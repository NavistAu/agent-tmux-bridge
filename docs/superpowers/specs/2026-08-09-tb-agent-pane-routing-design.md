# tb — Agent-pane detection and routing (tranche D′)

Date: 2026-08-09
Status: Design / spec — approved, not implemented

## Problem

When a Claude Code session drives another Claude Code session running in a tmux pane, tb makes it screen-scrape a TUI: full-screen captures containing borders, a status line, a keybind footer, a spinner, and a re-rendered transcript, repeated on every poll. It is the most expensive thing tb is routinely asked to do, and as of Claude Code 2.1.224 it is unnecessary.

**Cross-session messaging** (`https://code.claude.com/docs/en/cross-session-messaging`) gives one session a direct channel to another on the same machine, over a per-session Unix socket, never through Anthropic servers. `ListAgents` discovers reachable sessions; `SendMessage` delivers plain text into the target's turn. Verified in this session: `ListAgents` lists a peer as

```
skilleval-8-23zrat-f9 [e1cd80]  ·  interactive  ·  tmux main:@23.%175
```

— Claude Code already knows which tmux pane a session occupies.

That channel is strictly better than scraping for this case. It eliminates the screen entirely, it delivers input without `send-keys` (no bracketed-paste or autocomplete mangling), and the reply arrives as a message rather than as pixels to be parsed.

**So tb's job is not to build a channel. It is to stop the caller from scraping a pane that has a better one.**

## What this tranche does not cover

Cross-session messaging reaches only same-machine sessions that bind an inbox socket. It does not reach a session on another machine (cross-machine is reply-only — a session here cannot initiate), inside a container (separate filesystem, so the registry is invisible), or started in bare mode (no socket bound).

An earlier draft proposed an out-of-band hook-and-transcript channel for those cases. **It is cut.** The author confirmed all Claude panes they drive are local interactive sessions. Should that change — Claude running on a homelab host over ssh, or in a container — the case returns and deserves its own spec.

## Verified and unverified facts

**Verified in this session:**

- The session registry lives at `~/.claude/sessions/<pid>.json`, one file per session.
- Its fields are: `pid`, `sessionId`, `cwd`, `startedAt`, `procStart`, `version`, `peerProtocol`, `kind`, `entrypoint`, `name`, `nameSource`, `status`, `updatedAt`, `statusUpdatedAt`.
- `kind` takes values including `interactive` and `bg`. `status` values observed in the wild: `idle`, `shell`, and `null`.
- `name` is the address `SendMessage` uses. It is set by `/rename` or `--name`, otherwise derived from the working directory's folder name.

**Verified (Task 0, 2026-08-09):**

