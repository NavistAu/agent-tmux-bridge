# tb Agent-Pane Routing (Tranche D′) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Teach tb to recognise a tmux pane running a Claude Code session and stop the caller from screen-scraping it, because cross-session messaging is a strictly better channel to that pane.

**Architecture:** tb resolves a pane to a Claude session by walking the pane's process descendants against the on-disk session registry. A resolved session yields a new `PaneKind::Agent` and a `peer` name that is the address `SendMessage` takes. The five pane-driving commands refuse on such a pane unless `--force` is passed.

**Tech Stack:** Rust 2024, no new dependencies — one `ps` subprocess plus `serde_json` over the registry files.

**Spec:** `docs/superpowers/specs/2026-08-09-tb-agent-pane-routing-design.md` — converged against codex over 7 rounds. Read it first.

**Dependency on tranche A:** the `peer` / `peer_status` response fields assume A's verbosity ladder and `OutputCtx`. Build A first. If you must build D′ standalone, the fields still land — they just ride the old response structs.

**Dependency on tranche B:** the guard covers `tb watch`, which B introduces. If B is not built yet, guard the four commands that exist and add `watch` to the same guard when B lands. Task 7 notes both cases.

---

## Task 0's outcome superseded Task 1 — read this before starting

The gate passed, but it found something better than the method it was asked to verify. **The registry entry carries a `tmux` field holding the pane's stable id** — e.g. `"tmux": "main:@23.%175"`. Verified against two live sessions.

That makes the whole process-walk approach unnecessary. Mapping a pane to a session is now: scan `<config_dir>/sessions/*.json`, find the entry whose `tmux` field contains the target `%N`. No `ps`, no descendant traversal, no pid→ppid map, no cycle handling, and no PID-reuse hazard — the id in the file is the stable `%N` itself.

**Task 1 (`proc.rs`) is therefore deleted.** Its work folds into Task 2's `session.rs`. Task 3's self-reference check also simplifies: compare the target pane against `$TMUX_PANE` rather than resolving tb's own ancestry.

The gate also established two limits worth carrying forward:

- **The registry only lists live sessions on versions new enough to support messaging.** At probe time roughly a dozen running `claude` processes had no entry. That is correct behaviour, not a gap — a pane whose session cannot receive `SendMessage` must not be guarded, because there is nothing to route the caller to.
- **The schema drifted** from what the design recorded, gaining `tmux`, `messagingSocketPath`, and `waitingFor`. This is why the spec insists the registry is an undocumented implementation detail and every read must degrade to "no peer" rather than erroring.

## Task 0 was a gate

The whole tranche rests on one unproven assumption: that a tmux pane can be mapped to its Claude session by walking process descendants. That was **not** verified during design. Task 0 proves it before any other work.

**If Task 0 fails, abandon the tranche.** Do not build a partial version. Spec verification criterion 1 is explicit: without a resolved `peer` there is nothing to route a caller to, so emitting a bare `kind: agent` would cost a process walk per pane to deliver nothing actionable. Report the failure and stop.

---

## File Structure

| File | Responsibility |
|---|---|
| `src/cli/crates/tb-core/src/session.rs` | New. Locates the config dir, scans registry entries, matches a pane by its `tmux` field, degrades silently. |
| `src/cli/crates/tb-core/src/pane_kind.rs` | `PaneKind::Agent` variant and its precedence. |
| `src/cli/crates/tb-core/src/output.rs` | `peer` / `peer_status` / `session_id` / `peer_cwd` fields. |
| `src/cli/crates/tb-core/src/error.rs` | New `AgentPaneGuarded` error variant. |
| `src/cli/crates/tb/src/commands/*.rs` | Guard call at the head of the five driving commands. |
| `plugin/skills/tmux-bridge/SKILL.md` | Routing rule, `agent` kind, `--force`, the `crossSessionInbound` setup note. |

