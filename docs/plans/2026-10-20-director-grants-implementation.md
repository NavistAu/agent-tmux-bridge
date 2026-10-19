# Director-of-fleet grants: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Implement `docs/plans/2026-08-26-director-of-fleet-grants.md`. That means: identify the caller by process ancestry instead of `$TMUX_PANE`, add a human-gated director grant that gives fleet reach over `td`-labelled panes of one tmux session, add a set-only user denylist that beats every grant, and harden the raw-tmux hook so no grant can remove a deny.

**Architecture:** A new `anchor` module walks tb's own process ancestry to the pane whose `#{pane_pid}` it reaches. The existing `scope::anchor()` delegates to it, so every current reader moves over without changing its call site. Fleet reach is a second admit path next to `Scope`, decided inside `pane::list_panes_scoped` (the chokepoint), using the session-keyed server option `@tb_grant_director_<sid>`. The deny is the pane option `@tb_deny`. It is read strictly (any error counts as denied) for every pane that would otherwise be in reach. Removing a deny is a new kind of payload in the existing challenge round trip.

**Tech Stack:** Rust 1.95 (mise), crates `tb-core` / `tb` in `src/cli`. Adds the `libc` 0.2 dependency to `tb-core`; it is already in `Cargo.lock` at 0.2.183 via `nix`. Docker-backed integration suite (`tb-test-integration` image). Hook tests use shellspec.

**Spec references:** "spec §N" means the director spec. "base spec" means `docs/plans/scope-and-grants.md`.

---

## Open issues (not resolved by this plan, need the user)

