# Workflows, Sync vs Async, and Vault Secrets

## Waiting for commands

- **Short command:** `tb run <name> "<cmd>"` — blocks, returns `exit_code` + `diff`.
- **Long command (builds, upgrades):** `tb start <name> "<cmd>"` returns a handle; you'll be notified when work completes; then `tb await <handle>` (or `tb poll <handle>` to check progress). Started a REPL/TUI command instead of a shell one, and know what "done" looks like on screen (a log line, a prompt returning)? `tb await <handle> --until <regex>` — the handle has no exit code to wait on, so idle stabilization is its only other completion signal, and a pane that keeps redrawing can outlast that.
- **Pane with no command/exit-code to wait on (REPL, TUI):** `tb watch <name> --until <regex>` or `--idle <ms>` — blocks until the *screen* reaches the state you're after, replacing a `tb read` polling loop.
- **Do NOT** use `tb run … --timeout` with backgrounded shell execution to "wait" — that returns instantly and fires completion at the wrong time. Use `tb start`/`tb await`/`tb watch`.

## Sync vs async: pick by whether you must wait on something external

**Sync (`tb run`)** — the command runs to completion on its own. You block, you get `exit_code` + `diff`.

```bash
tb status infra                                    # kind=shell
tb run infra "systemctl is-active nginx" --format json   # → {"diff":"active","exit_code":0}
```

**Async (`tb start` → `tb await`/`tb poll`)** — use when completion depends on something you don't control inline: a long build, OR a human action in the pane.

Long build:

```bash
HANDLE=$(tb start build "cargo build --release")   # bare handle — no flags needed
# … you are notified on completion …
tb await "$HANDLE" --format json                   # → {"diff":"…Finished","exit_code":0}
```

Command that will pause for a sudo/password prompt — async is smarter than `run` here. `tb start` fires it and returns; the user types the password in their own pane; your `await` returns once the command actually finishes:

```bash
tb status remote                                   # kind=ssh, ssh_target=deploy@web01
HANDLE=$(tb start remote "sudo systemctl restart nginx")
# The user sees the sudo prompt in the pane and types their password.
tb await "$HANDLE" --timeout 120                   # returns when the command completes
```

If you have the password in the vault, send it instead of waiting on the human:

```bash
HANDLE=$(tb start remote "sudo systemctl restart nginx")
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
tb status repl             # kind=repl (python)
tb send repl "import json"
tb send repl "print(json.dumps({'a': 1}))"
tb read repl --lines 20    # inspect the REPL screen
```

### SSH with a sudo password

```bash
tb status remote           # kind=ssh, ssh_target=deploy@web01
tb vault capture sudo-pw --pane remote --prompt "sudo password for web01:"
tb send remote "sudo systemctl restart nginx"
tb read remote --lines 5   # wait for the password prompt
tb vault send sudo-pw remote
```

## Secrets (`tb vault`)

```bash
echo "pw" | tb vault store db-pw --pane infra --ttl 1h   # store from stdin
tb vault capture become-pw --pane infra --prompt "Enter sudo password:"  # prompt user (echo off)
tb vault send db-pw infra        # pipe stored secret to a prompt
tb vault list                    # CSV: name, ttl, pane — never values
tb vault purge db-pw             # or --all
```

Secrets are auto-redacted from captured output (shown as `[REDACTED:db-pw]`); `tb run`'s `redacted` field reports a nonzero count whenever redaction fired.

## Notes

- `tb run` is for **shell commands**. Over SSH the remote shell must be POSIX (`bash`/`zsh`/`sh`); `fish` remotes are unsupported by `run` — use `send`/`read`.
- `tb run` does not support backgrounded (`&`), `exec`, or multi-line commands — use `tb send` for interactive/multi-line entry.