- A tmux pane maps to its session by taking `#{pane_pid}`, building **one** `pid→ppid` table via `ps -Ao pid=,ppid=`, walking transitive descendants of the pane pid in memory, and testing each descendant for `<config_dir>/sessions/<pid>.json`. Tested against a live server with ~40 panes (a mix of Claude panes across seven `claude` versions, `nvim`, `zsh`, `node`). Method: a throwaway `cargo run --example` in `tb-core` (never a raw `tmux` call from Bash — the plugin's own hook was left untouched), using `tb_core::tmux::tmux_cmd` for the one read-only `list-panes` call and the crate's existing `PaneId` plumbing.
  - **Two panes resolved to a session file**, both correctly:
    - Pane `%188` (`3:1.1`, cwd `~/ws/example.proj`) → child pid `24116` → `sessions/24116.json` → `name: "example-proj-9a"`, `cwd` identical, `status: "waiting"`.
    - Pane `%175` (`main:8.1`, cwd `~/ws/PA`) → child pid `99826` → `sessions/99826.json` → `name: "pa-91"`, `cwd` identical, `status: "idle"`.
  - **Corroboration, independent of the walk:** each matched registry file carries its own self-reported `"tmux"` field (`"3:@32.%188"` and `"main:@23.%175"` respectively) — Claude Code's own internal record of which pane it occupies. Both agree exactly with the pane id the walk started from, with zero shared derivation between the two. `procStart` in each file (UTC) also matches `ps -o lstart` for that pid once adjusted for local timezone (e.g. registry `02:22:31` = `ps` `12:22:31 AEST`), and `cwd` matches in both.
  - **~38 other panes correctly resolved to no match**, including plain `zsh` panes with zero descendants (`%98`, `%97`, `%172`) and `nvim`/`node` panes with several descendants. No false positive was observed anywhere in the sample.
  - **Caveat — registry coverage, not walk correctness:** of ~14 concurrently-running `claude` processes on the same server (confirmed via `ps`, e.g. pid `61126` under pane `%182`, pid `21339` under pane `%157`), only the two above had a live registry file at probe time; the other ~12 processes are unambiguously `claude` but currently have no `<pid>.json`. This looks tied to session status (the two hits were `waiting`/`idle`; the misses were mid-turn at probe time) rather than to a flaw in the walk — every pid the walk found was a real, single, unambiguous `claude` process in every case. Practically: a busy agent pane may transiently resolve to no peer and fall back to `Tui`, exactly the degradation the design already specifies for a missing file. This does not need rescuing; it is the intended "never error, just degrade" behaviour, and it means "no peer resolved" undercounts true Claude panes at any given instant rather than ever overcounting them.
  - **Not observed but worth flagging:** pid reuse could in principle make a stale, uncleaned registry file alias to an unrelated new process. Not seen in this sample (no stale files existed at all — misses were simply absent files, not wrong ones), but the design's existing `sessionId`/`name` presence check is the mitigation and should stay a hard requirement in `session.rs`.
  - Building the pid→ppid map with `ps -Ao pid=,ppid=` (no `command` field at all) avoids the multiline-cmdline parsing failure that garbled the earlier design-session attempt.

**Ruled out:**

- Matching a pane to a session by `cwd`. The live registry contains five interactive sessions sharing `~/ws/demo.sh` (`demo-sh-be`, `demo-sh-8f`, `demo-sh-7c`, `demo-sh-73`, `demo-sh-5f`). The mapping is not unique.
- Detecting a Claude pane by `#{pane_current_command}`. Observed live, it reports a version string (`2.1.220`) for such panes, which `normalize_cmd` reduces to `"2"`. See the tranche A spec for the wider consequences.

**Treat the registry as an undocumented implementation detail.** Its path and schema are not part of the public docs. A missing file, absent field, or changed shape must degrade to "no peer resolved, no guard applied" — never to an error.

**Verified (2026-08-09, post-implementation): a registry entry alone is not sufficient.** A `tmux`-field match was found to false-positive — an entry can exist for a session that never bound a `SendMessage` inbox socket, so it is not actually reachable. Empirically verified live, comparing five cases against Claude Code's own `ListAgents`:

| Session | Registry entry | `messagingSocketPath` | Socket on disk | Appears in `ListAgents` |
|---|---|---|---|---|
| `example-proj-9a` | yes | present | exists | **yes** |
| `pa-91` | yes | present | exists | **yes** |
| `demo-sh-8f` | yes | **absent from the JSON** | — | **no** |
| pid 21339 | **no entry** | — | socket exists | **no** |
| pid 61126 | **no entry** | — | socket exists | **no** |

All five pids were live at probe time, including the two that must resolve to no peer — pid liveness is not a signal `ListAgents` uses, and `resolve_peer` must not use it either. The rule that reproduces `ListAgents` exactly across all five cases: a pane is a reachable peer **iff** it has a registry entry, that entry's `messagingSocketPath` is present, and that path exists on disk as a Unix domain socket (`session::is_bound_socket`, a `stat` + `S_IFSOCK` check, not a connect attempt — it doesn't care whether anything is currently listening). Implemented in `session::resolve_in_dir`; see that module's doc comment and tests for the injectable filesystem-check plumbing.

## Scope of changes

### 1. `PaneKind::Agent`

Add a variant to the enum in `pane_kind.rs:6`.

**Precedence becomes:** `agent > tui > ssh > shell > repl > unknown`.

A Claude pane sets `alternate_on`, so it classifies as `Tui` today. `Agent` requires a successfully resolved registry entry — a pane that looks like a TUI but resolves to no session stays `Tui`.

**Cost control:** the registry walk runs only when a pane would otherwise classify as `Tui`, and its result is cached per `(pane_id, pane_pid)` for the lifetime of the tb process. `detect_full` is called on every `run_command` and `start_command`, so an uncached walk on each within one invocation would be a real cost. The cache does not survive the process — see §3.

