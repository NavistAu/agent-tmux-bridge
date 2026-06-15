---
name: tmux-claude-bridge
description: Use when the user has tmux sessions open and wants Claude to work in the same terminal space. Enables shared workspace for SSH, sudo, REPLs, builds, log tailing, or any interactive terminal.
---

# TB — Tmux Bridge

Work alongside the user in their tmux sessions. Both sides see the same panes.

**Binary:** `tb` (on PATH). All commands output JSON by default; add `--plain` for human-readable text, `--verbose` to include full before/after pane capture for debugging.

## Choosing a command by situation

| Situation | Command |
|---|---|
| See what panes exist and which are registered | `tb list` |
| Register a pane the user points you at | `tb mark <name> --pane <id>` |
| Check a pane's state before touching it (host, cwd, kind) | `tb status <name>` |
| Run a shell command and capture output + exit code | `tb run <name> "<cmd>"` (sync) or `tb start`/`tb await` (long) |
| Send a keystroke/line to a REPL/TUI/prompt (returns the pre-send screen) | `tb send <name> "<text>"` |
| Keep a large result out of context | add `--report` to any command, then Read/Grep the `report` path |
| Interrupt or signal a pane | `tb signal <name> <key>` |
| Handle a password/secret prompt | `tb vault …` |
| Enable invisible exit-code capture in a local shell | `tb init` |

## Command reference

| Command | What it does / when to reach for it |
|---|---|
| `tb list` | All panes with registration status. Use first, to discover panes. |
| `tb status <name>` | Pane state: host, cwd, `kind` (`shell`/`ssh`/`repl`/`tui`/`unknown`), and ssh `user@host`. **Run before first interaction** so you know what you're driving. |
| `tb mark <name> --pane <id>` | Register a pane with a codeword. The user chooses which pane. |
| `tb unmark [name]` / `tb clear` / `tb prune` | Unregister one / all / dead panes. |
| `tb run <name> "<cmd>"` | Execute a shell command; blocks; returns `diff` (the output) + `exit_code`. For shell panes — on a `repl`/`tui`/`unknown` pane `exit_code` is `null` and you just get the diff. |
| `tb start <name> "<cmd>"` | Fire a long command, return a handle immediately. |
| `tb poll <handle>` | Check an async command: `status`, partial `diff`, `exit_code` when done. |
| `tb await <handle> [--timeout N]` | Block until an async command completes; returns `diff` + `exit_code`. |
| `tb cancel <handle>` | Interrupt an async command (sends C-c). |
| `tb send <name> "<text>"` | Send literal text, no command-capture. Returns `before`: the ANSI-stripped pane screen captured *immediately before* the text was sent — check it to confirm the pane is in the state you expect (no surprise dialog) before driving further. For REPLs/TUIs/interactive prompts. |
| `tb read <name> [--lines N]` | Read current pane contents on demand. `tb run` returns command output already; `tb send` now returns the pre-send screen — reach for `read` when you need the *current* screen after interaction. |
| `tb signal <name> <key>` | Send a signal key: `C-c`, `Escape`, `C-d` (only on explicit user request). |
| `tb init [--zsh\|--bash\|--fish]` | Print shell integration to source. Enables invisible exit-code capture for a local shell (command sent verbatim, no marker in history). |
| `tb vault store/capture/send/list/purge` | Secret handling — see Secrets below. |

## Keeping results out of context: `--report`

Any output-bearing command (`run`, `read`, `find`, `status`, `list`, `send`, `poll`, `await`, `cancel`) accepts `--report`. With it, tb writes the full JSON to a `$TMPDIR/tb-reports/*.json` file and returns a compact summary: decision scalars (`status`, `exit_code`, `handle`, `pane`, `elapsed`) stay inline, and a `report` field gives the file path. Read or Grep that file for the bulky parts (`diff`, `before`, `output`, …).

The report format is documented in @report-structure.json — read it once so you never jq-probe to discover field names.

Reports older than 1 hour are swept automatically.

## Core rules

