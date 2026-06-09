# tb Phase 6 — Pane-type detection, exit codes, and lean output

Date: 2026-06-09
Status: Design / spec

## Problem

Agents over-rely on `tb run` and get confused by pane scrollback. Concrete drivers in the current code:

- `tb run` returns `before` (500 lines) + `after` (500 lines) + `diff` (`output.rs:94-104`). The agent is handed the full pane dump twice; it reads old scrollback as current output.
- No exit code (`status` is hardcoded `"completed"`, `run.rs:24`). The agent greps output to infer success/failure — which drags scrollback in — and injects its own `echo`/marker hacks to recover a boundary.
- Completion is "output unchanged for 50 ms" (`capture.rs:49-70`) — a guess, not a signal.
- SKILL.md teaches `tb run --timeout` under Bash `run_in_background: true` (lines 85, 93-95, 184, 193-195), which returns instantly and fires "completed" at the wrapper's exit, not the command's.

The fixes are mechanical: give the tool a real exit code + completion signal, stop handing the agent scrollback by default, detect what kind of pane it's driving and adapt, and rewrite the skill so the right path is the documented path.

## Scope of changes

### 1. Detect pane type and branch the capture strategy

Before running a command, tb classifies the target pane and adapts. Detection uses tmux pane facts: `pane_current_command`, `alternate_on`, `pane_in_mode` (all empirically confirmed readable on tmux 3.6a).

Pane types:

| Type | Detected by | Exit-code + completion strategy |
|---|---|---|
| `shell` (local) | `pane_current_command` ∈ {zsh,bash,sh,dash,fish, login variants} | **integration hooks** if `tb init` active; **sentinel** (break-glass) otherwise |
| `ssh` / remote | `pane_current_command` ∈ {ssh,mosh,sshd} | **sentinel** (the invisible OSC-over-ssh transport is deferred — see §7) |
| `repl` | `pane_current_command` ∈ {python,node,irb,psql,…} (non-shell interactive) | **none** — `exit_code: null`, diff capture, stabilization = completion |
| `tui` / raw | `alternate_on=1` or `pane_in_mode=1` (vim,htop,less,fzf,copy-mode) | **none** — `exit_code: null`, diff capture, stabilization = completion |

tb does **not** refuse non-shell panes. It degrades: a REPL/TUI/raw pane gets the existing diff-based capture (send keys, wait for content to stabilize, diff before/after) with `exit_code: null`, because there is no shell exit code to wait for and no sentinel/hook that would land.

### 2. Shell integration — exit code + completion via passive hooks

The preferred path for shell panes. A snippet sourced once per shell installs **passive** `preexec`/`precmd` hooks. The command is sent **verbatim** (nothing appended to the command line, nothing in shell history) — the hooks publish the exit code and completion out-of-band. Output remains diff-based; the hooks never touch output.

Transport, chosen at runtime by the hook:

- **Local** (`$TMUX` set and the `tmux` CLI reaches the server): `precmd` runs `tmux set -p @tb_exit "$ec"` and `tmux wait-for -S tb_done_<pane>`. tb blocks on `wait-for` (zero-poll; helper already exists at `tmux.rs:131`), then reads `@tb_exit`.
- **Remote/ssh** — deferred (§7). For now, ssh shells use the sentinel.

This is qualitatively different from the `__tcb_exec` shell integration removed in the 2026-03-23 diff refactor. That was an **active wrapper** (`__tcb_exec seq "cmd"`) that captured **output** to a file and had to be constructed and sent through `send-keys` (quoting-fragile); it was removed because the diff replaced its output capture and the wrapper was brittle. The Phase 6 hooks are passive, send the command untouched, capture **only** exit-code + completion metadata, and leave output to the diff. When integration is absent the command still runs normally (just without an exit code) — it does not error.

### 3. Sentinel — break-glass exit code

Used for shell panes with no integration, and for ssh shells (until §7 lands). tb wraps the command: `<cmd>; printf '\nTB_EXIT:%d:<nonce>\n' "$?"` (fish form using `$status` when `pane_current_command=fish`). The wrapper text is printable ASCII (arrives intact in all shells per the probe data), and the `TB_EXIT` line is normal printf output captured from the pane. tb polls `capture-pane` for the nonce'd line → command done, parse `exit_code`, strip the sentinel line + the echoed command from the returned `diff`.

