# tmux-exec v2 — Planning Notes

Collected issues and design directions for the next major revision.

## Issues

### 1. Typing speed is too slow

The `human_type()` emulation feels sluggish even on "fast". The config defaults
(30ms base + 40ms jitter) don't match the script defaults (50ms base + 80ms
jitter) — the script defaults load first, then config overrides, but the
perceived speed is still too slow for a tool that agents call hundreds of times.

**Questions to resolve:**
- Is human typing even needed for agent use? Agents don't benefit from watching
  themselves type. Maybe human mode should only apply to `send` (user-visible)
  and `run` should always blast text instantly.
- If we keep it, the speed needs to be much faster — closer to paste speed with
  a slight stagger.

### 2. Agents struggle with timing and `--timeout`

Agents misuse `--timeout`, causing background task hangs and failures. The
polling mechanism (fixed 0.2s interval, up to 500 lines of scrollback scan) is
naive — it doesn't adapt to command duration and wastes cycles on fast commands
while being fragile on slow ones.

**Problems:**
- `--timeout` on a Bash tool call can cause the entire background task to fail
  when the timeout fires
- Fixed polling interval means ~5 captures/sec regardless of command speed
- Agents guess at timeout values and usually get them wrong
- No way to distinguish "command still running" from "command finished but
  marker scrolled off screen"

**Key context:** tmux is often used precisely because something interactive is
blocking — sudo prompts, password input, confirmation dialogs. So the tool
must handle "command hasn't finished because it's waiting for user input" as a
first-class scenario, not just "command is slow."

**Possible approaches:**
- Use `tmux wait-for` channels instead of polling — command signals completion
  via a channel, `tmux-exec` blocks on `tmux wait-for <channel>` (instant,
  zero-poll)
