---
name: tmux-claude-bridge
description: Use when the user has tmux sessions open and wants Claude to work in the same terminal space. Enables shared workspace for SSH, sudo, REPLs, builds, log tailing, or any interactive terminal.
---

# TB — Tmux Bridge

Work alongside the user in their tmux sessions. Both sides see the same panes.

**Binary:** `tb` (on PATH)

## Commands

| Command | Description |
|---------|-------------|
| `tb list` | Show all panes with registration status |
| `tb mark <name> --pane <id>` | Register a pane with a codeword |
| `tb unmark [name]` | Unregister a pane (defaults to current pane) |
| `tb clear` | Unregister all panes |
| `tb prune` | Unregister marks for panes that no longer exist |
| `tb status <name>` | Show pane state (host, cwd, process) |
| `tb run <name> <cmd>` | Execute command and capture output (blocks) |
| `tb send <name> <text>` | Send text to a pane (no capture) |
| `tb read <name>` | Read current pane contents |
| `tb find <pattern>` | Search pane content |
| `tb signal <name> <key>` | Send signal key (C-c, C-d, Escape) |
| `tb probe <name>` | Calibrate vi-mode detection for a pane |
| `tb mode <name>` | Check current vi mode (requires prior probe) |
| `tb vault store <name> --pane <panes> [--ttl T]` | Store secret from stdin |
| `tb vault capture <name> --pane <pane> [--prompt "text"] [--ttl T]` | Prompt user for credential |
| `tb vault send <name> <pane>` | Pipe stored secret to pane |
| `tb vault list` | Show secret names and metadata (never values) |
| `tb vault purge <name>` | Delete a secret |
| `tb vault purge --all` | Delete all secrets |

All commands output JSON by default. Add `--plain` for human-readable text.

## Rules

1. **Always `tb status` before first interaction** with any pane in a session.
2. **Never send `exit`, `logout`, or Ctrl+D** unless the user explicitly asks.
3. **Always use codewords**, never raw pane IDs. Use `tb list` to discover panes, ask the user to `tb mark` the pane they want you to use.
4. **Use the Agent tool for multi-step tmux workflows.** The subagent owns the interaction and returns a summary. This keeps the main context clean.
5. **Use `tb vault send` for password prompts** — never type secrets as literal text via `tb send`.
6. **Use `tb vault capture` to request credentials** from the user. Never ask the user to type a password where it would be visible.
7. **Never use `sleep` between tb calls.** This is enforced by a hook and will be blocked. See "Waiting for commands" below.

## Workflow

### 1. Discover and register panes

```bash
tb list
```

Ask the user which pane to use. They register it:
```bash
tb mark infra --pane 6:1.4
```

### 2. Check state before acting

```bash
tb status infra
```

### 3. Run commands

`tb run` is the primary way to execute commands. It blocks until the command completes and returns structured JSON with the output diff.

```bash
tb run infra "systemctl status nginx"
```

Default timeout is 30 seconds. For longer commands:
```bash
tb run infra "apt upgrade -y" --timeout 300
```

### 4. Waiting for commands

**Never use `sleep`.** All waiting is handled by tb and the Bash tool:

- **Short commands (< 30s):** Just use `tb run`. It blocks and returns when done.
- **Long commands (builds, upgrades, transfers):** Use `tb run --timeout 300` with Bash `run_in_background: true`. You'll be notified when it completes.
- **Need to cancel?** Use `tb signal <name> C-c` to interrupt.

```bash
# Short command — blocks, returns output
tb run infra "df -h"

# Long command — runs in background, you get notified when done
# (use Bash tool with run_in_background: true)
tb run infra "make -j8" --timeout 600
```

### 5. Interactive sessions (REPLs, TUIs, SSH)

For interactive programs where you're not running discrete commands, use `tb send` + `tb read`:

```bash
# Send text to a Python REPL
tb send repl "import json"
tb send repl "print(json.dumps({'a': 1}))"

# Read what's on screen
tb read repl --lines 30

# Navigate in vim
tb send editor ":e src/main.rs" --no-enter
tb send editor ""  # send Enter separately
```

### 6. Signal if needed

```bash
tb signal infra C-c      # interrupt running command
tb signal infra Escape    # escape key (e.g. exit vim insert mode)
tb signal infra C-d       # EOF (only if user explicitly asks)
```

### 7. Managing secrets

Store a secret for use in panes:
```bash
echo "password123" | tb vault store db-pw --pane infra --ttl 1h
```

Prompt the user to enter a credential (echo disabled):
```bash
tb vault capture become-pw --pane infra --prompt "Enter sudo password:"
```

Send a stored secret to a pane (e.g. at a password prompt):
```bash
tb vault send become-pw infra
```

Check what secrets are available:
```bash
tb vault list
```

Secrets are automatically redacted from command output:
```bash
tb run infra "echo password123"
# Output shows: [REDACTED:db-pw]
```

Clean up when done:
```bash
tb vault purge db-pw
tb vault purge --all
```

## Common patterns

### SSH session workflow

```bash
# User marks their SSH pane
tb mark remote --pane 2:1.0

# Check what's running
tb status remote

# Run commands on the remote host
tb run remote "uptime"
tb run remote "docker ps"

# If a command needs sudo
tb vault capture sudo-pw --pane remote --prompt "Enter sudo password for remote host:"
tb send remote "sudo systemctl restart nginx"
# Wait for password prompt to appear
tb read remote --lines 5
tb vault send sudo-pw remote
```

### Deploying with output capture

```bash
# Run deploy in background (long-running)
# Use Bash run_in_background: true for this call
tb run deploy "cd /app && git pull && make deploy" --timeout 600

# When notified of completion, check the result
tb read deploy --lines 50
```

### Monitoring a build

```bash
# Start the build (blocking, but in background via Bash tool)
# Use Bash run_in_background: true
tb run build "cargo build --release 2>&1" --timeout 300

# If you need to check progress before it completes
tb read build --lines 20

# If you need to cancel
tb signal build C-c
```
