pub mod protocol;
pub mod store;

use protocol::{Request, Response, ResponseData, SecretInfo};
use store::SecretStore;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use nix::unistd::getuid;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::sync::{Mutex, Notify};

// ---------------------------------------------------------------------------
// Helper functions
// ---------------------------------------------------------------------------

/// Returns the path for the vault Unix socket. Uses the system temp dir
/// (honoring `$TMPDIR`); must match the client's `socket_path` in
/// `tb-core::vault`. The uid keeps it per-user when the temp dir is shared.
fn socket_path() -> PathBuf {
    let uid = getuid();
    std::env::temp_dir().join(format!("tb-vault-{}.sock", uid))
}

/// Query tmux for codewords assigned to live panes.
/// Returns a list of codeword strings (the `@tb_name` option value for each pane).
fn get_live_pane_codewords() -> Vec<String> {
    // Get all pane IDs
    let output = match std::process::Command::new("tmux")
        .args(["list-panes", "-a", "-F", "#{pane_id}"])
        .output()
    {
        Ok(o) => o,
        Err(_) => return Vec::new(),
    };

    if !output.status.success() {
        return Vec::new();
    }

    let pane_ids: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| l.to_string())
        .collect();

    let mut codewords = Vec::new();
    for pane_id in &pane_ids {
        if let Ok(o) = std::process::Command::new("tmux")
            .args(["show-options", "-p", "-t", pane_id, "-v", "@tb_name"])
            .output()
            && o.status.success()
        {
            let cw = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if !cw.is_empty() {
                codewords.push(cw);
            }
        }
    }

    codewords
}

/// Send a secret value to a tmux pane using send-keys -l (literal).
fn send_secret_to_pane(value: &str, pane_id: &str) -> Result<(), String> {
    let status = std::process::Command::new("tmux")
        .args(["send-keys", "-t", pane_id, "-l", value])
        .status()
        .map_err(|e| format!("failed to run tmux send-keys: {}", e))?;

    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "tmux send-keys exited with status {}",
            status.code().unwrap_or(-1)
        ))
    }
}

// ---------------------------------------------------------------------------
// Request handling
// ---------------------------------------------------------------------------

