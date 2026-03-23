# tcb Diff-Based Output Refactor

## Problem

tcb's command execution (`run`, `start`/`poll`/`await`) uses multiple capture mechanisms — shell integration with `__tcb_exec`, pipe-pane with `__TCB_S_`/`__TCB_E_` markers, and prompt-based output extraction. These are fragile, environment-dependent, and built on assumptions that the tmux assumption test suite proved wrong:

- No invisible marker/delimiter survives across all shell environments (readline/ZLE consume nonprinting chars)
- Shell integration requires sourcing a script, adding a dependency the user must manage
- Pipe-pane captures both input and output, making extraction ambiguous
- Prompt detection varies across shells (bash `$`, zsh `%`, fish `~>`, p10k `❯`, REPLs `>>>`)

The test suite (396 probes across 11 environments) showed that the simplest approach — capture before, send command, capture after, diff — produces correct results in every shell and REPL environment. The diff is more honest than any extracted output because it shows exactly what changed.

## Design

### `tcb run`

1. Capture pane content (`capture-pane -p`)
2. Send command via `send-keys -l` + `send-keys Enter`
3. Wait for content stabilization (poll until two consecutive captures match)
4. Capture pane content again
5. Compute unified diff
6. Apply heuristic redaction to the diff
7. Return JSON result

**Output format:**

```json
{
  "command": "echo hello",
  "before": "probeuser@host:~$",
  "after": "probeuser@host:~$ echo hello\nhello\nprobeuser@host:~$",
  "diff": "@@ -1 +1,3 @@\n+probeuser@host:~$ echo hello\n+hello\n probeuser@host:~$",
  "pane": "%5",
  "pane_current_command": "bash"
}
```

No `exit_code` field — if the caller needs it, they append `; echo $?` to the command themselves. No `mode` field — there's only one capture mechanism now. No `output` field — the diff IS the output.

### `tcb start` (async)

1. Capture pane content (the "before" snapshot)
2. Send command via `send-keys -l` + `send-keys Enter`
3. Store handle with: command text, before snapshot, pane ID, timestamp
4. Return handle ID immediately

### `tcb poll`

1. Read handle to get the before snapshot
2. Capture current pane content
3. Compute diff between before and current
4. Return JSON:

```json
{
  "handle": "abc123",
  "command": "make build",
  "stabilized": false,
  "diff": "@@ -1 +1,5 @@\n+$ make build\n+Compiling foo...\n ...",
  "pane": "%5",
  "pane_current_command": "make"
}
```

### `tcb await`

1. Read handle to get the before snapshot
2. Poll until content stabilizes
3. Compute final diff
4. Apply heuristic redaction
5. Return JSON with final diff (same format as `run`)

### `tcb cancel`

1. Send C-c to the pane
2. Run one stabilization cycle (two captures 50ms apart) to let the interrupt land
3. Compute diff between before (from handle) and current
4. Return JSON with partial diff (same format as `run`)

### `tcb send` — unchanged

Sends text to a pane via `send-keys -l`. No capture, no diff.

### `tcb read` — unchanged

Captures pane content via `capture-pane -p`. Returns raw text.

## What gets removed

### Shell integration
- `tcb shell-init` command
- `tcb-exec.sh` script (the `__tcb_exec` function)
- `@tcb_mode` pane option (set by shell integration to indicate mode)
- `CaptureMode` enum (`ShellIntegration`, `PipePane`, `Unknown`)
- `detect_mode()` function

### Marker-based extraction
- `__TCB_S_{seq}` / `__TCB_E_{seq}` start/end markers
- `extract_between_markers()` function
- Marker-wrapped command construction in `start_pipe_pane()`

### Pipe-pane capture
- `start_pipe_pane()` function
- `/tmp/tcb-pipe-{seq}` pipe files
- `collect_partial_output()` function

### Output extraction
- `extract_new_output()` — prompt detection, similarity matching, multi-line prompt handling
- All the prompt-matching heuristics (70% similarity threshold, 15-char minimum, etc.)

## What stays

- **Pane registration** (`mark`/`unmark`, `@tcb_name` option) — still needed for addressing panes by codeword
- **Content stabilization** — poll `capture-pane` until two consecutive captures match (50ms interval, configurable timeout)
- **`send`/`read` primitives** — raw tmux operations, no changes needed
- **Heuristic redaction** — applied to the diff text before returning
- **Vault integration** — deterministic + heuristic redaction pipeline
- **Handle persistence** — JSON files in `/tmp/tcb-handles/`, storing: handle ID, command text, before snapshot, pane ID, timestamp. Fields removed from current Handle: `mode`, `seq_id`, `output_file`, `rc_file`, `pipe_file`, `start_marker`, `end_marker`, `channel`.
- **`pane_current_command`** — still reported, useful for callers to know what's running
- **`strip_ansi`** — kept and applied to capture-pane output before diffing, so the diff contains clean text (same as `capture-pane -p` which strips escapes)

## Diff format

Standard unified diff format (same as `diff -u` output), generated using the `similar` crate. This is widely understood, parseable, and shows context around changes. The `+` lines show what appeared, `-` lines show what disappeared, ` ` lines show unchanged context.

## Capture scope

Both before and after captures use `capture-pane -p` with scrollback (`-S -500`). This ensures command output that scrolls past the visible area is still included in the diff. `capture-pane -p` strips ANSI escapes automatically, so the diff contains clean text.

## TUI and raw-mode behavior

If the target pane is running a TUI (vim, less, htop) or raw-mode process (cat, a custom REPL), `tcb run` still works — it returns the diff as-is. For TUIs the diff will be a full-screen redraw; for raw-mode processes the diff won't have prompt anchors. The consumer deals with interpretation. tcb does not error out or refuse to run based on `pane_current_command`.

## Design rationale

Based on the tmux assumption test suite results:

1. **Diff-based extraction works in every environment** — bash, zsh (vanilla, vi, p10k, omz), fish, python REPL, node REPL. The diff structure is identical across all prompt-based environments.

2. **The diff is honest** — it shows exactly what changed, including unexpected side effects (prompt rewrites, warnings, extra output). Marker-based extraction actively hides this information.

3. **No environment detection needed** — the same code path handles every shell and REPL. No `CaptureMode` switching, no shell-specific logic.

4. **The consumer interprets the diff** — an LLM can trivially extract command output from a unified diff. The tool doesn't need to do this parsing.

5. **Two environments don't fit the model** — raw-mode processes (no prompt, input/output indistinguishable) and TUIs like vim (full-screen redraws). These are fundamentally different interaction models, not edge cases to handle with special logic.