Splitting `proc.rs` from `session.rs` keeps the OS-specific process work separate from the registry-schema work, so a change to either does not force re-reading the other.

---

### Task 0: GATE — prove pane-to-session mapping

**Files:**
- Create: `src/cli/crates/tb-core/src/proc.rs` (throwaway binary or test at this stage)

- [ ] **Step 1: Start a Claude session in a tmux pane and register it**

Use an existing pane. Record its `%N` id via `tb list`.

- [ ] **Step 2: Prove the chain by hand**

Get the pane pid, build the pid→ppid map, walk descendants, and find one with a `<config_dir>/sessions/<pid>.json`. Confirm the `name` in that file matches what `/list-agents` reports for the same pane.

The design session could not complete this: the ancestry walk was garbled by a multiline process command line, and the plugin's own PreToolUse hook blocks raw `tmux` from the agent. Work around the hook by reading the pane pid through a small Rust test rather than a shell `tmux` call.

- [ ] **Step 3: Record the outcome**

If it holds, note in the spec that criterion 1 is satisfied and continue to Task 1.

If it does not hold, **stop**. Add a section to the spec recording what failed and why, commit that, and report. Do not proceed.

- [ ] **Step 4: Commit the finding either way**

```bash
git add docs/superpowers/specs/2026-08-09-tb-agent-pane-routing-design.md
git commit -m "docs(spec): record pane-to-session mapping verification result"
```

---

### Task 1: Process-tree helper

**Files:**
- Create: `src/cli/crates/tb-core/src/proc.rs`
- Modify: `src/cli/crates/tb-core/src/lib.rs`

**Interface:**

```rust
pub fn pid_map() -> Result<&'static HashMap<u32, u32>>;
pub fn descendants(root: u32) -> Result<Vec<u32>>;
```

Behaviours, from spec §2:
- **One** `ps -Ao pid=,ppid=` subprocess builds the whole child→parent table, cached for the process lifetime via `LazyLock`. This is what makes a fifty-pane `tb list` cost one `ps` call rather than fifty.
- Portable across macOS and Linux, the two platforms cross-session messaging supports. Do **not** use `/proc` — it does not exist on macOS. Do **not** shell out per candidate pid.
- `descendants` returns the transitive closure below `root`, excluding `root`. It must terminate on a cyclic or self-parenting table rather than looping.

- [ ] **Step 1: Write the failing tests**

In `proc.rs` tests, against a hand-built fixture map so no real processes are involved:
- `descendants_finds_transitive_children` — a three-level tree returns both levels below root.
- `descendants_excludes_root`.
- `descendants_terminates_on_cycle` — a map where a pid is its own ancestor returns rather than hanging.
- `pid_map_parses_ps_output` — a fixture string of `ps` output parses to the expected map, including lines with leading whitespace.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb-core descendants_`
Expected: FAIL — module not found.

- [ ] **Step 3: Implement**

Split parsing from traversal so the parser is testable without running `ps`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb-core --lib proc`
Expected: PASS, 4 tests.

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/proc.rs src/cli/crates/tb-core/src/lib.rs
git commit -m "feat(tb-core): add cached process-tree helper"
```

---

### Task 2: Session registry reader

**Files:**
- Create: `src/cli/crates/tb-core/src/session.rs`
- Modify: `src/cli/crates/tb-core/src/lib.rs`

**Interface:**

```rust
pub struct Session { pub name: String, pub status: Option<String>, pub session_id: String, pub kind: String, pub cwd: String }
pub fn config_dir() -> PathBuf;
pub fn load(pid: u32) -> Option<Session>;
```

Behaviours, from spec §2 and the "verified facts" section:
- `config_dir` is `$CLAUDE_CONFIG_DIR` when set, `~/.claude` otherwise. **Never hardcode the home-relative path.**
- `load` reads `<config_dir>/sessions/<pid>.json`. Verified fields: `pid`, `sessionId`, `cwd`, `startedAt`, `procStart`, `version`, `peerProtocol`, `kind`, `entrypoint`, `name`, `nameSource`, `status`, `updatedAt`, `statusUpdatedAt`.
- **Treat the registry as an undocumented implementation detail.** Missing file, unreadable file, malformed JSON, or a missing `name` all return `None`. Never error, never panic.
- `status` is an **open string passthrough**, not a closed enum. `idle` and `shell` are observed; an unrecognised value is reported verbatim and must **not** invalidate the session. A null status yields `None` for that field only.
- `kind: bg` is loaded and reported like `interactive`. It is parsed for reporting, not for gating.

- [ ] **Step 1: Write the failing tests**

In `session.rs` tests, over fixture files in a temp dir with `$CLAUDE_CONFIG_DIR` pointed at it:
- `load_reads_well_formed_entry`.
- `load_returns_none_on_missing_name`.
- `load_returns_none_on_malformed_json`.
- `load_returns_none_on_missing_file`.
- `unknown_status_still_resolves` — a session whose `status` is `"something-new"` loads, with that string reported verbatim.
- `null_status_resolves_with_none_status`.
- `config_dir_honours_env_var`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb-core --lib session`
Expected: FAIL — module not found.

