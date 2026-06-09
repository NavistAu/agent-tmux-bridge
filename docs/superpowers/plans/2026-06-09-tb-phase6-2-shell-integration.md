# tb Phase 6 — Plan 2 of 3: Shell integration (invisible exit codes)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add an opt-in, invisible exit-code path for local shells: `tb init` emits a snippet that installs passive `preexec`/`precmd` hooks; the command is sent verbatim (clean history, no flashed line) and the hooks publish the exit code via nonce-keyed pane options, with `wait-for` as a wake hint. Falls back to Plan 1's sentinel when integration is absent.

**Architecture:** `tb init [--zsh|--bash|--fish]` prints a per-shell snippet (embedded with `include_str!`) that sets `@tb_integrated` and installs hooks. tb correlates each command with a `nonce`: it sets `@tb_pending=<nonce>` before sending; `preexec` captures the nonce into a shell-local; `precmd` publishes `@tb_exit_<nonce>`/`@tb_done_<nonce>` and signals `tb_done_<nonce>`. The persisted option is the source of completion truth (no missed-edge race); `wait-for` is only a low-latency wake. Integration is preferred for local shells where `@tb_integrated` is set; everything else stays on Plan 1's sentinel/diff paths.

**Tech Stack:** Rust 2024 (`tb`, `tb-core`); zsh `add-zsh-hook`; bash `DEBUG` trap + `PROMPT_COMMAND` (chained, never overwriting); fish `--on-event` functions; tmux pane user options + `wait-for`.

**Spec:** `docs/superpowers/specs/2026-06-09-tb-phase6-design.md` (§2 integration, §2a handle state, §4 `tb init`).

**Depends on:** Plan 1 (PaneKind, CaptureStrategy, Handle fields, sentinel fallback already in place).

---

## File structure

| File | Responsibility | Action |
|---|---|---|
| `src/cli/crates/tb-core/shell/tb-integration.zsh` | zsh hook snippet | Create |
| `src/cli/crates/tb-core/shell/tb-integration.bash` | bash hook snippet (chained DEBUG/PROMPT_COMMAND) | Create |
| `src/cli/crates/tb-core/shell/tb-integration.fish` | fish event-function snippet | Create |
| `src/cli/crates/tb/src/commands/init.rs` | `tb init` — print the snippet for a shell | Create |
| `src/cli/crates/tb/src/commands/mod.rs` | register `init` | Modify |
| `src/cli/crates/tb/src/main.rs` | `Init` subcommand | Modify |
| `src/cli/crates/tb-core/src/capture.rs` | integration detection + branch in run/start/poll/await/cancel | Modify |
| `src/cli/crates/tb/tests/integration/test_integration.rs` | integration-path + hook-coexistence tests | Create |
| `src/cli/crates/tb/tests/integration/main.rs` | register `test_integration` | Modify |

---

## Task 1: Integration snippets

**Files:**
- Create: `src/cli/crates/tb-core/shell/tb-integration.zsh`
- Create: `src/cli/crates/tb-core/shell/tb-integration.bash`
- Create: `src/cli/crates/tb-core/shell/tb-integration.fish`

Nonce note: tb sanitizes nonces to `[A-Za-z0-9_]` (replacing `-`), so `@tb_exit_<nonce>` / `tb_done_<nonce>` are valid tmux option/channel names. The snippets treat `@tb_pending`'s value as opaque.

- [ ] **Step 1: zsh snippet**

```zsh
# tb shell integration (zsh) — source via: source <(tb init --zsh)
if [ -n "$TMUX_PANE" ]; then
  typeset -g _tb_nonce=""
  _tb_preexec() {
    _tb_nonce=$(tmux show -p -v @tb_pending 2>/dev/null)
    [ -n "$_tb_nonce" ] && tmux set -p -u @tb_pending 2>/dev/null
  }
  _tb_precmd() {
    local ec=$?
    if [ -n "$_tb_nonce" ]; then
      tmux set -p "@tb_exit_${_tb_nonce}" "$ec" 2>/dev/null
      tmux set -p "@tb_done_${_tb_nonce}" 1 2>/dev/null
      tmux wait-for -S "tb_done_${_tb_nonce}" 2>/dev/null
      _tb_nonce=""
    fi
  }
  autoload -Uz add-zsh-hook
  add-zsh-hook preexec _tb_preexec
  add-zsh-hook precmd _tb_precmd
  tmux set -p @tb_integrated 1 2>/dev/null
fi
```

