# tb Phase 6 — Plan 3 of 3: Surface & docs (status, SKILL.md, raw-tmux hook)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the pane classification visible to the agent (`tb status` reports `kind` + best-effort ssh `user@host`), rewrite SKILL.md into a complete per-command reference with worked workflows (removing the `run_in_background`/`--timeout` trap), and add a PreToolUse hook that blocks raw `tmux` so agents use `tb`.

**Architecture:** `tb status` calls the Plan 1 `pane_kind::detect_full` and adds `kind`/`ssh_target` to the response; `ssh_target` is parsed best-effort from the pane title. SKILL.md is replaced wholesale. The hook is a small shell script registered as a `PreToolUse` `Bash` matcher in `plugin.json`.

**Tech Stack:** Rust 2024 (`tb`, `tb-core`); Markdown; bash hook + `python3` JSON parse (already a plugin dependency); shellspec for the hook test.

**Spec:** `docs/superpowers/specs/2026-06-09-tb-phase6-design.md` (§6 status, §7 SKILL.md, §8 hook).

**Depends on:** Plan 1 (`pane_kind::detect_full`). Independent of Plan 2; can land before or after it.

---

## File structure

| File | Responsibility | Action |
|---|---|---|
| `src/cli/crates/tb-core/src/output.rs` | `kind` + `ssh_target` on `StatusResponse` | Modify |
| `src/cli/crates/tb-core/src/pane.rs` | `parse_ssh_target` helper | Modify |
| `src/cli/crates/tb/src/commands/status.rs` | populate kind + ssh_target | Modify |
| `plugin/skills/tmux-bridge/SKILL.md` | full rewrite | Modify |
| `plugin/hooks/block-raw-tmux.sh` | PreToolUse deny for raw tmux | Create |
| `plugin/.claude-plugin/plugin.json` | register PreToolUse hook | Modify |
| `spec/block_raw_tmux_spec.sh` | shellspec test for the hook | Create |

---

## Task 1: `tb status` reports pane kind + ssh target

**Files:**
- Modify: `src/cli/crates/tb-core/src/output.rs`
- Modify: `src/cli/crates/tb-core/src/pane.rs`
- Modify: `src/cli/crates/tb/src/commands/status.rs`

- [ ] **Step 1: Add a pure `parse_ssh_target` with a failing test**

Add to `pane.rs` (and a test in its `tests` module):

```rust
/// Best-effort parse of `user@host` from a pane title. SSH sessions commonly
/// set the title to "user@host: cwd" or "user@host". Returns None if no
/// `user@host` token is present.
pub fn parse_ssh_target(title: &str) -> Option<String> {
    let t = title.trim();
    let at = t.find('@')?;
    // user = trailing run of [A-Za-z0-9._-] before '@'
    let user_start = t[..at]
        .rfind(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '_' | '-')))
        .map(|i| i + 1)
        .unwrap_or(0);
    let user = &t[user_start..at];
    // host = run of [A-Za-z0-9.-] after '@'
    let after = &t[at + 1..];
    let host_end = after
        .find(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '-')))
        .unwrap_or(after.len());
    let host = &after[..host_end];
    if user.is_empty() || host.is_empty() {
        return None;
    }
    Some(format!("{user}@{host}"))
}
```

Test:

```rust
    #[test]
    fn test_parse_ssh_target() {
        assert_eq!(parse_ssh_target("deploy@web01: ~/app"), Some("deploy@web01".into()));
        assert_eq!(parse_ssh_target("root@203.0.113.10"), Some("root@203.0.113.10".into()));
        assert_eq!(parse_ssh_target("just a title"), None);
        assert_eq!(parse_ssh_target(""), None);
    }
```

- [ ] **Step 2: Run it, expect PASS**

Run: `cargo test -p tb-core parse_ssh_target`
Expected: PASS.

- [ ] **Step 3: Add fields to `StatusResponse`**

In `output.rs`, change `StatusResponse`:

```rust
#[derive(Debug, Serialize)]
pub struct StatusResponse {
    pub pane: PaneInfo,
    pub screen: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssh_target: Option<String>,
    pub vault_running: bool,
    pub secrets_available: Vec<String>,
}
```

