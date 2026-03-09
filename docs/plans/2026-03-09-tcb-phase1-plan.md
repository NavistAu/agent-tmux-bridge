# TCB Phase 1: Foundation — Rust CLI + Basic Pane Operations

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Build the `tcb` Rust binary with basic pane operations (list, read, send, find, status, signal) and pane registration (mark, unmark, codeword resolution), outputting structured JSON.

**Architecture:** A Rust workspace with two crates: `tcb` (CLI binary) and `tcb-core` (shared library for tmux interaction, JSON output, pane resolution). The CLI uses `clap` for argument parsing and `serde_json` for structured output. All pane operations shell out to `tmux` commands. A thin bash wrapper script integrates with the Claude Code skill system.

**Tech Stack:** Rust (2024 edition), clap (derive), serde/serde_json, thiserror, assert_cmd/predicates (integration tests)

**Design doc:** `docs/plans/2026-03-09-tcb-v2-design.md`

**Phase 1 verification criteria (from design doc):**
- `tcb mark test-pane && tcb read test-pane` returns JSON with pane status
- `tcb send test-pane "echo hello" && tcb read test-pane` shows "hello" in output
- All commands refuse unregistered panes

---

## Project Structure

```
tmux-claude-bridge/
  Cargo.toml                    # workspace root
  crates/
    tcb-core/
      Cargo.toml
      src/
        lib.rs                  # re-exports
        tmux.rs                 # low-level tmux command wrappers
        pane.rs                 # pane discovery, registration, codeword resolution
        output.rs               # structured JSON output types
        error.rs                # error types
    tcb/
      Cargo.toml
      src/
        main.rs                 # clap CLI, subcommand dispatch
        commands/
          mod.rs
          list.rs
          read.rs
          send.rs
          find.rs
          status.rs
          signal.rs
          mark.rs
  tests/
    integration/
      helpers.rs                # test tmux session setup/teardown
      test_list.rs
      test_read.rs
      test_send.rs
      test_find.rs
      test_status.rs
      test_signal.rs
      test_mark.rs
      test_registration_gate.rs
  scripts/
    tcb-wrapper.sh              # bash wrapper for Claude Code skill
  SKILL.md                      # updated skill definition
  docs/                         # existing
  PLANNING.md                   # existing
  LANDSCAPE.md                  # existing
```

---

## Task 1: Initialize Rust Workspace

**Files:**
- Create: `Cargo.toml` (workspace root)
- Create: `crates/tcb-core/Cargo.toml`
- Create: `crates/tcb-core/src/lib.rs`
- Create: `crates/tcb/Cargo.toml`
- Create: `crates/tcb/src/main.rs`

**Step 1: Create workspace root Cargo.toml**

```toml
[workspace]
resolver = "2"
members = [
    "crates/tcb",
    "crates/tcb-core",
]

[workspace.package]
version = "2.0.0-alpha.1"
edition = "2024"
license = "MIT"
```

**Step 2: Create tcb-core crate**

`crates/tcb-core/Cargo.toml`:
```toml
[package]
name = "tcb-core"
version.workspace = true
edition.workspace = true

[dependencies]
serde = { version = "1", features = ["derive"] }
serde_json = "1"
thiserror = "2"
```

`crates/tcb-core/src/lib.rs`:
```rust
pub mod error;
pub mod output;
pub mod pane;
pub mod tmux;
```

Create empty module files:
- `crates/tcb-core/src/error.rs` with `// TODO`
- `crates/tcb-core/src/output.rs` with `// TODO`
- `crates/tcb-core/src/pane.rs` with `// TODO`
- `crates/tcb-core/src/tmux.rs` with `// TODO`

**Step 3: Create tcb CLI crate**

`crates/tcb/Cargo.toml`:
```toml
[package]
name = "tcb"
version.workspace = true
edition.workspace = true

[dependencies]
tcb-core = { path = "../tcb-core" }
clap = { version = "4", features = ["derive"] }
serde_json = "1"
```

`crates/tcb/src/main.rs`:
```rust
use clap::Parser;

#[derive(Parser)]
#[command(name = "tcb", about = "tmux-claude-bridge: shared workspace CLI")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(clap::Subcommand)]
enum Commands {
    /// Show registered panes
    List,
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        Commands::List => {
            eprintln!("tcb list: not yet implemented");
            std::process::exit(1);
        }
    }
}
```

**Step 4: Verify it compiles**

Run: `cd ~/.claude/skills/tmux-claude-bridge && cargo build`
Expected: Compiles successfully, produces `target/debug/tcb`

**Step 5: Verify CLI scaffolding works**

Run: `cargo run -- --help`
Expected: Shows "tmux-claude-bridge: shared workspace CLI" and "list" subcommand

Run: `cargo run -- list`
Expected: Prints "tcb list: not yet implemented" to stderr, exits 1

**Step 6: Commit**

```bash
git add Cargo.toml crates/
git commit -m "feat: initialize Rust workspace with tcb and tcb-core crates"
```

---

## Task 2: Error Types and tmux Command Layer

**Files:**
- Modify: `crates/tcb-core/src/error.rs`
- Modify: `crates/tcb-core/src/tmux.rs`
- Create: `crates/tcb-core/tests/tmux_tests.rs`

**Step 1: Write error types**

`crates/tcb-core/src/error.rs`:
```rust
use thiserror::Error;

#[derive(Error, Debug)]
pub enum TcbError {
    #[error("tmux pane '{0}' not found")]
    PaneNotFound(String),

    #[error("pane '{0}' is not registered — use `tcb mark` first")]
    PaneNotRegistered(String),

    #[error("codeword '{0}' not found — use `tcb list` to see registered panes")]
    CodewordNotFound(String),

    #[error("codeword '{0}' is already in use by pane {1}")]
    CodewordTaken(String, String),

    #[error("pane '{0}' is locked by session {1}")]
    PaneLocked(String, String),

    #[error("tmux command failed: {0}")]
    TmuxCommand(String),

    #[error("tmux is not running")]
    TmuxNotRunning,

    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, TcbError>;
```