- [ ] **Step 2: bash snippet (chain, never overwrite; degrade if DEBUG owned)**

```bash
# tb shell integration (bash) — source via: source <(tb init --bash)
if [ -n "$TMUX_PANE" ] && [ -z "$_tb_loaded" ]; then
  _tb_loaded=1
  _tb_nonce=""
  _tb_in_cmd=""
  # Preserve any existing DEBUG trap so we chain rather than clobber it.
  _tb_prev_debug="$(trap -p DEBUG | sed -n "s/^trap -- '\(.*\)' DEBUG$/\1/p")"
  _tb_preexec() {
    [ -n "$COMP_LINE" ] && return                       # skip during completion
    [ -n "$_tb_prev_debug" ] && eval "$_tb_prev_debug"  # run inherited trap
    if [ -z "$_tb_in_cmd" ]; then
      _tb_in_cmd=1
      _tb_nonce=$(tmux show -p -v @tb_pending 2>/dev/null)
      [ -n "$_tb_nonce" ] && tmux set -p -u @tb_pending 2>/dev/null
    fi
  }
  _tb_precmd() {
    local ec=$?
    _tb_in_cmd=""
    if [ -n "$_tb_nonce" ]; then
      tmux set -p "@tb_exit_${_tb_nonce}" "$ec" 2>/dev/null
      tmux set -p "@tb_done_${_tb_nonce}" 1 2>/dev/null
      tmux wait-for -S "tb_done_${_tb_nonce}" 2>/dev/null
      _tb_nonce=""
    fi
  }
  trap '_tb_preexec' DEBUG
  # precmd first so $? is the just-finished command; preserve existing PROMPT_COMMAND.
  case "$PROMPT_COMMAND" in
    *_tb_precmd*) : ;;
    *) PROMPT_COMMAND="_tb_precmd${PROMPT_COMMAND:+; $PROMPT_COMMAND}" ;;
  esac
  tmux set -p @tb_integrated 1 2>/dev/null
fi
```

- [ ] **Step 3: fish snippet**

```fish
# tb shell integration (fish) — source via: tb init --fish | source
if set -q TMUX_PANE
    set -g _tb_nonce ""
    function _tb_preexec --on-event fish_preexec
        set -g _tb_nonce (tmux show -p -v @tb_pending 2>/dev/null)
        test -n "$_tb_nonce"; and tmux set -p -u @tb_pending 2>/dev/null
    end
    function _tb_postexec --on-event fish_postexec
        set -l ec $status
        if test -n "$_tb_nonce"
            tmux set -p "@tb_exit_$_tb_nonce" $ec 2>/dev/null
            tmux set -p "@tb_done_$_tb_nonce" 1 2>/dev/null
            tmux wait-for -S "tb_done_$_tb_nonce" 2>/dev/null
            set -g _tb_nonce ""
        end
    end
    tmux set -p @tb_integrated 1 2>/dev/null
end
```

- [ ] **Step 4: Commit**

```bash
git add src/cli/crates/tb-core/shell/
git commit -m "feat(tb-core): shell integration snippets (zsh/bash/fish)"
```

---

## Task 2: `tb init` command

**Files:**
- Create: `src/cli/crates/tb/src/commands/init.rs`
- Modify: `src/cli/crates/tb/src/commands/mod.rs`
- Modify: `src/cli/crates/tb/src/main.rs`

- [ ] **Step 1: Create `init.rs`**

```rust
const ZSH: &str = include_str!("../../../tb-core/shell/tb-integration.zsh");
const BASH: &str = include_str!("../../../tb-core/shell/tb-integration.bash");
const FISH: &str = include_str!("../../../tb-core/shell/tb-integration.fish");

/// Print the shell-integration snippet for the requested shell. When no shell
/// is given, detect from $SHELL (defaulting to bash).
pub fn run(shell: Option<&str>) {
    let detected;
    let shell_type = match shell {
        Some(s) => s,
        None => {
            detected = std::env::var("SHELL").unwrap_or_default();
            if detected.contains("zsh") {
                "zsh"
            } else if detected.contains("fish") {
                "fish"
            } else {
                "bash"
            }
        }
    };
    match shell_type {
        "zsh" => print!("{ZSH}"),
        "bash" => print!("{BASH}"),
        "fish" => print!("{FISH}"),
        other => {
            eprintln!("unsupported shell: {other}. Supported: zsh, bash, fish");
            std::process::exit(1);
        }
    }
}
```

