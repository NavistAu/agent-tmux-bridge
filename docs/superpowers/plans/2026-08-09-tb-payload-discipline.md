# tb Payload Discipline (Tranche A) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make tb's default response the minimum a caller needs to decide what to do next, with detail available on demand via a verbosity ladder and a per-command-shape output format.

**Architecture:** A single `Render` trait in `tb-core::output` becomes the one source of truth for what each command emits at each verbosity level. Text, CSV, and JSON are three renderings of the same `(scalars, body, table)` description, so a field can never appear in one format and not another. Every response type implements `Render`; `emit` dispatches on an `OutputCtx` carrying format, level, and the report flag.

**Tech Stack:** Rust 2024, clap 4 (derive), serde/serde_json, `csv` crate (new dependency).

**Spec:** `docs/superpowers/specs/2026-08-09-tb-payload-discipline-design.md` — converged against codex over 7 rounds. Read it before starting; this plan implements it and does not restate its rationale.

**Execution order — not the order tasks are numbered.** Run them **1, 2, 3, 4, 6, 7, 8, 9, 10, 5, 11**.

Task 5 rewires every command call site to pass `&OutputCtx`, but `emit` requires `T: Render`, which nothing implements until Tasks 7-10. Running 5 in numeric position leaves `cargo build -p tb` uncompilable across five consecutive tasks with no integration signal — only `cargo test -p tb-core` would work. Deferring 5 until after the `Render` impls exist makes it a mechanical call-site sweep that turns the binary green in one step, and shrinks the broken surface monotonically instead of holding it wide open. Task 6 stays ahead of 7 because `list`'s `Render` impl needs the `kind` classification that Task 6's format-string extension provides.

Expect `cargo build -p tb` to fail from Task 4 until Task 5 completes. Within that window, `cargo test -p tb-core` is the verification signal.

**Working style:** This is a breaking change to the JSON contract. The existing integration suite asserts field names throughout `src/cli/crates/tb/tests/integration/` and will fail loudly as you go. That is expected — Task 11 is where the suite is brought back to green, but update tests within each task as you break them rather than deferring all of it.

---

## File Structure

| File | Responsibility |
|---|---|
| `src/cli/crates/tb-core/src/output.rs` | `Render` trait, `Format`, `OutputCtx`, `emit`. Existing response structs stay here and gain `Render` impls. |
| `src/cli/crates/tb-core/src/render/mod.rs` | New. Format dispatch: turns a `Render` description into bytes. |
| `src/cli/crates/tb-core/src/render/text.rs` | New. `key=value` lines, blank line, body. |
| `src/cli/crates/tb-core/src/render/csv_out.rs` | New. Header row + rows via the `csv` crate. |
| `src/cli/crates/tb-core/src/render/json_out.rs` | New. Compact JSON built from the same description. |
| `src/cli/crates/tb-core/src/pane.rs` | `PaneInfo` field correction; `list-panes` format string extension. |
| `src/cli/crates/tb/src/main.rs` | `-v` count flag, `--verbose` bool, `--format`; builds `OutputCtx`. |
| `src/cli/crates/tb/src/commands/*.rs` | Each passes `OutputCtx` instead of `plain`/`verbose`/`report` bools. |
| `plugin/skills/tmux-bridge/SKILL.md` | Command table, examples, new verbosity/format section. |
| `plugin/skills/tmux-bridge/report-structure.json` | Report shape. |
| `plugin/.claude-plugin/plugin.json` | Version 2.1.0 → 3.0.0. |

Rationale for splitting `render/` out of `output.rs`: `output.rs` is already 275 lines of response structs, and three format backends would push it past the point where it can be held in context. Response *shapes* stay in `output.rs`; response *rendering* moves to `render/`.

---

### Task 1: Add the `csv` dependency and the `Format` enum

**Files:**
- Modify: `src/cli/crates/tb-core/Cargo.toml`
- Create: `src/cli/crates/tb-core/src/render/mod.rs`
- Modify: `src/cli/crates/tb-core/src/lib.rs`

- [ ] **Step 1: Write the failing test**

In `render/mod.rs`, a `#[cfg(test)]` module with `format_parses_from_str`: asserts `"text"`, `"csv"`, `"json"` parse to the three `Format` variants and that an unknown string returns an error.

- [ ] **Step 2: Run test to verify it fails**

Run: `cd src/cli && cargo test -p tb-core format_parses_from_str`
Expected: FAIL — `render` module not found.