**Step 2: Write tmux command wrapper**

`crates/tcb-core/src/tmux.rs`:
```rust
use crate::error::{TcbError, Result};
use std::process::Command;

/// Run a tmux command and return stdout as a string.
/// Returns TmuxNotRunning if tmux server isn't running.
/// Returns TmuxCommand error on non-zero exit.
pub fn tmux_cmd(args: &[&str]) -> Result<String> {
    let output = Command::new("tmux")
        .args(args)
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                TcbError::TmuxNotRunning
            } else {
                TcbError::Io(e)
            }
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("no server running")
            || stderr.contains("no current client")
            || stderr.contains("server not found")
        {
            return Err(TcbError::TmuxNotRunning);
        }
        return Err(TcbError::TmuxCommand(stderr.trim().to_string()));
    }

    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Check if a raw pane ID exists in tmux.
pub fn pane_exists(pane_id: &str) -> Result<bool> {
    match tmux_cmd(&["list-panes", "-t", pane_id, "-F", "#{pane_id}"]) {
        Ok(_) => Ok(true),
        Err(TcbError::TmuxCommand(_)) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Capture pane content. `lines` is how many lines of scrollback to include.
pub fn capture_pane(pane_id: &str, lines: u32) -> Result<String> {
    tmux_cmd(&[
        "capture-pane",
        "-t", pane_id,
        "-p",
        "-S", &format!("-{lines}"),
    ])
}

/// Send keys to a pane. If `literal` is true, uses -l flag (literal text).
pub fn send_keys(pane_id: &str, keys: &str, literal: bool) -> Result<()> {
    let mut args = vec!["send-keys", "-t", pane_id];
    if literal {
        args.push("-l");
    }
    args.push(keys);
    tmux_cmd(&args)?;
    Ok(())
}

/// Send Enter key to a pane.
pub fn send_enter(pane_id: &str) -> Result<()> {
    tmux_cmd(&["send-keys", "-t", pane_id, "Enter"])?;
    Ok(())
}

/// Send a signal key (C-c, C-d, Escape, etc.) to a pane.
pub fn send_signal(pane_id: &str, key: &str) -> Result<()> {
    tmux_cmd(&["send-keys", "-t", pane_id, key])?;
    Ok(())
}

/// Get a tmux option from a pane. Returns None if option is not set.
pub fn get_pane_option(pane_id: &str, option: &str) -> Result<Option<String>> {
    match tmux_cmd(&["show-options", "-p", "-t", pane_id, "-v", option]) {
        Ok(val) => {
            let trimmed = val.trim().to_string();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed))
            }
        }
        Err(TcbError::TmuxCommand(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Set a tmux user option on a pane.
pub fn set_pane_option(pane_id: &str, option: &str, value: &str) -> Result<()> {
    tmux_cmd(&["set-option", "-p", "-t", pane_id, option, value])?;
    Ok(())
}

/// Unset a tmux user option on a pane.
pub fn unset_pane_option(pane_id: &str, option: &str) -> Result<()> {
    tmux_cmd(&["set-option", "-p", "-t", pane_id, "-u", option])?;
    Ok(())
}

/// List all panes across all sessions. Returns raw tmux format output.
pub fn list_all_panes(format: &str) -> Result<String> {
    tmux_cmd(&["list-panes", "-a", "-F", format])
}
```

**Step 3: Verify it compiles**

Run: `cargo build`
Expected: Compiles

**Step 4: Commit**

```bash
git add crates/tcb-core/src/error.rs crates/tcb-core/src/tmux.rs
git commit -m "feat: add error types and tmux command wrapper layer"
```

---

## Task 3: Output Types (Structured JSON)

**Files:**
- Modify: `crates/tcb-core/src/output.rs`

**Step 1: Define output structs**

`crates/tcb-core/src/output.rs`:
```rust
use serde::Serialize;

/// Pane status info, included in every pane-targeting response.
#[derive(Debug, Clone, Serialize)]
pub struct PaneInfo {
    pub name: Option<String>,
    pub id: String,
    pub host: String,
    pub cwd: String,
    pub cmd: String,
    pub mode: String,
    pub locked: Option<String>,
}

/// Response from `tcb list`.
#[derive(Debug, Serialize)]
pub struct ListResponse {
    pub panes: Vec<PaneInfo>,
}

/// Response from `tcb read`.
#[derive(Debug, Serialize)]
pub struct ReadResponse {
    pub pane: PaneInfo,
    pub output: String,
    pub lines: usize,
}

/// Response from `tcb status`.
#[derive(Debug, Serialize)]
pub struct StatusResponse {
    pub pane: PaneInfo,
    pub screen: String,
    pub vault_running: bool,
    pub secrets_available: Vec<String>,
}

/// Response from `tcb find`.
#[derive(Debug, Serialize)]
pub struct FindResponse {
    pub matches: Vec<FindMatch>,
}

#[derive(Debug, Serialize)]
pub struct FindMatch {
    pub pane: PaneInfo,
    pub matched_line: String,
}

/// Response from `tcb send`.
#[derive(Debug, Serialize)]
pub struct SendResponse {
    pub status: String,
    pub pane: PaneInfo,
}

/// Response from `tcb signal`.
#[derive(Debug, Serialize)]
pub struct SignalResponse {
    pub status: String,
    pub pane: PaneInfo,
    pub key: String,
}

/// Response from `tcb mark`.
#[derive(Debug, Serialize)]
pub struct MarkResponse {
    pub status: String,
    pub name: String,
    pub pane_id: String,
}

/// Generic error response for JSON output.
#[derive(Debug, Serialize)]
pub struct ErrorResponse {
    pub error: String,
}

/// Print a JSON response to stdout and exit 0.
pub fn print_json<T: Serialize>(response: &T) {
    println!("{}", serde_json::to_string_pretty(response).unwrap());
}

/// Print a JSON error to stderr and exit with code.
pub fn print_error(error: &str) -> ! {
    eprintln!(
        "{}",
        serde_json::to_string_pretty(&ErrorResponse {
            error: error.to_string(),
        })
        .unwrap()
    );
    std::process::exit(1);
}
```

