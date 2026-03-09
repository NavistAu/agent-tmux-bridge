# TCB (tmux-claude-bridge) v2 Design

Date: 2026-03-09

## Summary

Redesign of tmux-remote-exec into a proper toolchain: a stateless Rust CLI (`tcb`),
a secret management daemon (`tcb-vault`), and a TPM-compatible tmux plugin
(`tmux-claude-bridge`). The shared workspace philosophy is preserved — Claude works
in the user's existing tmux panes, both sides see everything.

## Component Architecture

```
+-------------------------------------+
|  tmux-claude-bridge (TPM plugin)    |
|  Shell integration, keybindings,    |
|  pane registration, lifecycle hooks |
+------------------+------------------+
                   | sets up
                   v
+------------------+   unix    +------------------+
|  tcb (CLI)       |<-socket-->|  tcb-vault       |
|  Stateless pane  |           |  Secret store,   |
|  operations      |           |  redaction,      |
|                  |           |  pane PID monitor |
+------------------+           +------------------+
                   |
                   v
+--------------------------------------+
|  SKILL.md (Claude Code skill def)    |
|  Agent behavior rules, subagent      |
|  patterns, command reference         |
+--------------------------------------+
```

### tcb (stateless Rust CLI)

Single binary with subcommands. Compiled as a static Rust binary.

**Read-only (safe to auto-approve):**
- `tcb list` — show registered panes, codewords, lock status, capture mode
- `tcb find <pattern>` — search pane content
- `tcb read <name> [--lines N]` — read pane content
- `tcb status <name>` — structured state: host, cwd, process, screen mode, capture mode

**Write (needs approval):**
- `tcb run <name> <cmd>` — execute and capture (sync, wraps start+await)
- `tcb start <name> <cmd>` — async: fire command, return handle
- `tcb poll <handle>` — check async status (running/completed/pane_dead/process_changed)
- `tcb await <handle> [--timeout N]` — block until async completion
- `tcb send <name> <text>` — send text without capture
- `tcb signal <name> <key>` — send Ctrl+C, Ctrl+D, Escape, etc.
- `tcb cancel <handle>` — interrupt async command

**Registration:**
- `tcb mark <name> [--pane <id>]` — register pane with codeword
- `tcb unmark <name>` — remove registration
- `tcb claim <name>` — take exclusive ownership
- `tcb release <name>` — give up ownership

**Vault (delegates to tcb-vault daemon):**
- `tcb vault store <name> --pane <panes> [--ttl T]` — store secret from stdin
- `tcb vault capture <name> --pane <pane> [--prompt "text"] [--ttl T]` — prompt user for credential
- `tcb vault send <name> <pane>` — pipe secret to pane
- `tcb vault list` — show secret names and metadata (never values)
- `tcb vault purge <name>` — delete a secret
- `tcb vault purge --all` — delete all secrets

**Logging:**
- `tcb log [--pane <name>] [--last N]` — review audit trail

**Utility:**
- `tcb shell-init` — output shell integration script (for manual sourcing)

**All pane-targeting commands:**
- Resolve codewords to pane IDs internally
- Refuse unregistered panes (unless `--force`)
- Return JSON by default (`--plain` for raw text)
- Include pane status block in every response
- Log to audit trail
- Run captured output through redaction before returning

### tcb-vault (Rust daemon)

Long-running process that holds secrets in memory and provides redaction services.

**Lifecycle:**
- Starts on first `tcb vault store` or `tcb vault capture`
- Listens on Unix socket: `/tmp/tcb-vault-<uid>.sock` (0600)
- Shuts down when secret store is empty and idle for 60s (configurable)

**Secret storage:**
- `HashMap<String, Secret>` in process memory — never serialized to disk
- Each secret has: value, associated pane codewords, TTL, created timestamp
- Monitors pane PIDs — when all associated panes are dead, purges the secret
- TTL is a hard cap — secret is purged even if panes are alive

**Credential capture flow:**
1. Agent calls `tcb vault capture become-pw --pane infra --prompt "Enter password:"`
2. Vault displays prompt in pane, disables echo
3. User types credential, hits enter
4. Vault captures input, stores in memory, re-enables echo
5. Returns `{"status": "captured", "name": "become-pw"}` — value never exposed
6. Agent uses `tcb vault send become-pw infra` when needed

**Two-tier redaction:**
1. Deterministic: exact-match against all stored secret values. Zero false negatives
   for secrets the system injected. Tags as `[REDACTED:<name>]`.
2. Heuristic: compiled RegexSet from gitleaks.toml rules + entropy-based detection.
   Catches secrets the system didn't inject. Tags as `[REDACTED:detected-secret]`.

When vault isn't running, `tcb` falls back to heuristic-only redaction using
compiled-in rules.

