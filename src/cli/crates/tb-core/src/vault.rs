use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::time::Duration;

use nix::unistd::getuid;
use serde::{Deserialize, Serialize};

use crate::error::{Result, TcbError};
use crate::pane_id::PaneId;

// ---------------------------------------------------------------------------
// Protocol types (must match tb-vault's protocol.rs exactly)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "method", content = "params")]
enum Request {
    Store {
        name: String,
        value: String,
        panes: Vec<String>,
        ttl_secs: Option<u64>,
    },
    Capture {
        name: String,
        pane_id: PaneId,
        pane_codeword: Option<String>,
        prompt: String,
        ttl_secs: Option<u64>,
    },
    Send {
        name: String,
        pane_id: PaneId,
    },
    List,
    Purge {
        name: String,
    },
    PurgeAll,
    Redact {
        text: String,
    },
    Ping,
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status")]
enum Response {
    Ok {
        #[serde(skip_serializing_if = "Option::is_none")]
        data: Option<ResponseData>,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum ResponseData {
    SecretList {
        secrets: Vec<SecretInfo>,
    },
    Redacted {
        text: String,
        count: u32,
        heuristic_count: u32,
    },
    Captured {
        name: String,
    },
    SecretNames {
        names: Vec<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecretInfo {
    pub name: String,
    pub panes: Vec<String>,
    pub ttl_secs: Option<u64>,
    pub age_secs: u64,
}

// ---------------------------------------------------------------------------
// VaultClient
// ---------------------------------------------------------------------------

/// Path for the vault Unix socket. Uses the system temp dir (honoring
/// `$TMPDIR`); must match the daemon's `socket_path` in `tb-vault`.
fn socket_path() -> String {
    std::env::temp_dir()
        .join(format!("tb-vault-{}.sock", getuid()))
        .to_string_lossy()
        .into_owned()
}

pub struct VaultClient {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

impl VaultClient {
    /// Connect to the vault daemon socket.
    pub fn connect() -> Result<Self> {
        let path = socket_path();
        let stream = UnixStream::connect(&path)
            .map_err(|e| TcbError::VaultError(format!("cannot connect to vault at {path}: {e}")))?;
        stream
            .set_read_timeout(Some(Duration::from_secs(130)))
            .map_err(|e| TcbError::VaultError(format!("failed to set read timeout: {e}")))?;
        let writer = stream
            .try_clone()
            .map_err(|e| TcbError::VaultError(format!("failed to clone stream: {e}")))?;
        Ok(Self {
            reader: BufReader::new(stream),
            writer,
        })
    }

    /// Send a request and read the response.
    fn call(&mut self, req: &Request) -> Result<Response> {
        let mut line = serde_json::to_string(req)
            .map_err(|e| TcbError::VaultError(format!("serialize request: {e}")))?;
        line.push('\n');
        self.writer
            .write_all(line.as_bytes())
            .map_err(|e| TcbError::VaultError(format!("write to vault: {e}")))?;
        self.writer
            .flush()
            .map_err(|e| TcbError::VaultError(format!("flush to vault: {e}")))?;

        let mut buf = String::new();
        self.reader
            .read_line(&mut buf)
            .map_err(|e| TcbError::VaultError(format!("read from vault: {e}")))?;
        if buf.is_empty() {
            return Err(TcbError::VaultError("vault closed the connection".into()));
        }
        serde_json::from_str(&buf)
            .map_err(|e| TcbError::VaultError(format!("deserialize response: {e}")))
    }

    /// Unwrap an Ok response or convert Error into TcbError::VaultError.
    fn ok_response(&mut self, req: &Request) -> Result<Option<ResponseData>> {
        match self.call(req)? {
            Response::Ok { data } => Ok(data),
            Response::Error { message } => Err(TcbError::VaultError(message)),
        }
    }

    pub fn ping(&mut self) -> Result<()> {
        self.ok_response(&Request::Ping)?;
        Ok(())
    }

    pub fn store(
        &mut self,
        name: String,
        value: String,
        panes: Vec<String>,
        ttl_secs: Option<u64>,
    ) -> Result<()> {
        self.ok_response(&Request::Store {
            name,
            value,
            panes,
            ttl_secs,
        })?;
        Ok(())
    }

    pub fn capture(
        &mut self,
        name: String,
        pane_id: PaneId,
        pane_codeword: Option<String>,
        prompt: String,
        ttl_secs: Option<u64>,
    ) -> Result<()> {
        self.ok_response(&Request::Capture {
            name,
            pane_id,
            pane_codeword,
            prompt,
            ttl_secs,
        })?;
        Ok(())
    }

    pub fn send_secret(&mut self, name: String, pane_id: PaneId) -> Result<()> {
        self.ok_response(&Request::Send { name, pane_id })?;
        Ok(())
    }

    pub fn list(&mut self) -> Result<Vec<SecretInfo>> {
        match self.ok_response(&Request::List)? {
            Some(ResponseData::SecretList { secrets }) => Ok(secrets),
            _ => Ok(Vec::new()),
        }
    }

    pub fn purge(&mut self, name: String) -> Result<()> {
        self.ok_response(&Request::Purge { name })?;
        Ok(())
    }

    pub fn purge_all(&mut self) -> Result<()> {
        self.ok_response(&Request::PurgeAll)?;
        Ok(())
    }

    pub fn redact(&mut self, text: String) -> Result<(String, u32, u32)> {
        match self.ok_response(&Request::Redact { text })? {
            Some(ResponseData::Redacted {
                text,
                count,
                heuristic_count,
            }) => Ok((text, count, heuristic_count)),
            _ => Err(TcbError::VaultError(
                "unexpected response from redact".into(),
            )),
        }
    }

    pub fn secret_names(&mut self) -> Result<Vec<String>> {
        let secrets = self.list()?;
        Ok(secrets.into_iter().map(|s| s.name).collect())
    }
}

// ---------------------------------------------------------------------------
// Free functions
// ---------------------------------------------------------------------------

/// Returns true if the vault daemon is reachable and responds to ping.
pub fn is_running() -> bool {
    VaultClient::connect().and_then(|mut c| c.ping()).is_ok()
}

/// Ensure the vault daemon is running. If not, spawn it and wait up to 3s.
pub fn ensure_running() -> Result<()> {
    if is_running() {
        return Ok(());
    }

    // Find the tb-vault binary next to the current executable.
    let current_exe = std::env::current_exe()
        .map_err(|e| TcbError::VaultError(format!("cannot determine current exe: {e}")))?;
    let exe_dir = current_exe
        .parent()
        .ok_or_else(|| TcbError::VaultError("cannot determine exe directory".into()))?;
    let vault_bin = exe_dir.join("tb-vault");
    if !vault_bin.exists() {
        return Err(TcbError::VaultError(format!(
            "tb-vault binary not found at {}",
            vault_bin.display()
        )));
    }

    // Spawn detached.
    Command::new(&vault_bin)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| TcbError::VaultError(format!("failed to spawn tb-vault: {e}")))?;

    // Poll for up to 3 seconds.
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        if is_running() {
            return Ok(());
        }
    }

    Err(TcbError::VaultError(
        "tb-vault did not start within 3 seconds".into(),
    ))
}
