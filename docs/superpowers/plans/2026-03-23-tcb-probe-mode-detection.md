# tcb Probe & Mode Detection Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add `tcb probe` and `tcb mode` commands for calibrating and detecting vi insert/normal mode in tmux panes.

**Architecture:** `probe` runs the A123 calibration trick, stores insert/normal signatures keyed by process name in `/tmp/tcb-signatures.json`. `mode` does a fast read-only check by comparing current capture against stored signatures. Optional prompt injection for shells with no visible mode indicator.

**Tech Stack:** Rust, existing tcb-core infrastructure (tmux wrappers, capture, serde)

**Spec:** `docs/superpowers/specs/2026-03-23-tcb-probe-mode-detection-design.md`

---

## File Structure

```
Create:
  src/cli/crates/tcb-core/src/probe.rs       # Calibration logic, signature storage, mode checking
  src/cli/crates/tcb/src/commands/probe.rs    # CLI command: tcb probe
  src/cli/crates/tcb/src/commands/mode.rs     # CLI command: tcb mode

Modify:
  src/cli/crates/tcb-core/src/lib.rs          # Add pub mod probe
  src/cli/crates/tcb-core/src/output.rs       # Add ProbeResponse, ModeResponse
  src/cli/crates/tcb/src/commands/mod.rs      # Add pub mod probe, pub mod mode
  src/cli/crates/tcb/src/main.rs              # Add Probe and Mode subcommands

Test probes:
  tests/tmux-assumptions/probe/send-keys/17-calibration-round-trip.sh
  tests/tmux-assumptions/probe/send-keys/18-calibration-after-process-change.sh
  tests/tmux-assumptions/probe/send-keys/19-injection-fallback.sh
```

---

### Task 1: Signature storage and types

**Files:**
- Create: `src/cli/crates/tcb-core/src/probe.rs`
- Modify: `src/cli/crates/tcb-core/src/lib.rs`

- [ ] **Step 1: Create probe.rs with types and storage**

```rust
use crate::error::{Result, TcbError};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

/// Signature data for a process's vi mode indicators.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModeSignature {
    /// Last line(s) of capture when in insert mode
    pub insert_snapshot: String,
    /// Last line(s) of capture when in normal mode
    pub normal_snapshot: String,
    /// Unified diff between insert and normal captures
    pub signature_diff: String,
    /// Whether the mode change produces a visible difference in capture-pane
    pub has_visible_indicator: bool,
    /// Whether a prompt indicator was injected to make mode visible
    pub injected_indicator: bool,
}

/// All stored signatures, keyed by process name.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct SignatureStore {
    pub signatures: HashMap<String, ModeSignature>,
}

fn store_path() -> PathBuf {
    PathBuf::from("/tmp/tcb-signatures.json")
}

impl SignatureStore {
    pub fn load() -> Self {
        std::fs::read_to_string(store_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| TcbError::CaptureError(format!("serialize signatures: {e}")))?;
        std::fs::write(store_path(), json).map_err(TcbError::Io)?;
        Ok(())
    }

    pub fn get(&self, process: &str) -> Option<&ModeSignature> {
        self.signatures.get(process)
    }

    pub fn insert(&mut self, process: String, sig: ModeSignature) {
        self.signatures.insert(process, sig);
    }
}

/// Result of a probe calibration.
#[derive(Debug, Clone)]
pub struct ProbeResult {
    pub process: String,
    pub detected_mode: String,       // "insert" or "normal"
    pub has_visible_indicator: bool,
    pub insert_snapshot: String,
    pub normal_snapshot: String,
    pub calibrated: bool,            // false if loaded from cache
    pub injected_indicator: bool,
}

/// Result of a fast mode check.
#[derive(Debug, Clone)]
pub struct ModeCheckResult {
    pub process: String,
    pub mode: String,                // "insert", "normal", or "unknown"
    pub needs_calibration: bool,
    pub no_indicator: bool,
}
```

- [ ] **Step 2: Add `pub mod probe;` to lib.rs**