**Step 2: Verify it compiles**

Run: `cargo build`
Expected: Compiles

**Step 3: Commit**

```bash
git add crates/tcb-core/src/output.rs
git commit -m "feat: add structured JSON output types"
```

---

## Task 4: Pane Resolution (Codeword System)

**Files:**
- Modify: `crates/tcb-core/src/pane.rs`
- Create: `crates/tcb-core/src/pane_tests.rs` (unit tests with mock)

**Step 1: Implement pane discovery and codeword resolution**

`crates/tcb-core/src/pane.rs`:
```rust
use crate::error::{TcbError, Result};
use crate::output::PaneInfo;
use crate::tmux;

const TCB_NAME_OPTION: &str = "@tcb_name";
const TCB_LOCK_OPTION: &str = "@tcb_lock";

/// Raw pane data from tmux list-panes.
#[derive(Debug)]
struct RawPane {
    id: String,      // e.g. "6:1.4"
    cmd: String,
    cwd: String,
    width: String,
    height: String,
    active: bool,
}

/// Parse tmux list-panes output into RawPane structs.
fn parse_pane_list(output: &str) -> Vec<RawPane> {
    output
        .lines()
        .filter(|l| !l.is_empty())
        .filter_map(|line| {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() >= 5 {
                Some(RawPane {
                    id: parts[0].to_string(),
                    cmd: parts[1].to_string(),
                    cwd: parts[2].to_string(),
                    width: parts[3].to_string(),
                    height: parts[4].to_string(),
                    active: parts.get(5).is_some_and(|s| *s == "*"),
                })
            } else {
                None
            }
        })
        .collect()
}

/// List all tmux panes, enriching with TCB registration info.
pub fn list_panes() -> Result<Vec<PaneInfo>> {
    let format = "#{session_name}:#{window_index}.#{pane_index}\t#{pane_current_command}\t#{pane_current_path}\t#{pane_width}\t#{pane_height}\t#{?pane_active,*,}";
    let output = tmux::list_all_panes(format)?;
    let raw_panes = parse_pane_list(&output);

    let mut panes = Vec::new();
    for raw in raw_panes {
        let name = tmux::get_pane_option(&raw.id, TCB_NAME_OPTION)?;
        let locked = tmux::get_pane_option(&raw.id, TCB_LOCK_OPTION)?;

        // Extract hostname from cwd or use pane title
        let host = extract_hostname(&raw.id).unwrap_or_else(|| "localhost".to_string());

        panes.push(PaneInfo {
            name,
            id: raw.id,
            host,
            cwd: raw.cwd,
            cmd: raw.cmd,
            mode: "unknown".to_string(), // capture mode detection is Phase 2
            locked,
        });
    }

    Ok(panes)
}

/// Resolve a codeword to a pane ID. Returns error if not found.
pub fn resolve_codeword(codeword: &str) -> Result<String> {
    let panes = list_panes()?;
    for pane in &panes {
        if pane.name.as_deref() == Some(codeword) {
            return Ok(pane.id.clone());
        }
    }
    Err(TcbError::CodewordNotFound(codeword.to_string()))
}

/// Resolve a pane target: could be a codeword or a raw pane ID (with --force).
/// Returns (pane_id, PaneInfo).
pub fn resolve_target(target: &str, force: bool) -> Result<(String, PaneInfo)> {
    // First try as codeword
    let panes = list_panes()?;
    for pane in &panes {
        if pane.name.as_deref() == Some(target) {
            return Ok((pane.id.clone(), pane));
        }
    }

    // If force mode, try as raw pane ID
    if force {
        if tmux::pane_exists(target)? {
            // Build a minimal PaneInfo for the raw pane
            for pane in &panes {
                if pane.id == target {
                    return Ok((pane.id.clone(), pane));
                }
            }
        }
        return Err(TcbError::PaneNotFound(target.to_string()));
    }

    Err(TcbError::PaneNotRegistered(target.to_string()))
}

/// Register a pane with a codeword.
pub fn mark_pane(pane_id: &str, codeword: &str) -> Result<()> {
    // Verify pane exists
    if !tmux::pane_exists(pane_id)? {
        return Err(TcbError::PaneNotFound(pane_id.to_string()));
    }

    // Check codeword isn't already taken by another pane
    let panes = list_panes()?;
    for pane in &panes {
        if pane.name.as_deref() == Some(codeword) && pane.id != pane_id {
            return Err(TcbError::CodewordTaken(
                codeword.to_string(),
                pane.id.clone(),
            ));
        }
    }

    tmux::set_pane_option(pane_id, TCB_NAME_OPTION, codeword)?;
    Ok(())
}

/// Unregister a pane by codeword.
pub fn unmark_pane(codeword: &str) -> Result<()> {
    let pane_id = resolve_codeword(codeword)?;
    tmux::unset_pane_option(&pane_id, TCB_NAME_OPTION)?;
    // Also clear lock if set
    let _ = tmux::unset_pane_option(&pane_id, TCB_LOCK_OPTION);
    Ok(())
}

/// Get PaneInfo for a registered pane by codeword.
pub fn get_pane_info(codeword: &str) -> Result<PaneInfo> {
    let (_, info) = resolve_target(codeword, false)?;
    Ok(info)
}

/// Extract hostname from pane. Uses tmux pane_title or falls back.
fn extract_hostname(pane_id: &str) -> Option<String> {
    tmux::tmux_cmd(&["display-message", "-t", pane_id, "-p", "#{pane_title}"])
        .ok()
        .map(|s| {
            let trimmed = s.trim().to_string();
            // pane_title often contains "user@host: path" or just "host"
            if let Some(at_pos) = trimmed.find('@') {
                if let Some(colon_pos) = trimmed[at_pos..].find(':') {
                    trimmed[at_pos + 1..at_pos + colon_pos].to_string()
                } else {
                    trimmed[at_pos + 1..].to_string()
                }
            } else {
                trimmed
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_pane_list_basic() {
        let input = "main:0.0\tbash\t/home/user\t120\t40\t*\nmain:0.1\tvim\t/home/user/src\t120\t40\t\n";
        let panes = parse_pane_list(input);
        assert_eq!(panes.len(), 2);
        assert_eq!(panes[0].id, "main:0.0");
        assert_eq!(panes[0].cmd, "bash");
        assert!(panes[0].active);
        assert_eq!(panes[1].id, "main:0.1");
        assert_eq!(panes[1].cmd, "vim");
        assert!(!panes[1].active);
    }

    #[test]
    fn test_parse_pane_list_empty() {
        let panes = parse_pane_list("");
        assert!(panes.is_empty());
    }

    #[test]
    fn test_parse_pane_list_malformed_lines_skipped() {
        let input = "main:0.0\tbash\t/home\t120\t40\t*\nbad line\nmain:0.1\tvim\t/src\t80\t24\t\n";
        let panes = parse_pane_list(input);
        assert_eq!(panes.len(), 2);
    }
}
```