- Adaptive polling: start fast (50ms), back off exponentially, cap at 2s
- **Async split model (preferred direction):** Separate "send command" and
  "collect output" into distinct operations. Matches JS-style async patterns:
  - `start <pane> <cmd>` — fire the command, return immediately with a handle
  - `poll <handle>` — check if done, return output if so, status if not
  - `await <handle>` — block until done (with sane timeout)
  - This lets agents do other work while waiting, avoids blocking background
    tasks, and naturally handles interactive prompts (agent can `read` the pane
    to see what's being asked, `send` a response, then continue polling)
- Hybrid: keep a simple `run` that wraps start+await for quick commands, but
  expose the split model for complex/interactive workflows

### 3. Marker tagging is intrusive

The `__TMUXEXEC_<timestamp>_S__` / `__TMUXEXEC_<timestamp>_E__` markers echo
visibly into the terminal. This clutters the user's view and breaks the "shared
workspace" promise — the user sees implementation noise.

**Approaches to invisible output capture:**

#### A. `pipe-pane` to file
Pipe all pane output to a temp file. Read the file for output. Could use
invisible ANSI/OSC escape sequences as markers that terminals swallow but are
present in the pipe stream.

- Pro: No visible markers, works with existing shells
- Con: Pipe captures everything (interleaved if user types too), file management

#### B. `wait-for` channels
Command signals a tmux channel on completion. No polling. But still need a way
to capture output without visible markers.

- Pro: No polling, instant completion detection
- Con: Doesn't solve output capture by itself, needs pairing with another method

#### C. Custom tmux plugin (TPM-compatible)
A tmux plugin that hooks pane output, tags command boundaries with invisible
escape sequences, and exposes a tmux command to retrieve clean output.

- Pro: Cleanest UX, fully invisible, integrates with TPM
- Con: Most complex to build, tmux plugin API is limited

#### D. Shell integration function
A small shell function sourced in the remote shell. Wraps command execution,
writes output to a temp file, signals completion via `tmux wait-for`.

- Pro: Simplest to implement, works across SSH, combines wait-for + file output
- Con: Requires sourcing a function in the remote shell, may not survive shell
  restarts or new SSH sessions

**Likely best path:** Combine B + D — shell integration that writes output to a
file and signals a `wait-for` channel. The tmux plugin component handles
setup/teardown and provides the `tmux-exec` command interface.

### 4. Sandbox settings should be packaged with the skill

Currently the tmux unix socket path (`/private/tmp/tmux-501`) is manually
configured in `~/.claude/settings.json`. This should be part of the skill so
it's portable and self-contained.

**Options:**
- Claude Code skills don't have a native "required sandbox settings" mechanism
- Could add a `sandbox.json` or similar that documents required settings
- Could add a setup/install command that patches settings.json
- Could document it in SKILL.md with a copy-paste snippet
- If we build a tmux plugin, the plugin install could handle this

### 5. Agents don't check current state before acting

Agents assume they know what's on screen (e.g., which host they're on, what
directory they're in) and run commands that fail because the state is different.
This is a "look before you leap" problem.

**Fixes:**
- The skill instructions (SKILL.md) should explicitly mandate: **always read
  the pane before sending commands**
- The `run` command could auto-prepend a pane read and return it alongside
  output (so the agent always sees context)
- Add a `--context` flag to `run` that includes N lines of pre-existing pane
  content before the command output
- Build a `status` command that returns: current directory, hostname, shell,
  last command, whether a process is running — structured data the agent can
  use without parsing raw terminal output

### 6. Pane reads eat context window fast

Every `tmux-exec read` dumps terminal content into the main conversation. Over
a multi-step session this fills the context window quickly.

**Design principle:** Well-prompted, narrowly-scoped subagents are the preferred
working pattern — they can run in parallel, self-solve problems, and stay
guardrailed to their task. But forcing subagent usage for every single pane read
may be overkill depending on how the async model and output capture shake out.

**Approaches (to be refined after other design choices settle):**
- SKILL.md should strongly recommend the subagent pattern for multi-step tmux
  interactions, not just mention it as an option
- Provide a wrapper or skill instruction that makes subagent usage the default
  for anything beyond a single quick command
- Consider a "session" abstraction — a subagent that owns an entire multi-step
  tmux interaction and returns only a summary
- If the async split model (issue #2) produces compact status responses, single
  poll/read calls may be cheap enough to stay in the main context
- The skill instructions should specify using the Agent tool with a tmux-focused
  prompt for multi-step workflows (SSH setup, service debugging, etc.)

### 7. Agents accidentally exit panes

Agents send `exit`, `logout`, or Ctrl+D and kill the user's shell session.
There's no guardrail preventing this — and once a pane is gone, the user's
context (SSH session, environment, history) is lost.

**Approaches:**
- Blocklist: refuse to send known-dangerous commands (`exit`, `logout`) unless
  explicitly overridden with a `--force` flag
- The `status` command (issue #5) would help — if the agent can see "this is an
  SSH session to prod-server", it's less likely to blindly `exit`
- SKILL.md instruction: "Never send exit/logout/Ctrl+D to a pane unless
  explicitly instructed by the user"

### 8. Permission prompts triggered by odd arguments

Agents pass empty strings `""` or malformed arguments to `tmux-exec`, which
triggers Claude Code's permission system because the Bash command looks
suspicious. This creates friction and breaks automated workflows.

**Root cause:** Single monolithic script means every invocation is a freeform
Bash call. Claude Code's permission system can't distinguish safe vs unsafe
invocations.

**Fix:** Splitting into multiple tools (see issue #9) would help — each tool
has a well-defined argument signature, reducing the chance of freeform strings
triggering permission checks. Also, input validation should reject empty/invalid
args early with clear error messages rather than letting them propagate.

### 9. Single god-script should be split into multiple tools

`tmux-exec` is one script with subcommands. This causes problems:
- Permission prompts for every invocation since it's a freeform Bash call
- Agents pass wrong subcommands or malformed args
- Can't grant different permission levels (read-only vs write)
- Hard to document — one big usage block vs focused per-tool docs

**Proposed split:**
- `tmux-read <pane> [--lines N]` — read-only, safe to auto-approve
- `tmux-send <pane> <text> [opts]` — write, needs approval
- `tmux-run <pane> <cmd> [opts]` — write + capture, needs approval
- `tmux-list` / `tmux-find` — read-only, safe to auto-approve
- `tmux-signal <pane> <key>` — write, needs approval
- `tmux-status <pane>` — read-only, safe to auto-approve

Or alternatively: keep one script but register it as a proper Claude Code tool
(if the skill system supports that) so arguments are structured, not freeform
Bash strings.

### 10. Agent ignores typing mode configuration

Agents pick whatever they want for `--human`, `--speed`, etc. — sometimes
adding `--human --speed slow` to every command, sometimes ignoring it entirely.
The config file exists but agents don't read it and the SKILL.md doesn't give
clear guidance on when to use which mode.

**Approaches:**
- Make config the single source of truth — remove `--human`/`--speed` flags
  from the CLI entirely, only configurable via config file or env vars
- Or: have sensible defaults that agents never need to override:
  - `run` always uses instant mode (agent use case)
  - `send` reads config for human/speed (user-visible use case)
- SKILL.md should say: "Do not pass --human or --speed flags. The config file
  controls typing behavior. Only the user changes these settings."

### 11. Secret/password handling for interactive prompts

Agents currently can't handle sudo/password prompts without exposing the
password in the conversation context. This is both a security risk and a
practical blocker for automation.

**Requirements:**
- Secrets must never appear in the model's context window
- Secrets should have a lifecycle (session-scoped, TTL-based, or on-demand)
- Integration with 1Password (`op`) for retrieval
- The tool should pipe secrets directly into the pane without the agent seeing
  the value

**Prior art — current op skill pattern:**
The op-secrets skill already handles a similar flow: if no service user token
exists, it prompts the user for TouchID, caches the token, and reuses it. This
pattern could be extended to tmux password handling.

**Possible caching backends:**
- `dimo414/bkt` — subprocess caching utility (Rust binary), TTL-based
- `dimo414/bash-cache` — transparent bash function caching
- `jingminglang/cmd_cache` — command result caching with TTL
- Temp files with 0600 permissions + cleanup lifecycle
- In-memory via a background process or fifo (preferred for secrets)

**Proposed design:**
- `tmux-secret <pane> <op-reference>` — retrieves secret from op (or cache),
  sends it directly to the pane via `send-keys`, never returns the value
- Secret is piped: `op read <ref> | tmux send-keys -t <pane> -l "$(cat)"`
  — the value flows through pipes, never stored in a variable the agent sees
- Session cache: a background process or named pipe holds recently-used secrets
  in memory with TTL, so repeated sudo prompts don't need repeated TouchID
- Temp file fallback: 0600 permissions, `trap` cleanup on exit, shred on delete
- Integration point: the `run` command detects password prompts (configurable
  patterns like `[Pp]assword:`, `[sudo]`) and can auto-invoke the secret flow

### 12. Pane registration, naming, and ownership

Currently agents must discover panes by scanning all of tmux (`list`, `find`)
and guess which one to use. This leads to wrong-pane mistakes and is unsafe
when multiple Claude sessions run concurrently — two agents could fight over
the same pane.

**Proposed: pane registration system**

The user explicitly marks panes as available to Claude, with a codeword:

```bash
# User marks a pane (from within the pane, or via tmux command)
tmux-mark infra          # "this pane is called 'infra', Claude can use it"
tmux-mark webserver      # "this pane is called 'webserver'"

# Or via tmux plugin keybinding:
# prefix + m → prompt for codeword → marks current pane
```

The agent uses the codeword instead of raw pane IDs:

```bash
tmux-run infra "systemctl status nginx"
tmux-read webserver
```

**Benefits:**
- User controls which panes Claude can touch — unmarked panes are off-limits
- Codewords are semantic ("infra", "db", "logs") vs opaque ("6:1.4")
- Natural handoff: user says "use the infra pane" and the agent knows exactly
  which one
- Multiple Claude sessions can coexist — each claims different named panes

**Ownership and locking:**
- `tmux-claim <codeword>` — agent takes exclusive ownership (sets a tmux pane
  option or env var). Other agents see it as locked.
- `tmux-release <codeword>` — agent gives up ownership
- `tmux-list` shows: registered panes, their codewords, and lock status
- Auto-release on session end (or timeout) to prevent orphaned locks
- Locking is advisory — user can always override or force-release

**Implementation via tmux:**
- Store codewords as tmux pane user options: `set-option -p @claude_name "infra"`
- Store lock owner as: `set-option -p @claude_lock "<session-id>"`
- The tmux plugin provides the keybinding for marking + a `list-marked` command
- `tmux-exec` commands refuse to operate on unmarked panes (with `--force` to
  override for admin use)
- Codewords must be unique across the tmux server

**Interaction with issue #9 (split tools):**
If tools are split, each tool resolves codewords to pane IDs internally. The
agent never needs to know or use raw pane IDs.

### 13. Connection resilience (SSH drops, pane death)

Infrastructure work over SSH means connections drop. If an agent has an async
handle waiting on a `wait-for` channel and the SSH session dies mid-command,
that channel never fires — the agent hangs or times out ungracefully.

**Scenarios:**
- SSH drops mid-command: pane may still exist but shell is dead
- Pane is killed by user or another process
- tmux server restarts (rare but possible)
- Command produces so much output the pane scrollback overflows

**Approaches:**
- Async handles should have a heartbeat: periodically check pane is still alive
  and has the expected process running, not just wait on the channel
- `poll` should return distinct states: `running`, `completed`, `pane_dead`,
  `process_changed` — not just "done or not done"
- On pane death, clean up the handle and return a clear error, don't hang
- The status header (issue #5) helps detect "SSH dropped and I'm back at local
  shell" vs "still on remote host"

### 14. Audit logging

Agents do unpredictable things in panes. For debugging agent behavior and for
security when panes touch production systems, a log of all interactions is
valuable.

**What to log:**
- Timestamp, pane (codeword + raw ID), command/text sent
- Whether it was `run`, `send`, `signal`, `secret`
- Which Claude session initiated it (for multi-session scenarios)
- Outcome: success, timeout, error, pane death

**Where:**
- File-based log: `~/.claude/tmux-exec.log` or configurable path
- Structured format (JSONL) for easy parsing/filtering
- Rotation/size limits to prevent unbounded growth
- `tmux-log [--pane <name>] [--last N]` command to review recent activity

**Security consideration:** Secret sends (issue #11) must be logged as
"[SECRET SENT]" — never the actual value.

### 15. Structured output mode

Agents parse raw terminal text poorly — they hallucinate line boundaries, miss
whitespace significance, and waste context on verbose output.

**Proposed:** `--json` flag (or default for agent use) that wraps output in
structured format:

```json
{
  "status": "completed",
  "exit_code": 0,
  "pane": {"name": "infra", "id": "6:1.4", "host": "prod-server", "cwd": "/var/log"},
  "output": "nginx.service - A high performance web server...",
  "lines": 12,
  "truncated": false
}
```

**Benefits:**
- Exit code, pane status, and output in one parseable response
- Agent doesn't need to guess if command succeeded
- `truncated` flag tells agent if output was cut off
- Pairs with issue #5 (status header) — same data, structured format
- Reduces context consumption (compact JSON vs raw terminal with ANSI codes)

## Cross-Cutting Notes

### Issues 2 + 3 are tightly coupled

The async split model (issue #2) and invisible output capture (issue #3) should
be designed together, not independently. If we go with shell integration +
`wait-for` (option D from issue #3), both problems dissolve at once: the shell
function writes output to a file (no markers in terminal) and signals a wait-for
channel (no polling). The async model (`start`/`poll`/`await`) layers naturally
on top of that.

### Issue 5: enforce at the tool level, not just docs

Rather than relying on SKILL.md instructions that agents will ignore under
pressure, `run` and `send` should *always* return a compact pane status header
alongside their output:

```
[host:myserver cwd:/var/log proc:bash]
<command output here>
```

Zero extra agent effort, impossible to skip. Stronger than a `--context` flag.

### Missing issue: interrupt/signal support

From LANDSCAPE.md feature gaps — agents currently have no way to Ctrl+C a
runaway command or cancel an interactive prompt. With the async model this
becomes critical: if you can `start` something, you need `cancel` too.

**Proposed addition:**
- `cancel <handle>` — sends Ctrl+C (SIGINT) to the pane, cleans up the handle
- `signal <pane> <key>` — send arbitrary special keys (Ctrl+C, Ctrl+D, Escape)
- This pairs with the async model: start → realize it's stuck → cancel → retry

### TUI application support (nvim, htop, Claude Code itself)

The current design assumes a shell prompt. TUI apps break every assumption:

**What breaks:**
- **Markers:** TUI apps take over the alternate screen buffer. No shell prompt
  exists, so `echo __TMUXEXEC_*` markers never appear. `run` is useless.
- **Output capture:** `capture-pane -p` returns a 2D spatial grid (menus,
  status bars, buffer regions), not linear text. Parsing requires spatial
  awareness — "what's at row 3, cols 10-40" not "grep for pattern."
- **Key input:** `send-keys -l` sends literal text. TUI navigation needs
  control sequences: `Escape`, `:w`, `Ctrl+w s`, arrow keys, etc.
- **Screen detection:** The code doesn't know if a pane shows a shell or a TUI.
  `capture-pane -a` is needed for alternate screen content.

**Two distinct operating modes emerge:**

1. **Shell mode** (current + v2 improvements) — command execution, output
   capture, async model, shell integration. Works when a shell prompt is
   available.

2. **TUI mode** — screen reading, key sequence sending, spatial content parsing.
   Needed for nvim, htop, interactive programs, or even Claude Code itself.

**TUI mode would need:**
- `capture` command that detects alternate screen and returns structured grid
- `keys <pane> <sequence>` — send arbitrary key sequences (not literal text)
  e.g. `keys "6:1.4" "Escape :wq Enter"` or `keys "6:1.4" "C-w s"`
- Screen region extraction: "read lines 5-20 of the pane" for parsing specific
  UI areas
- Mode detection: `status` command should report whether pane is in shell mode
  or alternate screen (TUI) mode so agents know which commands to use
- For nvim specifically: could bypass tmux entirely and use nvim's remote API
  (`nvim --remote-send`, `nvim --server`) which is far more reliable

**Scope:** TUI support is a later phase, not v2. But v2 architecture choices
must not paint us into a corner — the command/mode abstraction should be
designed so TUI mode can be added without rewriting the shell-mode layer.
Similarly, LANDSCAPE.md feature gaps (pane creation, REPL-aware sync, session
lifecycle) are future phases but should inform v2's extension points.

### Buddy pane mode (low priority, future phase)

When Claude is itself running inside tmux, it could detect this and
auto-split its pane to create a "buddy" pane — a side-by-side workspace where
all commands run visibly. The user watches Claude work in real time, like
pair-programming with a live terminal feed.

**How it would work:**
- On startup, detect `$TMUX` is set → Claude is inside tmux
- Split the current pane (horizontal or vertical, configurable)
- Auto-register the new pane with a codeword (e.g., `claude-buddy`)
- Route all Bash tool commands through the buddy pane instead of inline
- User sees every command and its output live in the split pane
- Claude still gets structured output via the normal capture mechanism

**Benefits:**
- More visceral oversight than reading inline tool output
- User can scroll the buddy pane independently
- Natural "pair programming" feel
- Could be toggled: `tmux-exec buddy on|off`

**Considerations:**
- Only makes sense when Claude is already in tmux (not all sessions)
- Screen real estate trade-off — the buddy pane eats space
- Needs clean teardown when the session ends
- Low priority compared to core issues (1-15), but architecturally it's just
  "auto-create a registered pane and route commands through it"

## Architecture Direction

This has grown beyond "fix a script" into a proper toolchain. The v2 redesign
involves four layers:

### 1. tmux plugin (TPM-compatible)

Installed via TPM, provides the infrastructure layer:

- **Pane registration:** keybinding (e.g., `prefix + m`) to mark panes with
  codewords, stores as pane user options (`@claude_name`, `@claude_lock`)
- **Shell integration:** auto-sources a helper function in new panes that
  enables `wait-for` signaling and file-based output capture
- **Lifecycle management:** auto-release stale locks, clean up temp files,
  handle pane death gracefully
- **Sandbox config:** documents (or auto-configures) required Claude Code
  sandbox settings for the tmux socket

### 2. CLI tools (split from monolithic script)

Separate executables with well-defined argument signatures, reducing permission
prompt friction and enabling per-tool approval levels:

**Read-only (safe to auto-approve):**
- `tmux-list` — show registered panes, codewords, lock status
- `tmux-find <pattern>` — search pane content
- `tmux-read <name> [--lines N]` — read pane content
- `tmux-status <name>` — structured state: host, cwd, process, mode (shell/TUI)

**Write (needs approval):**
- `tmux-run <name> <cmd>` — execute and capture (sync, for quick commands)
- `tmux-start <name> <cmd>` — async: fire command, return handle
- `tmux-poll <handle>` — check async status (running/completed/dead)
- `tmux-await <handle>` — block until async completion
- `tmux-send <name> <text>` — send text without capture
- `tmux-signal <name> <key>` — send Ctrl+C, Ctrl+D, Escape, etc.
- `tmux-cancel <handle>` — interrupt async command
- `tmux-secret <name> <op-ref>` — pipe secret to pane without context exposure

**Management:**
- `tmux-claim <name>` — take exclusive ownership
- `tmux-release <name>` — give up ownership
- `tmux-log [--pane <name>] [--last N]` — review audit trail

**All pane-touching commands:**
- Resolve codewords to pane IDs internally
- Refuse to operate on unregistered panes (unless `--force`)
- Auto-include status header in output
- Support `--json` for structured output
- Log to audit trail

### 3. Secret handling layer

Isolated from the main tools for security:
- Retrieves secrets from 1Password (`op read`) or session cache
- Pipes directly to pane via Unix pipes — value never in agent context
- Session cache with TTL (in-memory via background process, or 0600 temp files)
- Auto-detection of password prompts in pane output (configurable patterns)
- Audit log records "[SECRET SENT]", never the value

### 4. Skill definition (SKILL.md)

Rewritten to enforce correct agent behavior through instruction, not hope:

- **Mandatory:** always `tmux-status` before first interaction with a pane
- **Mandatory:** use subagent pattern for multi-step tmux workflows
- **Mandatory:** never send `exit`/`logout`/Ctrl+D unless user explicitly asks
- **Forbidden:** `--human`/`--speed` flags removed from CLI; config-only
- **Forbidden:** guessing timeout values; use async model instead
- **Recommended:** `--json` output for programmatic use
- **Recommended:** `tmux-claim` before extended work in a pane

## Phasing (rough)

**v2.0 — Core fixes (issues 1-5, 8-10, 15):**
Shell integration + wait-for, async model, split tools, structured output,
status headers, typing mode cleanup, permission prompt fixes.

**v2.1 — Safety and multi-session (issues 7, 12, 13, 14):**
Pane registration + codewords, claim/release locking, exit protection,
connection resilience, audit logging.

**v2.2 — Secrets (issue 11):**
Secret handling, op integration, session cache, auto-detection of prompts.

**v3.0 — TUI mode + buddy pane (cross-cutting, issue 16):**
Alternate screen detection, key sequence sending, spatial capture, nvim
remote API integration, buddy pane mode.

**Ongoing — Skill instructions (issue 6):**
SKILL.md evolves with each phase as new capabilities land. Subagent patterns
refined based on real usage.
