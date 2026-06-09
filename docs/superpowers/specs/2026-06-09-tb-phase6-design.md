# tb Phase 6 — Pane-type detection, exit codes, and lean output

Date: 2026-06-09
Status: Design / spec (rev 2 — incorporates async/nonce/shell-hook review)

## Problem

Agents over-rely on `tb run` and get confused by pane scrollback. Concrete drivers in the current code:

- `tb run` returns `before` (500 lines) + `after` (500 lines) + `diff` (`output.rs:93`). The agent is handed the full pane dump twice; it reads old scrollback as current output.
- No exit code (`status` is hardcoded `"completed"`, `run.rs:24`). The agent greps output to infer success/failure — which drags scrollback in — and injects its own `echo`/marker hacks to recover a boundary.
- Completion is "output unchanged for 50 ms" (`capture.rs:49-70`) — a guess, not a signal.
- SKILL.md teaches `tb run --timeout` under Bash `run_in_background: true` (`SKILL.md:80` ff.), which returns instantly and fires "completed" at the wrapper's exit, not the command's.

The fixes are mechanical: give the tool a real exit code + completion signal, stop handing the agent scrollback by default, detect what kind of pane it's driving and adapt, and rewrite the skill so the right path is the documented path.

## Scope of changes

### 1. Detect pane type and branch the capture strategy

Before running a command, tb classifies the target pane and adapts. Detection reads tmux pane facts in one `display-message`: `pane_current_command`, `alternate_on`, `pane_in_mode` (all confirmed readable on tmux 3.6a).

**Classification precedence (first match wins):**

1. **`tui`** — `alternate_on == 1` OR `pane_in_mode == 1` (vim, htop, less, fzf, tmux copy-mode). Takes precedence over everything: an ssh session that has launched a full-screen app is a TUI for our purposes.
2. **`ssh`** — normalized `pane_current_command` ∈ {ssh, mosh, mosh-client, sshd, autossh}.
3. **`shell`** — normalized command ∈ {zsh, bash, sh, dash, fish, ksh} (and login-dash variants like `-zsh`).
4. **`repl`** — normalized command ∈ a known interactive set {python, node, irb, psql, ipython, ghci, …}.
5. **`unknown`** — anything else (e.g. `sudo`, `script`, a busy foreground process, an unrecognized binary).

**Normalization:** strip a leading `-` (login shells) and trailing version suffix (`python3.12` → `python3` → matched as `python`). Match on the normalized stem.

**Per-type exit-code + completion strategy:**

| Type | Strategy |
|---|---|
| `shell` (local) | **integration** (nonce-keyed pane options, §2) if `tb init` active; **sentinel** (§3) otherwise |
| `ssh` | **sentinel** (§3); invisible OSC-over-ssh transport is deferred (§7) |
| `repl`, `tui`, `unknown` | **none** — `exit_code: null`, existing diff-based capture (send, stabilize, diff), stabilization = completion |

tb does **not** refuse any pane. Non-shell/unknown panes degrade to diff capture with `exit_code: null` — there is no shell exit code to wait for and no sentinel/hook that would land, so the honest result is the diff plus a null exit code. `unknown` is surfaced as such in `tb status` (§6) so the agent knows the classification was inconclusive.

### 2. Shell integration — nonce-keyed exit code + completion

The preferred path for local shell panes. A snippet sourced once per shell (`tb init`, §4) installs **passive** `preexec`/`precmd` hooks. The command is sent **verbatim** — nothing appended to the command line, nothing in shell history. Output stays diff-based; the hooks only publish exit-code + completion as out-of-band, **nonce-keyed** tmux pane options.

**Why nonce-keyed, not a single option + edge-triggered wait-for:** a bare `tmux wait-for -S` signal can be missed if the command finishes before `tb await`/`tb poll` starts listening (the common case for `tb start`). A single `@tb_exit` is also clobbered by any later manual command in the pane. So completion truth is a **persisted, per-command** option keyed by nonce; `wait-for` is used only as a low-latency wake hint, always backed by reading the option.

**Protocol:**