- [ ] **Step 3: Verify it compiles**

Run: `cargo check --manifest-path src/cli/Cargo.toml -p tcb-core`

- [ ] **Step 4: Commit**

```
git add src/cli/crates/tcb-core/src/probe.rs src/cli/crates/tcb-core/src/lib.rs
git commit -m "feat: add probe types and signature storage"
```

---

### Task 2: Calibration logic

**Files:**
- Modify: `src/cli/crates/tcb-core/src/probe.rs`

- [ ] **Step 1: Add calibrate function**

This is the core A123 trick. Add to `probe.rs`:

```rust
use crate::capture::{compute_diff, get_pane_command, strip_ansi};
use crate::tmux;
use std::time::Duration;

/// Configuration for the probe key character.
#[derive(Debug, Clone)]
pub struct ProbeConfig {
    /// Key character used for detection and return-to-insert.
    /// "A" (append after cursor) or "i" (insert at cursor).
    pub key_char: String,
    /// Whether to end in insert mode (true) or normal mode (false).
    pub end_in_insert: bool,
}

impl Default for ProbeConfig {
    fn default() -> Self {
        Self {
            key_char: "A".to_string(),
            end_in_insert: true,
        }
    }
}

/// Run the A123 calibration on a pane. Returns ProbeResult and stores
/// signatures in the SignatureStore.
pub fn calibrate(pane_id: &str, config: &ProbeConfig) -> Result<ProbeResult> {
    let process = get_pane_command(pane_id)?;

    // Check cache first
    let store = SignatureStore::load();
    if let Some(sig) = store.get(&process) {
        return Ok(ProbeResult {
            process,
            detected_mode: "unknown".to_string(), // cached, didn't detect
            has_visible_indicator: sig.has_visible_indicator,
            insert_snapshot: sig.insert_snapshot.clone(),
            normal_snapshot: sig.normal_snapshot.clone(),
            calibrated: false,
            injected_indicator: sig.injected_indicator,
        });
    }

    // Phase 1: Detect current mode
    let probe_text = format!("{}123", config.key_char);
    let before = strip_ansi(&tmux::capture_pane(pane_id, 500)?);

    tmux::send_keys(pane_id, &probe_text, true)?;
    wait_stable_short(pane_id)?;

    let after = strip_ansi(&tmux::capture_pane(pane_id, 500)?);

    let detected_mode = if after.contains(&probe_text) {
        "insert".to_string()
    } else if after.contains("123") {
        "normal".to_string()
    } else {
        "unknown".to_string()
    };

    // Backspace to clean up
    let backspace_count = if detected_mode == "insert" { 4 } else { 3 };
    let bspaces: Vec<&str> = (0..backspace_count).map(|_| "BSpace").collect();
    tmux::send_keys_raw(pane_id, &bspaces)?;
    wait_stable_short(pane_id)?;

    // Phase 2: Calibrate signatures
    // We're now in insert mode. Capture insert signature.
    let insert_capture = strip_ansi(&tmux::capture_pane(pane_id, 500)?);
    let insert_snapshot = last_line(&insert_capture);

    // Switch to normal mode (Escape), wait for escape-time + margin
    tmux::send_keys_raw(pane_id, &["Escape"])?;
    std::thread::sleep(Duration::from_millis(800));
    wait_stable_short(pane_id)?;

    let normal_capture = strip_ansi(&tmux::capture_pane(pane_id, 500)?);
    let normal_snapshot = last_line(&normal_capture);

    let signature_diff = compute_diff(&insert_capture, &normal_capture);
    let has_visible_indicator = !signature_diff.is_empty();

    // Phase 3: Return to desired end state
    if config.end_in_insert {
        tmux::send_keys(pane_id, &config.key_char, true)?;
        std::thread::sleep(Duration::from_millis(100));
        wait_stable_short(pane_id)?;
    }
    // If end_in_insert is false, we're already in normal mode

    // Store signatures
    let sig = ModeSignature {
        insert_snapshot: insert_snapshot.clone(),
        normal_snapshot: normal_snapshot.clone(),
        signature_diff,
        has_visible_indicator,
        injected_indicator: false,
    };

    let mut store = SignatureStore::load();
    store.insert(process.clone(), sig);
    store.save()?;

    Ok(ProbeResult {
        process,
        detected_mode,
        has_visible_indicator,
        insert_snapshot,
        normal_snapshot,
        calibrated: true,
        injected_indicator: false,
    })
}

/// Fast mode check — read-only, no side effects.
pub fn check_mode(pane_id: &str) -> Result<ModeCheckResult> {
    let process = get_pane_command(pane_id)?;
    let store = SignatureStore::load();

    let sig = match store.get(&process) {
        Some(s) => s,
        None => return Ok(ModeCheckResult {
            process,
            mode: "unknown".to_string(),
            needs_calibration: true,
            no_indicator: false,
        }),
    };

    if !sig.has_visible_indicator {
        return Ok(ModeCheckResult {
            process,
            mode: "unknown".to_string(),
            needs_calibration: false,
            no_indicator: true,
        });
    }

    let current = strip_ansi(&tmux::capture_pane(pane_id, 500)?);
    let current_last = last_line(&current);

    let mode = if current_last == sig.insert_snapshot {
        "insert".to_string()
    } else if current_last == sig.normal_snapshot {
        "normal".to_string()
    } else {
        "unknown".to_string()
    };

    Ok(ModeCheckResult {
        process,
        mode,
        needs_calibration: false,
        no_indicator: false,
    })
}

/// Get the last non-empty line of a capture.
fn last_line(capture: &str) -> String {
    capture.lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .to_string()
}

/// Short stabilization wait (two identical captures 50ms apart).
fn wait_stable_short(pane_id: &str) -> Result<()> {
    let first = tmux::capture_pane(pane_id, 500)?;
    std::thread::sleep(Duration::from_millis(50));
    let second = tmux::capture_pane(pane_id, 500)?;
    if first != second {
        // One more try
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}
```

