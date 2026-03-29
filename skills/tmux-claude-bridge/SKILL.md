---
name: tmux-claude-bridge
description: Use when the user has tmux sessions open and wants Claude to work in the same terminal space. Enables shared workspace for SSH, sudo, REPLs, builds, log tailing, or any interactive terminal.
---

# TCB — Tmux Claude Bridge

Work alongside the user in their tmux sessions. Both sides see the same panes.

**Binary:** `tcb` (on PATH)

## Commands

| Command | Description |
|---------|-------------|
| `tcb list` | Show all panes with registration status |
| `tcb mark <name> --pane <id>` | Register a pane with a codeword |
| `tcb unmark <name>` | Unregister a pane |
| `tcb status <name>` | Show pane state (host, cwd, process) |
| `tcb run <name> <cmd>` | Execute command and capture output (blocks) |
| `tcb send <name> <text>` | Send text to a pane (no capture) |
| `tcb read <name>` | Read current pane contents |
| `tcb find <pattern>` | Search pane content |
| `tcb signal <name> <key>` | Send signal key (C-c, C-d, Escape) |
| `tcb probe <name>` | Calibrate vi-mode detection for a pane |
| `tcb mode <name>` | Check current vi mode (requires prior probe) |
| `tcb vault store <name> --pane <panes> [--ttl T]` | Store secret from stdin |
| `tcb vault capture <name> --pane <pane> [--prompt "text"] [--ttl T]` | Prompt user for credential |
| `tcb vault send <name> <pane>` | Pipe stored secret to pane |
| `tcb vault list` | Show secret names and metadata (never values) |
| `tcb vault purge <name>` | Delete a secret |
| `tcb vault purge --all` | Delete all secrets |

All commands output JSON by default. Add `--plain` for human-readable text.

## Rules

1. **Always `tcb status` before first interaction** with any pane in a session.
2. **Never send `exit`, `logout`, or Ctrl+D** unless the user explicitly asks.
3. **Always use codewords**, never raw pane IDs. Use `tcb list` to discover panes, ask the user to `tcb mark` the pane they want you to use.
4. **Use the Agent tool for multi-step tmux workflows.** The subagent owns the interaction and returns a summary. This keeps the main context clean.
5. **Use `tcb vault send` for password prompts** — never type secrets as literal text via `tcb send`.
6. **Use `tcb vault capture` to request credentials** from the user. Never ask the user to type a password where it would be visible.
7. **Never use `sleep` between tcb calls.** This is enforced by a hook and will be blocked. See "Waiting for commands" below.

## Workflow

### 1. Discover and register panes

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

### 3. Run commands

`tcb run` is the primary way to execute commands. It blocks until the command completes and returns structured JSON with the output diff.

```bash
tcb run infra "systemctl status nginx"
```

Default timeout is 30 seconds. For longer commands:
```bash
tcb run infra "apt upgrade -y" --timeout 300
```

### 4. Waiting for commands

**Never use `sleep`.** All waiting is handled by tcb and the Bash tool:

- **Short commands (< 30s):** Just use `tcb run`. It blocks and returns when done.
- **Long commands (builds, upgrades, transfers):** Use `tcb run --timeout 300` with Bash `run_in_background: true`. You'll be notified when it completes.
- **Need to cancel?** Use `tcb signal <name> C-c` to interrupt.

```bash
# Short command — blocks, returns output
tcb run infra "df -h"

# Long command — runs in background, you get notified when done
# (use Bash tool with run_in_background: true)
tcb run infra "make -j8" --timeout 600
```

### 5. Interactive sessions (REPLs, TUIs, SSH)

For interactive programs where you're not running discrete commands, use `tcb send` + `tcb read`:

```bash
# Send text to a Python REPL
tcb send repl "import json"
tcb send repl "print(json.dumps({'a': 1}))"

# Read what's on screen
tcb read repl --lines 30

# Navigate in vim
tcb send editor ":e src/main.rs" --no-enter
tcb send editor ""  # send Enter separately
```

### 6. Signal if needed

```bash
tcb signal infra C-c      # interrupt running command
tcb signal infra Escape    # escape key (e.g. exit vim insert mode)
tcb signal infra C-d       # EOF (only if user explicitly asks)
```

### 7. Managing secrets

Store a secret for use in panes:
```bash
echo "password123" | tcb vault store db-pw --pane infra --ttl 1h
```

Prompt the user to enter a credential (echo disabled):
```bash
tcb vault capture become-pw --pane infra --prompt "Enter sudo password:"
```

Send a stored secret to a pane (e.g. at a password prompt):
```bash
tcb vault send become-pw infra
```

Check what secrets are available:
```bash
tcb vault list
```

Secrets are automatically redacted from command output:
```bash
tcb run infra "echo password123"
# Output shows: [REDACTED:db-pw]
```

Clean up when done:
```bash
tcb vault purge db-pw
tcb vault purge --all
```

## Common patterns

### SSH session workflow

```bash
# User marks their SSH pane
tcb mark remote --pane 2:1.0

# Check what's running
tcb status remote

# Run commands on the remote host
tcb run remote "uptime"
tcb run remote "docker ps"

# If a command needs sudo
tcb vault capture sudo-pw --pane remote --prompt "Enter sudo password for remote host:"
tcb send remote "sudo systemctl restart nginx"
# Wait for password prompt to appear
tcb read remote --lines 5
tcb vault send sudo-pw remote
```

### Deploying with output capture

```bash
# Run deploy in background (long-running)
# Use Bash run_in_background: true for this call
tcb run deploy "cd /app && git pull && make deploy" --timeout 600

# When notified of completion, check the result
tcb read deploy --lines 50
```

### Monitoring a build

```bash
# Start the build (blocking, but in background via Bash tool)
# Use Bash run_in_background: true
tcb run build "cargo build --release 2>&1" --timeout 300

# If you need to check progress before it completes
tcb read build --lines 20

# If you need to cancel
tcb signal build C-c
```