- [ ] **Step 2: Register in `mod.rs`**

Add `pub mod init;` to `src/cli/crates/tb/src/commands/mod.rs`.

- [ ] **Step 3: Add the `Init` subcommand in `main.rs`**

Add to the `Commands` enum:

```rust
    /// Print shell integration to source (enables invisible exit-code capture)
    Init {
        /// Shell to emit integration for (defaults to $SHELL)
        #[arg(long, value_parser = ["zsh", "bash", "fish"])]
        shell: Option<String>,
    },
```

Note the `--zsh`/`--bash`/`--fish` ergonomic in the spec is expressed here as `tb init --shell zsh`. To support the bare `tb init --zsh` form, instead add three boolean flags and resolve them:

```rust
    Init {
        #[arg(long)] zsh: bool,
        #[arg(long)] bash: bool,
        #[arg(long)] fish: bool,
    },
```

and dispatch:

```rust
        Commands::Init { zsh, bash, fish } => {
            let shell = if zsh { Some("zsh") } else if bash { Some("bash") }
                        else if fish { Some("fish") } else { None };
            commands::init::run(shell);
        }
```

- [ ] **Step 4: Build + smoke test**

Run: `cargo build -p tb && cargo run -p tb -- init --zsh | head -3`
Expected: prints the zsh snippet header.

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb/src/commands/init.rs src/cli/crates/tb/src/commands/mod.rs src/cli/crates/tb/src/main.rs
git commit -m "feat(tb): tb init — emit shell integration snippet"
```

---

## Task 3: Integration detection + `run_command` integration branch

**Files:**
- Modify: `src/cli/crates/tb-core/src/capture.rs`

- [ ] **Step 1: Add integration helpers**

Add to `capture.rs`:

```rust
/// True if the pane has shell integration active (set by `tb init`).
fn is_integrated(pane: &PaneId) -> bool {
    matches!(tmux::get_pane_option(pane, "@tb_integrated"), Ok(Some(_)))
}

/// Generate a nonce safe for tmux option/channel names ([A-Za-z0-9_]).
fn safe_nonce() -> String {
    generate_seq_id().replace('-', "_")
}

/// Block until the integration hooks publish completion for `nonce`, or
/// timeout. Source of truth is the persisted `@tb_done_<nonce>` option;
/// `wait-for` is only a wake hint (so a completion that landed before we
/// started waiting is never missed). Returns (exit_code, after_capture).
fn await_integration(
    pane: &PaneId,
    nonce: &str,
    timeout: Duration,
) -> Result<(Option<i32>, String)> {
    let done_opt = format!("@tb_done_{nonce}");
    let exit_opt = format!("@tb_exit_{nonce}");
    let channel = format!("tb_done_{nonce}");
    let start = Instant::now();
    loop {
        if matches!(tmux::get_pane_option(pane, &done_opt), Ok(Some(_))) {
            let code = tmux::get_pane_option(pane, &exit_opt)
                .ok()
                .flatten()
                .and_then(|s| s.trim().parse::<i32>().ok());
            let after = strip_ansi(&tmux::capture_pane(pane, 500)?);
            let _ = tmux::unset_pane_option(pane, &done_opt);
            let _ = tmux::unset_pane_option(pane, &exit_opt);
            return Ok((code, after));
        }
        if start.elapsed() > timeout {
            return Err(TcbError::Timeout(timeout.as_secs()));
        }
        if !tmux::pane_exists(pane)? {
            return Err(TcbError::CaptureError("pane died during command".into()));
        }
        // Wake hint: returns on signal or its own short timeout; we re-check
        // the option either way.
        let _ = tmux::wait_for(&channel, Duration::from_millis(500));
    }
}
```

- [ ] **Step 2: Prefer integration in `run_command` for local shells**

In `run_command`, inside the `Shell | Ssh` match arm, add an integration branch *before* the sentinel (integration only applies to local `Shell`, never `Ssh` — a remote shell can't set the local option):

```rust
        crate::pane_kind::PaneKind::Shell if is_integrated(pane) => {
            let nonce = safe_nonce();
            tmux::set_pane_option(pane, "@tb_pending", &nonce)?;
            tmux::send_keys(pane, cmd, true)?;   // verbatim — no wrapper
            tmux::send_enter(pane)?;
            let (code, after) = await_integration(pane, &nonce, timeout)?;
            let diff = compute_diff(&before, &after);  // no sentinel to strip
            return Ok(RunResult {
                command: cmd.to_string(),
                before,
                after,
                diff,
                pane_current_command: get_pane_command(pane)?,
                exit_code: code,
            });
        }