- [ ] **Step 3: Implement**

Add `csv = "1"` to `[dependencies]` in `tb-core/Cargo.toml`.

Create `render/mod.rs` declaring `pub mod text; pub mod csv_out; pub mod json_out;` (empty stubs for now) and:

```rust
pub enum Format { Text, Csv, Json }
```

with `impl std::str::FromStr for Format`. Add `pub mod render;` to `lib.rs`.

- [ ] **Step 4: Run test to verify it passes**

Run: `cd src/cli && cargo test -p tb-core format_parses_from_str`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/Cargo.toml src/cli/crates/tb-core/src/render/ src/cli/crates/tb-core/src/lib.rs src/cli/Cargo.lock
git commit -m "feat(tb-core): add Format enum and csv dependency"
```

---

### Task 2: Define the `Render` trait and `OutputCtx`

**Files:**
- Modify: `src/cli/crates/tb-core/src/output.rs`

**Interface to implement exactly:**

```rust
pub struct OutputCtx { pub format: Format, pub level: u8, pub report: bool }

pub enum Scalar { Str(String), Int(i64), Bool(bool), Null }

pub struct Table { pub headers: Vec<&'static str>, pub rows: Vec<Vec<Scalar>> }

pub enum Payload<'a> { None, Body(&'a str), Table(Table) }

