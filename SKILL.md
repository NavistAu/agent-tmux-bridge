---
name: tmux-remote-exec
description: >-
  Use when the user has tmux sessions open and wants Claude to work in the same
  terminal space. Enables shared workspace — user and Claude see the same panes,
  can observe each other's actions. Use for SSH sessions, sudo shells, REPLs,
  build watchers, log tailing, or any interactive terminal the user has open.
---

# Tmux Shared Workspace

Work alongside the user in their tmux sessions. Both sides see the same panes —
the user can watch Claude type commands, Claude can read what the user does.

**Script location:** `~/.claude/skills/tmux-remote-exec/tmux-exec`

## Quick Reference

| Command | Description |
|---------|-------------|
| `tmux-exec list [-v]` | Show all panes (verbose: with content preview) |
| `tmux-exec find <pattern>` | Find panes by content grep |
| `tmux-exec read <pane>` | Read current pane contents |
| `tmux-exec run <pane> <cmd>` | Execute command and capture output |
| `tmux-exec send <pane> <text>` | Send text without capturing output |

## Two-Phase Workflow

### 1. Discover the right pane

```bash
# Overview of all panes
tmux-exec list

# With content previews (slower, reads each pane)
tmux-exec list -v

# Search for a specific pane by content
tmux-exec find "root@freeipa"
tmux-exec find "npm run dev"
```

### 2. Interact

```bash
# Execute and capture output (for programmatic use)
tmux-exec run "6:1.4" "systemctl status nginx"

# Just send text (for interactive/visual work)
tmux-exec send "6:1.4" "cd /var/log"
```

## Human Typing Mode

Add `--human` to make Claude type visibly — the user can follow along in real time.

```bash
tmux-exec run "6:1.4" "kubectl get pods" --human
tmux-exec run "6:1.4" "git log --oneline -5" --human --speed normal
tmux-exec send "6:1.4" "vim config.yaml" --human --speed slow
```

Speeds: `fast` (~30 chars/sec), `normal` (~12 chars/sec), `slow` (~6 chars/sec)

## Sub-Agent Pattern

Use **Bash sub-agents** via the Task tool to keep the main context clean:

```
Task(subagent_type="Bash", prompt="""
Run and return output:
~/.claude/skills/tmux-remote-exec/tmux-exec run "6:1.4" "command" --timeout 30
""")
```

Launch multiple sub-agents in parallel for independent commands.

## Limitations

- **Non-interactive only** for `run`: Cannot handle password prompts or confirmations. Use `send` for interactive work (but no output capture).
- **Scrollback**: Captures up to 500 lines per `run` invocation.
- **Single-line commands**: For multi-line scripts, write to a temp file first.