async fn handle_request(
    req: Request,
    store: &Arc<Mutex<SecretStore>>,
    _shutdown: &Arc<Notify>,
) -> Response {
    match req {
        Request::Ping => Response::ok(),

        Request::Store {
            name,
            value,
            panes,
            ttl_secs,
        } => {
            let mut s = store.lock().await;
            s.store(name, value, panes, ttl_secs);
            Response::ok()
        }

        Request::List => {
            let s = store.lock().await;
            let secrets: Vec<SecretInfo> = s
                .list()
                .into_iter()
                .map(|m| SecretInfo {
                    name: m.name,
                    panes: m.panes,
                    ttl_secs: m.ttl_secs,
                    age_secs: m.age_secs,
                })
                .collect();
            Response::ok_with(ResponseData::SecretList { secrets })
        }

        Request::Purge { name } => {
            let mut s = store.lock().await;
            if s.purge(&name) {
                Response::ok()
            } else {
                Response::error(format!("secret '{}' not found", name))
            }
        }

        Request::PurgeAll => {
            let mut s = store.lock().await;
            s.purge_all();
            Response::ok()
        }

        Request::Redact { text } => {
            let s = store.lock().await;
            let (redacted, det_count, heur_count) = s.redact_combined(&text);
            Response::ok_with(ResponseData::Redacted {
                text: redacted,
                count: det_count,
                heuristic_count: heur_count,
            })
        }

        Request::Send { name, pane_id } => {
            let s = store.lock().await;
            match s.get(&name) {
                Some(value) => {
                    let value = value.to_string();
                    drop(s); // release lock before calling tmux
                    match send_secret_to_pane(&value, &pane_id) {
                        Ok(()) => Response::ok(),
                        Err(e) => Response::error(e),
                    }
                }
                None => Response::error(format!("secret '{}' not found", name)),
            }
        }

        Request::Capture {
            name,
            pane_id,
            pane_codeword,
            prompt,
            ttl_secs,
        } => {
            // 1. Send prompt to pane
            let prompt_status = std::process::Command::new("tmux")
                .args(["send-keys", "-t", &pane_id, "-l", &prompt])
                .status();
            if let Err(e) = prompt_status {
                return Response::error(format!("failed to send prompt: {}", e));
            }

            // 2. Send shell command to disable echo, read input, re-enable echo, write to temp file
            let random_suffix: u64 = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos() as u64
                ^ std::process::id() as u64;
            let capture_file = std::env::temp_dir()
                .join(format!("tb-capture-{:x}", random_suffix))
                .to_string_lossy()
                .into_owned();
            let shell_cmd = format!(
                "stty -echo; read -r __tb_val; stty echo; printf '%s' \"$__tb_val\" > {}; unset __tb_val\n",
                shell_escape(&capture_file)
            );
            let cmd_status = std::process::Command::new("tmux")
                .args(["send-keys", "-t", &pane_id, "-l", &shell_cmd])
                .status();
            if let Err(e) = cmd_status {
                return Response::error(format!("failed to send capture command: {}", e));
            }

            // 3. Poll for temp file (up to 120s)
            let capture_path = PathBuf::from(&capture_file);
            let deadline = Instant::now() + std::time::Duration::from_secs(120);
            loop {
                if capture_path.exists() {
                    // Small delay to ensure the file is fully written
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    break;
                }
                if Instant::now() >= deadline {
                    return Response::error("capture timed out after 120s");
                }
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            }

            // 4. Read value from temp file, delete file immediately
            let value = match std::fs::read_to_string(&capture_path) {
                Ok(v) => v,
                Err(e) => {
                    return Response::error(format!("failed to read capture file: {}", e));
                }
            };
            let _ = std::fs::remove_file(&capture_path);

            // 5. Store in SecretStore
            let panes = if let Some(cw) = pane_codeword {
                vec![cw]
            } else {
                vec![]
            };
            {
                let mut s = store.lock().await;
                s.store(name.clone(), value, panes, ttl_secs);
            }

            // 6. Return Captured response
            Response::ok_with(ResponseData::Captured { name })
        }

        Request::Shutdown => {
            // The actual shutdown notification is handled by the caller
            // (handle_connection) after writing the response.
            Response::ok()
        }
    }
}