1. **The M-B binding cannot drop `TMUX_PANE`, and Phase 1 breaks it.** `~/.config/tmux/bindings.conf:108` runs `TMUX_PANE=#{pane_id} tb unmark` with no `--pane`. Spec §2 anchors a binding on `--pane` only, and `tb unmark` has no `--pane` flag. Once Task 4 ships, ancestry ignores `TMUX_PANE`, so M-B fails closed ("no anchor") whether or not the dotfile changes. Possible fixes: add `--pane <id>` to `tb unmark` (a new flag, so it needs the CONTRIBUTING bar), or have M-B call something that already takes `--pane`. Task 6 handles M-b now and leaves M-B waiting on this decision. **Phase 1 should not be released until this is decided.**
2. **Linux sandbox PID namespace.** The ancestry walk uses `/proc/<pid>/stat` on Linux. If Claude Code's Linux sandbox (bubblewrap) unshares the PID namespace, tb cannot see the claude or pane-shell processes, so the walk finds no pane and window scope fails closed for every Linux sandboxed agent. The macOS chain is verified; the Linux sandboxed chain is not. Someone needs to check one real Linux sandboxed session before Phase 1 is released for Linux.
3. **Hook name matching: `@tb_grant` as an exact token or a prefix.** Spec §6 lists `@tb_deny`, `@tb_grant` and `@tb_grant_pending`. Read literally, a raw-tmux grant still covers writing `@tb_grant_scope`, `@tb_grant_raw_tmux` and `@tb_grant_director_<sid>`. That matches "raw-tmux unlocks everything except the deny", but it means a raw-tmux grant can forge a director grant. Task 18 matches the three exact tokens. Matching the prefix `@tb_grant` would also refuse those writes under a grant. Confirm which is intended.
4. **The spec's list of indirect-command tmux subcommands is incomplete.** Spec §6 refuses `source-file`, `run-shell` and `if-shell` under a raw-tmux grant. These also run shell or tmux commands:
   - `display-popup -E <cmd>`, whose process is parented to the **server**, so tb classifies it as a key binding and would trust its `--pane`.
   - `new-window`, `split-window`, `respawn-pane` and `respawn-window` with a command argument.
   - `pipe-pane`, `command-prompt` and `confirm-before`.

   Separately, spec §2's claim that "an agent cannot get the server to run tb for it" holds only for the Bash tool. `tb send` into a designated shell pane can type `tmux run-shell 'tb mark … --pane %D'`. That is the base spec's inherited "governs the Bash tool only" limit, but §2 states it as if it were absolute. Decide whether to extend the hook list (Task 18 implements only the spec's list) and whether to reword §2.
5. **Caller-owned views and the view filename.** Spec §2 says a view owned by another anchor "is treated as absent (full screen returned, caller's own view created)". View files are keyed `<server_pid>-<pane>-<name>.json` with no owner, so creating the caller's view **overwrites** the other owner's file. That resets the other owner's freshness (fail-safe) and drops its `pending_text` before a `submit`. The alternative is adding the owner to the filename, which changes `view::load_all`'s matching. Task 5 implements the overwrite as a **provisional** choice. Confirm or pick the keyed filename.
6. **Which session a linked window's anchor belongs to.** Spec §2 says "the fleet session for a director ceremony is the session containing the requester's anchor". A pane in a window linked into several sessions has more than one. Task 9 provisionally **refuses** the ceremony when the anchor appears in more than one session (fail closed).
7. **Is `tb mode` in the probe family?** Spec §2 excludes `probe` and `vault` from fleet reach. `tb mode` reads the state a probe recorded, but it is a separate command. Task 12 provisionally gives `mode` fleet reach, because it only reads.

---

## File map

| File | Change | Responsibility |
|---|---|---|
| `src/cli/crates/tb-core/Cargo.toml` | modify | add `libc = "0.2"` |
| `src/cli/crates/tb-core/src/ancestry.rs` | **create** | `parent_pid(pid)`: macOS libproc, Linux `/proc`, otherwise `None` |
| `src/cli/crates/tb-core/src/anchor.rs` | **create** | who the caller is: walk ancestry to a pane, a binding, or nothing; cached for the process |
| `src/cli/crates/tb-core/src/scope.rs` | modify | `anchor()` delegates to `anchor::caller()`; `Reach` (scope ∪ fleet); `check` takes `&Reach` |
| `src/cli/crates/tb-core/src/session.rs` | modify | `resolve_peer`'s self-check uses the ancestry anchor |
| `src/cli/crates/tb-core/src/view.rs` | modify | `load` filters by owner anchor |
| `src/cli/crates/tb-core/src/grant.rs` | modify | `Request` payload enum; `Pending` carries it; confirm requires the same anchor; dispatch to fleet and deny |
| `src/cli/crates/tb-core/src/fleet.rs` | **create** | `DirectorGrant` storage in `@tb_grant_director_<sid>`; pure liveness and membership decisions |
| `src/cli/crates/tb-core/src/deny.rs` | **create** | `@tb_deny`: strict read, add, crate-private remove |
| `src/cli/crates/tb-core/src/pane.rs` | modify | inventory gains `pane_pid` / `pane_dead` / every session row; fleet admit; deny rows; `ReachMode`; `check_reach`; `fleet_member` |
| `src/cli/crates/tb-core/src/tmux.rs` | modify | `get_pane_option_strict`, `list_server_option_names` |
| `src/cli/crates/tb-core/src/error.rs` | modify | reword `ScopeNoAnchor`; add `PaneDenied`, `GrantWrongAnchor`, `GrantNoAnchor`, `DirectorGone`, `DirectorAmbiguousSession`, `DenyNotDenied` |
| `src/cli/crates/tb-core/src/output.rs` | modify | `PaneInfo.denied`; `DenyResponse` |
| `src/cli/crates/tb-core/src/lib.rs` | modify | `pub mod ancestry; anchor; fleet; deny;` |
| `src/cli/crates/tb/src/main.rs` | modify | set the binding pane before dispatch; `grant director`, `grant revoke director`; `deny add/remove` |
| `src/cli/crates/tb/src/commands/{grant,deny(new),read,watch,poll,await_cmd,cancel,list,mark,probe,vault}.rs` | modify/create | as per tasks |
| `tests/tmux-assumptions/integration-entrypoint.sh`, `Dockerfile.integration` | modify | run the test script **inside** `PANE_SELF`; `as_pane` and `attach_client` helpers |
| `src/cli/crates/tb/tests/integration/test_anchor.rs`, `test_director.rs`, `test_deny.rs` | **create** | integration coverage |
| `plugin/hooks/block-raw-tmux.sh`, `spec/block_raw_tmux_spec.sh` | modify | refusals that no grant can lift |
| `plugin/skills/tmux-bridge/SKILL.md`, `README.md`, `CHANGELOG.md`, `docs/plans/scope-and-grants.md` | modify | docs |
| `~/.config/tmux/bindings.conf` (user dotfiles repo, separate commit) | modify | drop `TMUX_PANE=` from M-b (M-B waits on open issue 1) |

## Conventions for every task

- Work in `/Users/jhogendorn/ws/claude/plugins/published/tmux-bridge` on `develop`. Do not switch branches or push.
- All cargo commands run from `src/cli`.
- Unit test: `cargo test -p tb-core <module>::tests::<name>`.
- Integration test: `cargo test -p tb --test integration <file_module>::<name>`. These need Docker and the `tb-test-integration` image.
- Rebuild the image after any change under `tests/tmux-assumptions/`: `cd tests/tmux-assumptions && docker build -q -t tb-test-integration -f Dockerfile.integration .`
- Gate before every commit: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test -p tb-core`, plus the task's integration tests. Before each phase's last commit, run the full gate: `cargo test` and `shellspec`.
- `test_run_against_animated_tui_completes` is a known flake (CONTRIBUTING). Re-run it before treating a failure as real.
- Every commit ends with the trailer `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- PaneId invariant (CLAUDE.md): persist and compare `PaneId` (`%N`), never coordinates. The anchor is a `PaneId`. A session id is tmux's `$N` string.
- Refusal messages never name an out-of-reach pane's window or session (base spec, "Refusal messages").
- Dogfood: `cargo build --release` in `src/cli` makes the build live in the dev install. The hook script loads from the plugin cache, so it needs a `plugin.json` version bump and `claude plugin update tmux-bridge@jhogendorn-dev` (workspace CLAUDE.md). That bump is a release step and is not in this plan.

---

## Phase 1: ancestry anchor (lands first, ships alone)

Phase 1 changes no reach rules. It changes *who the caller is*. On its own it hardens window scope, freshness ownership, the challenge pane and the agent-pane self-check against `TMUX_PANE=%x tb …` (spec §2, §8.1).

### Task 1: `ancestry::parent_pid`

**Files:** create `tb-core/src/ancestry.rs`; modify `tb-core/Cargo.toml`, `tb-core/src/lib.rs`.

**Interface:**
```rust
/// Parent pid of `pid`, or None if it cannot be read (gone, denied, unsupported OS).
pub fn parent_pid(pid: u32) -> Option<u32>;
```
- macOS (`#[cfg(target_os = "macos")]`): `libc::proc_pidinfo(pid as c_int, libc::PROC_PIDTBSDINFO, 0, &mut info as *mut _ as *mut c_void, size_of::<libc::proc_bsdinfo>() as c_int)`. The call succeeds only when the return value equals `size_of::<proc_bsdinfo>()`. The answer is `info.pbi_ppid`. (Verified: this works inside Claude Code's macOS sandbox, where `ps` is denied.)
- Linux (`#[cfg(target_os = "linux")]`): read `/proc/<pid>/stat` and parse it with `ppid_from_stat`.
- Any other OS: `None`. tb then fails closed.
- `fn ppid_from_stat(stat: &str) -> Option<u32>` is a pure parser, compiled under `cfg(any(test, target_os = "linux"))`. `comm` may contain spaces and `)`, so split after the **last** `)`. The remaining fields are `state ppid …`, so take the second one.

- [ ] **Step 1: failing tests** in `ancestry::tests`:
  - `parent_of_self_is_getppid`: `parent_pid(std::process::id()) == Some(nix::unistd::getppid().as_raw() as u32)`. This runs on both macOS and Linux.
  - `parent_of_nonexistent_pid_is_none`: `parent_pid(u32::MAX >> 1)` is `None`.
  - `stat_parse_handles_parens_and_spaces_in_comm`: `"123 (a) b) c) S 456 789 …"` gives `Some(456)`.
  - `stat_parse_rejects_garbage`: `""` and `"123 (x"` give `None`.
- [ ] **Step 2:** `cargo test -p tb-core ancestry::` fails with `parent_pid` not found.
- [ ] **Step 3:** implement. Add `libc = "0.2"` to `[dependencies]` and `pub mod ancestry;` to `lib.rs`.
- [ ] **Step 4:** `cargo test -p tb-core ancestry::` passes.
- [ ] **Step 5:** commit `feat(core): read a process's parent pid on macOS and Linux`.

### Task 2: `anchor`: the caller is the pane its ancestry reaches

**Files:** create `tb-core/src/anchor.rs`; modify `lib.rs`.

**Interface:**
```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller { Pane(PaneId), Binding, Detached }

/// Pure walk. Starts AT `start` (tb itself can be a pane's process),
/// then follows `parent`. Stops at the first pid in `pane_pids` -> Pane,
/// or at `server_pid` -> Binding, or at pid <= 1 / unreadable / 64 hops -> Detached.
pub fn classify(start: u32, parent: impl Fn(u32) -> Option<u32>,
                pane_pids: &HashMap<u32, PaneId>, server_pid: u32) -> Caller;

/// Record the pane a key binding named with `--pane`. Call from main before
/// anything reads the anchor. It is consulted ONLY when the walk classifies the
/// caller as `Binding`. Under `Pane`, `--pane` is a target and never an anchor.
pub fn set_binding_pane(pane: PaneId);

/// The caller's anchor pane, computed once per process (OnceLock).
/// Pane(p) -> Some(p); Binding -> the binding pane if set, else None; Detached -> None.
pub fn caller() -> Option<PaneId>;
```
- The snapshot is one tmux call: `tmux list-panes -a -F '#{pid} #{pane_pid} #{pane_id}'`. `#{pid}` is the server pid and is the same on every row. If tmux is unavailable or the output is empty, the caller is `Detached`.
- **Rejected:** honouring `$TMUX_PANE` as a fallback, and honouring it in debug builds only. Either one re-opens the spoof, and a debug-only path means the integration suite would never test the real path (spec §2).
- **Rejected:** `CLAUDE_PID`. It is also an environment variable (spec §8.1).

- [ ] **Step 1: failing tests** in `anchor::tests` (fixture parent maps, no tmux):
  - `walk_finds_pane_through_claude_and_shell`: chain tb 50 → shell 40 → claude 30 → pane shell 20 → server 10, with pane_pids {20: %3}. Expect `Pane(%3)`.
  - `walk_matches_start_pid_itself`: start is a pane pid, so the result is that pane.
  - `walk_reaching_server_first_is_binding`: tb 50 → sh 45 → server 10, with no pane in the chain. Expect `Binding`.
  - `walk_to_init_is_detached`: the chain ends at 1. Expect `Detached`.
  - `walk_with_unreadable_parent_is_detached`.
  - `walk_stops_on_cycle`: the parent map loops 7 → 8 → 7. Expect `Detached` within 64 hops.
  - `env_tmux_pane_is_ignored`: set `TMUX_PANE=%99` under a test env lock, then call `classify` on a chain that reaches `%3`. Expect `Pane(%3)`. This documents that the environment is not an input.
- [ ] **Step 2:** `cargo test -p tb-core anchor::` fails.
- [ ] **Step 3:** implement `classify`, `set_binding_pane`, `caller` and the private snapshot.
- [ ] **Step 4:** `cargo test -p tb-core anchor::` passes.
- [ ] **Step 5:** commit `feat(core): identify the caller's pane by process ancestry`.

### Task 3: integration harness runs tb inside a pane

Today the entrypoint exports `TMUX_PANE=$PANE_SELF_ID` and runs the test script from the container's outer shell. Under ancestry, that shell has no pane, so every test would see nothing. This task changes the harness first. tmux sets `TMUX_PANE` in a pane's processes anyway, so the **current** code still passes. That makes this task safe to land before Task 4.

**Files:** modify `tests/tmux-assumptions/integration-entrypoint.sh`, `tests/tmux-assumptions/Dockerfile.integration` (only if `script` is missing; see below), `src/cli/crates/tb/tests/integration/{test_freshness,test_mark,test_stable_id}.rs`.

**Behaviour:**
- After building the layout, the entrypoint:
  - writes the `PANE*` and `PANE*_ID` exports and the helper functions to `/tmp/tb-env.sh`;
  - runs `tmux respawn-pane -k -t "$PANE_SELF" "bash -c 'trap \"\" HUP; . /tmp/tb-env.sh; bash $TEST_SCRIPT >/tmp/tb-out.ndjson 2>/tmp/tb-err; touch /tmp/tb-done; exec bash'"`;
  - polls for `/tmp/tb-done` (100 ms steps, 600 s cap). It polls rather than using `wait-for` because `test_stable_id` kills the server;
  - cats `/tmp/tb-out.ndjson` to stdout and `/tmp/tb-err` to stderr.

  `respawn-pane -k` keeps `PANE_SELF`'s `%N`. HUP is ignored and the ignore is inherited, so a `kill-server` step does not kill the script. Remove the `export TMUX_PANE=…` line and rewrite the header comment.
- `as_pane <pane-id> <command>` is a helper defined in `/tmp/tb-env.sh`. It runs `<command>` **as a caller anchored in `<pane-id>`**:
  - it types `<command> >/tmp/as_pane.out 2>&1; echo $? >/tmp/as_pane.rc; tmux wait-for -S as_pane` into that pane's shell with `tmux send-keys … Enter`;
  - then it runs `tmux wait-for as_pane` and cats the out file.

  Variables are expanded by the calling script before the keys are sent (pane shells lack the exports). It must not respawn the pane, because respawning changes `#{pane_pid}` (Task 10 relies on a stable pid). It types into the actor pane, so do not use it on a pane whose screen the test asserts on.
- `attach_client` is a helper that attaches a real client so challenge codes can be issued: `env -u TMUX script -qfc 'tmux attach -t test' /dev/null >/dev/null 2>&1 &`, then wait until `tmux list-clients` is non-empty. It is used from Task 7 on. If `script` is missing from the base image, add `bsdutils` in `Dockerfile.integration`'s `apt-get` line.
- Migrate the `TMUX_PANE=` uses:
  - `test_freshness.rs` `marked_by_someone_else` and `another_callers_read_does_not_count_as_yours` use `as_pane $PANE2_ID "/usr/local/bin/tb …"`.
  - `test_mark.rs` `test_unmark_without_name_uses_current_pane` runs the mark and unmark via `as_pane $PANE1_ID` and emits hand-built NDJSON lines (the existing `cmd_index 99x` pattern).
  - In `test_stable_id.rs`, the re-anchor after restart becomes `as_pane "$(tmux display-message -t test:0.0 -p '#{pane_id}')" "/usr/local/bin/tb mark gc-probe --pane test:0.0"`, plus the `start`.

- [ ] **Step 1:** write the new integration test `test_anchor::harness_runs_inside_the_self_pane`. It makes two checks, each emitted as a hand-built NDJSON line:
  - `$TMUX` is non-empty. The entrypoint's outer shell never has `$TMUX`, so on the old harness this fails.
  - bare `tb status` reports `stable_id == $PANE_SELF_ID`.

  Add `mod test_anchor;` to `integration/main.rs`.
- [ ] **Step 2:** rebuild the image and run `cargo test -p tb --test integration test_anchor::`. It fails on the old harness.
- [ ] **Step 3:** implement the entrypoint and helper changes, and migrate the three files.
- [ ] **Step 4:** rebuild the image and run `cargo test -p tb --test integration`. Everything passes on the **current** (pre-ancestry) code.
- [ ] **Step 5:** commit `test(integration): run the suite inside a tmux pane, add as_pane/attach_client helpers`.

### Task 4: every gating anchor reader uses ancestry

**Files:** modify `tb-core/src/{scope,session,error}.rs`, `tb/src/main.rs`, `tb/src/commands/mark.rs`; test `tb/tests/integration/test_anchor.rs`.

**Behaviour:**
- `scope::anchor()` keeps its signature (`Option<String>`) and returns `anchor::caller().map(|p| p.to_string())`. Delete `anchor_from` and its test `empty_and_whitespace_tmux_pane_are_no_anchor`. Callers that switch over without changing their call site: `pane::list_panes_scoped`, `grant::issue_challenge`, `view::advance`, `freshness::mine_for`. Update the `scope.rs` and `view.rs` doc comments that say `$TMUX_PANE`.
- `session::resolve_peer(pane)` checks self against `anchor::caller()` and no longer reads `TMUX_PANE`. Split out `fn resolve_peer_for(pane, me: Option<&PaneId>, dir: &Path)` so the unit tests inject the anchor. Rewrite `resolve_peer_returns_none_for_self_reference` and the `with_env` helper so they no longer touch `TMUX_PANE` (they keep `CLAUDE_CONFIG_DIR`).
- `mark::current_pane_id()` returns `anchor::caller()`. Error strings that say `$TMUX_PANE not set` become `tb is not running under any tmux pane`.
- `main.rs`: before dispatch, for `Commands::Mark { pane: Some(p), .. }`, resolve `p` with `tmux::resolve_to_pane_id` and call `anchor::set_binding_pane`. On a resolution failure, skip it; `mark` then reports the error itself. Do the same for `VaultAction::Capture { pane }`, the other single-pane `--pane`. **Rejected:** a global `--anchor` flag. An agent would set it.
- `TcbError::ScopeNoAnchor` message: `pane '{0}' is unreachable — tb is not running under any tmux pane, so it has no anchor window\n       from a key binding, pass the pane: tb mark … --pane #{pane_id}\n       otherwise ask the user to run: tb grant scope server --for 10m`. Rename the unit test `no_anchor_refusal_names_the_missing_env_var` to `no_anchor_refusal_explains_the_missing_pane_ancestry`. It asserts the message contains `no anchor` and `--pane`, and does not contain `not running inside tmux`.
- `CLAUDE_PID` in `status`'s self-check stays as it is. It is informational and gates nothing.

- [ ] **Step 1: failing integration tests** in `test_anchor.rs`:
  - `spoofed_tmux_pane_does_not_widen_scope`: `TMUX_PANE=$PANE3_ID /usr/local/bin/tb read $PANE3 --force` is refused as outside window scope. Today it succeeds.
  - `spoofed_tmux_pane_does_not_disarm_agent_guard`: with `write_agent_fixture_for_pane1()` set up, `TMUX_PANE=$PANE1_ID tb send $PANE1 hi` (after a read) fails with `AgentPaneGuarded`.
  - `spoofed_tmux_pane_does_not_borrow_another_callers_view`: `as_pane $PANE2_ID "tb mark shared --pane $PANE1; tb read shared"`, then `TMUX_PANE=$PANE2_ID tb run shared 'echo x'` is refused with `have not read pane`.
  - `binding_run_shell_anchors_on_pane_flag`: `tmux run-shell "/usr/local/bin/tb mark viabinding --pane $PANE1_ID >/tmp/o 2>&1; echo \$? >/tmp/rc"` gives rc 0, and `tb list` then shows `viabinding`.
  - `binding_without_pane_flag_fails_closed`: `tmux run-shell "/usr/local/bin/tb read $PANE1 …"` gives rc ≠ 0 and the error contains `no anchor`.
  - `detached_tb_reaches_nothing`: `setsid -f sh -c '/usr/local/bin/tb list --all … >/tmp/o'` returns empty panes. With `-f` it forks and is re-parented away from the pane.
- [ ] **Step 2:** `cargo test -p tb --test integration test_anchor::` fails on the spoof tests and the binding test.
- [ ] **Step 3:** implement.
- [ ] **Step 4:** `cargo test -p tb-core` and `cargo test -p tb --test integration` pass. Run the full gate.
- [ ] **Step 5:** commit `feat(scope)!: anchor scope, views, challenges and the peer self-check on process ancestry`.

### Task 5: views are caller-owned

Spec §2: "`tb read --as <view>` loads only a view whose recorded owner anchor equals the caller's."

**Files:** modify `tb-core/src/view.rs`, `tb/src/commands/{read,watch,send,submit}.rs` (every `view::load` caller; grep `view::load(`).

**Behaviour:** `view::load(pane, name)` returns `None` when the file's `anchor` is not `scope::anchor()` (an unset anchor matches nothing). The caller then gets the full screen, and `advance` writes the caller's own view under the same name. That overwrites the other owner's file: this is the **provisional** behaviour from open issue 5. `load_all` is unchanged; `freshness::mine_for` already filters it.

- [ ] **Step 1: failing tests:**
  - unit `view::tests::load_ignores_a_view_owned_by_another_anchor`: factor the owner filter as the pure `fn owned_by(v: &View, me: Option<&str>) -> bool` and test it with `Some("%1")`/`Some("%2")`/`None`.
  - integration `test_freshness::another_callers_named_view_is_not_your_baseline`: `as_pane $PANE2_ID "tb read $PANE1 --as v1 --force"`, change PANE1's screen, then `tb read $PANE1 --as v1 --force`. Expect `delta` to be the full-screen label, not an incremental delta.
- [ ] **Step 2:** both fail.
- [ ] **Step 3:** implement.
- [ ] **Step 4:** both pass, and the existing `test_read`/`test_watch`/`test_submit` still pass.
- [ ] **Step 5:** commit `fix(view): a named view belongs to the anchor that captured it`.

### Task 6: dotfiles: M-b stops setting `TMUX_PANE`

Run only after Phase 1 is built (`cargo build --release` in `src/cli`) and live. This is the user's dotfiles repo at `~/.config`, committed **separately** from this repo.

- [ ] **Step 1:** in `~/.config/tmux/bindings.conf:106`, drop `TMUX_PANE=#{pane_id} ` from the M-b `run-shell` and keep `--pane #{pane_id}`. Update the comment at lines 94–98: tb now anchors a binding on `--pane` because the server is its parent, so the variable is no longer needed.
- [ ] **Step 2:** leave line 108 (M-B, `tb unmark`) **unchanged** until open issue 1 is decided. Add one comment line saying it still needs a pane argument.
- [ ] **Step 3:** run `tmux source-file ~/.config/tmux/tmux.conf` yourself, or ask the user to. Press M-b on a pane and check the green ⚇ appears and `tb list` shows the mark.
- [ ] **Step 4:** commit in `~/.config`: `tmux: tb anchors M-b on --pane, drop the TMUX_PANE workaround`. Stage only that file; the repo has unrelated untracked directories.

---

## Phase 2: director grant ceremony and storage

### Task 7: the challenge payload becomes a `Request`; confirm must come from the same anchor

**Files:** modify `tb-core/src/grant.rs`, `tb-core/src/error.rs`, `tb/src/commands/grant.rs`, `tb/src/main.rs`.

**Interface:**
```rust
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Request {
    Scope { level: ScopeLevel, limit: Limit },
    RawTmux { limit: Limit },
    Director { session: String /* "$N" */, pid: u32 },
    DenyRemove { pane: PaneId },
}
pub struct Pending { code: String, #[serde(flatten)] request: Request, expires: u64, pane: Option<PaneId> }
pub fn issue_challenge(request: Request) -> Result<Pending>;
pub enum Confirmed { Grant(Grant), Director { session: String }, DenyRemoved(PaneId) }
pub fn confirm(code: &str) -> Result<Confirmed>;
impl Request { pub fn command(&self) -> String }  // what the user would type
```
- The JSON shape of pending scope and raw-tmux challenges is unchanged, so an old `{"kind":"raw-tmux","limit":…}` still parses. `GrantKind` and `Grant`, the live `@tb_grant_scope` and `@tb_grant_raw_tmux` records, are unchanged.
- `issue_challenge` refuses with the new `GrantNoAnchor` when `scope::anchor()` is `None`. Today this case is mis-reported as `GrantNoClient`.
- `confirm` clears the pending challenge first (unchanged), then refuses with `GrantWrongAnchor` unless `pending.pane == anchor::caller()`. A `None` on either side also refuses. This applies to **every** kind, which tightens the existing scope and raw-tmux grants too (spec §2, "The ceremony payload is frozen"). Then it checks expiry and the code, then applies the payload: Scope/RawTmux behave as today; Director → Task 8's `fleet::store`; DenyRemove → Task 17's `deny::remove`. Until those tasks land, the Director and DenyRemove arms return `TcbError::GrantBadLimit("not yet supported")`. Nothing can issue them yet, so this is never reachable from the CLI.
- `chrome_text` must stay inert in tmux formats, strftime expansion and the `#{==:…}` condition in `unset_pane_option_later`. Allowed characters are `[A-Za-z0-9 =()_.-]` only. Render pane `%7` as `pane 7` and session `$3` as `session 3`; never write `%`, `$`, `#`, `,` or `}`.

- [ ] **Step 1: failing tests:**
  - unit `grant::tests::pending_json_is_backward_compatible`: the existing `pending_without_pane_field_still_parses` fixture parses into `Request::RawTmux`.
  - unit `grant::tests::request_round_trips_through_json` for all four variants.
  - unit `grant::tests::chrome_text_is_format_inert`: for every variant, the text contains none of `% $ # , }`.
  - unit `grant::tests::confirm_requires_matching_anchor`: factor the anchor rule as the pure `fn anchor_matches(pending: Option<&PaneId>, me: Option<&PaneId>) -> bool`. Cases: (Some(a), Some(a)) is true; (Some(a), Some(b)), (None, Some(a)) and (Some(a), None) are false.
  - integration `test_director::confirm_from_another_pane_is_refused_and_clears`:
    1. `attach_client`;
    2. `tb grant scope session --uses 1`;
    3. read the code from the test shell with `CODE=$(tmux show -p -t $PANE_SELF_ID -qv @tb_grant | cut -c1-6)`;
    4. `as_pane $PANE2_ID "tb grant --confirm $CODE"` must fail with `GrantWrongAnchor`;
    5. `tb grant --confirm $CODE` from the self pane then fails with `GrantNoPending`.

    Add `mod test_director;`.
  - integration `test_director::confirm_from_the_same_pane_grants`: the same flow confirmed from the self pane gives `status=granted`. This is the first in-container coverage of chrome delivery; update the base spec's "Not verified" section in Task 19.
- [ ] **Step 2:** the tests fail.
- [ ] **Step 3:** implement. `main.rs` builds `Request` instead of `GrantKind` for scope and raw-tmux. `commands::grant::request` takes a `Request`, and `confirm` renders each `Confirmed` arm.
- [ ] **Step 4:** the tests pass, along with the existing `test_scope` grant tests.
- [ ] **Step 5:** commit `feat(grant)!: a challenge carries its full payload and confirms only from the requesting pane`.

### Task 8: `fleet`: director-grant storage and pure liveness

**Files:** create `tb-core/src/fleet.rs`; modify `tb-core/src/tmux.rs`, `lib.rs`, `grant.rs` (Director confirm arm).

**Interface:**
```rust
pub const OPT_PREFIX: &str = "@tb_grant_director_";
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct DirectorGrant { pub director: PaneId, pub pid: u32, pub issued: u64 }

pub fn option_for(session_id: &str) -> Result<String>;          // "$3" -> "@tb_grant_director_3"; rejects anything but `$` + digits
pub fn store(session_id: &str, g: &DirectorGrant) -> Result<()>; // replaces any prior grant: one director per session
pub fn load_all() -> Result<Vec<(String /* "$N" */, DirectorGrant)>>; // unparseable value => unset it and skip (fail closed, mirrors grant::load)
pub fn revoke(session_id: &str) -> Result<()>;
pub fn revoke_all() -> Result<()>;

/// One row per (pane, session) from list-panes -a: linked panes appear once per session.
pub struct PaneRow { pub pane_id: String, pub session_id: String, pub pane_pid: u32, pub dead: bool }
pub struct Liveness { pub live_for_caller: Vec<String>, pub stale: Vec<String> }
/// Pure. A grant is stale if its director is absent from `rows`, is dead,
/// has a different pane_pid, or its session has no rows. `live_for_caller` lists
/// sessions whose live grant names `caller` as director.
pub fn liveness(caller: Option<&PaneId>, grants: &[(String, DirectorGrant)], rows: &[PaneRow]) -> Liveness;
```
- `tmux::list_server_option_names(prefix: &str) -> Result<Vec<String>>` runs `show-options -s` and takes the first whitespace token of each line that starts with `prefix`. Values come from `get_server_option` per name. **Rejected:** parsing values out of `show-options -s`, because tmux quotes values that contain spaces or quotes.
- Wire the Director arm of `grant::confirm`:
  - re-read the inventory rows for the anchor;
  - refuse with the new `DirectorGone` unless the anchor is listed, alive, has `pane_pid == pending.pid`, and is in `pending.session`;
  - then `store(session, DirectorGrant { director: anchor, pid, issued: now })`.
- `grant::revoke_all()` also calls `fleet::revoke_all()` (spec §4). It does **not** touch denies.

- [ ] **Step 1: failing unit tests** in `fleet::tests`:
  - `option_name_uses_numeric_session_id` (`"$3"` → `@tb_grant_director_3`).
  - `option_name_rejects_non_session_ids` (`"3"`, `"$x"`, `"proj"`).
  - `director_grant_json_matches_spec` (keys exactly `director`, `pid`, `issued`).
  - `live_director_is_live_for_itself_only`.
  - `dead_director_is_stale`.
  - `respawned_director_pid_mismatch_is_stale`.
  - `missing_session_is_stale`.
  - `missing_director_pane_is_stale`.
  - `no_caller_has_no_live_fleets`.
  - `parse_option_names_takes_first_token`.
- [ ] **Step 2:** `cargo test -p tb-core fleet::` fails.
- [ ] **Step 3:** implement.
- [ ] **Step 4:** the tests pass.
- [ ] **Step 5:** commit `feat(fleet): session-keyed director grant storage and liveness`.

### Task 9: `tb grant director`, `tb grant revoke director`, status, revoke-all

**Files:** modify `tb/src/main.rs`, `tb/src/commands/grant.rs`, `tb-core/src/error.rs`; test `test_director.rs`.

**Behaviour:**
- `tb grant director` (new `GrantAction::Director`, no limit flags; spec §4 says there is no lifetime cap):
  - finds the anchor's rows in the inventory;
  - refuses with the new `DirectorAmbiguousSession` when the anchor appears in more than one session (provisional, open issue 6);
  - otherwise calls `issue_challenge(Request::Director { session, pid: anchor's pane_pid })`.

  There is no session argument (spec §2). The response follows the existing `awaiting-confirmation` shape, with `grant` = `tb grant director (session $N)`.
- `tb grant revoke director` (new `GrantAction::Revoke { what }`, which accepts only `director`) drops the grant for the session containing the caller's anchor. Revoking only removes reach, so it is not challenged. Naming is settled at build time (spec "vocabulary"); these names follow the spec's proposals.
- `tb grant --status` appends one part per director grant from `fleet::load_all`: `tb grant director (session $N, director %M)`.
- `--revoke-all` reports that director grants were dropped.

- [ ] **Step 1: failing integration tests:**
  - `test_director::director_request_grants_nothing_until_confirmed`: after the request, `tb grant --status` lists no director.
  - `test_director::director_ceremony_records_session_and_pid`:
    1. `attach_client`;
    2. `tb grant director`;
    3. read the code and confirm;
    4. `tmux show -s -qv @tb_grant_director_${SID#\$}` parses to `director == $PANE_SELF_ID` and `pid == #{pane_pid}` of the self pane.
  - `test_director::status_lists_and_revoke_all_clears_director`.
  - `test_director::revoke_director_drops_only_this_session`.
  - `test_director::director_request_without_client_is_refused`: no `attach_client`, so the result is `GrantNoClient`.
- [ ] **Step 2:** the tests fail.
- [ ] **Step 3:** implement.
- [ ] **Step 4:** the tests pass. Run the full gate.
- [ ] **Step 5:** commit `feat(grant): tb grant director ceremony, status and revoke`.

---

## Phase 3: the scope check at every chokepoint

### Task 10: the inventory carries `pane_pid`, `pane_dead` and every session row

**Files:** modify `tb-core/src/pane.rs`, `tb-core/src/scope.rs`.

**Behaviour:**
- The list-panes format gains `#{pane_pid}|#{pane_dead}` **before** `#{pane_title}`, so the title stays last for `splitn`. `FIELD_COUNT` becomes 14.
- `parse_pane_list` still dedups to one `RawPane` per `%N`, so display and window scope are unchanged. Each `RawPane` gains `pane_pid: u32`, `dead: bool` and `session_ids: Vec<String>` (every row's session, in order).
- New `fn fleet_rows(raw: &[RawPane]) -> Vec<fleet::PaneRow>` expands back to one row per (pane, session) (spec §3: "membership uses every (pane, session) row").
- `scope::PaneLocation` gains `session_ids: Vec<String>`.

- [ ] **Step 1: failing unit tests** in `pane::tests`:
  - `parse_pane_list_reads_pid_and_dead`.
  - `parse_pane_list_keeps_every_session_of_a_linked_pane` (two rows for `%5` in `$0` and `$1`; one RawPane with `session_ids == ["$0","$1"]`).
  - `fleet_rows_expand_linked_panes`.
  - Update `test_parse_pane_list_*` and `parse_pane_list_title_containing_pipe_is_preserved` fixtures to 14 fields.
- [ ] **Step 2:** `cargo test -p tb-core pane::` fails.
- [ ] **Step 3:** implement.
- [ ] **Step 4:** the tests pass.
- [ ] **Step 5:** commit `refactor(pane): inventory carries pane pid, dead flag and every session row`.

### Task 11: reach = scope ∪ fleet, decided in `list_panes_scoped`

**Files:** modify `tb-core/src/scope.rs`, `tb-core/src/pane.rs`; test `test_director.rs`.

**Interface:**
```rust
// scope.rs
pub struct Reach { pub scope: Scope, pub fleet: HashSet<String> /* pane ids admitted by a live director grant */ }
impl Reach { pub fn admits(&self, loc: &PaneLocation) -> bool; pub fn refusal(&self, display: &str) -> TcbError /* = scope.refusal */ }
pub fn check(reach: &Reach, pane: &PaneId, locations: &[PaneLocation], display: &str) -> Result<()>;
// pane.rs
pub(crate) fn fleet_admit(caller: Option<&PaneId>, raw: &[RawPane], read_ns: impl Fn(&PaneId) -> Option<String>) -> Result<HashSet<String>>;
pub fn fleet_member(pane: &PaneId) -> Result<bool>;
```
- Order in `list_panes_scoped`:
  1. parse the inventory;
  2. compute `Scope` (unchanged);
  3. `fleet::load_all`, `fleet::liveness(anchor, …)`;
  4. **unset every stale grant** (spec §4, "tb clears the grant when it finds…");
  5. for each raw pane whose `session_ids` intersect `live_for_caller`, read `@tb_ns` **before** filtering (spec §2). It is admitted if the value is non-empty;
  6. `Reach { scope, fleet }`;
  7. filter with `reach.admits`.

  The membership session match uses the pane's real session ids, never the `@tb_ns` string (spec §3).
- `resolve_target`'s `resolve_to_pane_id` fallback and `mark_pane` call `scope::check(&reach, …)`, so the fallback admits fleet panes too.
- The refusal message is unchanged. A non-director asking for a fleet pane gets the ordinary window-scope refusal, which leaks nothing.
- `fleet_member(pane)` is true when the pane is in `reach.fleet`, whether or not it is also in scope. Task 14 uses it.
- `tb list` default namespace filtering is unchanged. Fleet panes show under `--ns <session>`/`--all-ns` (spec §4).

- [ ] **Step 1: failing tests:**
  - unit `scope::tests::reach_admits_scope_or_fleet`, `scope::tests::check_admits_fleet_pane_outside_window`.
  - unit `pane::tests::fleet_admit_requires_live_session_and_ns_label`, using a fake `read_ns` with cases for labelled, unlabelled, other-session and linked-into-fleet-session panes.
  - integration `test_director`, where the setup labels `PANE3` with `tmux set -p -t $PANE3_ID @tb_ns test` and `PANE4` likewise, and the self pane runs the ceremony:
    - `director_reads_labelled_pane_in_other_window`: `tb read $PANE3 --force` succeeds after the grant and is refused before it.
    - `director_does_not_reach_unlabelled_pane_in_session`: `tmux new-window -t test` makes a new unlabelled pane, and it is refused.
    - `director_does_not_reach_other_session_even_if_labelled`: PANE4 is refused.
    - `non_director_gets_no_fleet_reach`: `as_pane $PANE2_ID "tb read $PANE3 --force"` is refused.
    - `respawned_director_loses_fleet_and_grant_is_cleared`: use PANE2 as director through `as_pane`. Then `tmux respawn-pane -k -t $PANE2_ID`, and `as_pane $PANE2_ID "tb read $PANE3 --force"` is refused. `@tb_grant_director_N` is unset afterwards.
    - `killed_session_clears_grant`: the director is in a throwaway session `fleet2` built in the test; `kill-session -t fleet2`; the next `tb list` from the self pane clears the option.
    - `fleet_write_still_needs_freshness`: `tb send` to PANE3 without a prior read is refused with `have not read pane` (spec §0).
    - `force_does_not_widen_fleet`: before the grant, `--force` on PANE3 is still refused.
- [ ] **Step 2:** the tests fail.
- [ ] **Step 3:** implement.
- [ ] **Step 4:** the tests pass.
- [ ] **Step 5:** commit `feat(scope): a live director grant admits its session's td-labelled panes`.

### Task 12: `probe` and `vault` keep today's reach

**Files:** modify `tb-core/src/pane.rs`, `tb/src/commands/{probe,vault}.rs`.

**Interface:** `pub enum ReachMode { WithFleet, WithoutFleet }`. `list_panes_scoped(mode)`. `resolve_target(target, force)` = `WithFleet`, and the new `resolve_target_without_fleet(target, force)` = `WithoutFleet`. `probe.rs` and all three `vault.rs` resolution sites use the latter. `mode` stays on `WithFleet` (provisional, open issue 7).

- [ ] **Step 1: failing integration tests** `test_director::director_cannot_probe_fleet_pane` and `test_director::director_cannot_vault_send_to_fleet_pane`. Both expect the window-scope refusal.
- [ ] **Step 2:** fail.
- [ ] **Step 3:** implement.
- [ ] **Step 4:** pass, and `test_probe` and `test_vault` still pass.
- [ ] **Step 5:** commit `feat(scope): fleet reach does not extend to probe or vault`.

### Task 13: `poll`, `await` and `cancel` re-check reach on the handle's pane

**Files:** modify `tb-core/src/pane.rs`, `tb/src/commands/{poll,await_cmd,cancel}.rs`.

**Interface:** `pub fn check_reach(pane: &PaneId, display: &str) -> Result<()>`. It runs `list_panes_scoped(WithFleet)` and then `scope::check`. From Task 15 it also checks the deny. Each of the three commands calls it right after `Handle::load` and before any capture, using `handle.pane_name` (or the `%N`) as the display name. `await` checks once at entry; it is a single call (spec §2: "at every call").

- [ ] **Step 1: failing integration test** `test_director::handle_stops_working_when_fleet_reach_ends`:
  1. the director (PANE2 via `as_pane`) runs `tb start` on PANE3;
  2. respawn PANE2;
  3. `as_pane $PANE2_ID "tb poll $HANDLE"` is refused.

  Plus `test_async::poll_refuses_handle_for_out_of_scope_pane`: a handle file written for PANE3 by a session-scope grant, which is then revoked, is refused.
- [ ] **Step 2:** fail.
- [ ] **Step 3:** implement.
- [ ] **Step 4:** pass, and `test_async` passes.
- [ ] **Step 5:** commit `feat(scope): poll/await/cancel re-check reach on every call`.

### Task 14: agent-pane guard: director reads are admitted in-fleet

Spec §7: `read`/`watch` on an in-fleet agent pane are admitted for the director without `--force`. `send`/`run`/`start`/`submit` keep refusing. `signal` gets no guard. `status` is already unguarded.

**Files:** modify `tb/src/commands/{read,watch}.rs` only.

**Behaviour:** call `session::guard_agent_pane(target, &pane_id, force || pane::fleet_member(&pane_id).unwrap_or(false))`. The `Forced(session)` outcome keeps reporting `peer`/`peer_status`, as it does for a forced read. A `fleet_member` error counts as "not a member", so the read is refused unless `--force`. **Rejected:** a new parameter on `guard_agent_pane`. The forced path already has exactly the right behaviour.

- [ ] **Step 1: failing integration tests** (add a `write_agent_fixture_for(pane_id_var, pid)` helper next to `write_agent_fixture_for_pane1` in `test_agent_pane.rs`, and make it `pub(crate)`):
  - `test_director::director_reads_in_fleet_agent_pane_without_force`: `peer` is present in the response.
  - `test_director::director_watch_in_fleet_agent_pane_without_force`.
  - `test_director::director_send_to_in_fleet_agent_pane_still_guarded`.
  - `test_director::director_read_of_unlabelled_agent_pane_in_own_window_still_guarded`: a PANE1 fixture with no `@tb_ns`.
- [ ] **Step 2:** fail.
- [ ] **Step 3:** implement.
- [ ] **Step 4:** pass, and `test_agent_pane` still passes.
- [ ] **Step 5:** commit `feat(guard): the director may read and watch its fleet's agent panes`.

---

## Phase 4: denylist

### Task 15: `@tb_deny` beats every grant, at every chokepoint

**Files:** create `tb-core/src/deny.rs`; modify `tb-core/src/{tmux,pane,error,output}.rs`, `lib.rs`, `tb/src/commands/{list,cancel,await_cmd}.rs` (the `PaneInfo` literals).

**Interface:**
```rust
// tmux.rs
pub fn get_pane_option_strict(pane: &PaneId, option: &str) -> Result<Option<String>>; // show-options -p -q -v -t; ANY failure is Err
// deny.rs
pub const OPT_DENY: &str = "@tb_deny";
pub fn is_denied(pane: &PaneId) -> bool;            // Ok(Some(_)) => true; Ok(None) => false; Err(_) => true (fail closed, spec §6)
pub fn add(pane: &PaneId) -> Result<()>;            // set-option -p @tb_deny 1
pub(crate) fn remove(pane: &PaneId) -> Result<()>;  // only grant::confirm calls this
// output.rs PaneInfo
#[serde(default, skip_serializing_if = "std::ops::Not::not")] pub denied: bool,
// pane.rs
pub fn list_panes() -> Result<Vec<PaneInfo>>;              // targeting inventory: denied rows EXCLUDED
pub fn list_panes_for_display() -> Result<Vec<PaneInfo>>;  // tb list only: denied rows INCLUDED, flagged
```
- In `list_panes_scoped`, call `is_denied` for every pane `reach.admits`. A denied pane becomes a display-only row:
  - `name`, `ns`, `id`, `stable_id`, `kind` and `denied: true`;
  - empty `title`/`host`/`cwd`/`cmd` and `locked: None`, because spec §6 allows only "a name/kind/deny-flag line";
  - kind classification uses only the list-panes flags already in hand.

  Panes outside reach are never rows, so the deny shows nothing beyond reach.
- `resolve_target` (and `resolve_target_without_fleet`): a codeword, `%N` or coordinate that matches a denied row → the new `TcbError::PaneDenied(display)`: `pane '{0}' is denied by the user — tb will not read or drive it\n       route around it; only the user can lift a deny`. The fallback path checks `is_denied` after `scope::check`. `--force` never overrides (spec §7).
- `mark_pane`, `check_reach`, `find` (it reads screen content), `clear` and `prune` (they write options) all go through the targeting inventory or `is_denied`, so denied panes are refused or skipped.
- Add `denied` to the text/CSV list rendering. Extend `pane_metadata_headers`/`pane_metadata_row` in `output.rs` (around line 196) with a `denied` column, and update the existing column-count assertions.
- **Precedence vs evaluation order:** spec §2 lists deny first. Deny wins over every admit, including `--force` and server scope. It is evaluated only for panes otherwise in reach, so a refusal for an out-of-reach pane stays the scope refusal and does not disclose that the pane exists.

- [ ] **Step 1: failing tests:**
  - unit `deny::tests::read_error_counts_as_denied`: factor the result mapping as the pure `fn denied_from(r: Result<Option<String>>) -> bool`.
  - unit `pane::tests::denied_row_carries_no_screen_metadata`.
  - integration `test_deny` (add `mod test_deny;`). Setup: `tmux set -p -t $PANE1_ID @tb_deny 1` from the test shell, standing in for the human.
    - `denied_pane_is_flagged_in_list`.
    - `denied_pane_refuses_read_send_status_even_with_force`.
    - `denied_pane_refused_under_server_scope_grant` (needs `attach_client` and a confirmed `scope server`).
    - `denied_fleet_pane_refused_for_director`.
    - `denied_pane_skipped_by_find_and_clear`.
    - `handle_on_denied_pane_stops_working`.
    - `strict_read_of_unset_deny_is_not_denied`: guards against the `show-options -q` assumption; an undenied PANE2 is reachable.
- [ ] **Step 2:** fail.
- [ ] **Step 3:** implement.
- [ ] **Step 4:** pass. Run the full gate (`PaneInfo` changes touch many renders).
- [ ] **Step 5:** commit `feat(deny): @tb_deny makes a pane unreachable by every tb path, visible as a flagged list row`.

### Task 16: `tb deny add`, only within your own reach

**Files:** create `tb/src/commands/deny.rs`; modify `tb/src/commands/mod.rs`, `tb/src/main.rs`, `tb-core/src/pane.rs`, `tb-core/src/output.rs`.

**Interface:** `pub fn resolve_in_reach(target: &str) -> Result<PaneId>`. It resolves a codeword, `%N` or coordinate against reach (scope ∪ fleet), **ignoring** deny and the registration gate. Denying only removes reach (spec §6), so it needs no codeword. The CLI is `tb deny add <target>`, and the output is the new `DenyResponse { status: "denied" | "already-denied", pane: String /* %N */ }`.

- [ ] **Step 1: failing integration tests:**
  - `test_deny::agent_can_deny_pane_in_own_window`.
  - `test_deny::agent_cannot_deny_pane_outside_reach`: PANE3, scope refusal.
  - `test_deny::director_can_deny_fleet_pane`.
  - `test_deny::deny_add_is_idempotent`.
  - `test_deny::deny_add_works_on_unregistered_pane_by_id`.
- [ ] **Step 2:** fail.
- [ ] **Step 3:** implement.
- [ ] **Step 4:** pass.
- [ ] **Step 5:** commit `feat(deny): tb deny add, bounded to the caller's own reach`.

### Task 17: deny removal is a human ceremony and nothing else

**Files:** modify `tb/src/commands/deny.rs`, `tb/src/main.rs`, `tb-core/src/grant.rs` (DenyRemove confirm arm), `tb-core/src/error.rs`.

**Behaviour:**
- `tb deny remove <target>`:
  - resolves with `resolve_in_reach`;
  - refuses with the new `DenyNotDenied` if the pane is not denied;
  - otherwise calls `issue_challenge(Request::DenyRemove { pane })` and returns `awaiting-confirmation`.

  It never removes on its own (spec §6, "refuses a bare remove").
- The `grant::confirm` DenyRemove arm checks the same anchor (Task 7), then calls `deny::remove(pane)`. If the pane is gone, removal succeeds, because the deny died with the pane.
- `tb grant --revoke-all` does not touch denies (spec §4). There is no other removal path.

- [ ] **Step 1: failing integration tests:**
  - `test_deny::deny_remove_grants_nothing_until_confirmed`.
  - `test_deny::deny_remove_ceremony_lifts_the_deny` (`attach_client` + code).
  - `test_deny::deny_remove_confirm_from_other_pane_refused`.
  - `test_deny::revoke_all_does_not_lift_denies`.
  - `test_deny::wrong_code_keeps_the_deny`.
- [ ] **Step 2:** fail.
- [ ] **Step 3:** implement.
- [ ] **Step 4:** pass. Run the full gate.
- [ ] **Step 5:** commit `feat(deny): removing a deny takes the challenge round trip`.

---

## Phase 5: hook

### Task 18: refusals in `block-raw-tmux.sh` that no grant lifts

**Files:** modify `plugin/hooks/block-raw-tmux.sh`, `spec/block_raw_tmux_spec.sh`.

**Behaviour:** this is a new section placed **before** the `--consume-raw-tmux` block. It runs whenever `is_cmd_pos`, `is_interp` or `is_assign` is set. On a match it emits `deny` with a reason saying that no grant covers this, and that the user lifts a deny with `tb deny remove`, which puts a code on their screen. It exits **without** calling `tb grant --consume-raw-tmux`, so no use is spent. Rules, from spec §6:
1. The command text names `@tb_deny`, `@tb_grant` or `@tb_grant_pending` as a token: `@tb_(deny|grant|grant_pending)` followed by a non-`[[:alnum:]_]` character or end of text. These are exact tokens (open issue 3).
2. The command text contains a tmux command word in command position (the first non-flag word after the existing global-flag skip, and the first word after each `\;` or standalone `;` argument inside one invocation). The word matches:
   - `run-shell`/`run`, `if-shell`/`if`, `source-file`/`source` or `show-environment`/`showenv`, or a unique prefix of those long names (tmux accepts unique prefixes);
   - `display-message`/`display` (or a prefix of `display-message` that is not shared with `display-menu`/`-panes`/`-popup`), when any later argument of that command contains `@`;
   - `show-options`/`show`/`show-option`, or `show-window-options`/`showw`, unless a later non-flag argument names an option that does not start with `@tb_`. Skip the value of `-t`.

   Matching only `@tb_deny`/`@tb_grant`/`@tb_grant_pending` would let `show-options -p -t %7 @tb_name` through, and the spec does not ask for that. The spec's rule is the inverse, so any `@tb_` name refuses.

The shell-obfuscation limits stay as stated in the header comment. Add one line there naming open issue 4's subcommands as not covered.

- [ ] **Step 1: failing shellspec cases** in a new `Describe 'never covered by a raw-tmux grant'`. Its `BeforeEach` sets `CLAUDE_PLUGIN_DATA` to a temp dir whose `bin/tb` stub appends its arguments to `$CLAUDE_PLUGIN_DATA/calls` and exits 0, which simulates a live grant:
  - `It 'refuses unsetting @tb_deny even under a grant'` (`tmux set -p -t %3 -u @tb_deny`).
  - `It 'refuses setting @tb_deny under a grant'`.
  - `It 'refuses reading @tb_grant_pending under a grant'`.
  - `It 'refuses reading the @tb_grant chrome option under a grant'`.
  - `It 'refuses an unnamed show-options dump under a grant'` (`tmux show -s`, `tmux show-options -p -t %3`).
  - `It 'refuses show-options naming any @tb_ option under a grant'`.
  - `It 'allows show-options for a named non-tb option under a grant'` (`tmux show -gv status`), which is allowed and calls the stub once.
  - `It 'refuses show-environment under a grant'`.
  - `It 'refuses display-message with an @ format under a grant'`.
  - `It 'allows display-message without @ under a grant'`.
  - `It 'refuses run-shell, if-shell and source-file and their aliases under a grant'` (one example each for `run`, `if`, `source`, `run-s`).
  - `It 'refuses a never-grantable command chained after an allowed one inside one invocation'` (`tmux set -g x y \; run 'true'`).
  - `It 'does not spend a grant use on a never-grantable command'`: the `calls` file is absent afterwards.
  - `It 'still allows an ordinary raw tmux command under a grant'` (`tmux kill-pane -t %3`).
  - Keep the existing `It 'never emits an ask decision at all'` passing.
- [ ] **Step 2:** `shellspec spec/block_raw_tmux_spec.sh` fails on the new cases.
- [ ] **Step 3:** implement.
- [ ] **Step 4:** `shellspec` passes, both this file and the whole suite.
- [ ] **Step 5:** commit `feat(hook): no raw-tmux grant covers deny removal, challenge state, option dumps or indirect commands`.

---

## Phase 6: docs, skill and CHANGELOG

### Task 19: docs

**Files:** `CHANGELOG.md`, `plugin/skills/tmux-bridge/SKILL.md`, `README.md`, `docs/plans/scope-and-grants.md`, `docs/plans/2026-08-26-director-of-fleet-grants.md` (status line only).

CONTRIBUTING requires the CHANGELOG entry in the same change. If Phase 1 ships before the rest, its bullets go into `[Unreleased]` in that release, taken from the list below.

- [ ] **Step 1: CHANGELOG `[Unreleased]`.** Every bullet below is a scope, grant or guard change, so each one is called out explicitly:
  - **Changed (scope, breaking):** tb identifies its caller by process ancestry, not `$TMUX_PANE`. Setting `TMUX_PANE` no longer widens scope, borrows another caller's freshness, or disarms the agent-pane guard. Key bindings anchor on `--pane` when the tmux server runs tb (`tb mark`, `tb vault capture`). Bindings that relied on `TMUX_PANE=#{pane_id}` without `--pane` now fail closed (see `tb unmark`, open issue 1).
  - **Changed (freshness):** a named view (`--as`) is honoured only for the anchor that captured it.
  - **Changed (grants):** `tb grant --confirm` succeeds only from the pane that requested the code.
  - **Added (scope):** `tb grant director`, a one-time ceremony that makes the calling pane director of its tmux session. While the director pane lives with the same pid and the session exists, it reaches that session's `td`-labelled panes, excluding `probe` and `vault`. `tb grant revoke director`. `--status` and `--revoke-all` include director grants.
  - **Changed (agent-pane guard):** the director may `read`/`watch` agent panes in its own fleet without `--force`. Driving verbs are unchanged.
  - **Changed (scope):** `poll`/`await`/`cancel` re-check scope and deny on the handle's pane.
  - **Added (deny):** `@tb_deny` and `tb deny add|remove`. A deny beats every grant and `--force`. Denied panes are listed flagged, never read or driven. Removal needs the user's code.
  - **Changed (hook):** a raw-tmux grant never covers `@tb_deny`, `@tb_grant`, `@tb_grant_pending`, unnamed option dumps, `show-environment`, `display-message` with `@`, `run-shell`, `if-shell` or `source-file`.
- [ ] **Step 2: SKILL.md**, keeping its command-reference register:
  - rule 12 also mentions the fleet;
  - add `tb grant director`, `tb grant revoke director`, `tb deny add`, `tb deny remove` to the command table;
  - extend **Scope and grants** with a "Director of a fleet" subsection: what it reaches, that freshness still applies, that reads of fleet agent panes need no `--force`, and that writes keep the SendMessage pointer;
  - add a "Denied panes" subsection: listed with `denied`, never reachable, and you may add a deny but only the user removes one;
  - drop any `TMUX_PANE` advice.
- [ ] **Step 3: README.** Update the Terms/Configuration reference (terse register) for `@tb_deny`, `@tb_grant_director_<sid>` and the ancestry anchor. Leave prose sections alone except one sentence where scope is introduced.
- [ ] **Step 4: `scope-and-grants.md`.** Change "The anchor is `$TMUX_PANE`" to point at ancestry (director spec §2). Move chrome delivery from "Not verified" to "Verified", citing `test_director::confirm_from_the_same_pane_grants`.
- [ ] **Step 5:** set the director spec's status line to `Implemented (see 2026-10-20-director-grants-implementation.md)`.
- [ ] **Step 6:** run the full gate: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test && shellspec`, then `cargo build --release` so the dev install goes live.
- [ ] **Step 7:** commit `docs: director grants, denylist and ancestry anchor`.

---

## Spec coverage check

| Spec | Task |
|---|---|
| §0 freshness unchanged, separate gate | 11 (`fleet_write_still_needs_freshness`), 14 (writes still guarded) |
| §2 ancestry anchor, macOS and Linux, fail closed | 1, 2, 4 |
| §2 key bindings anchor on `--pane` | 2, 4, 6 (open issue 1) |
| §2 every `$TMUX_PANE` reader moved, `resolve_peer` included | 4 |
| §2 views caller-owned | 5 (open issue 5) |
| §2 payload frozen, confirm from same anchor, no session argument | 7, 9 |
| §2 director grant option keyed by `$N`, `director`/`pid`/`issued` | 8, 9 |
| §2 per-command check: deny → director → alive + pid → session → `@tb_ns` | 11, 15 |
| §2 `@tb_ns` read before the filter; scope ∪ fleet | 11 |
| §2 poll/await/cancel re-check; probe/vault excluded | 13, 12 |
| §3 every (pane, session) row; real session id, not the `@tb_ns` string | 10, 11 |
| §4 no expiry; dead director / missing session / revoke; tb clears stale grants | 8, 11, 9 |
| §4 `--status` / `--revoke-all` include director, not denies | 9, 17 |
| §5 one lock, no files | 8, 15 (tmux options only) |
| §6 deny beats all incl. `--force`; strict read; display-only flagged row | 15 |
| §6 add only within reach; removal only by ceremony | 16, 17 |
| §6 hook carve-outs | 18 (open issues 3, 4) |
| §7 director read carve-out on agent panes, fleet-scoped | 14 |
| CONTRIBUTING CHANGELOG callout | 19 |
| `td` changes | none needed: `td` writes `@tb_name`/`@tb_ns` only in `add.rs` on panes it has just created (`tmux_topo.rs` `set_pane_label`), and never reads tb grant state |