The sentinel is visible (one line, briefly) and lands in shell history — this is why integration is preferred where available. It is the fallback, not the default.

### 4. `tb init [--zsh|--bash|--fish]`

New subcommand. Prints the integration snippet to stdout for the chosen shell (idiom: `source <(tb init --zsh)`). The snippet sets a per-pane marker so tb can detect integration is active, and installs the `preexec`/`precmd` hooks described in §2.

### 5. Lean command output

`tb run`, `tb start`, `tb poll` (and `await`/`cancel`, which share the shape):

- **Add `exit_code`** (`null` when unknown — non-shell panes, or pane died).
- **Drop `before` and `after` from the default response.** These are the scrollback dumps that confuse the agent.
- Default response is **semantic only**: `diff` + `exit_code` + the existing `pane`/`command`/`elapsed`. No internal mechanism fields (no `@tb_exit`, no capture transport, no sentinel nonce) are exposed to the agent.
- **`--verbose` flag** (global) restores the full `before`/`after` capture and mechanism detail (which transport, sentinel vs integration) for *human* debugging.

### 6. `tb status` — pane ground truth

Surface the detected pane type so the agent can check state before acting (and choose `run` vs `send`/`read`):

- `kind`: `shell` | `ssh` | `repl` | `tui`.
- For `ssh` panes, **best-effort `user@host`** for the session, parsed from the ssh process arguments and/or pane title. Best-effort: may be partial or absent; reliability is an implementation concern, not a guarantee.

### 7. Rewrite SKILL.md

- Overview of **every** command: one line on what it does and the situation it suits.
- **Worked workflow examples** the agent copies (e.g. ssh ops, build monitoring, interactive REPL, sudo-with-vault).
- **Remove** the `run_in_background` / `tb run --timeout`-as-wait guidance. Short command → `tb run` (blocks, returns `diff` + `exit_code`). Long command → `tb start` → notified → `tb await`/`tb poll`.
- **Narrow `tb read`**: "for inspecting live TUI/REPL state only — not for command output; `tb run` returns the output and exit code."
- "Never inject your own `echo`/sentinel markers — `tb run` returns `exit_code`."
- Document `tb init`.

### 8. Raw-tmux Bash hook

New PreToolUse hook in `plugin/hooks/`. Denies a Bash command whose leading token is `tmux` (word-boundary; must not match `tb`), with a message redirecting to the `tb` CLI / the skill. Backstop for agents reaching for raw `tmux list-panes`/`send-keys` and trusting unreliable raw pane titles.

## Deferred — to be implemented later (recorded, not built now)

- **Invisible OSC-over-ssh exit code.** A remote shell can reach the local tmux via OSC sequences in the terminal stream (OSC 7 → `#{pane_current_path}` with remote host; OSC title → `#{pane_title}` — both cross ssh and tmux parses them). This would let an integrated *remote* shell publish its exit code invisibly (e.g. OSC title carrying `seq:exit`, polled from `#{pane_title}`), beating the visible sentinel over ssh. Carries a title-collision concern (prompts that set the title) and needs an end-to-end test through a real ssh hop. Until built, ssh shells use the sentinel.
- **OSC 7 for richer remote host/cwd** beyond the best-effort `user@host` in §6.

## Non-goals

- TUI interaction mode (key-sequence driving of vim/htop), buddy pane, audit logging — later phases.
- Replacing the diff as the output mechanism — it stays; Phase 6 adds exit-code + completion *around* it.

## Verification criteria

1. `tb run <local integrated shell> "false"` → `exit_code: 1`, clean `diff`, no `before`/`after`, command verbatim in history (no sentinel).
2. `tb run <local un-integrated shell> "false"` → `exit_code: 1` via sentinel; sentinel line stripped from `diff`.
3. `tb run <ssh shell> "false"` → `exit_code: 1` via sentinel.
4. `tb run <vim/python pane> "x"` → `exit_code: null`, diff capture; no hang waiting for an exit code.
5. `tb run` default response has no `before`/`after`; `tb run --verbose` does.
6. `tb status <ssh pane>` → `kind: "ssh"` and best-effort `user@host`.
7. `source <(tb init --zsh)` makes a subsequent `tb run` use the integration path (no sentinel line).
8. Raw `tmux send-keys …` from a Bash tool call is denied; `tb …` is unaffected.
9. SKILL.md contains no `run_in_background`/`--timeout` waiting guidance and documents every command + `tb init`.