**Step 2: Verify unit tests pass**

Run: `cargo test -p tcb-core`
Expected: 3 tests pass (parse_pane_list_basic, parse_pane_list_empty, parse_pane_list_malformed_lines_skipped)

**Step 3: Commit**

```bash
git add crates/tcb-core/src/pane.rs
git commit -m "feat: add pane discovery and codeword resolution system"
```

---

## Task 5: CLI Subcommands — list, read, find, status

**Files:**
- Create: `crates/tcb/src/commands/mod.rs`
- Create: `crates/tcb/src/commands/list.rs`
- Create: `crates/tcb/src/commands/read.rs`
- Create: `crates/tcb/src/commands/find.rs`
- Create: `crates/tcb/src/commands/status.rs`
- Modify: `crates/tcb/src/main.rs`

**Step 1: Create command modules**

`crates/tcb/src/commands/mod.rs`:
```rust
pub mod find;
pub mod list;
pub mod mark;
pub mod read;
pub mod send;
pub mod signal;
pub mod status;
```

`crates/tcb/src/commands/list.rs`:
```rust
use tcb_core::output::{print_json, ListResponse};
use tcb_core::pane;

pub fn run(plain: bool) {
    let panes = match pane::list_panes() {
        Ok(p) => p,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    if plain {
        println!(
            "{:<18}  {:<14}  {:<20}  {:<14}  {}",
            "PANE", "NAME", "CMD", "CWD", "LOCKED"
        );
        for p in &panes {
            println!(
                "{:<18}  {:<14}  {:<20}  {:<14}  {}",
                p.id,
                p.name.as_deref().unwrap_or("-"),
                p.cmd,
                p.cwd,
                p.locked.as_deref().unwrap_or("-"),
            );
        }
    } else {
        print_json(&ListResponse { panes });
    }
}
```

`crates/tcb/src/commands/read.rs`:
```rust
use tcb_core::output::{print_json, ReadResponse};
use tcb_core::pane;
use tcb_core::tmux;

pub fn run(target: &str, lines: u32, force: bool, plain: bool) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    let content = match tmux::capture_pane(&pane_id, lines) {
        Ok(c) => c,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    if plain {
        print!("{content}");
    } else {
        let line_count = content.lines().count();
        print_json(&ReadResponse {
            pane: info,
            output: content,
            lines: line_count,
        });
    }
}
```

`crates/tcb/src/commands/find.rs`:
```rust
use tcb_core::output::{print_json, FindMatch, FindResponse};
use tcb_core::pane;
use tcb_core::tmux;

pub fn run(pattern: &str, plain: bool) {
    let panes = match pane::list_panes() {
        Ok(p) => p,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    let mut matches = Vec::new();
    for pane_info in panes {
        let content = match tmux::capture_pane(&pane_info.id, 100) {
            Ok(c) => c,
            Err(_) => continue,
        };

        for line in content.lines() {
            if line.to_lowercase().contains(&pattern.to_lowercase()) {
                matches.push(FindMatch {
                    pane: pane_info.clone(),
                    matched_line: line.trim().to_string(),
                });
                break; // one match per pane
            }
        }
    }

    if plain {
        for m in &matches {
            println!(
                "{}  ({})\n  > {}",
                m.pane.id,
                m.pane.name.as_deref().unwrap_or("-"),
                m.matched_line
            );
        }
    } else {
        print_json(&FindResponse { matches });
    }
}
```

`crates/tcb/src/commands/status.rs`:
```rust
use tcb_core::output::{print_json, StatusResponse};
use tcb_core::pane;

pub fn run(target: &str, force: bool, plain: bool) {
    let (_, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    if plain {
        println!("pane: {} ({})", info.id, info.name.as_deref().unwrap_or("-"));
        println!("host: {}", info.host);
        println!("cwd:  {}", info.cwd);
        println!("cmd:  {}", info.cmd);
        println!("mode: {}", info.mode);
        println!(
            "lock: {}",
            info.locked.as_deref().unwrap_or("none")
        );
    } else {
        print_json(&StatusResponse {
            pane: info,
            screen: "normal".to_string(), // Phase 2+ will detect alternate screen
            vault_running: false,          // Phase 4 will check vault
            secrets_available: vec![],     // Phase 4 will query vault
        });
    }
}
```

**Step 2: Create stub files for send, signal, mark (implemented in next tasks)**

`crates/tcb/src/commands/send.rs`:
```rust
pub fn run(_target: &str, _text: &str, _no_enter: bool, _force: bool, _plain: bool) {
    tcb_core::output::print_error("send: not yet implemented");
}
```

`crates/tcb/src/commands/signal.rs`:
```rust
pub fn run(_target: &str, _key: &str, _force: bool, _plain: bool) {
    tcb_core::output::print_error("signal: not yet implemented");
}
```

`crates/tcb/src/commands/mark.rs`:
```rust
pub fn run_mark(_name: &str, _pane: Option<&str>) {
    tcb_core::output::print_error("mark: not yet implemented");
}

pub fn run_unmark(_name: &str) {
    tcb_core::output::print_error("unmark: not yet implemented");
}
```

