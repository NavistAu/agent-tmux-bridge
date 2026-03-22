# TCB Event Bus Concept

## Problem

TCB currently uses several ad-hoc mechanisms to react to pane state changes:

1. **`__tcb_exec` wrapper** — wraps commands in a shell function to capture output via temp files and signal completion via `tmux wait-for`. Breaks shared workspace model (alters command execution, hides output from user).

2. **PID polling for deferred send_keys** — `tcb mark`/`init` spawns a background `sh` that polls `kill -0 $PID` to wait for the parent to exit before sending keys. Fragile, adds process overhead.

3. **Pipe-pane fallback** — enables `pipe-pane` to stream pane output to a file, sends command with OSC markers, polls file for end marker. Visible markers in pane, polling-based.

4. **Vault pane monitoring** — background task polls `tmux list-panes` every 10 seconds to detect dead panes and purge associated secrets. Coarse granularity.

5. **Async command polling** — `tcb poll` checks handle status by reading temp files and checking process state. Polling-based.

## Concept

A lightweight event bus that watches tmux panes and emits events:

- `command_start(pane_id, command)` — a new process started in the pane
- `command_end(pane_id, prev_command)` — process exited, shell prompt returned
- `pane_output(pane_id, new_lines)` — new content appeared in the pane
- `pane_died(pane_id)` — pane was closed/killed
- `pane_idle(pane_id, duration)` — pane has been at shell prompt for N seconds

## Implementation Options

1. **tmux hooks** — `after-send-keys`, `pane-exited`, `window-pane-changed`, etc. Native to tmux, zero polling.
2. **tmux control mode** (`tmux -C`) — persistent connection that streams events. Rich event stream but complex to manage.
3. **`aw-watcher-tmux` style** — external watcher process that polls pane state on an interval. Simple but polling-based.
4. **Hybrid** — use tmux hooks where available, poll for what hooks don't cover.

## Where It Would Replace Current Mechanisms

| Current mechanism | Event bus replacement |
|---|---|
| `__tcb_exec` wrapper for `tcb run` | `command_end` event triggers output capture |
| PID polling for deferred send_keys | `command_end` event on the tcb process itself |
| Pipe-pane marker polling | `command_end` + `pane_output` events |
| Vault dead pane monitoring | `pane_died` event |
| `tcb poll` handle checking | `command_end` event with handle correlation |
| `tcb await` blocking wait | Subscribe to `command_end` event |

## Relationship to Phases

- **Phase 2 (shell integration)** — `__tcb_exec` and pipe-pane would be replaced by event-driven capture
- **Phase 3 (async model)** — start/poll/await would use event subscriptions instead of file-based handles
- **Phase 4 (vault)** — pane monitoring would use `pane_died` events instead of 10s polling
- **Phase 5 (heuristic redaction)** — no change, redaction is a transform layer
- **Phase 6 (tmux plugin)** — plugin could host the event bus, providing hooks to the CLI

## Priority

This is foundational infrastructure that would simplify multiple phases. However, the immediate need (fixing `tcb run` to not wrap commands) can be solved with simple process monitoring without the full event bus. The event bus should be planned as its own phase when the current phases stabilize.