### 2. Peer resolution

Given a `PaneId`:

1. Read `#{pane_pid}`.
2. Walk its descendant processes. The repo has no process-tree helper today, and this must work on macOS and Linux, the two platforms cross-session messaging supports. Use one `ps -Ao pid=,ppid=` call to build the whole pid→ppid map in a single subprocess, then walk it in memory. This is portable across both platforms, avoids a subprocess per candidate pid, and avoids `/proc`, which does not exist on macOS. Do not shell out per descendant.
3. For each descendant pid, test for `<config_dir>/sessions/<pid>.json`, where `config_dir` is `$CLAUDE_CONFIG_DIR` when set and `~/.claude` otherwise. Do not hardcode the home-relative path.
4. On a hit, parse `name`, `status`, `sessionId`, `kind`.

On any failure — no matching pid, unreadable file, unparseable JSON, missing `name` — resolution returns nothing and the pane classifies as `Tui`.

**Self-reference.** tb is frequently run *from inside* a Claude session, against that same session's pane. Resolution must detect this and report no peer, because a session cannot `SendMessage` itself and the guard would otherwise trap an agent reading its own screen. Detect it by resolving tb's own ancestry to a session the same way, and comparing `sessionId`. A pane that resolves to the calling session classifies `Tui`, not `Agent`.

**`kind: bg`.** A background session resolved through a pane pid is still reachable by `SendMessage` and is treated exactly like an interactive one. The field is parsed for reporting, not for gating.

### 3. New response fields

At level 0 (see tranche A), on `status`, inside the guard error, and on any command that proceeded on an agent pane because `--force` was passed:

- `peer` — the session `name`; the address `SendMessage` takes.
- `peer_status` — the registry `status` passed through as an **open string**, not a closed enum. `idle` and `shell` are the values observed, but the registry is undocumented and may add more; an unrecognised value is reported as-is and never invalidates the peer. The field is absent when the registry value is null.

Including `peer` on forced responses is deliberate: a caller that overrode the guard should keep being told, in every response, that it is hand-driving an agent pane. Unforced commands on non-agent panes carry neither field.

**One exception: `tb start` in `text` format never carries them.** Its stdout is a bare handle for `HANDLE=$(tb start …)`, and any extra line breaks that capture. See tranche A §3. A forced `start` on an agent pane reports `peer` under `--format json` only.

At level 1 and above: `session_id`, and `peer_cwd` — the session's working directory. It is named `peer_cwd`, not `cwd`, because `status` already reports the **pane's** `cwd` at level 0 and the two are not necessarily the same directory.

`tb list` gains `agent` as a possible `kind` value in its tabular output. Tranche A makes `list` classify into the non-agent kinds from data the existing `list-panes` format string already returns, at no extra subprocess cost. Resolving `agent` is the one kind that costs more, and the cost is bounded:

**The `ps` map is built once per tb invocation, not once per pane.** §2's traversal is a single `ps -Ao pid=,ppid=` call producing the whole pid→ppid table, cached for the process. A `tb list` over fifty panes therefore costs **one** `ps` call plus fifty in-memory walks and at most fifty small file reads — not fifty subprocesses. This is what makes agent resolution affordable in `list` at all, and it qualifies tranche A's "free classification" guarantee rather than contradicting it.

The cache in §1 is **per-process only**, and every `tb` call is a fresh process, so it cannot amortise across commands. It bounds repeated resolution *within* one invocation — chiefly `list`, which resolves many panes, and any single command that classifies the same pane more than once. A persistent on-disk cache is deliberately not specified: the registry is already a cheap local file read, and a stale cache would report a peer for a session that has exited.

### 4. Soft guard

`tb send`, `tb read`, `tb run`, `tb start`, and `tb watch` **refuse** on a pane with a resolved peer unless `--force` is passed. These are the five paths that drive or scrape a pane: `start` is `run`'s async twin and sends keys identically, and `watch` (tranche B) exists to watch a screen, which is precisely what an agent pane should not need.

The error must name the peer and the way out:

```
error: pane 'worker' is Claude session 'skilleval-c0' (idle)
       use SendMessage to reach it, or --force to drive the TUI directly
```

**Not guarded:**

- `tb signal` — sending `C-c` or `Escape` to a stuck agent is legitimate and has no messaging equivalent.
- `tb status` and `tb list` — they are how a caller discovers the peer in the first place.
- `tb mark` / `unmark` / `clear` / `prune` — registration is orthogonal.

`--force` already exists as a global flag (`main.rs:16`), where it means "operate on unregistered panes". Overloading it is acceptable: both meanings are "I know what I'm doing, proceed on this pane". Document both meanings in SKILL.md rather than adding a second flag.

### 5. Skill changes

`plugin/skills/tmux-bridge/SKILL.md` gains:

- A core rule: **a pane with a `peer` is addressed with `SendMessage`, not `send`/`read`/`run`/`start`/`watch`.**
- `agent` added to the documented `kind` values, and to the "pick the command for the pane kind" rule.
- Documentation of `--force` for the genuine cases — driving the target TUI's own menus, or answering a dialog that messaging cannot reach.
- A setup note on **`crossSessionInbound`**. A receiving session in `bypassPermissions` mode **holds** inbound messages for the user's approval by default. Worker panes commonly run in bypass, so unattended driver-to-worker messaging needs `crossSessionInbound: accept` in the worker's settings. This is the failure a user would otherwise hit with no clear cause, and it belongs in the skill rather than being discovered.

## Testing

- **Registry parsing** — unit tests over fixture files: a well-formed entry resolves; one missing `name` resolves to no peer; one with malformed JSON resolves to no peer; one with an **unrecognised `status`** still resolves, reporting that status verbatim. None error.
- **Classification precedence** — a pane with `alternate_on` and a resolved session classifies `Agent`; the same pane with no resolved session classifies `Tui`.
- **Cache** — the registry walk runs once per `(pane_id, pane_pid)` within a process.
- **Guard** — integration tests that `send`, `read`, `run`, `start`, and `watch` each refuse on an agent pane; that `--force` bypasses each; and that `signal`, `status`, and `list` are unaffected.
- **Self-reference** — tb run from inside a Claude session against that session's own pane resolves to no peer and is not guarded.
- **`$CLAUDE_CONFIG_DIR`** — with the variable set to a fixture directory, resolution reads from there and not from `~/.claude`.
- **Degradation** — with the sessions directory absent entirely, every command behaves exactly as it does today.

## Verification criteria

1. **Satisfied 2026-08-09 (Task 0).** The pane-to-session mapping is demonstrated working before any other work in this tranche proceeds — see "Verified (Task 0, 2026-08-09)" above for the evidence chain. Tranche work proceeds to Task 1. If it cannot be made reliable, **the tranche is abandoned, not degraded** — `PaneKind::Agent` is never emitted and tb behaves exactly as it does today. Without a resolved `peer` there is nothing to route a caller to, so a bare `kind: agent` would cost a process walk per pane to deliver no actionable information. This supersedes any earlier framing of a partial fallback.
2. `tb status <claude pane>` reports `kind: agent`, the correct `peer` name, and a `peer_status`.
3. `tb list` shows `agent` as the kind for that pane and `tui` for a `vim` pane.
4. `tb send <claude pane> "x"` fails with an error naming the peer; `tb send --force` succeeds.
5. `tb read`, `tb run`, `tb start`, and `tb watch` behave the same way.
6. `tb signal <claude pane> C-c` succeeds without `--force`.
7. A TUI pane that is not a Claude session (`vim`, `k9s`) is unaffected by every part of this tranche.
8. With the registry directory removed, tb behaves identically to the pre-tranche build.
9. SKILL.md documents the `SendMessage` rule, the `agent` kind, `--force`, and the `crossSessionInbound: accept` requirement.

## Non-goals

- **Proxying messages.** tb does not wrap `SendMessage` in a `tb ask` verb. The caller has the tool already; duplicating it inside tb would add a second, worse path to the same socket.
- **Reaching sessions cross-machine, in containers, or in bare mode.** Cut, per the section above.
- **Reading the target's transcript.** Unnecessary once the reply arrives as a message.
- **Any change to how non-agent panes are captured.** That is tranches A and B.