1. tb generates a `nonce` (reuse `generate_seq_id()`), captures the before-snapshot, sets pane option `@tb_pending = <nonce>`, then sends the command verbatim + Enter.
2. **preexec** hook (command accepted, about to run): reads `@tb_pending` into a shell-local `_tb_nonce` (so a later command's nonce can't overwrite this command's), then clears `@tb_pending`.
3. **precmd** hook (command finished, prompt about to draw): captures `$?`/`$status` on its first line; if `_tb_nonce` is set, publishes `@tb_exit_<nonce> = <ec>` and `@tb_done_<nonce> = 1`, signals `wait-for -S tb_done_<pane>_<nonce>`, then clears `_tb_nonce`.
4. tb (blocking `run`, or `await`) checks `@tb_done_<nonce>` first (already complete?); if not, blocks on `wait-for` with timeout and re-reads the option on wake. On completion it reads `@tb_exit_<nonce>`, then **unsets** `@tb_exit_<nonce>`/`@tb_done_<nonce>` to prevent option accumulation.
5. For `tb start`, the nonce is persisted in the handle (§2a); `tb poll` reads `@tb_done_<nonce>` (no stabilization, no missed edge), `tb await` does the wait-for/poll.

This is qualitatively different from the `__tcb_exec` integration removed on 2026-03-23. That was an **active wrapper** (`__tcb_exec seq "cmd"`) that captured **output** to a file and had to be constructed and sent through `send-keys` (quoting-fragile); it was removed because the diff replaced its output capture. Phase 6 hooks are passive, send the command untouched, capture **only** exit/completion metadata, and leave output to the diff. When integration is absent the command still runs normally (no error) — tb just falls back to the sentinel.

#### 2a. Async handle state

Current handles persist only `before_snapshot`, `diff`, and stabilization bookkeeping (`handle.rs:18`). That forces `start`/`poll`/`await` onto stabilization while `run` gets a real signal. Phase 6 adds persisted fields so async uses the same signal as `run`:

- `pane_kind` (shell/ssh/repl/tui/unknown)
- `capture_strategy` (`integration` | `sentinel` | `diff`)
- `nonce` (for integration and sentinel strategies)
- `wait_channel` (derived: `tb_done_<pane>_<nonce>`)
- `exit_code` (`Option<i32>`, populated on completion)

`poll`/`await`/`cancel` branch on `capture_strategy`: integration → read `@tb_done_<nonce>`/`@tb_exit_<nonce>`; sentinel → scan capture for the nonce'd line; diff → stabilization (unchanged behaviour, `exit_code` stays null).

### 3. Sentinel — break-glass exit code

Used for shell panes with no integration, and for ssh shells (until §7). The wrapper must preserve the command's exit code robustly, so it groups the command and captures `$?` immediately:

- **bash/zsh/sh:** `{ <cmd> ; } ; __tb_rc=$? ; printf '\nTB_EXIT:%d:<nonce>\n' "$__tb_rc"`
- **fish:** `begin; <cmd>; end; set __tb_rc $status; printf '\nTB_EXIT:%d:<nonce>\n' $__tb_rc`

The wrapper text is printable ASCII (arrives intact in all shells per the probe data); the `TB_EXIT` line is normal printf output captured from the pane. tb polls `capture-pane` for a line matching `^TB_EXIT:(\d+):<nonce>$` → done; parse `exit_code`; strip the sentinel line and the echoed command from the returned `diff`.

**Supported command forms:** single-line, foreground commands. **Known limitations, documented and where cheap, detected-and-refused:**

- Trailing `&` (backgrounds the command → printf runs immediately with the wrong rc): **refuse** with a clear error.
- `exec …` (replaces the shell → sentinel never prints): **refuse**.
- Embedded real newlines / heredocs (each newline executes early per probe axiom 1.4): tb sends a single line; multiline input is **not supported** by `run`/sentinel — use `send` for interactive multi-line entry.
- `set -e` active in the pane's shell can abort before the sentinel prints: documented limitation of the sentinel path (the integration path is immune, since `precmd` fires regardless). 

The sentinel is visible (one line, briefly) and lands in shell history — this is why integration is preferred where available.

### 4. `tb init [--zsh|--bash|--fish]`

New subcommand. Prints the integration snippet to stdout (idiom: `source <(tb init --zsh)`). The snippet sets a per-pane marker so tb detects integration is active, and installs the hooks from §2. **Shell-specific behaviour (must preserve existing user hooks/traps):**

- **zsh:** `autoload -Uz add-zsh-hook; add-zsh-hook preexec _tb_preexec; add-zsh-hook precmd _tb_precmd`. `add-zsh-hook` chains, so existing hooks are preserved.
- **bash:** no native preexec/precmd. Use the established `bash-preexec` technique: install via the `DEBUG` trap (preexec) and `PROMPT_COMMAND` (precmd), **chaining** any existing `DEBUG` trap and prepending/appending to `PROMPT_COMMAND` rather than overwriting. Guard against double-install. If a conflicting framework owns the DEBUG trap, degrade gracefully (fall back to sentinel; never break the user's prompt).
- **fish:** `function _tb_preexec --on-event fish_preexec` and `--on-event fish_postexec`; `$status` instead of `$?`. fish events are additive.

All variants: capture the exit status on the very first line of the completion hook (before any other command clobbers it), no-op cleanly when `$TMUX` is unset.

### 5. Lean command output

`tb run`, `tb start`, `tb poll` (and `await`/`cancel`, which share the shape):

- **Add `exit_code`** (`null` when unknown — non-shell/unknown panes, or pane died).
- **Drop `before` and `after` from the default response** — the scrollback dumps that confuse the agent.
- **Keep `status`** (`completed`/`running`/`cancelled`/`pane_dead` — semantic, and asserted by existing tests e.g. `test_run.rs:14`) and **keep `redacted`** (the count from `output.rs:102` — redaction must keep working and stay visible by default).
- Default response = `status`, `command`, `pane`, `diff`, `exit_code`, `redacted`, `elapsed` (+ `pane_current_command` for poll). **No internal mechanism fields** (nonce, `capture_strategy`, wait channel, `@tb_*` options) are exposed to the agent.
- **`--verbose` flag** (global) restores `before`/`after` and the mechanism detail (`capture_strategy`, transport) for *human* debugging.

### 6. `tb status` — pane ground truth

Surface the detected classification so the agent checks state before acting and picks `run` vs `send`/`read`:

- `kind`: `shell` | `ssh` | `repl` | `tui` | `unknown`.
- For `ssh` panes, **best-effort `user@host`**, parsed from the ssh process arguments and/or pane title. Best-effort: may be partial or absent; reliability is an implementation concern, not a guarantee.

### 7. Rewrite SKILL.md

- Overview of **every** command: one line on what it does and the situation it suits.
- **Worked workflow examples** the agent copies (ssh ops, build monitoring, interactive REPL, sudo-with-vault).
- **Remove** the `run_in_background` / `tb run --timeout`-as-wait guidance. Short command → `tb run`. Long command → `tb start` → notified → `tb await`/`tb poll`.
- **Narrow `tb read`**: "for inspecting live TUI/REPL state only — not for command output; `tb run` returns the output and exit code."
- "Never inject your own `echo`/sentinel markers — `tb run` returns `exit_code`."
- Document `tb init`.

### 8. Raw-tmux Bash hook

New PreToolUse hook in `plugin/hooks/`. Denies a Bash command whose leading token is `tmux` (word-boundary; must not match `tb`), with a message redirecting to the `tb` CLI / the skill. Backstop for agents reaching for raw `tmux list-panes`/`send-keys` and trusting unreliable raw pane titles.

## Deferred — to be implemented later (recorded, not built now)

- **Invisible OSC-over-ssh exit code.** A remote shell can reach the local tmux via OSC sequences in the terminal stream (OSC 7 → `#{pane_current_path}` with remote host; OSC title → `#{pane_title}` — both cross ssh and tmux parses them). This would let an integrated *remote* shell publish its exit code invisibly (e.g. OSC title carrying `nonce:exit`, polled from `#{pane_title}`), beating the visible sentinel over ssh. Carries a title-collision concern and needs an end-to-end test through a real ssh hop. Until built, ssh shells use the sentinel.
- **OSC 7 for richer remote host/cwd** beyond the best-effort `user@host` in §6.

## Non-goals

- TUI interaction mode (key-sequence driving of vim/htop), buddy pane, audit logging — later phases.
- Replacing the diff as the output mechanism — it stays; Phase 6 adds exit-code + completion *around* it.

## Verification criteria

1. `tb run <local integrated shell> "false"` → `exit_code: 1`, clean `diff`, no `before`/`after`, `redacted` present, command verbatim in history (no sentinel).
2. `tb run <local un-integrated shell> "false"` → `exit_code: 1` via sentinel; sentinel line stripped from `diff`.
3. `tb run <ssh shell> "false"` → `exit_code: 1` via sentinel.
4. `tb run <vim/python/unknown pane> "x"` → `exit_code: null`, diff capture, no hang.
5. **Async:** `tb start <integrated> "false"` then `tb poll`/`tb await` → `exit_code: 1`.
6. **Missed-edge race:** `tb start "false"` where the command completes *before* `tb await` starts → `await` still returns `exit_code: 1` (proves persisted-option truth, not reliance on the `wait-for` edge).
7. **Hook coexistence:** sourcing `tb init` in bash (with an existing `PROMPT_COMMAND`/`DEBUG` trap), zsh (with existing hooks), and fish preserves the user's prompt config and existing hooks.
8. **Sentinel timeout:** a command that never returns (e.g. `cat` waiting on stdin) hits the timeout cleanly with a clear error, not a false completion.
9. `tb run` default response has no `before`/`after`; `tb run --verbose` does.
10. `tb status <ssh pane>` → `kind: "ssh"` and best-effort `user@host`; an unrecognized foreground process → `kind: "unknown"`.
11. Raw `tmux send-keys …` from a Bash tool call is denied; `tb …` is unaffected.
12. SKILL.md contains no `run_in_background`/`--timeout` waiting guidance and documents every command + `tb init`.
13. **Redaction:** a vault-stored secret in command output is still redacted and counted in `redacted` under the new lean response.