Note: `tmux::send_keys_raw` may not exist yet — it needs to accept a slice of key names. Check `tmux.rs` and add it if needed. It should call `tmux send-keys -t {pane} {keys...}` without the `-l` flag.

- [ ] **Step 2: Add `send_keys_raw` to tmux.rs if missing**

Read `src/cli/crates/tcb-core/src/tmux.rs`. If there's no function that sends raw key names (without `-l`), add:

```rust
pub fn send_keys_raw(pane_id: &str, keys: &[&str]) -> Result<()> {
    let mut args = vec!["send-keys", "-t", pane_id];
    args.extend_from_slice(keys);
    tmux_cmd(&args)?;
    Ok(())
}
```

- [ ] **Step 3: Make `strip_ansi` and `get_pane_command` public in capture.rs if not already**

They need to be accessible from `probe.rs`.

- [ ] **Step 4: Verify it compiles**

Run: `cargo check --manifest-path src/cli/Cargo.toml -p tcb-core`

- [ ] **Step 5: Commit**

```
git add src/cli/crates/tcb-core/src/probe.rs src/cli/crates/tcb-core/src/tmux.rs src/cli/crates/tcb-core/src/capture.rs
git commit -m "feat: add calibration and mode check logic"
```

---

### Task 3: Response structs and CLI commands

**Files:**
- Modify: `src/cli/crates/tcb-core/src/output.rs`
- Create: `src/cli/crates/tcb/src/commands/probe.rs`
- Create: `src/cli/crates/tcb/src/commands/mode.rs`
- Modify: `src/cli/crates/tcb/src/commands/mod.rs`
- Modify: `src/cli/crates/tcb/src/main.rs`

- [ ] **Step 1: Add response structs to output.rs**

