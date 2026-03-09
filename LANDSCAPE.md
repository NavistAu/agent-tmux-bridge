# Competitive Landscape (March 2026)

Comparison of tmux-remote-exec against similar tools in the Claude Code ecosystem.

## 1. pchalasani/claude-code-tools `tmux-cli` — Most Similar

**Repo:** https://github.com/pchalasani/claude-code-tools
**Docs:** https://pchalasani.github.io/claude-code-tools/tools/tmux-cli/
**Type:** Claude Code skill + CLI script

| Feature | tmux-exec (ours) | tmux-cli |
|---|---|---|
| Pane discovery | `list`, `find` by content | Auto-detects local vs remote tmux |
| Execute + capture | `run` with marker-based extraction | `launch` > `send` > `wait_idle` > `capture` |
| Fire-and-forget | `send` | `send` |
| Output isolation | Start/end markers, extracts just command output | Full pane dump, relies on `wait_idle` |
| Human typing | Yes, configurable speeds | No |
| Pane creation | No (works with existing panes) | Yes (`launch` creates new panes) |
| Kill pane | No | Yes (with self-kill protection) |
| Interrupt signals | No | Yes (Ctrl+C, Escape) |

**Key difference:** `tmux-cli` follows a "launch a shell, run in it, kill it" lifecycle
-- it creates and destroys panes. Ours is a shared workspace model -- we join the
user's existing panes. Their output capture is less precise (full pane dump +
`wait_idle` heuristic vs our marker-based extraction with exit codes).

## 2. mitsuhiko/agent-stuff `tmux` skill — Different Philosophy

**Repo:** https://github.com/mitsuhiko/agent-stuff/blob/main/skills/tmux/SKILL.md
**Type:** Claude Code skill using isolated tmux sockets

| Feature | tmux-exec (ours) | mitsuhiko |
|---|---|---|
| Session isolation | Uses user's tmux | Separate socket in `$TMPDIR` |
| Output waiting | Marker-based polling | `wait-for-text.sh` regex polling |
| REPL support | General purpose | Specific Python/debugger handling |
| User visibility | Shared workspace by design | User must manually attach to watch |

**Key difference:** Creates its own isolated tmux sessions via separate sockets --
the user doesn't see them by default. Purpose-built for REPLs and debuggers (Python,
lldb), with prompt-aware synchronization. Ours is general-purpose and emphasizes the
shared workspace where both sides see everything.

## 3. MCP-based tmux servers

**Repos:**
- https://github.com/MediocreTriumph/tmux-mcp (Node.js, cross-platform incl WSL2)
- https://github.com/lox/tmux-mcp-server (Go)

**Type:** MCP protocol servers (for Claude Desktop / any MCP client, not Claude Code skills)

| Feature | tmux-exec (ours) | MCP servers |
|---|---|---|
| Integration | Claude Code skill (Bash) | MCP protocol (Claude Desktop etc) |
| Commands | `list`, `find`, `read`, `run`, `send` | `create_session`, `send_keys`, `capture_pane`, `split_window`, `kill_session` |
| Output capture | Marker-based, returns only command output | Raw `capture-pane` dump |
| Session management | No (uses existing) | Full lifecycle (create/split/kill) |
| Human typing | Yes | No |
| Cross-platform | macOS/Linux | macOS/Linux/WSL2 |

**Key difference:** MCP servers work with Claude Desktop and other MCP clients, not
just Claude Code. Full session lifecycle control but no output isolation -- raw pane
dumps, not clean command output.

## What Makes tmux-exec Unique

1. **Marker-based output extraction** -- Only ours uses start/end markers to return
   just the command's output with the correct exit code. Others dump the full pane or
   rely on idle-detection heuristics.

2. **Shared workspace philosophy** -- Works in the user's existing panes rather than
   creating isolated sessions. The user watches Claude work in real time.

3. **Human typing emulation** -- No other tool has this. Configurable speeds with
   word-boundary pauses.

## Feature Gaps to Consider

Capabilities seen in competitors that we don't currently have:

- **Pane creation/splitting** -- `tmux-cli` can launch new panes; MCP servers can
  split windows. We require panes to already exist.
- **Interrupt signals** -- `tmux-cli` can send Ctrl+C and Escape. Useful for stopping
  runaway commands or exiting interactive modes.
- **Idle detection** -- `tmux-cli` has `wait_idle` as a complement to marker-based
  capture, useful when markers can't be injected (e.g. interactive programs).
- **Session lifecycle** -- Create, kill, and manage sessions entirely. Trade-off:
  risks destroying user's work.
- **REPL-aware synchronization** -- mitsuhiko's skill waits for specific prompts
  (`^>>>` for Python) before sending next commands. Useful for multi-step REPL
  interactions.