**Audit logging:**
Both `tcb` and `tcb-vault` append to `~/.local/share/tcb/audit.jsonl`:
- Every command sent to a pane (command text, pane, timestamp, session ID)
- Secret sends logged as `{"action": "secret_sent", "name": "...", "pane": "..."}`
- Credential captures logged as `{"action": "secret_captured", "name": "..."}`
- Never the actual secret value
- Log rotation: configurable max size, default 10MB, keeps 3 rotations

### tmux-claude-bridge (TPM plugin)

Standard TPM-installable tmux plugin providing infrastructure.

**Installation:**
```tmux
set -g @plugin 'navistau/claude-tmux-bridge'
# prefix + I to install
```

**Keybindings:**
- `prefix + m` — prompt for codeword, mark current pane
- `prefix + M` — unmark current pane

**Shell integration hooks:**
- `after-new-window` / `after-new-session` — auto-source shell integration
- Detects shell type (bash/zsh/fish) and sources appropriate variant
- Defines `__tcb_exec` function for clean output capture

**Auto-inject for SSH (priority order):**
1. SCP — private, no internet, works in air-gapped networks
2. Public URL — curl from GitHub/CDN, with checksum verification
3. Heredoc paste — last resort, fragile but universal
4. pipe-pane fallback — degraded mode, always works, no cooperation needed

**Status bar widget:**
```tmux
set -g status-right '#{tcb_panes}'
# Shows: [infra:idle] [logs:running] [db:locked]
```

**Plugin options:**
```tmux
set -g @tcb-auto-inject 'on'        # auto-inject shell integration on SSH
set -g @tcb-stale-lock-ttl '30m'    # auto-release stale locks
set -g @tcb-audit-log '~/.local/share/tcb/audit.jsonl'
```

**Sandbox settings:**
Plugin provides `tcb setup` command that patches `~/.claude/settings.json` with
required `allowUnixSockets` entry for the tmux socket path.

## Output Capture

### Shell integration mode (preferred)

1. `tcb run infra "systemctl status nginx"`
2. `tcb` sends: `__tcb_exec 'systemctl status nginx'`
3. Shell function runs command, redirects stdout/stderr to temp file
   (`/tmp/tcb-<pane-id>-<seq>`), captures exit code, signals
   `tmux wait-for -S tcb-<pane-id>-<seq>`
4. `tcb` blocks on `tmux wait-for tcb-<pane-id>-<seq>` — zero polling
5. `tcb` reads temp file, runs through redaction, returns structured output, deletes file

Temp files: 0600 permissions, process-owned, wiped immediately after read.

### pipe-pane fallback mode

1. `tcb` enables `pipe-pane` on target pane, streaming to rolling temp file
2. Sends command via `send-keys`, bracketed by invisible OSC escape sequences
3. Polls temp file for end marker (adaptive: 50ms backoff to 2s cap)
4. Extracts output between markers, runs through redaction, returns output
5. Disables `pipe-pane`, wipes file

Limitations vs shell integration:
- No exit code
- Polling instead of instant wait-for
- Interleaved output if user types simultaneously
- Brief on-disk exposure of raw output

### Mode detection

`tcb` auto-detects which mode is available by checking for `__tcb_exec` in the pane.
Caches result per pane. `tcb status` reports active mode.

## Structured Output

Every pane-targeting command returns JSON by default:

```json
{
  "status": "completed",
  "exit_code": 0,
  "pane": {
    "name": "infra",
    "id": "6:1.4",
    "host": "prod-server",
    "cwd": "/var/log",
    "cmd": "bash",
    "mode": "shell-integration"
  },
  "output": "...",
  "lines": 12,
  "truncated": false,
  "redacted": 0,
  "elapsed": "0.3s"
}
```

- `pane` block always present — agent always knows where it is
- `redacted` — count of redactions applied
- `truncated` — whether output exceeded capture limit
- `mode` — capture mode in use
- `screen` field on `tcb status` reports `normal` vs `alternate` (future TUI support)
- `--plain` flag for human use / debugging

## Pane Registration & Ownership

Panes must be explicitly marked before `tcb` will interact with them.

**Storage:** tmux pane user options — `@tcb_name`, `@tcb_lock`, `@tcb_mode`.
Survive detach/reattach, not tmux server restart.

**Codeword resolution:** every pane-targeting command accepts a codeword. Resolution
scans all panes for matching `@tcb_name`. Raw pane IDs work with `--force`.

**Locking:**
- `tcb claim <name>` — sets `@tcb_lock` to session identifier + timestamp
- `tcb release <name>` — clears lock
- Other invocations refuse locked panes (`--force` override)
- Stale locks auto-released (configurable TTL, default 30 min)