/// Minimal shell escaping for a file path used in a shell command.
fn shell_escape(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

// ---------------------------------------------------------------------------
// Main
// ---------------------------------------------------------------------------

const USAGE: &str = "\
tb-vault: in-memory secret daemon for tb (started on demand by `tb`)

Usage: tb-vault [OPTIONS]

Options:
  -h, --help     Print this help and exit
  -V, --version  Print the version and exit

With no options, binds the per-user vault socket and serves until killed.";

/// What the command line asks for. Decided before anything is bound.
#[derive(Debug, PartialEq, Eq)]
enum Invocation {
    Serve,
    Help,
    Version,
    Unknown(String),
}

fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Invocation {
    let mut args = args.into_iter();
    match args.next().as_deref() {
        None => Invocation::Serve,
        Some("-h" | "--help") => Invocation::Help,
        Some("-V" | "--version") => Invocation::Version,
        Some(other) => Invocation::Unknown(other.to_string()),
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    match parse_args(std::env::args().skip(1)) {
        Invocation::Serve => {}
        Invocation::Help => {
            println!("{USAGE}");
            return Ok(());
        }
        Invocation::Version => {
            println!("tb-vault {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Invocation::Unknown(arg) => {
            eprintln!("tb-vault: unrecognised argument '{arg}'\n\n{USAGE}");
            std::process::exit(2);
        }
    }

    let path = socket_path();

    // Remove stale socket file on startup
    if path.exists() {
        std::fs::remove_file(&path)?;
    }

    // Bind the Unix socket listener
    let listener = UnixListener::bind(&path)?;

    // Set socket permissions to 0600
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(&path, perms)?;
    }

    eprintln!("tb-vault: listening on {}", path.display());

    let store = Arc::new(Mutex::new(SecretStore::new()));
    let shutdown = Arc::new(Notify::new());

    // Spawn the background maintenance task
    let bg_store = Arc::clone(&store);
    let bg_shutdown = Arc::clone(&shutdown);
    tokio::spawn(async move {
        background_task(bg_store, bg_shutdown).await;
    });

    // Accept loop with shutdown support
    let accept_shutdown = Arc::clone(&shutdown);
    loop {
        tokio::select! {
            result = listener.accept() => {
                match result {
                    Ok((stream, _addr)) => {
                        let conn_store = Arc::clone(&store);
                        let conn_shutdown = Arc::clone(&shutdown);
                        tokio::spawn(async move {
                            handle_connection(stream, conn_store, conn_shutdown).await;
                        });
                    }
                    Err(e) => {
                        eprintln!("tb-vault: accept error: {}", e);
                    }
                }
            }
            _ = accept_shutdown.notified() => {
                eprintln!("tb-vault: shutting down");
                break;
            }
        }
    }

    // Clean up socket file on shutdown
    let _ = std::fs::remove_file(&path);
    eprintln!("tb-vault: socket removed, exiting");

    Ok(())
}

// ---------------------------------------------------------------------------
// Connection handling
// ---------------------------------------------------------------------------

async fn handle_connection(
    stream: tokio::net::UnixStream,
    store: Arc<Mutex<SecretStore>>,
    shutdown: Arc<Notify>,
) {
    let (reader, mut writer) = stream.into_split();
    let buf_reader = BufReader::new(reader);
    let mut lines = buf_reader.lines();

    while let Ok(Some(line)) = lines.next_line().await {
        let response = match serde_json::from_str::<Request>(&line) {
            Ok(req) => {
                let is_shutdown = matches!(req, Request::Shutdown);
                let resp = handle_request(req, &store, &shutdown).await;
                if is_shutdown {
                    // Write the response before triggering shutdown
                    let mut resp_json = serde_json::to_string(&resp).unwrap_or_default();
                    resp_json.push('\n');
                    let _ = writer.write_all(resp_json.as_bytes()).await;
                    let _ = writer.flush().await;
                    shutdown.notify_waiters();
                    return;
                }
                resp
            }
            Err(e) => Response::error(format!("invalid request: {}", e)),
        };

        let mut resp_json = match serde_json::to_string(&response) {
            Ok(j) => j,
            Err(e) => {
                eprintln!("tb-vault: failed to serialize response: {}", e);
                continue;
            }
        };
        resp_json.push('\n');

        if writer.write_all(resp_json.as_bytes()).await.is_err() {
            break;
        }
        if writer.flush().await.is_err() {
            break;
        }
    }
}

// ---------------------------------------------------------------------------
// Background maintenance task
// ---------------------------------------------------------------------------

async fn background_task(store: Arc<Mutex<SecretStore>>, shutdown: Arc<Notify>) {
    let mut idle_since: Option<Instant> = None;
    let mut interval = tokio::time::interval(std::time::Duration::from_secs(10));

    loop {
        tokio::select! {
            _ = interval.tick() => {
                let mut s = store.lock().await;

                // Purge expired secrets
                let expired = s.purge_expired();
                for name in &expired {
                    eprintln!("tb-vault: purged expired secret '{}'", name);
                }

                // Purge secrets with dead panes
                let live_codewords = get_live_pane_codewords();
                let dead = s.purge_dead_panes(&live_codewords);
                for name in &dead {
                    eprintln!("tb-vault: purged dead-pane secret '{}'", name);
                }

                // Auto-shutdown: if store is empty for 60s continuous
                if s.is_empty() {
                    match idle_since {
                        Some(since) if since.elapsed().as_secs() >= 60 => {
                            eprintln!("tb-vault: idle for 60s, shutting down");
                            drop(s);
                            shutdown.notify_waiters();
                            return;
                        }
                        Some(_) => {} // still waiting
                        None => {
                            idle_since = Some(Instant::now());
                        }
                    }
                } else {
                    idle_since = None;
                }
            }
            _ = shutdown.notified() => {
                return;
            }
        }
    }
}