1. **`tb status` before first interaction** with any pane — know the host, cwd, and `kind`.
2. **Pick the command for the pane kind.** `shell`/`ssh` → `tb run`. `repl`/`tui` → `tb send`/`tb read`. `tb status` tells you the kind.
3. **Never inject your own markers.** Do not append `; echo $?`, `echo __DONE__`, or similar — `tb run` returns `exit_code` directly.
4. **Never `sleep` to wait.** `tb run` blocks until done; `tb start`/`tb await` handle long commands. (A hook blocks `sleep` between tb calls.)
5. **Never drive raw `tmux`** (`tmux send-keys`, `tmux list-panes`). Raw pane titles are unreliable; use `tb`. (A hook blocks raw `tmux`.)
6. **Prefer `--report` over piping/redirecting tb.** Don't reach for `tb … | grep/jq` or `tb … > file`: a wrong filter loses the output and forces re-running the command **in a live pane** (side effects!). Use `--report`, then Read/Grep the report file. (Capturing an async handle — `HANDLE=$(tb start … --plain)` — is fine; it's piping a command's *output* that's the trap.)
7. **Never send `exit`/`logout`/`C-d`** unless the user explicitly asks.
8. **Use the vault for secrets** — never type a password as literal text.
9. **Use a subagent for multi-step tmux workflows** — it owns the interaction and returns a summary, keeping the main context clean.

## Waiting for commands

- **Short command:** `tb run <name> "<cmd>"` — blocks, returns `diff` + `exit_code`.
- **Long command (builds, upgrades):** `tb start <name> "<cmd>"` returns a handle; you'll be notified when work completes; then `tb await <handle>` (or `tb poll <handle>` to check progress).
- **Do NOT** use `tb run … --timeout` with the Bash tool's `run_in_background` to "wait" — that returns instantly and fires completion at the wrong time. Use `tb start`/`tb await`.

## Sync vs async: pick by whether you must wait on something external

**Sync (`tb run`)** — the command runs to completion on its own. You block, you get `diff` + `exit_code`.

```bash
tb status infra                       # kind: shell
tb run infra "systemctl is-active nginx"   # → {"diff":"active","exit_code":0}
```

**Async (`tb start` → `tb await`/`tb poll`)** — use when completion depends on something you don't control inline: a long build, OR a human action in the pane.

Long build:

```bash
HANDLE=$(tb start build "cargo build --release" --plain)
# … you are notified on completion …
tb await "$HANDLE"                    # → {"diff":"…Finished","exit_code":0}
```

Command that will pause for a sudo/password prompt — async is smarter than `run` here. `tb start` fires it and returns; the user types the password in their own pane; your `await` returns once the command actually finishes:

```bash
tb status remote                      # kind: ssh, ssh: deploy@web01
HANDLE=$(tb start remote "sudo systemctl restart nginx" --plain)
# The user sees the sudo prompt in the pane and types their password.
tb await "$HANDLE" --timeout 120      # returns when the command completes
```

If you have the password in the vault, send it instead of waiting on the human:

```bash
HANDLE=$(tb start remote "sudo systemctl restart nginx" --plain)
tb read remote --lines 5              # confirm the password prompt is showing
tb vault send sudo-pw remote          # pipe the stored secret to the prompt
tb await "$HANDLE"
```

## Workflows

### Enable invisible capture in a local shell (optional)

```bash
# In the pane (one-time, e.g. in the user's rc): source <(tb init --zsh)
# Afterwards tb run sends the command verbatim — nothing extra in history.
tb run dev "make test"     # → exit_code with no visible marker
```

### Interactive REPL

```bash
tb status repl             # kind: repl (python)
tb send repl "import json"
tb send repl "print(json.dumps({'a': 1}))"
tb read repl --lines 20    # inspect the REPL screen
```

### SSH with a sudo password

```bash
tb status remote           # kind: ssh, ssh: deploy@web01
tb vault capture sudo-pw --pane remote --prompt "sudo password for web01:"
tb send remote "sudo systemctl restart nginx"
tb read remote --lines 5   # wait for the password prompt
tb vault send sudo-pw remote
```

## Secrets

```bash
echo "pw" | tb vault store db-pw --pane infra --ttl 1h   # store from stdin
tb vault capture become-pw --pane infra --prompt "Enter sudo password:"  # prompt user (echo off)
tb vault send db-pw infra        # pipe stored secret to a prompt
tb vault list                    # names + metadata, never values
tb vault purge db-pw             # or --all
```

Secrets are auto-redacted from captured output (shown as `[REDACTED:db-pw]`).

## Notes

- `tb run` is for **shell commands**. Over SSH the remote shell must be POSIX (bash/zsh/sh); fish remotes are unsupported by `run` — use `send`/`read`.
- `tb run` does not support backgrounded (`&`), `exec`, or multi-line commands — use `tb send` for interactive/multi-line entry.
