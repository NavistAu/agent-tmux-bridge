---
name: tmux-claude-bridge
description: >-
  Use when the user has tmux sessions open and wants Claude to work in the same
  terminal space. Enables shared workspace — user and Claude see the same panes,
  can observe each other's actions. Use for SSH sessions, sudo shells, REPLs,
  build watchers, log tailing, or any interactive terminal the user has open.
---

# TCB — Tmux Claude Bridge

Work alongside the user in their tmux sessions. Both sides see the same panes.

**Script location:** `~/.claude/skills/tmux-claude-bridge/scripts/tcb-wrapper.sh`
**Binary name:** `tcb` (via wrapper)

## Quick Reference

| Command | Description |
|---------|-------------|
| `tcb list` | Show all panes with registration status |
| `tcb mark <name> --pane <id>` | Register a pane with a codeword |
| `tcb unmark <name>` | Unregister a pane |
| `tcb read <name>` | Read pane contents |
| `tcb find <pattern>` | Search pane content |
| `tcb status <name>` | Show pane state (host, cwd, process) |
| `tcb send <name> <text>` | Send text to a pane |
| `tcb signal <name> <key>` | Send signal key (C-c, C-d, Escape) |
| `tcb run <name> <cmd>` | Execute command and capture output (JSON) |
| `tcb start <name> <cmd>` | Start command asynchronously, return handle |
| `tcb poll <handle>` | Check async command status |
| `tcb await <handle> [--timeout N]` | Block until async command completes |
| `tcb cancel <handle>` | Cancel a running async command |
| `tcb shell-init` | Output shell integration script for sourcing |
| `tcb vault store <name> --pane <panes> [--ttl T]` | Store secret from stdin |
| `tcb vault capture <name> --pane <pane> [--prompt "text"] [--ttl T]` | Prompt user for credential |
| `tcb vault send <name> <pane>` | Pipe stored secret to pane |
| `tcb vault list` | Show secret names and metadata (never values) |
| `tcb vault purge <name>` | Delete a secret |
| `tcb vault purge --all` | Delete all secrets |

All commands output JSON by default. Add `--plain` for human-readable text.

## Mandatory Rules

1. **Always `tcb status` before first interaction** with any pane in a session.
2. **Never send `exit`, `logout`, or Ctrl+D** unless the user explicitly asks.
3. **Always use codewords**, never raw pane IDs. Use `tcb list` to discover panes, ask the user to `tcb mark` the pane they want you to use.
4. **Use the Agent tool for multi-step tmux workflows.** The subagent owns the interaction and returns a summary. This keeps the main context clean.
5. **Use `tcb vault send` for password prompts** — never type secrets as literal text via `tcb send`.
6. **Use `tcb vault capture` to request credentials** from the user. Never ask the user to type a password where it would be visible.

## Workflow

### 1. Discover panes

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

### 3. Run commands (with output capture)

If shell integration is available (preferred):
```bash
tcb run infra "systemctl status nginx"
```

Returns structured JSON with exit code, output, and capture mode.
Falls back to pipe-pane mode automatically if shell integration isn't sourced.

To enable shell integration in a pane, source it first:
```bash
eval "$(tcb shell-init)"
```

`tcb status` shows the active capture mode (`shell-integration`, `pipe-pane`, or `unknown`).

### 3a. Async commands (long-running operations)

For commands that may take a while, use the async model:

```bash
# Start — returns immediately with a handle
tcb start infra "apt upgrade -y"

# Poll — check status without blocking
tcb poll <handle>

# Await — block until completion (with timeout)
tcb await <handle> --timeout 300

# Cancel — interrupt a running command
tcb cancel <handle>
```

Use `start` + `poll` for non-blocking monitoring. Use `start` + `await` when
you want to wait for the result. `tcb run` is equivalent to `start` + `await`.

Poll statuses: `running`, `completed`, `cancelled`, `pane_dead`.

### 4. Send text without capture

```bash
tcb send infra "systemctl status nginx"
tcb read infra --lines 30
```

### 5. Signal if needed

```bash
tcb signal infra C-c    # interrupt
tcb signal infra Escape  # escape key
```

### 6. Managing secrets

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