```rust
/// Response from `tcb probe`.
#[derive(Debug, Serialize)]
pub struct ProbeResponse {
    pub pane: PaneInfo,
    pub process: String,
    pub detected_mode: String,
    pub has_visible_indicator: bool,
    pub insert_signature: String,
    pub normal_signature: String,
    pub calibrated: bool,
    pub injected_indicator: bool,
}

/// Response from `tcb mode`.
#[derive(Debug, Serialize)]
pub struct ModeResponse {
    pub pane: PaneInfo,
    pub process: String,
    pub mode: String,
    pub needs_calibration: bool,
    pub no_indicator: bool,
}
```

- [ ] **Step 2: Write probe.rs CLI command**

```rust
use tcb_core::output::{print_json, ProbeResponse};
use tcb_core::pane;
use tcb_core::probe::{self, ProbeConfig};

pub fn probe(target: &str, force: bool, key_char: Option<String>, normal: bool) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    let config = ProbeConfig {
        key_char: key_char.unwrap_or_else(|| "A".to_string()),
        end_in_insert: !normal,
    };

    let result = match probe::calibrate(&pane_id, &config) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    print_json(&ProbeResponse {
        pane: info,
        process: result.process,
        detected_mode: result.detected_mode,
        has_visible_indicator: result.has_visible_indicator,
        insert_signature: result.insert_snapshot,
        normal_signature: result.normal_snapshot,
        calibrated: result.calibrated,
        injected_indicator: result.injected_indicator,
    });
}
```

- [ ] **Step 3: Write mode.rs CLI command**

```rust
use tcb_core::output::{print_json, ModeResponse};
use tcb_core::pane;
use tcb_core::probe;

pub fn mode(target: &str, force: bool) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    let result = match probe::check_mode(&pane_id) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    print_json(&ModeResponse {
        pane: info,
        process: result.process,
        mode: result.mode,
        needs_calibration: result.needs_calibration,
        no_indicator: result.no_indicator,
    });
}
```

- [ ] **Step 4: Add modules to mod.rs**

Add: `pub mod probe;` and `pub mod mode;`

- [ ] **Step 5: Add subcommands to main.rs**

Add to the `Commands` enum:

```rust
    /// Calibrate mode detection for a pane
    Probe {
        /// Pane codeword (or raw ID with --force)
        target: String,

        /// Key character for detection: A (append, default) or i (insert)
        #[arg(long, default_value = "A")]
        key: String,

        /// End in normal mode instead of insert mode
        #[arg(long)]
        normal: bool,
    },

    /// Check current vi mode of a pane (requires prior probe)
    Mode {
        /// Pane codeword (or raw ID with --force)
        target: String,
    },
```

Add match arms:

```rust
Commands::Probe { target, key, normal } => {
    commands::probe::probe(&target, cli.force, Some(key), normal);
}
Commands::Mode { target } => {
    commands::mode::mode(&target, cli.force);
}
```

- [ ] **Step 6: Verify it compiles**

Run: `cargo check --manifest-path src/cli/Cargo.toml -p tcb`

- [ ] **Step 7: Commit**

```
git add src/cli/crates/tcb-core/src/output.rs src/cli/crates/tcb/src/commands/probe.rs src/cli/crates/tcb/src/commands/mode.rs src/cli/crates/tcb/src/commands/mod.rs src/cli/crates/tcb/src/main.rs
git commit -m "feat: add tcb probe and tcb mode CLI commands"
```

---

### Task 4: Test probes

**Files:**
- Create: `tests/tmux-assumptions/probe/send-keys/17-calibration-round-trip.sh`
- Create: `tests/tmux-assumptions/probe/send-keys/18-calibration-after-process-change.sh`
- Create: `tests/tmux-assumptions/probe/send-keys/19-injection-fallback.sh`

- [ ] **Step 1: Write 17-calibration-round-trip.sh**

Tests that calibration produces usable signatures for fast mode checking.