- [ ] **Step 3: Implement**

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb-core --lib session`
Expected: PASS, 7 tests.

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/session.rs src/cli/crates/tb-core/src/lib.rs
git commit -m "feat(tb-core): read Claude session registry with graceful degradation"
```

---

### Task 3: Peer resolution with self-reference detection

**Files:**
- Modify: `src/cli/crates/tb-core/src/session.rs`

**Interface:**

```rust
pub fn resolve_peer(pane: &PaneId) -> Option<Session>;
```

Behaviours, from spec §2:
1. Read `#{pane_pid}` for the pane.
2. Walk descendants via `proc::descendants`.
3. First descendant with a loadable registry entry wins.
4. Cache the result per `(pane_id, pane_pid)` for the process lifetime.

**Self-reference is the subtle case.** tb is frequently run *from inside* a Claude session against that same session's pane. A session cannot `SendMessage` itself, so the guard would trap an agent reading its own screen. Resolve tb's own ancestry to a session the same way and compare `sessionId`; a pane resolving to the calling session returns `None` and therefore classifies `Tui`, not `Agent`.

- [ ] **Step 1: Write the failing tests**

- `resolve_peer_returns_none_when_no_descendant_matches`.
- `resolve_peer_returns_none_for_calling_session` — with tb's own session id stubbed to match the pane's, resolution yields `None`.
- `resolve_peer_caches_per_pane_pid` — a counter proves the walk runs once for two calls with the same pane.

Structure `resolve_peer` so the session-id comparison is injectable, otherwise the self-reference test cannot run.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb-core resolve_peer`
Expected: FAIL

- [ ] **Step 3: Implement**

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb-core resolve_peer`
Expected: PASS, 3 tests.

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/session.rs
git commit -m "feat(tb-core): resolve pane to peer session, excluding self"
```

---

### Task 4: `PaneKind::Agent`

**Files:**
- Modify: `src/cli/crates/tb-core/src/pane_kind.rs:6-54`

From spec §1:
- Add the `Agent` variant.
- Precedence becomes `agent > tui > ssh > shell > repl > unknown`.
- A Claude pane sets `alternate_on`, so it classifies `Tui` today. `Agent` requires a **successfully resolved** session; a TUI-looking pane that resolves to nothing stays `Tui`.
- **Cost control:** run resolution only when the pane would otherwise classify `Tui`.

Note for the implementer: `classify` is currently pure over `(cmd, alternate_on, pane_in_mode)` and has unit tests that depend on that purity. Keep `classify` pure and add the agent step in `detect_full`, which already does the tmux query. Do not push I/O into `classify`.

- [ ] **Step 1: Write the failing tests**

In `pane_kind.rs` tests:
- `agent_requires_resolved_session` — a `detect_full`-level test where resolution yields a session gives `Agent`; the same inputs with no session give `Tui`.
- `classify_stays_pure` — the existing `classify` tests still pass unchanged.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb-core agent_requires`
Expected: FAIL — no `Agent` variant.