## SKILL.md Agent Behavior Rules

**Mandatory:**
- `tcb status <pane>` before first interaction with any pane
- Agent tool for multi-step tmux workflows (subagent owns interaction, returns summary)
- Never send `exit`, `logout`, or Ctrl+D unless user explicitly asks
- Always use codewords, never raw pane IDs

**Forbidden:**
- No `--human` or `--speed` flags — config-only (typing behavior removed from CLI)
- No guessing timeout values — use async model for anything beyond quick commands

**Defaults:**
- JSON output
- `tcb claim` before extended multi-step work
- `tcb vault send` for password prompts — never type secrets as literal text
- `tcb vault capture` to request credentials from user

**Subagent prompt templates** included for common patterns.

## Phasing

### Phase 1 — Foundation: Rust CLI + basic pane operations

`tcb` binary with: `list`, `read`, `send`, `find`, `status`, `signal`.
Pane registration: `mark`, `unmark`, codeword resolution. JSON output.
Bash wrapper for Claude Code skill integration.

**Verification:** `tcb mark test-pane && tcb read test-pane` returns JSON with pane
status. `tcb send test-pane "echo hello" && tcb read test-pane` shows "hello".
All commands refuse unregistered panes.

### Phase 2 — Shell integration + clean capture

Shell integration script (`__tcb_exec`). `tcb run` using `wait-for` + temp file
capture. `pipe-pane` fallback with OSC markers. Mode auto-detection per pane.

**Verification:** `tcb run test-pane "echo hello"` returns
`{"exit_code": 0, "output": "hello"}` with no visible markers. Kill shell
integration — falls back to pipe-pane and still captures output.

### Phase 3 — Async model

`start`, `poll`, `await`, `cancel`. Handle management. `run` reimplemented as
`start` + `await`.

**Verification:** `tcb start test-pane "sleep 5 && echo done"` returns handle
immediately. `tcb poll <handle>` returns `running`. After 5s, `tcb poll` returns
`completed` with output. `tcb cancel` on running handle sends SIGINT.

### Phase 4 — Secret vault

`tcb-vault` daemon. `store`, `capture`, `send`, `list`, `purge`. Deterministic
redaction. Pane PID monitoring + TTL purge. Credential capture flow with echo
disabled.

**Verification:** `echo "s3cret" | tcb vault store pw --pane test --ttl 1h`.
`tcb vault send pw test` sends value without context exposure.
`tcb run test-pane "echo s3cret"` returns `[REDACTED:pw]`. Kill pane — secret
purged. `tcb vault capture become-pw --pane test --prompt "Password:"` prompts
user, stores value on input, returns without exposing it.

### Phase 5 — Heuristic redaction

Gitleaks rule import (TOML to compiled RegexSet). Entropy-based detection.
Combined redaction pipeline (deterministic first, heuristic second).

**Verification:** `tcb run test-pane "echo AKIAIOSFODNN7EXAMPLE"` redacts the
AWS key even without it being in the vault.

### Phase 6 — tmux plugin (TPM)

Keybinding for pane registration. Shell integration auto-sourcing via hooks.
Status bar widget. Auto-inject sequence (SCP, public URL, heredoc, pipe-pane
fallback). Claim/release locking with stale TTL.

**Verification:** Install via TPM. `prefix + m` prompts for codeword. New panes
auto-have shell integration. SSH to remote host — shell integration injected
via SCP. `tcb list` shows all registered panes with lock and mode status.

### Phase 7 — Audit logging + SKILL.md rewrite

JSONL audit log with rotation. `tcb log` command. SKILL.md rewrite with subagent
templates and behavior rules.

**Verification:** Run several commands, `tcb log --last 10` shows structured
entries. Secret sends show `[SECRET_SENT]`. Skill loads in Claude Code and
agent follows behavior rules.

## Future (not v2)

- TUI mode: alternate screen detection, key sequence sending, spatial capture
- Buddy pane: auto-split when Claude runs inside tmux, route commands through it
- REPL-aware synchronization: prompt detection for Python, debuggers, etc.
- Pane creation/splitting
- Session lifecycle management

## Technology Choices

- **Language:** Rust (static compiled binary)
- **Secret detection rules:** gitleaks.toml (TOML, well-curated) compiled to RegexSet
- **Entropy detection:** inspired by ripsecrets approach
- **Testing:** Rust native tests + integration tests against real tmux
- **Tmux plugin:** TPM-compatible shell scripts + tmux config
- **Shell integration:** bash/zsh/fish variants of `__tcb_exec`
- **IPC:** Unix socket between tcb and tcb-vault
- **Audit format:** JSONL with rotation
- **Secret store:** in-memory HashMap, never serialized