**Step 3: Wire up main.rs with all subcommands**

`crates/tcb/src/main.rs`:
```rust
use clap::Parser;

mod commands;

#[derive(Parser)]
#[command(name = "tcb", about = "tmux-claude-bridge: shared workspace CLI")]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    /// Output plain text instead of JSON
    #[arg(long, global = true)]
    plain: bool,

    /// Operate on unregistered panes (use raw pane ID)
    #[arg(long, global = true)]
    force: bool,
}

#[derive(clap::Subcommand)]
enum Commands {
    /// Show all panes (registered and unregistered)
    List,

    /// Read pane contents
    Read {
        /// Pane codeword (or raw ID with --force)
        target: String,

        /// Number of scrollback lines to capture
        #[arg(long, short = 'n', default_value = "50")]
        lines: u32,
    },

    /// Search pane content for a pattern
    Find {
        /// Text pattern to search for (case-insensitive)
        pattern: String,
    },

    /// Show pane status (host, cwd, process, etc.)
    Status {
        /// Pane codeword (or raw ID with --force)
        target: String,
    },

    /// Send text to a pane
    Send {
        /// Pane codeword (or raw ID with --force)
        target: String,

        /// Text to send
        text: String,

        /// Don't send Enter after text
        #[arg(long)]
        no_enter: bool,
    },

    /// Send a signal key (C-c, C-d, Escape, etc.)
    Signal {
        /// Pane codeword (or raw ID with --force)
        target: String,

        /// Key to send (e.g. C-c, C-d, Escape)
        key: String,
    },

    /// Register a pane with a codeword
    Mark {
        /// Codeword to assign
        name: String,

        /// Raw pane ID (defaults to current pane)
        #[arg(long)]
        pane: Option<String>,
    },

    /// Unregister a pane
    Unmark {
        /// Codeword to remove
        name: String,
    },
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        Commands::List => commands::list::run(cli.plain),
        Commands::Read { target, lines } => {
            commands::read::run(&target, lines, cli.force, cli.plain)
        }
        Commands::Find { pattern } => commands::find::run(&pattern, cli.plain),
        Commands::Status { target } => commands::status::run(&target, cli.force, cli.plain),
        Commands::Send {
            target,
            text,
            no_enter,
        } => commands::send::run(&target, &text, no_enter, cli.force, cli.plain),
        Commands::Signal { target, key } => {
            commands::signal::run(&target, &key, cli.force, cli.plain)
        }
        Commands::Mark { name, pane } => {
            commands::mark::run_mark(&name, pane.as_deref())
        }
        Commands::Unmark { name } => commands::mark::run_unmark(&name),
    }
}
```

**Step 4: Verify it compiles and --help shows all subcommands**

Run: `cargo build`
Expected: Compiles

Run: `cargo run -- --help`
Expected: Shows list, read, find, status, send, signal, mark, unmark subcommands

**Step 5: Commit**

```bash
git add crates/tcb/src/
git commit -m "feat: add CLI subcommands for list, read, find, status (+ stubs for send, signal, mark)"
```

---

## Task 6: CLI Subcommands — send, signal, mark/unmark

**Files:**
- Modify: `crates/tcb/src/commands/send.rs`
- Modify: `crates/tcb/src/commands/signal.rs`
- Modify: `crates/tcb/src/commands/mark.rs`

**Step 1: Implement send**

`crates/tcb/src/commands/send.rs`:
```rust
use tcb_core::output::{print_json, SendResponse};
use tcb_core::pane;
use tcb_core::tmux;

pub fn run(target: &str, text: &str, no_enter: bool, force: bool, plain: bool) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    if let Err(e) = tmux::send_keys(&pane_id, text, true) {
        tcb_core::output::print_error(&e.to_string());
    }

    if !no_enter {
        if let Err(e) = tmux::send_enter(&pane_id) {
            tcb_core::output::print_error(&e.to_string());
        }
    }

    if plain {
        println!("sent to {}", info.id);
    } else {
        print_json(&SendResponse {
            status: "sent".to_string(),
            pane: info,
        });
    }
}
```

**Step 2: Implement signal**

`crates/tcb/src/commands/signal.rs`:
```rust
use tcb_core::output::{print_json, SignalResponse};
use tcb_core::pane;
use tcb_core::tmux;

pub fn run(target: &str, key: &str, force: bool, plain: bool) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    if let Err(e) = tmux::send_signal(&pane_id, key) {
        tcb_core::output::print_error(&e.to_string());
    }

    if plain {
        println!("sent {} to {}", key, info.id);
    } else {
        print_json(&SignalResponse {
            status: "sent".to_string(),
            pane: info,
            key: key.to_string(),
        });
    }
}
```

**Step 3: Implement mark/unmark**

`crates/tcb/src/commands/mark.rs`:
```rust
use tcb_core::output::{print_json, MarkResponse};
use tcb_core::pane;
use tcb_core::tmux;

pub fn run_mark(name: &str, pane_id_arg: Option<&str>) {
    // If no pane specified, try to detect current pane from $TMUX_PANE
    let pane_id = match pane_id_arg {
        Some(id) => id.to_string(),
        None => match std::env::var("TMUX_PANE") {
            Ok(p) => {
                // $TMUX_PANE gives %id, need to resolve to session:window.pane format
                match resolve_tmux_pane_env(&p) {
                    Some(id) => id,
                    None => tcb_core::output::print_error(
                        "could not detect current pane — provide --pane explicitly",
                    ),
                }
            }
            Err(_) => tcb_core::output::print_error(
                "no --pane specified and $TMUX_PANE not set — are you inside tmux?",
            ),
        },
    };

    if let Err(e) = pane::mark_pane(&pane_id, name) {
        tcb_core::output::print_error(&e.to_string());
    }

    print_json(&MarkResponse {
        status: "marked".to_string(),
        name: name.to_string(),
        pane_id,
    });
}

pub fn run_unmark(name: &str) {
    if let Err(e) = pane::unmark_pane(name) {
        tcb_core::output::print_error(&e.to_string());
    }

    print_json(&MarkResponse {
        status: "unmarked".to_string(),
        name: name.to_string(),
        pane_id: String::new(),
    });
}

/// Resolve $TMUX_PANE (%123) to session:window.pane format.
fn resolve_tmux_pane_env(tmux_pane: &str) -> Option<String> {
    let format = "#{session_name}:#{window_index}.#{pane_index}";
    tmux::tmux_cmd(&[
        "display-message",
        "-t", tmux_pane,
        "-p", format,
    ])
    .ok()
    .map(|s| s.trim().to_string())
    .filter(|s| !s.is_empty())
}
```