```bash
#!/usr/bin/env bash
# Probe: Full calibration round-trip — calibrate, fast check insert,
# switch to normal, fast check normal, return to insert.
source /opt/probe/harness.sh
PROBE_NAME="send-keys/17-calibration-round-trip"

wait_stable "$PROBE_PANE" 3000

# Phase 1: Calibrate — run A123 trick, capture both mode signatures
before="$(capture_pane)"

# Send A123
send_keys "$PROBE_PANE" "A123"
wait_stable "$PROBE_PANE" 2000
after_a123="$(capture_pane)"

# Determine mode
if echo "$after_a123" | grep -qF "A123"; then
    mode="insert"
    send_keys_raw "$PROBE_PANE" BSpace BSpace BSpace BSpace
else
    mode="normal"
    send_keys_raw "$PROBE_PANE" BSpace BSpace BSpace
fi
wait_stable "$PROBE_PANE" 2000

# Capture insert signature (we're in insert mode now)
insert_cap="$(capture_pane)"
insert_last="$(echo "$insert_cap" | sed '/^[[:space:]]*$/d' | tail -1)"

# Switch to normal, capture
send_keys_raw "$PROBE_PANE" Escape
sleep 0.8
wait_stable "$PROBE_PANE" 2000
normal_cap="$(capture_pane)"
normal_last="$(echo "$normal_cap" | sed '/^[[:space:]]*$/d' | tail -1)"

sig_diff="$(compute_diff "$insert_cap" "$normal_cap")"
has_indicator="false"
if [ -n "$sig_diff" ]; then
    has_indicator="true"
fi

# Phase 2: Fast mode check — compare current (normal) against signatures
current_last="$(capture_pane | sed '/^[[:space:]]*$/d' | tail -1)"
if [ "$current_last" = "$normal_last" ]; then
    fast_check_normal="pass"
else
    fast_check_normal="fail"
fi

# Return to insert mode
send_keys "$PROBE_PANE" "A"
sleep 0.2
wait_stable "$PROBE_PANE" 2000

# Fast check insert
current_last="$(capture_pane | sed '/^[[:space:]]*$/d' | tail -1)"
if [ "$current_last" = "$insert_last" ]; then
    fast_check_insert="pass"
else
    fast_check_insert="fail"
fi

# Clean up — backspace the A we just sent to return to insert
send_keys_raw "$PROBE_PANE" BSpace
wait_stable "$PROBE_PANE" 2000

emit_result \
    "description=Calibration round-trip: calibrate, fast check both modes" \
    "setup=pane at idle prompt" \
    "action=A123 calibrate, capture signatures, verify fast mode checks work" \
    "capture_before=$before" \
    "capture_after=$(capture_pane)" \
    "diff=$sig_diff" \
    "expected_diff=" \
    "notes=detected_mode=$mode; has_indicator=$has_indicator; fast_check_insert=$fast_check_insert; fast_check_normal=$fast_check_normal; insert_last=$insert_last; normal_last=$normal_last"
```

- [ ] **Step 2: Write 18-calibration-after-process-change.sh**