pub trait Render {
    fn scalars(&self, level: u8) -> Vec<(&'static str, Scalar)>;
    fn payload(&self, _level: u8) -> Payload<'_> { Payload::None }
    fn payload_key(&self) -> &'static str { "output" }
    fn extra_bodies(&self, _level: u8) -> Vec<(&'static str, &str)> { Vec::new() }
}
```

**Why `extra_bodies` exists.** A response has one `Payload`, but the ladder at level 2 adds `before` *and* `after` captures on top of a primary body that is already occupied — `run`'s `diff` claims the payload slot, so `before`/`after` have nowhere to go. Without this, level 2 could not be implemented at all and verification criterion 6 would be unsatisfiable. It is separate from `payload` rather than replacing it because the primary payload is what a command is *for*, while these are debugging extras: text renders the payload bare and labels each extra, and CSV ignores extras entirely since it is table-only.

Contract, which the format backends rely on and the tests must pin:
- `scalars` returns them in **emission order**; text renders them in that order.
- `level` is already clamped to 0..=3 by the caller; implementations need not re-clamp.
- Every row in a `Table` has exactly `headers.len()` cells. The CSV backend would emit ragged output silently otherwise, so assert this in a debug assertion.

**Table cells are `Scalar`, not `String`, for the same reason.** `PaneInfo.name`, `ns`, and `locked` are `Option<String>` and serialize as `null` today. String-only cells would render them `""` in JSON, which is the same lossy stringification the typed scalar exists to prevent — just one layer further down. CSV renders `Scalar::Null` as an empty cell, which is CSV's only spelling for absent.

**Why `Scalar` is typed rather than pre-stringified.** JSON is built from this same description, so a `String`-only scalar would emit `"exit_code": "0"` where today's serde output gives `0`, and `"vault_running": "true"` for a bool. That is a regression for anything parsing tb's JSON. The enum keeps type fidelity across all three backends with one implementation. Text renders `Int`/`Bool` via `Display` and `Null` as the literal `null`.

**Why one `payload` method rather than `body` and `table`.** They are mutually exclusive — a command emits one or the other, never both. Two `Option`-returning methods make that a doc comment the type system cannot enforce, and each of the three backends would then have to decide independently which wins when both are `Some`. That is precisely the silent-divergence failure this trait exists to prevent, so the shape makes it unrepresentable instead.

`Payload` borrows for `Body` because the payload is typically a large field the response already owns (`diff`, `output`) and cloning it on every render would be wasteful. `scalars` returns owned values because they are small and usually computed.

**Why `payload_key` exists.** JSON needs a name for the payload, and it differs per command — `run`'s body is `diff`, `list`'s table is `panes`, `read`'s body is `output`. A single fixed key would silently rename fields that `--format json` consumers already depend on. The method is defaulted to `"output"` so implementers that happen to match it write nothing, and `run`/`list` override. Text and CSV ignore it: text emits the bare body, CSV emits the bare table.

- [ ] **Step 1: Write the failing test**

In `output.rs` tests, `render_trait_defaults`: define a minimal struct implementing only `scalars`, assert `payload` defaults to `Payload::None`.

- [ ] **Step 2: Run test to verify it fails**

Run: `cd src/cli && cargo test -p tb-core render_trait_defaults`
Expected: FAIL — `Render` not defined.

- [ ] **Step 3: Implement**

Add `OutputCtx` and `Render` to `output.rs` with the signatures above. Do not touch existing response structs yet.

- [ ] **Step 4: Run test to verify it passes**

Run: `cd src/cli && cargo test -p tb-core render_trait_defaults`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/output.rs
git commit -m "feat(tb-core): add Render trait and OutputCtx"
```

---

### Task 3: Implement the three format backends

**Files:**
- Modify: `src/cli/crates/tb-core/src/render/text.rs`, `csv_out.rs`, `json_out.rs`

Each exposes one function taking `&dyn Render` plus level and returning `String`.

**Behaviours to pin, from spec §3:**
- **text** — one `key=value` per line in `scalars` order, then a blank line, then the body if `Payload::Body`. No blank line when the payload is `Payload::None`. `Scalar::Int` and `Scalar::Bool` render via `Display`; `Scalar::Null` renders as the literal `null`.
- **csv_out** — header row from `Table::headers`, then rows, written through the `csv` crate so quoting is correct. Returns an error on any payload that is not `Payload::Table`.
- **json_out** — compact (`to_string`, not `to_string_pretty`), object keyed by `scalars` with **native JSON types preserved** from `Scalar` (`Int` → number, `Bool` → boolean, `Null` → null, never quoted strings), `Payload::Body` under `payload_key()`, and `Payload::Table` as an array of objects keyed by header, also under `payload_key()`.

- [ ] **Step 1: Write the failing tests**

In `render/mod.rs` tests:
- `text_renders_scalars_then_blank_then_body` — two scalars plus a body; assert exact output including the single blank line.
- `text_omits_blank_line_when_no_payload` — scalars only; assert no trailing blank line.
- `text_renders_null_scalar_as_null` — a `Scalar::Null` renders as `key=null`.
- `csv_quotes_embedded_comma_quote_newline` — one row whose `cwd` cell contains `a,b`, `c"d`, and an embedded newline; assert the output round-trips through `csv::Reader` back to the original cell values.
- `csv_errors_on_non_table_payload` — a `Payload::Body` response returns an error rather than empty output.
- `json_is_compact` — assert the rendered string contains no `\n` and no two-space indent.
- `json_preserves_scalar_types` — assert an `Int` renders as a JSON number, a `Bool` as a boolean, and a `Null` as null. This is the regression guard for the stringification bug the typed `Scalar` exists to prevent, so assert on parsed `serde_json::Value` types, not on substrings.
- `json_uses_payload_key` — a response overriding `payload_key()` to `"diff"` puts its body under `diff`, not `output`; a response using the default puts it under `output`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb-core --lib render`
Expected: FAIL — functions not defined.

- [ ] **Step 3: Implement the three backends**

Write `text.rs`, `csv_out.rs`, `json_out.rs` to the behaviours above.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb-core --lib render`
Expected: PASS, 4 tests.

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/render/
git commit -m "feat(tb-core): implement text, csv, and json render backends"
```

---

### Task 4: Wire `emit` to `OutputCtx`

**Files:**
- Modify: `src/cli/crates/tb-core/src/output.rs:216-232`

New signature: `pub fn emit<T: Render + Serialize>(response: &T, ctx: &OutputCtx)`.

Behaviour, from spec §5:
- No `--report`: render via `ctx.format` at `ctx.level`, print to stdout.
- With `--report`: spill the **full** response (level 3, JSON, pretty) to `$TMPDIR/tb-reports/` via the existing `report::write_report`, then render the inline summary at `ctx.level` in `ctx.format` with an added `report` scalar carrying the path.
- Spill failure keeps today's fallback: print full output inline, note on stderr, never hand back a path to a nonexistent file.

- [ ] **Step 1: Write the failing tests**

In `output.rs` tests:
- `emit_report_adds_report_scalar` — assert the inline render gains a `report` key.
- `emit_report_spills_full_level_regardless_of_ctx_level` — with `ctx.level == 0`, assert the spilled JSON contains a level-3-only field.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb-core emit_report`
Expected: FAIL — `emit` signature mismatch.

- [ ] **Step 3: Implement**

Rewrite `emit`. Keep `print_json` for the report file. Retain `BULKY_KEYS` — spec §5 says it still applies at `-v` and above.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb-core emit_report`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/output.rs
git commit -m "feat(tb-core): dispatch emit through OutputCtx"
```

---

### Task 5: CLI flags — `-v` count, `--verbose` bool, `--format`

**Files:**
- Modify: `src/cli/crates/tb/src/main.rs:5-38`

From spec §1, exactly:
- `-v` is `ArgAction::Count`, **short form only**, global. 1/2/3, clamped to 3.
- `--verbose` is a **separate global bool** mapping to level 2. Not `-v`'s long alias.
- Both given: effective level is the higher.
- `--format text|csv|json`, global, optional. When absent the level-0 table's per-command default applies (Task 7).
- `--plain` retained as an alias for `--format text`.

- [ ] **Step 1: Write the failing test**

Add `src/cli/crates/tb/tests/integration/test_verbosity.rs` (register it in `main.rs` of the test crate) with `verbosity_level_resolution`: a table-driven test over `[]→0, [-v]→1, [-vv]→2, [-vvv]→3, [-vvvv]→3, [--verbose]→2, [-vvv, --verbose]→3`.

- [ ] **Step 2: Run test to verify it fails**

Run: `cd src/cli && cargo test -p tb --test integration verbosity_level_resolution`
Expected: FAIL — no level resolution function.

- [ ] **Step 3: Implement**

Add the flags to `Cli`. Add a `fn level(&self) -> u8` resolving per the rules above. Build `OutputCtx` once in `main` and thread it to command dispatch.

- [ ] **Step 4: Run test to verify it passes**

Run: `cd src/cli && cargo test -p tb --test integration verbosity_level_resolution`
Expected: PASS, 7 cases.

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb/src/main.rs src/cli/crates/tb/tests/integration/
git commit -m "feat(tb): add -v count, --verbose bool, and --format flags"
```

---

### Task 6: Correct `PaneInfo` and extend the `list-panes` format string

**Files:**
- Modify: `src/cli/crates/tb-core/src/pane.rs:10-93`, `:217-245`
- Modify: `src/cli/crates/tb-core/src/output.rs:10-22`

From spec §4 and §2:
- Add `title: String` — the raw `#{pane_title}`, which is what `host` wrongly holds today.
- Redefine `host` — ssh `user@host` via the existing `parse_user_host` (`pane.rs:217`) when the pane is ssh, otherwise the local hostname, resolved once per process.
- Extend the format string at `pane.rs:60` with `#{alternate_on}`, `#{pane_in_mode}`, and `#{pane_title}`. Update `parse_pane_list`'s index expectations and its `parts.len() >= 7` guard to match the new field count.
- Retire `extract_hostname`'s per-pane `display-message` now that the title arrives in the format string.
- Add a comment beside the format string recording that `#{pane_current_command}` returns a version string for Claude Code panes.

- [ ] **Step 1: Write the failing tests**

In `pane.rs` tests:
- `parse_pane_list_reads_extended_format` — a fixture line with all new fields; assert every field including `title`, `alternate_on`, `pane_in_mode`.
- `parse_pane_list_rejects_short_line` — a line with too few fields returns no pane.
- `host_is_local_hostname_for_non_ssh` — a non-ssh pane's `host` is not the pane title.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb-core pane_list`
Expected: FAIL — `title` field missing.

- [ ] **Step 3: Implement**

Make the changes above. `RawPane` gains `title`, `alternate_on`, `pane_in_mode`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb-core pane`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/pane.rs src/cli/crates/tb-core/src/output.rs
git commit -m "fix(tb-core): split PaneInfo title from host, extend list-panes format"
```

---

### Convention for every `Render` impl (Tasks 7-10)

A response's fields reach the caller by two independent routes: `Render` for normal output, and `derive(Serialize)` for the `--report` spill. They can diverge. A field added to a response struct but never wired into its `Render::scalars` becomes invisible in **all** non-report output at **every** verbosity level, while still appearing in the spill — a silent, easily-missed hole.

So: when adding a field to any response struct, wire it into that struct's `Render::scalars` at the appropriate level in the same commit, or make a deliberate note of why it is spill-only.

### Task 7: `Render` impls for tabular commands

**Files:**
- Modify: `src/cli/crates/tb-core/src/output.rs` (`ListResponse`, `FindResponse`)
- Modify: `src/cli/crates/tb/src/commands/list.rs`, `find.rs`

Level-0 columns, from spec §2:
- `list` — `name`, `stable_id`, `kind`, `cwd`
- `find` — `name`, `stable_id`, `matched_line`

`kind` is classified locally from `alternate_on` / `pane_in_mode` / `pane_current_command` now present in the format string — no extra subprocess. Level 3 adds `title`, `host`, `cmd`, `ns`, `locked`, `id`.

Default format for both is CSV when `--format` is absent.

- [ ] **Step 1: Write the failing tests**

In `tests/integration/test_list.rs`:
- `list_level0_emits_four_csv_columns` — assert the header row is exactly `name,stable_id,kind,cwd`.
- `list_level3_adds_metadata_columns` — assert `title` and `host` appear at `-vvv`.
- `list_csv_quotes_cwd_with_comma` — a pane whose cwd contains a comma round-trips.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb --test integration list_level0`
Expected: FAIL — output is still JSON.

- [ ] **Step 3: Implement**

`Render` impls returning `Some` from `table`. Commands pass `OutputCtx`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb --test integration list_`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/output.rs src/cli/crates/tb/src/commands/list.rs src/cli/crates/tb/src/commands/find.rs
git commit -m "feat(tb): render list and find as CSV at level 0"
```

---

### Task 8: `Render` impls for `read`, `send`, `run`

**Files:**
- Modify: `src/cli/crates/tb-core/src/output.rs` (`ReadResponse`, `SendResponse`, `RunResponse`)
- Modify: `src/cli/crates/tb/src/commands/read.rs`, `send.rs`, `run.rs`

Level-0 payloads, from spec §2:
- `read` — body is the content. No `pane`, no `lines`.
- `send` — scalar `status` only. **The pre-send screen moves to level 1**, where it is that command's "current pane screen"; it is not a level-2 `before`/`after` pair, because `send` has no `after`.
- `run` — scalars `exit_code`, and `redacted` **only when nonzero**; body is `diff`. No `command` echo, no `pane`, no `elapsed` below level 3.

- [ ] **Step 1: Write the failing tests**

In `tests/integration/test_read.rs` and `test_send.rs` and `test_run.rs`:
- `read_level0_is_content_only` — no `pane=` and no `lines=` in output.
- `send_level0_omits_pre_send_screen` / `send_level1_includes_pre_send_screen`.
- `run_level0_has_exit_code_and_diff_only` — assert absence of `command=`, `pane=`, `elapsed=`.
- `run_omits_redacted_when_zero` / `run_includes_redacted_when_nonzero`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb --test integration level0`
Expected: FAIL

- [ ] **Step 3: Implement**

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb --test integration level0`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/output.rs src/cli/crates/tb/src/commands/read.rs src/cli/crates/tb/src/commands/send.rs src/cli/crates/tb/src/commands/run.rs
git commit -m "feat(tb): lean level-0 payloads for read, send, and run"
```

---

### Task 9: `Render` impls for `start`, `poll`, `await`, `cancel`

**Files:**
- Modify: `src/cli/crates/tb-core/src/output.rs` (`StartResponse`, `PollResponse`, `CancelResponse`)
- Modify: `src/cli/crates/tb/src/commands/start.rs`, `poll.rs`, `await_cmd.rs`, `cancel.rs`

Level-0, from spec §2:
- `start` — `handle` only.
- `poll` — `status`, `stabilized`, `diff`, `exit_code`. `pane_current_command` moves to level 1.
- `await` / `cancel` — `status`, `diff`, `exit_code`.

**`tb start` in text format is an absolute exception** (spec §3 and §5): stdout is the bare handle, no `key=value` framing, at every level, with or without `--report`, agent pane or not. Any second line breaks `HANDLE=$(tb start …)`, which SKILL.md documents. Under `--format json` it behaves normally.

- [ ] **Step 1: Write the failing tests**

In `tests/integration/test_start.rs` and `test_async.rs`:
- `start_text_is_bare_handle` — output is exactly the handle plus one newline; no `=` present.
- `start_text_with_report_is_still_bare_handle` — same assertion with `--report`.
- `start_json_includes_report_path` — with `--format json --report`, a `report` key is present.
- `poll_level0_includes_stabilized` and `poll_level0_omits_pane_current_command`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb --test integration start_text`
Expected: FAIL

- [ ] **Step 3: Implement**

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb --test integration start_ poll_`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/output.rs src/cli/crates/tb/src/commands/
git commit -m "feat(tb): lean async payloads, pin tb start to a bare handle"
```

---

### Task 10: `status` — delete `screen`, place the vault fields

**Files:**
- Modify: `src/cli/crates/tb-core/src/output.rs:38-48` (`StatusResponse`)
- Modify: `src/cli/crates/tb/src/commands/status.rs`

From spec §2:
- **Delete the `screen` field entirely.** `status.rs:53` sets it to the literal `"normal"`; it is a vestige of the probe/mode work, superseded by `tb mode`, and carries no information. `tb status` gains no screen at any level — a caller wanting one uses `tb read`.
- Level 0: `kind`, `host`, `cwd`, `ssh_target`, `vault_running`.
- Level 1: `secrets_available`.
- `status` is the documented exception to the rule that `host`/`cwd` are level-3 `PaneInfo` fields — pane metadata is this command's whole purpose.

- [ ] **Step 1: Write the failing tests**

In `tests/integration/test_integration.rs`:
- `status_has_no_screen_field_at_any_level` — loop levels 0..=3, assert `screen` absent in all.
- `status_level0_has_vault_running_not_secrets` / `status_level1_adds_secrets_available`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb --test integration status_`
Expected: FAIL — `screen` still emitted.

- [ ] **Step 3: Implement**

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb --test integration status_`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/output.rs src/cli/crates/tb/src/commands/status.rs
git commit -m "feat(tb): drop vestigial status.screen, tier the vault fields"
```

---

### Task 11: Green the suite, update docs, bump the version

**Files:**
- Modify: `src/cli/crates/tb/tests/integration/*.rs` (whatever remains red)
- Modify: `plugin/skills/tmux-bridge/SKILL.md`
- Modify: `plugin/skills/tmux-bridge/report-structure.json`
- Modify: `plugin/.claude-plugin/plugin.json`

These ship in one commit with the code because they document field names the agent relies on (spec §6).

SKILL.md needs: the command table's field references corrected; every worked example re-run against the new output; a new section covering the verbosity ladder and `--format`; and the note that `tb start`'s text output is a bare handle by design.

- [ ] **Step 1: Run the full suite and list every failure**

Run: `cd src/cli && cargo test 2>&1 | tail -40`
Expected: a list of tests still asserting removed fields.

- [ ] **Step 2: Fix each failing test to assert the new contract**

Do not weaken assertions to make them pass — each should now pin the level-0 shape from spec §2.

- [ ] **Step 3: Verify the suite is green**

Run: `cd src/cli && cargo test`
Expected: all pass.

- [ ] **Step 4: Update SKILL.md and report-structure.json**

- [ ] **Step 5: Bump the plugin version**

`plugin/.claude-plugin/plugin.json`: `2.1.0` → `3.0.0`.

- [ ] **Step 6: Verify no stale field names remain in docs**

Run: `grep -rn "screen\|pane_current_command\|\"lines\"" plugin/skills/tmux-bridge/`
Expected: no hits referring to removed response fields.

- [ ] **Step 7: Commit**

```bash
git add src/cli/crates/tb/tests/ plugin/
git commit -m "feat(tb)!: lean default payloads, verbosity ladder, per-shape formats

BREAKING CHANGE: default responses drop pane metadata, before/after
captures, and the vestigial status.screen field. Tabular commands emit
CSV and blob commands emit text unless --format json is given. Use
-v/-vv/-vvv to restore detail."
```

---

## Verification Criteria

From the spec's own list — the plan is done when all pass:

1. `tb run <shell> "false"` at level 0 returns `exit_code` and `diff` and nothing else.
2. `tb send` at level 0 has no pane screen; `tb send -v` does.
3. `tb status` has no `screen` at any level; `vault_running` at 0, `secrets_available` at 1+.
4. `tb list` emits CSV with a header row; a cwd containing a comma parses correctly.
5. `tb list --format json` is compact, not pretty-printed.
6. `tb --verbose run …` matches level 2.
7. A stored secret in command output still reports nonzero `redacted` at level 0.
8. `tb read --report` prints the path in the caller's format; the JSON file has the full screen.
9. `HANDLE=$(tb start <pane> "<cmd>")` captures exactly the handle id.
10. `PaneInfo.host` is `user@host` on ssh, local hostname otherwise; the task description is under `title`.
11. `plugin.json` is at `3.0.0`; SKILL.md references no removed field.

## Out of Scope

- Delta or view semantics for `read`/`send` — tranche B, `2026-08-09-tb-wait-and-deltas-design.md`.
- Agent-pane detection, `peer` fields, the `--force` guard — tranche D′, `2026-08-09-tb-agent-pane-routing-design.md`.
- Any change to what tb captures. This tranche changes only what it reports.