- [ ] **Step 3: Implement**

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb-core pane_kind`
Expected: PASS, existing tests included.

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/pane_kind.rs
git commit -m "feat(tb-core): add PaneKind::Agent above Tui in precedence"
```

---

### Task 5: `peer` response fields

**Files:**
- Modify: `src/cli/crates/tb-core/src/output.rs`
- Modify: `src/cli/crates/tb/src/commands/status.rs`, `list.rs`

From spec §3:
- Level 0 on `status`, inside the guard error, and on **any command that proceeded because `--force` was passed**: `peer`, `peer_status`.
- Level 1+: `session_id`, `peer_cwd`. Named `peer_cwd`, not `cwd`, because `status` already reports the **pane's** `cwd` at level 0 and the two need not match.
- Unforced commands on non-agent panes carry neither field.
- `tb list` gains `agent` as a `kind` value.

**One exception:** `tb start` in text format never carries them. Its stdout is a bare handle for `HANDLE=$(tb start …)` and any extra line breaks that capture. A forced `start` reports `peer` under `--format json` only. This is tranche A §3's absolute rule and it outranks this one.

- [ ] **Step 1: Write the failing tests**

- `status_on_agent_pane_reports_peer_and_status`.
- `status_level1_reports_peer_cwd_distinct_from_pane_cwd`.
- `list_shows_agent_kind`.
- `forced_send_includes_peer`.
- `forced_start_text_is_still_bare_handle` — the exception holds.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb --test integration peer`
Expected: FAIL

- [ ] **Step 3: Implement**

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb --test integration peer`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/output.rs src/cli/crates/tb/src/commands/
git commit -m "feat(tb): report peer and peer_status for agent panes"
```

---

### Task 6: The soft guard

**Files:**
- Modify: `src/cli/crates/tb-core/src/error.rs`
- Modify: `src/cli/crates/tb/src/commands/send.rs`, `read.rs`, `run.rs`, `start.rs`, and `watch.rs` when tranche B exists

From spec §4, the guarded set is `send`, `read`, `run`, `start`, `watch` — the five paths that drive or scrape a pane. `start` is `run`'s async twin and sends keys identically; `watch` exists to watch a screen, which is exactly what an agent pane should not need.

**Not guarded, and each for a stated reason:**
- `signal` — sending `C-c` to a stuck agent is legitimate and has no messaging equivalent.
- `status`, `list` — they are how a caller discovers the peer.
- `mark` / `unmark` / `clear` / `prune` — registration is orthogonal.

The error must name the peer and the way out. Exact shape:

```
error: pane 'worker' is Claude session 'skilleval-c0' (idle)
       use SendMessage to reach it, or --force to drive the TUI directly
```

`--force` already exists as a global flag (`main.rs:16`) meaning "operate on unregistered panes". Overloading it is deliberate — both readings are "I know what I'm doing, proceed on this pane".

- [ ] **Step 1: Write the failing tests**

In `tests/integration/test_registration_gate.rs` (it already covers `--force` semantics):
- `guard_refuses_send_read_run_start_on_agent_pane` — parameterised over the commands that exist.
- `guard_error_names_peer_and_suggests_sendmessage` — assert both the peer name and the word `SendMessage` appear.
- `force_bypasses_guard_for_each_command`.
- `signal_is_not_guarded`.
- `status_and_list_are_not_guarded`.
- `non_agent_tui_pane_is_unaffected` — a `vim` pane behaves exactly as before.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb --test integration guard_`
Expected: FAIL

- [ ] **Step 3: Implement**

