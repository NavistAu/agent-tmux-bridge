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
| Run a shell command and get its output + exit code | `tb run <name> "<cmd>"` |
| Run something long without blocking | `tb start` → `tb await`/`tb poll` |
| Drive a REPL or TUI (python, vim, htop, less) | `tb send` + `tb read` |
| Read what's currently on a live REPL/TUI screen | `tb read <name>` |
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
| `tb send <name> "<text>"` | Send literal text, no capture. For REPLs/TUIs/interactive prompts. |
| `tb read <name> [--lines N]` | Read current pane contents. **For inspecting live REPL/TUI state only — NOT for command output.** `tb run` already returns command output + exit code. |
| `tb signal <name> <key>` | Send a signal key: `C-c`, `Escape`, `C-d` (only on explicit user request). |
| `tb init [--zsh\|--bash\|--fish]` | Print shell integration to source. Enables invisible exit-code capture for a local shell (command sent verbatim, no marker in history). |
| `tb vault store/capture/send/list/purge` | Secret handling — see Secrets below. |

## Core rules

1. **`tb status` before first interaction** with any pane — know the host, cwd, and `kind`.
2. **Pick the command for the pane kind.** `shell`/`ssh` → `tb run`. `repl`/`tui` → `tb send`/`tb read`. `tb status` tells you the kind.
3. **Never inject your own markers.** Do not append `; echo $?`, `echo __DONE__`, or similar — `tb run` returns `exit_code` directly.
4. **Never `sleep` to wait.** `tb run` blocks until done; `tb start`/`tb await` handle long commands. (A hook blocks `sleep` between tb calls.)
5. **Never drive raw `tmux`** (`tmux send-keys`, `tmux list-panes`). Raw pane titles are unreliable; use `tb`. (A hook blocks raw `tmux`.)
6. **Never send `exit`/`logout`/`C-d`** unless the user explicitly asks.
7. **Use the vault for secrets** — never type a password as literal text.
8. **Use a subagent for multi-step tmux workflows** — it owns the interaction and returns a summary, keeping the main context clean.

## Waiting for commands

- **Short command:** `tb run <name> "<cmd>"` — blocks, returns `diff` + `exit_code`.
- **Long command (builds, upgrades):** `tb start <name> "<cmd>"` returns a handle; you'll be notified when work completes; then `tb await <handle>` (or `tb poll <handle>` to check progress).
- **Do NOT** use `tb run … --timeout` with the Bash tool's `run_in_background` to "wait" — that returns instantly and fires completion at the wrong time. Use `tb start`/`tb await`.

## Workflows

### Run a command and check it worked

```bash
tb status infra            # kind: shell, host: prod-01
tb run infra "systemctl is-active nginx"
# → { "diff": "active", "exit_code": 0 }
```

Branch on `exit_code` — no need to grep output.

### Long-running build

```bash
HANDLE=$(tb start build "cargo build --release" --plain)
# … you are notified on completion …
tb await "$HANDLE"
# → { "diff": "...Compiling...Finished", "exit_code": 0 }
```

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
