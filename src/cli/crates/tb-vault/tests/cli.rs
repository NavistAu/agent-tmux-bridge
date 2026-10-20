//! Argument handling must happen before the daemon binds its socket.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn scratch_tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tbv-cli-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Run `tb-vault <args>` with a private TMPDIR. Returns (exit success,
/// stdout+stderr, whether any socket file was created). Kills the process if
/// it is still running after a few seconds (i.e. it started the daemon).
fn run(tag: &str, args: &[&str]) -> (Option<i32>, String, bool) {
    let tmp = scratch_tmpdir(tag);
    let mut child = Command::new(env!("CARGO_BIN_EXE_tb-vault"))
        .args(args)
        .env("TMPDIR", &tmp)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let code = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status.code();
        }
        if start.elapsed() > Duration::from_secs(3) {
            child.kill().unwrap();
            child.wait().unwrap();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let out = child.wait_with_output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let bound = std::fs::read_dir(&tmp).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .contains("tb-vault")
    });
    let _ = std::fs::remove_dir_all(&tmp);
    (code, text, bound)
}

#[test]
fn help_prints_usage_and_exits_without_binding() {
    for flag in ["--help", "-h"] {
        let (code, text, bound) = run("help", &[flag]);
        assert_eq!(code, Some(0), "{flag} should exit 0, output: {text}");
        assert!(text.contains("Usage"), "{flag} should print usage: {text}");
        assert!(!bound, "{flag} must not bind the socket");
    }
}

#[test]
fn version_prints_and_exits_without_binding() {
    for flag in ["--version", "-V"] {
        let (code, text, bound) = run("version", &[flag]);
        assert_eq!(code, Some(0), "{flag} should exit 0, output: {text}");
        assert!(text.contains(env!("CARGO_PKG_VERSION")), "{text}");
        assert!(!bound, "{flag} must not bind the socket");
    }
}

#[test]
fn unknown_flag_is_refused_without_binding() {
    let (code, text, bound) = run("unknown", &["--bogus"]);
    assert_eq!(code, Some(2), "unknown flag should exit 2, output: {text}");
    assert!(text.contains("--bogus"), "should name the flag: {text}");
    assert!(!bound, "unknown flag must not bind the socket");
}