- [ ] **Step 4: Populate kind + ssh_target in `status.rs`**

Replace `commands/status.rs`'s response construction. After resolving `(pane_id, info)`:

```rust
    use tb_core::pane_kind::{detect_full, PaneKind};
    let kind = detect_full(&pane_id).map(|(k, _)| k).unwrap_or(PaneKind::Unknown);
    let kind_str = serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_else(|| "unknown".to_string());

    let ssh_target = if kind == PaneKind::Ssh {
        tb_core::tmux::tmux_cmd(&["display-message", "-t", pane_id.as_str(), "-p", "#{pane_title}"])
            .ok()
            .and_then(|title| pane::parse_ssh_target(&title))
    } else {
        None
    };
```

Update the JSON branch:

```rust
        print_json(&StatusResponse {
            pane: info,
            screen: "normal".to_string(),
            kind: kind_str,
            ssh_target,
            vault_running,
            secrets_available,
        });
```

And add to the `plain` branch (after the `cmd:` line):

```rust
        println!("kind: {kind_str}");
        if let Some(ref t) = ssh_target {
            println!("ssh:  {t}");
        }
```

- [ ] **Step 5: Build, expect success**

Run: `cargo build -p tb`
Expected: compiles.

- [ ] **Step 6: Integration test**

Add to `src/cli/crates/tb/tests/integration/test_list.rs` (or `test_run.rs`, wherever status is tested):

```rust
#[test]
fn status_reports_kind_shell() {
    let pane = setup_marked_bash_pane("kind_test");
    let out = run_tb(&["status", "kind_test"]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["kind"], "shell");
    teardown(pane);
}
```

Run: `cargo test -p tb --test integration -- status_reports_kind`
Expected: PASS.

- [ ] **Step 7: Commit**

```bash
git add src/cli/crates/tb-core/src/output.rs src/cli/crates/tb-core/src/pane.rs src/cli/crates/tb/src/commands/status.rs src/cli/crates/tb/tests/integration/
git commit -m "feat(tb): tb status reports pane kind + best-effort ssh user@host"
```

---

## Task 2: Raw-tmux PreToolUse hook

**Files:**
- Create: `plugin/hooks/block-raw-tmux.sh`
- Modify: `plugin/.claude-plugin/plugin.json`
- Create: `spec/block_raw_tmux_spec.sh`

- [ ] **Step 1: Create the hook script**

```bash
#!/bin/bash
# PreToolUse(Bash) hook: deny raw `tmux` invocations and redirect to the tb CLI.
# Raw tmux pane titles/ids are unreliable; tb gives ground truth.
set -euo pipefail

input="$(cat)"
cmd="$(printf '%s' "$input" \
  | python3 -c 'import json,sys; print(json.load(sys.stdin).get("tool_input",{}).get("command",""))' \
  2>/dev/null || true)"

# Match `tmux` as a command token: at start of line/command, or after a
# separator (; | & && ||), followed by whitespace or end. `tb` never matches.
if printf '%s' "$cmd" | grep -qE '(^|[;&|]|&&|\|\|)[[:space:]]*tmux([[:space:]]|$)'; then
  cat <<'JSON'
{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"Don't drive tmux directly — raw pane titles and ids are unreliable. Use the tb CLI (tb list / tb status / tb run / tb send) per the claude-tmux-bridge skill."}}
JSON
  exit 0
fi
exit 0
```

- [ ] **Step 2: Make it executable**

Run: `chmod +x plugin/hooks/block-raw-tmux.sh`

- [ ] **Step 3: Register the hook in `plugin.json`**

Add a `PreToolUse` array to the `hooks` object in `plugin/.claude-plugin/plugin.json` (sibling of the existing `SessionStart`):

```json
    "PreToolUse": [
      {
        "matcher": "Bash",
        "hooks": [
          {
            "type": "command",
            "command": "${CLAUDE_PLUGIN_ROOT}/hooks/block-raw-tmux.sh"
          }
        ]
      }
    ]
```