```

Place this arm above the existing `Shell | Ssh => { ... sentinel ... }` arm so the guard takes precedence.

- [ ] **Step 3: Build, expect success**

Run: `cargo build -p tb-core`
Expected: compiles.

- [ ] **Step 4: Commit**

```bash
git add src/cli/crates/tb-core/src/capture.rs
git commit -m "feat(tb-core): integration exit-code path for run_command (nonce-keyed options)"
```

---

## Task 4: Integration in async (start/poll/await/cancel)

**Files:**
- Modify: `src/cli/crates/tb-core/src/capture.rs`

- [ ] **Step 1: `start_command` integration branch**

In `start_command`, add an integration branch for local integrated shells, ahead of the sentinel branch:

```rust
        crate::pane_kind::PaneKind::Shell if is_integrated(pane) => {
            let nonce = safe_nonce();
            tmux::set_pane_option(pane, "@tb_pending", &nonce)?;
            tmux::send_keys(pane, cmd, true)?;
            tmux::send_enter(pane)?;
            (CaptureStrategy::Integration, Some(nonce), None)
        }
```

(The tuple shape `(strategy, nonce, pipe_file)` matches Plan 1's `start_command`; integration has no pipe file.) Also set `wait_channel: handle nonce -> Some(format!("tb_done_{}", n))` when building the `Handle`: change the `Handle { … wait_channel: None, … }` line to derive it from the nonce:

```rust
        wait_channel: nonce.as_ref().map(|n| format!("tb_done_{n}")),
```

- [ ] **Step 2: `poll_handle` Integration arm**

Add a match arm in `poll_handle` (alongside `Sentinel` and the `_ =>` diff arm):

```rust
        CaptureStrategy::Integration => {
            let nonce = handle.nonce.clone().unwrap_or_default();
            let done_opt = format!("@tb_done_{nonce}");
            let exit_opt = format!("@tb_exit_{nonce}");
            if matches!(tmux::get_pane_option(&handle.pane_id, &done_opt), Ok(Some(_))) {
                handle.exit_code = tmux::get_pane_option(&handle.pane_id, &exit_opt)
                    .ok().flatten().and_then(|s| s.trim().parse::<i32>().ok());
                handle.diff = Some(compute_diff(&handle.before_snapshot, &current));
                handle.status = "completed".to_string();
                handle.elapsed = Some(handle.compute_elapsed());
                let _ = tmux::unset_pane_option(&handle.pane_id, &done_opt);
                let _ = tmux::unset_pane_option(&handle.pane_id, &exit_opt);
            } else {
                handle.diff = Some(compute_diff(&handle.before_snapshot, &current));
            }
        }
```

- [ ] **Step 3: `await_handle` Integration arm**

Add to the `await_handle` match:

```rust
        CaptureStrategy::Integration => {
            let nonce = handle.nonce.clone().unwrap_or_default();
            match await_integration(&handle.pane_id, &nonce, timeout) {
                Ok((code, after)) => {
                    handle.exit_code = code;
                    handle.diff = Some(compute_diff(&handle.before_snapshot, &after));
                    handle.status = "completed".to_string();
                }
                Err(TcbError::CaptureError(_)) => {
                    handle.status = "pane_dead".to_string();
                }
                Err(e) => return Err(e),
            }
        }
```

- [ ] **Step 4: `cancel_handle` Integration cleanup**

Extend the sentinel-cleanup block in `cancel_handle`:

```rust
    if handle.capture_strategy == CaptureStrategy::Integration {
        if let Some(ref nonce) = handle.nonce {
            let _ = tmux::unset_pane_option(&handle.pane_id, &format!("@tb_done_{nonce}"));
            let _ = tmux::unset_pane_option(&handle.pane_id, &format!("@tb_exit_{nonce}"));
            let _ = tmux::unset_pane_option(&handle.pane_id, "@tb_pending");
        }
    }