**Step 4: Verify it compiles**

Run: `cargo build`
Expected: Compiles

**Step 5: Commit**

```bash
git add crates/tcb/src/commands/send.rs crates/tcb/src/commands/signal.rs crates/tcb/src/commands/mark.rs
git commit -m "feat: implement send, signal, mark/unmark commands"
```

---

## Task 7: Integration Test Harness

**Files:**
- Create: `tests/integration/helpers.rs`
- Create: `tests/integration/main.rs`
- Modify: `crates/tcb/Cargo.toml` (add dev-dependencies)

**Step 1: Add test dependencies**

Add to `crates/tcb/Cargo.toml`:
```toml
[dev-dependencies]
assert_cmd = "2"
predicates = "3"
serde_json = "1"
```

**Step 2: Create test harness**

The integration tests need a real tmux session. The harness creates a dedicated
tmux session with test panes, runs tests, then tears it down.

`tests/integration/helpers.rs`:
```rust
use std::process::Command;

pub const TEST_SESSION: &str = "tcb-test";

/// Create a test tmux session with two panes.
/// Returns the pane IDs of the two panes.
pub fn setup_test_session() -> (String, String) {
    // Kill any leftover test session
    let _ = Command::new("tmux")
        .args(["kill-session", "-t", TEST_SESSION])
        .output();

    // Create session (detached)
    Command::new("tmux")
        .args(["new-session", "-d", "-s", TEST_SESSION, "-x", "120", "-y", "40"])
        .output()
        .expect("failed to create test tmux session");

    // Split to create second pane
    Command::new("tmux")
        .args(["split-window", "-t", TEST_SESSION, "-h"])
        .output()
        .expect("failed to split test pane");

    // Get pane IDs
    let output = Command::new("tmux")
        .args([
            "list-panes",
            "-t", TEST_SESSION,
            "-F", "#{session_name}:#{window_index}.#{pane_index}",
        ])
        .output()
        .expect("failed to list test panes");

    let panes: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|s| s.to_string())
        .collect();

    assert!(panes.len() >= 2, "expected at least 2 panes, got {}", panes.len());

    // Small delay for shells to initialize
    std::thread::sleep(std::time::Duration::from_millis(500));

    (panes[0].clone(), panes[1].clone())
}

/// Tear down the test tmux session.
pub fn teardown_test_session() {
    let _ = Command::new("tmux")
        .args(["kill-session", "-t", TEST_SESSION])
        .output();
}

/// Get the path to the tcb binary (built by cargo).
pub fn tcb_bin() -> String {
    let output = Command::new("cargo")
        .args(["build", "--quiet"])
        .output()
        .expect("cargo build failed");
    assert!(output.status.success(), "cargo build failed");

    // Find the binary
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    // Walk up to workspace root
    let workspace_root = std::path::Path::new(manifest_dir)
        .parent()  // crates/
        .unwrap()
        .parent()  // workspace root
        .unwrap();
    let bin_path = workspace_root.join("target/debug/tcb");
    assert!(bin_path.exists(), "tcb binary not found at {}", bin_path.display());
    bin_path.to_string_lossy().to_string()
}
```

`tests/integration/main.rs`:
```rust
mod helpers;

// Test modules will be added in subsequent tasks
mod test_list;
mod test_mark;
mod test_read;
mod test_registration_gate;
mod test_send;
```

**Step 3: Create first integration test — list**

`tests/integration/test_list.rs`:
```rust
use crate::helpers::*;
use std::process::Command;

#[test]
fn test_list_returns_json_with_panes() {
    let (_pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    let output = Command::new(&tcb)
        .args(["list"])
        .output()
        .expect("tcb list failed");

    assert!(output.status.success(), "tcb list failed: {}", String::from_utf8_lossy(&output.stderr));

    let json: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("invalid JSON from tcb list");

    let panes = json["panes"].as_array().expect("panes should be an array");
    assert!(
        panes.iter().any(|p| p["id"].as_str().unwrap().starts_with("tcb-test:")),
        "should find tcb-test session panes"
    );

    teardown_test_session();
}

#[test]
fn test_list_plain_shows_header() {
    let (_pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    let output = Command::new(&tcb)
        .args(["list", "--plain"])
        .output()
        .expect("tcb list --plain failed");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("PANE"), "plain output should have header");

    teardown_test_session();
}
```

**Step 4: Run the integration test**

Run: `cargo test --test integration -- test_list`
Expected: 2 tests pass (requires tmux to be available)

**Step 5: Commit**

```bash
git add tests/ crates/tcb/Cargo.toml
git commit -m "feat: add integration test harness with tmux session setup/teardown"
```

---

## Task 8: Integration Tests — mark, read, send, registration gate

**Files:**
- Create: `tests/integration/test_mark.rs`
- Create: `tests/integration/test_read.rs`
- Create: `tests/integration/test_send.rs`
- Create: `tests/integration/test_registration_gate.rs`

**Step 1: Mark/unmark tests**

