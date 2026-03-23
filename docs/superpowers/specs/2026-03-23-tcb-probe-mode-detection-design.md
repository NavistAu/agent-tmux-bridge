# tcb Probe & Mode Detection

## Problem

tcb interacts with tmux panes that may be in different input modes (vi insert vs normal). Sending text to a pane in normal mode produces unexpected results — characters are interpreted as commands, not input. tcb needs to detect the current mode and ensure a known state before sending commands.

The mode indicator varies by environment: vim shows `-- INSERT --`, p10k shows `INSERT`/`NORMAL` in the prompt, vanilla zsh-vi shows nothing visible in `capture-pane` output. There's no universal string to look for.

The tmux assumption test suite proved that the A123 trick works reliably across all environments: send `A123`, check the diff. `A123` in diff = insert mode, `123` without `A` = normal mode (A was interpreted as append-after-cursor, entering insert mode).

## Design

### `tcb probe <pane>`

Calibrates mode detection for a pane by learning what insert and normal mode look like on screen.

**Steps:**
1. Get `pane_current_command`
2. Check if signatures already exist for that process name — if so, skip calibration and return stored data
3. Run A123 calibration:
   - Capture before
   - Send `A123` (or `i123` depending on config) via `send-keys -l`
   - Capture after, determine mode from diff
   - Backspace to clean up (4 if insert, 3 if normal)
   - Now in known insert mode: capture insert signature
   - Send Escape, wait for escape-time + margin (0.8s): capture normal signature
   - Compute insert→normal diff (the mode signature)
   - Return to insert mode by sending the key character (`A` or `i`) — unless `--normal` flag is set
4. If no visible indicator found and prompt injection is enabled for this shell/locality, inject vi-mode indicator via env var, re-calibrate
5. Store signatures keyed by process name
6. Return result

**Key character:** Configurable — `A` (default) or `i`. Used for both the detection sequence (`A123` or `i123`) and the return-to-insert step. Not mixed. `A` appends after cursor (safer, but moves cursor to end of line). `i` inserts at cursor position.

**End state:** Default is insert mode. `--normal` flag ends in normal mode instead — skips the final key character step.

**Output:**
```json
{
  "pane": "%5",
  "process": "zsh",
  "detected_mode": "insert",
  "has_visible_indicator": true,
  "insert_signature": " INSERT  ~ ... ok",
  "normal_signature": " NORMAL  ~ ... ok",
  "calibrated": true,
  "injected_indicator": false
}
```

### `tcb mode <pane>`

Fast mode check — no probing, no side effects. Read-only.

1. Get `pane_current_command`
2. Look up signatures for that process
3. If no signatures → return `"mode": "unknown", "needs_calibration": true`
4. If `has_visible_indicator` is false → return `"mode": "unknown", "no_indicator": true`
5. Capture pane, compare against stored insert/normal signatures
6. Return detected mode

**Output:**
```json
{
  "pane": "%5",
  "process": "zsh",
  "mode": "insert"
}
```

### Signature Storage

Signatures are stored in a map keyed by process name. Not per-pane — once `zsh` is calibrated, that applies to any pane running `zsh`.

```json
{
  "zsh": {
    "insert_snapshot": "...",
    "normal_snapshot": "...",
    "signature_diff": "...",
    "has_visible_indicator": true,
    "injected_indicator": false
  },
  "vim": { ... }
}
```

Location: `/tmp/tcb-signatures.json` (ephemeral, session-scoped, same pattern as handles).

**No invalidation on process change.** When `pane_current_command` changes from `zsh` to `vim`, look up `vim` in the map. If it exists, use it. If not, calibrate. When the user exits vim back to zsh, the zsh signatures are still there. The map accumulates signatures over the session.

### Prompt Injection

For shells where calibration finds no visible mode indicator (vanilla zsh-vi, bash with vi mode), tcb can optionally inject a vi-mode indicator via environment variable. This only affects the running shell session — it dies when the shell exits.

**Config:** Per-shell, per-locality (local vs remote/SSH):

```toml
[probe.inject_vi_indicator]
local.zsh = true
local.bash = false
remote.zsh = true
remote.bash = false
```

The injection method is shell-specific:
- zsh: set `RPS1` or `RPROMPT` to include vi mode via `zle-keymap-select`
- bash: set `PS1` to include mode via `READLINE_LINE` hooks

When injection is disabled (or not configured for a shell), tcb falls back to running the full A123 probe each time mode needs to be checked.

### Integration with `tcb run`

`tcb run` does NOT automatically probe or check mode before sending commands. Mode detection is opt-in — the caller (LLM or user) runs `tcb probe` or `tcb mode` when they need to know. This keeps `tcb run` simple and fast.

## Test Probes

Three new probes validate the calibration approach:

### `send-keys/17-calibration-round-trip.sh`

Full calibration round trip:
1. Run A123 calibration, capture insert/normal signatures
2. Return to insert mode
3. Do a fast mode check by comparing current capture against insert signature — should match insert
4. Send Escape, wait
5. Do a fast mode check against normal signature — should match normal
6. Return to insert mode

Validates that stored signatures can be used for fast detection.

### `send-keys/18-calibration-after-process-change.sh`

Test signature persistence across process changes:
1. Calibrate in the shell (bash/zsh)
2. Start `python3` in the pane
3. Confirm `pane_current_command` changed
4. Calibrate python — both shell and python signatures should now exist
5. Exit python
6. Confirm shell signatures still work for mode detection

### `send-keys/19-injection-fallback.sh`

Test prompt injection for shells with no visible indicator:
1. In vanilla zsh-vi, run calibration
2. Confirm `has_visible_indicator` is false (empty signature diff)
3. Inject vi-mode prompt indicator via env var
4. Re-calibrate
5. Confirm `has_visible_indicator` is now true
6. Exit the shell, start a new one
7. Confirm the injection did not persist