```

- [ ] **Step 5: Build + workspace tests**

Run: `cargo build -p tb-core && cargo test -p tb-core`
Expected: compiles; unit tests pass.

- [ ] **Step 6: Commit**

```bash
git add src/cli/crates/tb-core/src/capture.rs
git commit -m "feat(tb-core): integration strategy in start/poll/await/cancel"
```

---

## Task 5: Integration tests (real shells)

**Files:**
- Create: `src/cli/crates/tb/tests/integration/test_integration.rs`
- Modify: `src/cli/crates/tb/tests/integration/main.rs`

> Use the existing integration harness helpers. These need a real shell that can `source` the snippet. Reuse the Docker/bash pane helpers from `test_run.rs`.

- [ ] **Step 1: Register the test module**

Add `mod test_integration;` to `src/cli/crates/tb/tests/integration/main.rs`.

- [ ] **Step 2: Integrated run produces exit code with NO sentinel in the pane**

```rust
#[test]
fn integrated_run_is_invisible_and_reports_exit_code() {
    let pane = setup_marked_bash_pane("integ");
    // Activate integration in the pane.
    run_tb(&["send", "integ", "source <(./target/debug/tb init --bash)"]);
    std::thread::sleep(std::time::Duration::from_millis(200));

    let out = run_tb(&["run", "integ", "false"]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["exit_code"], 1);

    // The command must have been sent verbatim — no TB_EXIT marker anywhere.
    let screen = run_tb(&["read", "integ", "--lines", "50"]);
    assert!(!screen.contains("TB_EXIT"), "integration must not emit a sentinel");
    teardown(pane);
}
```

- [ ] **Step 3: Hook coexistence — existing PROMPT_COMMAND survives**

```rust
#[test]
fn bash_integration_preserves_existing_prompt_command() {
    let pane = setup_marked_bash_pane("coexist");
    run_tb(&["send", "coexist", "export PROMPT_COMMAND='echo PRE_EXISTING_MARK'"]);
    std::thread::sleep(std::time::Duration::from_millis(150));
    run_tb(&["send", "coexist", "source <(./target/debug/tb init --bash)"]);
    std::thread::sleep(std::time::Duration::from_millis(150));
    let out = run_tb(&["run", "coexist", "true"]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["exit_code"], 0);
    // The user's PROMPT_COMMAND still fires.
    let screen = run_tb(&["read", "coexist", "--lines", "50"]);
    assert!(screen.contains("PRE_EXISTING_MARK"));
    teardown(pane);
}
```

- [ ] **Step 4: Missed-edge — completion before await still resolves**

```rust
#[test]
fn integrated_start_completes_before_await() {
    let pane = setup_marked_bash_pane("integ_async");
    run_tb(&["send", "integ_async", "source <(./target/debug/tb init --bash)"]);
    std::thread::sleep(std::time::Duration::from_millis(200));
    let handle = run_tb(&["start", "integ_async", "false"]).trim().to_string();
    std::thread::sleep(std::time::Duration::from_millis(300)); // finishes first
    let out = run_tb(&["await", &handle]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["exit_code"], 1);
    teardown(pane);
}
```

- [ ] **Step 5: Run the integration suite**

Run: `cargo test -p tb --test integration -- integrated_ bash_integration`
Expected: PASS (requires tmux + bash).

- [ ] **Step 6: Full sweep + commit**

Run: `cargo test --workspace`

```bash
git add src/cli/crates/tb/tests/integration/
git commit -m "test(tb): integration-path, hook-coexistence, and missed-edge tests"
```

---

## Self-review

- **Spec coverage:** §4 `tb init` → Tasks 1,2; §2 nonce protocol + transport → Tasks 1,3,4; §2a `wait_channel`/strategy → Task 4. Integration is local-`Shell`-only (ssh stays on sentinel per §1) — enforced by the `if is_integrated` guard sitting under the `Shell` arm only.
- **Types consistent:** `CaptureStrategy::Integration`, `safe_nonce`, `await_integration`, `is_integrated`, option names `@tb_pending`/`@tb_exit_<nonce>`/`@tb_done_<nonce>`, channel `tb_done_<nonce>` match across tasks and snippets.
- **No placeholders:** snippets and Rust are complete.
- **Degradation:** bash snippet bails (does not set `@tb_integrated`) only via the `_tb_loaded` guard; if a framework owns DEBUG, the chained `_tb_prev_debug eval` preserves it. If integration is absent, tb falls back to the Plan 1 sentinel automatically (the `if is_integrated` guard fails).