- [ ] **Step 4: Create the shellspec test**

`spec/block_raw_tmux_spec.sh`:

```sh
Describe 'block-raw-tmux hook'
  hook="plugin/hooks/block-raw-tmux.sh"

  call_hook() { printf '%s' "$1" | "$hook"; }

  It 'denies a raw tmux command'
    json='{"tool_input":{"command":"tmux list-panes"}}'
    When call call_hook "$json"
    The output should include '"permissionDecision":"deny"'
  End

  It 'denies tmux after a separator'
    json='{"tool_input":{"command":"cd /tmp && tmux send-keys foo"}}'
    When call call_hook "$json"
    The output should include 'deny'
  End

  It 'allows a tb command'
    json='{"tool_input":{"command":"tb list"}}'
    When call call_hook "$json"
    The output should equal ''
  End

  It 'allows commands that merely contain tmux as a substring'
    json='{"tool_input":{"command":"echo tmuxfoo"}}'
    When call call_hook "$json"
    The output should equal ''
  End
End
```

- [ ] **Step 5: Run the shellspec test**

Run: `shellspec spec/block_raw_tmux_spec.sh`
Expected: 4 examples pass.

- [ ] **Step 6: Commit**

```bash
git add plugin/hooks/block-raw-tmux.sh plugin/.claude-plugin/plugin.json spec/block_raw_tmux_spec.sh
git commit -m "feat(plugin): PreToolUse hook blocking raw tmux, redirecting to tb"
```

---

## Task 3: Rewrite SKILL.md

**Files:**
- Modify: `plugin/skills/tmux-bridge/SKILL.md`

- [ ] **Step 1: Replace the entire file with the new reference**

Write `plugin/skills/tmux-bridge/SKILL.md` with exactly this content:

````markdown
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

| Command | What it does / when to use |
|---|---|
| `tb list` | All panes with registration status. Use first, to discover panes. |
| `tb status <name>` | Pane state: host, cwd, `kind` (`shell`/`ssh`/`repl`/`tui`/`unknown`), ssh `user@host`. **Run before first interaction** so you know what you're driving. |
| `tb mark <name> --pane <id>` | Register a pane with a codeword. The user chooses which pane. |
| `tb unmark [name]` / `tb clear` / `tb prune` | Unregister one / all / dead panes. |
| `tb run <name> "<cmd>"` | Execute a shell command; blocks; returns `diff` (the output) + `exit_code`. For shell panes only — on a `repl`/`tui`/`unknown` pane `exit_code` is `null` and you get the diff. |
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
````

- [ ] **Step 2: Verify the trap guidance is gone and every command is present**

Run: `grep -n "run_in_background\|--timeout" plugin/skills/tmux-bridge/SKILL.md`
Expected: only the line under "Waiting for commands" that *warns against* it (no guidance recommending it).

Run: `for c in list status mark run start poll await cancel send read signal init vault; do grep -q "tb $c" plugin/skills/tmux-bridge/SKILL.md && echo "ok $c" || echo "MISSING $c"; done`
Expected: every command `ok`.

- [ ] **Step 3: Commit**

```bash
git add plugin/skills/tmux-bridge/SKILL.md
git commit -m "docs(skill): rewrite SKILL.md — per-command reference, workflows, kill the run_in_background trap"
```

---

## Self-review

- **Spec coverage:** §6 status kind + ssh `user@host` → Task 1; §8 raw-tmux hook → Task 2; §7 SKILL.md rewrite (every command, workflows, `tb init`, narrowed `read`, no markers, no `run_in_background`) → Task 3.
- **Types consistent:** `StatusResponse.kind`/`ssh_target`, `parse_ssh_target`, `pane_kind::detect_full` match Plan 1's definitions; hook decision JSON matches the PreToolUse `permissionDecision` schema.
- **No placeholders:** full SKILL.md content, complete hook script, complete shellspec.
- **Dependency note:** Task 1 needs Plan 1's `pane_kind`. Tasks 2–3 are independent of Plans 1–2 and can land any time.