Add the error variant, then one guard helper called at the head of each guarded command. One helper, five call sites — do not duplicate the check.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb --test integration guard_ force_ signal_`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/error.rs src/cli/crates/tb/src/commands/
git commit -m "feat(tb): guard pane-driving commands on agent panes behind --force"
```

---

### Task 7: Degradation and portability tests

**Files:**
- Modify: `src/cli/crates/tb-core/src/session.rs` tests
- Modify: `src/cli/crates/tb/tests/integration/`

The tranche must be invisible when the registry is absent. This is what makes it safe to ship.

- [ ] **Step 1: Write the tests**

- `no_registry_dir_behaves_exactly_as_before` — with `$CLAUDE_CONFIG_DIR` pointed at an empty dir, every command behaves identically to the pre-tranche build.
- `config_dir_env_var_is_honoured` — resolution reads the fixture dir, not `~/.claude`.
- `self_reference_pane_is_not_guarded` — tb run from inside a session against its own pane is not trapped.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb-core --lib session::tests`
Expected: FAIL for any not yet covered.

- [ ] **Step 3: Fix whatever the degradation tests expose**

- [ ] **Step 4: Run the full suite**

Run: `cd src/cli && cargo test`
Expected: all pass.

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/
git commit -m "test(tb): cover registry-absent degradation and self-reference"
```

---

### Task 8: SKILL.md

**Files:**
- Modify: `plugin/skills/tmux-bridge/SKILL.md`

From spec §5, four additions:

- **The core routing rule:** a pane with a `peer` is addressed with `SendMessage`, not `send`/`read`/`run`/`start`/`watch`.
- `agent` added to the documented `kind` values and to the "pick the command for the pane kind" rule.
- `--force` documented for the genuine cases — driving the target TUI's own menus, or answering a dialog messaging cannot reach.
- **The `crossSessionInbound` setup note.** A receiving session in `bypassPermissions` mode **holds** inbound messages for the user's approval by default. Worker panes commonly run in bypass, so unattended driver-to-worker messaging needs `crossSessionInbound: accept` in the worker's settings. This is the failure a user hits with no obvious cause, so it belongs in the skill rather than being rediscovered.

- [ ] **Step 1: Make the edits**

- [ ] **Step 2: Verify the skill has no stale guidance**

Run: `grep -n "kind\|--force\|SendMessage" plugin/skills/tmux-bridge/SKILL.md`
Expected: `agent` present in the kind list; the routing rule present; `crossSessionInbound` present.

- [ ] **Step 3: Commit**

```bash
git add plugin/skills/tmux-bridge/SKILL.md
git commit -m "docs(skill): route agent panes to SendMessage, document --force"
```

---

## Verification Criteria

From the spec — the tranche is done when all pass:

1. **Gate.** Pane-to-session mapping demonstrated working. If unreliable, the tranche is abandoned, not degraded.
2. `tb status <claude pane>` reports `kind: agent`, the correct `peer`, and a `peer_status`.
3. `tb list` shows `agent` for that pane and `tui` for a `vim` pane.
4. `tb send <claude pane> "x"` fails naming the peer; `--force` succeeds.
5. `tb read`, `tb run`, `tb start`, and `tb watch` behave the same way.
6. `tb signal <claude pane> C-c` succeeds without `--force`.
7. A non-Claude TUI pane is unaffected by every part of this tranche.
8. With the sessions directory removed, tb behaves identically to the pre-tranche build.
9. SKILL.md documents the `SendMessage` rule, the `agent` kind, `--force`, and `crossSessionInbound: accept`.

## Out of Scope

- **Proxying messages.** tb does not wrap `SendMessage` in a `tb ask` verb. The caller already has the tool; a second path to the same socket would be worse than the first.
- **Sessions cross-machine, in containers, or in bare mode.** Cut during design — all driven Claude panes are local interactive sessions. Cross-machine messaging is reply-only, so tb could not initiate anyway.
- **Reading the target's transcript.** Unnecessary once the reply arrives as a message.
- Any change to how non-agent panes are captured.