```bash
#!/usr/bin/env bash
# Probe: Verify signatures persist across process changes.
# Start in shell, calibrate. Start python3, calibrate.
# Exit python3, verify shell signatures still valid.
source /opt/probe/harness.sh
PROBE_NAME="send-keys/18-calibration-after-process-change"

wait_stable "$PROBE_PANE" 3000

# Get current process (should be a shell)
shell_cmd="$(tmux display-message -p -t "$PROBE_PANE" '#{pane_current_command}')"

# Calibrate shell: just capture the idle state as our "shell signature"
shell_sig="$(capture_pane | sed '/^[[:space:]]*$/d' | tail -1)"

# Start python3
send_keys "$PROBE_PANE" "python3"
send_keys_raw "$PROBE_PANE" Enter
wait_stable "$PROBE_PANE" 3000

# Verify process changed
python_cmd="$(tmux display-message -p -t "$PROBE_PANE" '#{pane_current_command}')"
process_changed="false"
if [ "$python_cmd" != "$shell_cmd" ]; then
    process_changed="true"
fi

# Capture python signature
python_sig="$(capture_pane | sed '/^[[:space:]]*$/d' | tail -1)"

# Exit python
send_keys "$PROBE_PANE" "exit()"
send_keys_raw "$PROBE_PANE" Enter
wait_stable "$PROBE_PANE" 3000

# Verify we're back to shell
back_cmd="$(tmux display-message -p -t "$PROBE_PANE" '#{pane_current_command}')"
back_to_shell="false"
if [ "$back_cmd" = "$shell_cmd" ]; then
    back_to_shell="true"
fi

# Check shell signature still matches
current_sig="$(capture_pane | sed '/^[[:space:]]*$/d' | tail -1)"
shell_sig_valid="false"
if [ "$current_sig" = "$shell_sig" ]; then
    shell_sig_valid="true"
fi

emit_result \
    "description=Signatures persist across process changes" \
    "setup=pane at shell prompt" \
    "action=calibrate shell, start python3, calibrate, exit, verify shell sig" \
    "capture_before=$shell_sig" \
    "capture_after=$current_sig" \
    "diff=" \
    "expected_diff=" \
    "notes=shell_cmd=$shell_cmd; python_cmd=$python_cmd; process_changed=$process_changed; back_to_shell=$back_to_shell; shell_sig_valid=$shell_sig_valid; shell_sig=$shell_sig; python_sig=$python_sig"
```

- [ ] **Step 3: Write 19-injection-fallback.sh**

```bash
#!/usr/bin/env bash
# Probe: Test prompt injection for shells with no visible mode indicator.
# In vanilla zsh-vi, calibrate (should find no indicator).
# Inject vi-mode prompt indicator, re-calibrate, verify indicator now visible.
# Only meaningful in zsh-vi environment.
source /opt/probe/harness.sh
PROBE_NAME="send-keys/19-injection-fallback"

wait_stable "$PROBE_PANE" 3000

# Phase 1: Calibrate without injection
before="$(capture_pane)"

# Capture insert mode
insert_cap="$(capture_pane)"

# Switch to normal
send_keys_raw "$PROBE_PANE" Escape
sleep 0.8
wait_stable "$PROBE_PANE" 2000
normal_cap="$(capture_pane)"

sig_diff_before="$(compute_diff "$insert_cap" "$normal_cap")"
has_indicator_before="false"
if [ -n "$sig_diff_before" ]; then
    has_indicator_before="true"
fi

# Return to insert
send_keys "$PROBE_PANE" "A"
sleep 0.2
wait_stable "$PROBE_PANE" 2000
send_keys_raw "$PROBE_PANE" BSpace
wait_stable "$PROBE_PANE" 2000

# Phase 2: Inject vi-mode indicator via RPS1
# This sets the right-side prompt to show [I] or [N] based on keymap
inject_cmd='function zle-keymap-select { RPS1="${${KEYMAP/vicmd/[N]}/(main|viins)/[I]}"; zle reset-prompt; }; zle -N zle-keymap-select; RPS1="[I]"'
send_keys "$PROBE_PANE" "$inject_cmd"
send_keys_raw "$PROBE_PANE" Enter
wait_stable "$PROBE_PANE" 3000

# Phase 3: Re-calibrate with injection
insert_cap2="$(capture_pane)"

send_keys_raw "$PROBE_PANE" Escape
sleep 0.8
wait_stable "$PROBE_PANE" 2000
normal_cap2="$(capture_pane)"

sig_diff_after="$(compute_diff "$insert_cap2" "$normal_cap2")"
has_indicator_after="false"
if [ -n "$sig_diff_after" ]; then
    has_indicator_after="true"
fi

# Return to insert
send_keys "$PROBE_PANE" "A"
sleep 0.2
wait_stable "$PROBE_PANE" 2000
send_keys_raw "$PROBE_PANE" BSpace
wait_stable "$PROBE_PANE" 2000

emit_result \
    "description=Prompt injection makes mode visible in shells without indicator" \
    "setup=pane in zsh-vi with no vi-mode prompt indicator" \
    "action=calibrate (no indicator), inject RPS1 vi indicator, re-calibrate (indicator visible)" \
    "capture_before=$before" \
    "capture_after=$(capture_pane)" \
    "diff=$sig_diff_after" \
    "expected_diff=" \
    "notes=has_indicator_before=$has_indicator_before; has_indicator_after=$has_indicator_after; sig_diff_before=$sig_diff_before; sig_diff_after=$sig_diff_after"
```