`tests/integration/test_mark.rs`:
```rust
use crate::helpers::*;
use std::process::Command;

#[test]
fn test_mark_and_unmark() {
    let (pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Mark pane1 as "infra"
    let output = Command::new(&tcb)
        .args(["mark", "infra", "--pane", &pane1])
        .output()
        .expect("tcb mark failed");
    assert!(output.status.success(), "mark failed: {}", String::from_utf8_lossy(&output.stderr));

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "marked");
    assert_eq!(json["name"], "infra");

    // Verify it shows up in list
    let output = Command::new(&tcb)
        .args(["list"])
        .output()
        .expect("tcb list failed");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let panes = json["panes"].as_array().unwrap();
    assert!(
        panes.iter().any(|p| p["name"] == "infra"),
        "should find 'infra' in pane list"
    );

    // Unmark
    let output = Command::new(&tcb)
        .args(["unmark", "infra"])
        .output()
        .expect("tcb unmark failed");
    assert!(output.status.success());

    // Verify it's gone
    let output = Command::new(&tcb)
        .args(["list"])
        .output()
        .expect("tcb list failed");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let panes = json["panes"].as_array().unwrap();
    assert!(
        !panes.iter().any(|p| p["name"] == "infra"),
        "should not find 'infra' after unmark"
    );

    teardown_test_session();
}

#[test]
fn test_mark_duplicate_codeword_fails() {
    let (pane1, pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Mark pane1 as "web"
    Command::new(&tcb)
        .args(["mark", "web", "--pane", &pane1])
        .output()
        .expect("first mark failed");

    // Try to mark pane2 with same codeword
    let output = Command::new(&tcb)
        .args(["mark", "web", "--pane", &pane2])
        .output()
        .expect("second mark failed");

    assert!(!output.status.success(), "duplicate codeword should fail");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("already in use"), "should mention codeword conflict");

    teardown_test_session();
}
```

**Step 2: Read tests**

`tests/integration/test_read.rs`:
```rust
use crate::helpers::*;
use std::process::Command;

#[test]
fn test_read_registered_pane() {
    let (pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Register pane
    Command::new(&tcb)
        .args(["mark", "test-read", "--pane", &pane1])
        .output()
        .unwrap();

    // Read it
    let output = Command::new(&tcb)
        .args(["read", "test-read"])
        .output()
        .expect("tcb read failed");

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json["pane"]["name"] == "test-read");
    assert!(json["output"].is_string());
    assert!(json["lines"].is_number());

    teardown_test_session();
}
```

**Step 3: Send tests**

`tests/integration/test_send.rs`:
```rust
use crate::helpers::*;
use std::process::Command;

#[test]
fn test_send_text_appears_in_pane() {
    let (pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Register pane
    Command::new(&tcb)
        .args(["mark", "test-send", "--pane", &pane1])
        .output()
        .unwrap();

    // Send a command
    let output = Command::new(&tcb)
        .args(["send", "test-send", "echo TCB_SEND_TEST"])
        .output()
        .expect("tcb send failed");

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "sent");

    // Wait for command to execute
    std::thread::sleep(std::time::Duration::from_millis(500));

    // Read pane and verify text appeared
    let output = Command::new(&tcb)
        .args(["read", "test-send", "--lines", "10"])
        .output()
        .expect("tcb read failed");

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let content = json["output"].as_str().unwrap();
    assert!(
        content.contains("TCB_SEND_TEST"),
        "sent text should appear in pane output, got: {content}"
    );

    teardown_test_session();
}
```

**Step 4: Registration gate tests**

`tests/integration/test_registration_gate.rs`:
```rust
use crate::helpers::*;
use std::process::Command;

#[test]
fn test_read_unregistered_pane_fails() {
    let (pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Try to read without registering — should fail
    let output = Command::new(&tcb)
        .args(["read", &pane1])
        .output()
        .expect("tcb read failed");

    // The pane ID is treated as a codeword and won't be found
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("not found") || stderr.contains("not registered"),
        "should refuse unregistered pane: {stderr}"
    );
}

#[test]
fn test_read_unregistered_pane_with_force_succeeds() {
    let (pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Try with --force — should work with raw pane ID
    let output = Command::new(&tcb)
        .args(["read", &pane1, "--force"])
        .output()
        .expect("tcb read --force failed");

    assert!(
        output.status.success(),
        "should succeed with --force: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn test_send_unregistered_pane_fails() {
    let (pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    let output = Command::new(&tcb)
        .args(["send", &pane1, "echo hi"])
        .output()
        .expect("tcb send failed");

    assert!(!output.status.success());
}

#[test]
fn test_status_unregistered_pane_fails() {
    let (pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    let output = Command::new(&tcb)
        .args(["status", &pane1])
        .output()
        .expect("tcb status failed");

    assert!(!output.status.success());
}
```

**Step 5: Run all integration tests**

Run: `cargo test --test integration`
Expected: All tests pass

**Step 6: Commit**

```bash
git add tests/integration/
git commit -m "test: add integration tests for mark, read, send, and registration gate"
```

---

## Task 9: Bash Wrapper Script for Claude Code Skill

**Files:**
- Create: `scripts/tcb-wrapper.sh`

**Step 1: Create the wrapper**

`scripts/tcb-wrapper.sh`:
```bash
#!/bin/bash
# tcb-wrapper.sh — thin wrapper for Claude Code skill integration
# Locates and runs the tcb binary, handling PATH resolution.
set -uo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SKILL_DIR="$(dirname "$SCRIPT_DIR")"

# Look for tcb binary in order:
# 1. $SKILL_DIR/target/release/tcb (local build)
# 2. $SKILL_DIR/target/debug/tcb (local dev build)
# 3. PATH
find_tcb() {
    local release="$SKILL_DIR/target/release/tcb"
    local debug="$SKILL_DIR/target/debug/tcb"

    if [[ -x "$release" ]]; then
        echo "$release"
    elif [[ -x "$debug" ]]; then
        echo "$debug"
    elif command -v tcb &>/dev/null; then
        command -v tcb
    else
        echo "Error: tcb binary not found" >&2
        echo "Build with: cd $SKILL_DIR && cargo build --release" >&2
        exit 1
    fi
}

TCB="$(find_tcb)"
exec "$TCB" "$@"
```

**Step 2: Make it executable**

Run: `chmod +x scripts/tcb-wrapper.sh`

**Step 3: Commit**

```bash
git add scripts/tcb-wrapper.sh
git commit -m "feat: add bash wrapper script for Claude Code skill integration"
```