- [ ] **Step 4: Make all three executable**

```bash
chmod +x tests/tmux-assumptions/probe/send-keys/17-calibration-round-trip.sh
chmod +x tests/tmux-assumptions/probe/send-keys/18-calibration-after-process-change.sh
chmod +x tests/tmux-assumptions/probe/send-keys/19-injection-fallback.sh
```

- [ ] **Step 5: Test probe 17 on vim (has visible indicator)**

Run: `docker run --rm -e PROBE_ENV=vim -e PROBE_NAME=send-keys/17-calibration-round-trip -v {probe_dir}:/opt/probe/scripts:ro tcb-test-vim /opt/probe/scripts/send-keys/17-calibration-round-trip.sh`

Expected: `fast_check_insert=pass; fast_check_normal=pass; has_indicator=true`

- [ ] **Step 6: Test probe 17 on zsh-vi (no visible indicator)**

Expected: `has_indicator=false; fast_check_insert=fail; fast_check_normal=fail` (no visible difference to match against)

- [ ] **Step 7: Test probe 18 on bash (process change)**

Expected: `process_changed=true; back_to_shell=true; shell_sig_valid=true`

- [ ] **Step 8: Test probe 19 on zsh-vi (injection)**

Expected: `has_indicator_before=false; has_indicator_after=true`

- [ ] **Step 9: Commit**

```
git add tests/tmux-assumptions/probe/send-keys/17-calibration-round-trip.sh tests/tmux-assumptions/probe/send-keys/18-calibration-after-process-change.sh tests/tmux-assumptions/probe/send-keys/19-injection-fallback.sh
git commit -m "feat: add test probes for calibration round-trip, process change, and injection"
```

---

### Task 5: Integration tests

**Files:**
- Create: `src/cli/crates/tcb/tests/integration/test_probe.rs`
- Modify: `src/cli/crates/tcb/tests/integration/main.rs`

- [ ] **Step 1: Write test_probe.rs**

Tests that invoke `tcb probe` and `tcb mode` via the CLI binary against real tmux panes.

```rust
// test_probe_returns_json — mark a pane, run tcb probe, check JSON has expected fields
// test_probe_cached — run probe twice, second time should have calibrated=false
// test_mode_without_probe — run tcb mode before tcb probe, should get needs_calibration=true
// test_mode_after_probe — probe then mode, should get a mode result
```

- [ ] **Step 2: Add `mod test_probe;` to main.rs**

- [ ] **Step 3: Verify tests compile**

Run: `cargo check --manifest-path src/cli/Cargo.toml --tests`

- [ ] **Step 4: Run integration tests**

Run: `cargo test --manifest-path src/cli/Cargo.toml -p tcb --test integration test_probe -- --nocapture`

- [ ] **Step 5: Commit**

```
git add src/cli/crates/tcb/tests/integration/test_probe.rs src/cli/crates/tcb/tests/integration/main.rs
git commit -m "test: add integration tests for tcb probe and tcb mode"
```

---

### Task 6: Final verification

- [ ] **Step 1: Run all unit tests**

Run: `cargo test --manifest-path src/cli/Cargo.toml -p tcb-core`

- [ ] **Step 2: Run all integration tests**

Run: `cargo test --manifest-path src/cli/Cargo.toml -p tcb --test integration`

- [ ] **Step 3: Manual smoke test**

```
tcb mark myterm
tcb probe myterm
tcb mode myterm
# Press Escape in the pane
tcb mode myterm
```

Verify probe returns calibration data, mode returns current mode, mode changes after Escape.

- [ ] **Step 4: Commit any fixes**