---

## Task 10: Update SKILL.md for Phase 1

**Files:**
- Modify: `SKILL.md`

**Step 1: Rewrite SKILL.md**

Replace the current SKILL.md with the Phase 1 version. This will be expanded
in later phases as capabilities land.

```markdown
---
name: tmux-claude-bridge
description: >-
  Use when the user has tmux sessions open and wants Claude to work in the same
  terminal space. Enables shared workspace — user and Claude see the same panes,
  can observe each other's actions. Use for SSH sessions, sudo shells, REPLs,
  build watchers, log tailing, or any interactive terminal the user has open.
---

# TCB — Tmux Claude Bridge

Work alongside the user in their tmux sessions. Both sides see the same panes.

**Script location:** `~/.claude/skills/tmux-claude-bridge/scripts/tcb-wrapper.sh`
**Binary name:** `tcb` (via wrapper)

## Quick Reference

| Command | Description |
|---------|-------------|
| `tcb list` | Show all panes with registration status |
| `tcb mark <name> --pane <id>` | Register a pane with a codeword |
| `tcb unmark <name>` | Unregister a pane |
| `tcb read <name>` | Read pane contents |
| `tcb find <pattern>` | Search pane content |
| `tcb status <name>` | Show pane state (host, cwd, process) |
| `tcb send <name> <text>` | Send text to a pane |
| `tcb signal <name> <key>` | Send signal key (C-c, C-d, Escape) |

All commands output JSON by default. Add `--plain` for human-readable text.

## Mandatory Rules

1. **Always `tcb status` before first interaction** with any pane in a session.
2. **Never send `exit`, `logout`, or Ctrl+D** unless the user explicitly asks.
3. **Always use codewords**, never raw pane IDs. Use `tcb list` to discover panes, ask the user to `tcb mark` the pane they want you to use.
4. **Use the Agent tool for multi-step tmux workflows.** The subagent owns the interaction and returns a summary. This keeps the main context clean.

## Workflow

### 1. Discover panes

```bash
tcb list
```

Ask the user which pane to use. They register it:
```bash
tcb mark infra --pane 6:1.4
```

### 2. Check state before acting

```bash
tcb status infra
```

### 3. Interact

```bash
tcb send infra "systemctl status nginx"
tcb read infra --lines 30
```

### 4. Signal if needed

```bash
tcb signal infra C-c    # interrupt
tcb signal infra Escape  # escape key
```
```

**Step 2: Commit**

```bash
git add SKILL.md
git commit -m "docs: rewrite SKILL.md for tcb Phase 1"
```

---

## Task 11: Final Phase 1 Verification

Run the full verification criteria from the design doc:

**Test 1: Mark and read**
```bash
# Find a real pane
tcb list --plain
# Mark it (use actual pane ID from list output)
tcb mark test-pane --pane <actual-pane-id>
# Read it
tcb read test-pane
# Expected: JSON with pane.name = "test-pane", output field with content
```

**Test 2: Send and read**
```bash
tcb send test-pane "echo hello-from-tcb"
# Wait a moment
tcb read test-pane --lines 5
# Expected: output contains "hello-from-tcb"
```

**Test 3: Registration gate**
```bash
tcb read nonexistent-codeword
# Expected: JSON error about codeword not found, non-zero exit
```

**Test 4: Full test suite**
```bash
cargo test
# Expected: all unit and integration tests pass
```

**Clean up:**
```bash
tcb unmark test-pane
```

**Step 1: Run all tests and verify**

Run: `cargo test`
Expected: All tests pass

**Step 2: Final commit if any fixes were needed**

```bash
git add -A
git commit -m "fix: phase 1 verification fixes"
```

---

## Phases 2-7 Roadmap

These phases will be planned in detail when Phase 1 is complete and stable.
Each phase builds on the previous and has its own verification criteria
(defined in the design doc).

### Phase 2: Shell Integration + Clean Capture
- Shell integration script (`__tcb_exec`) in bash/zsh/fish variants
- `tcb run` command using `wait-for` + temp file capture
- `pipe-pane` fallback with OSC markers and adaptive polling
- Mode auto-detection per pane
- Integration tests for both capture modes
- **Depends on:** Phase 1 (pane resolution, send_keys, tmux wrappers)

### Phase 3: Async Model
- `tcb start`, `tcb poll`, `tcb await`, `tcb cancel` commands
- Handle management (JSON files in `/tmp/tcb-handles/`)
- Reimplement `tcb run` as `start` + `await`
- Integration tests for async lifecycle
- **Depends on:** Phase 2 (output capture, run command)

### Phase 4: Secret Vault
- `tcb-vault` daemon binary (second crate in workspace)
- Unix socket IPC between tcb and tcb-vault
- `tcb vault store`, `capture`, `send`, `list`, `purge` commands
- Deterministic redaction (exact-match stored secrets)
- Pane PID monitoring + TTL-based purge
- Credential capture flow with echo disable
- **Depends on:** Phase 1 (pane resolution), Phase 2 (output capture for redaction integration)

### Phase 5: Heuristic Redaction
- Parse gitleaks.toml into compiled `RegexSet`
- Entropy-based detection
- Combined redaction pipeline (deterministic first, heuristic second)
- Integration with `tcb run` output path
- **Depends on:** Phase 4 (vault provides deterministic tier)

### Phase 6: tmux Plugin (TPM)
- TPM-compatible plugin structure
- `prefix + m` keybinding for pane registration
- Shell integration auto-sourcing via tmux hooks
- Auto-inject sequence (SCP > public URL > heredoc > pipe-pane fallback)
- Status bar widget
- Claim/release locking with stale TTL
- `tcb setup` for sandbox configuration
- **Depends on:** Phase 2 (shell integration script), Phase 1 (mark/unmark)

### Phase 7: Audit Logging + SKILL.md Rewrite
- JSONL audit log with rotation
- `tcb log` command with filtering
- Full SKILL.md rewrite with subagent templates and all commands
- **Depends on:** All previous phases
