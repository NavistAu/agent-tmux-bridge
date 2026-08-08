# tb — Response payload discipline (tranche A)

Date: 2026-08-09
Status: Design / spec — approved, not implemented

## Problem

Every tb response carries more than the caller asked for, and the caller is usually an LLM paying per token.

Concrete, from the current code and a live `tb list`:

- **`PaneInfo` rides on every pane-targeting response** (`output.rs:11`) — eight fields (`name`, `ns`, `id`, `stable_id`, `host`, `cwd`, `cmd`, `locked`). That covers `list`, `read`, `send`, `status`, `run`, `start`, `cancel`, `signal`, `find`, `probe`, and `mode`. It does **not** cover `poll`, `mark`, `clear`, or the vault responses, which carry no `PaneInfo`. A `tb send` needs at most the codeword.
- **`SendResponse.before` returns a full pre-send screen on every send** (`output.rs:69`). This is the single largest default payload in the tool.
- **`PollResponse.pane_current_command`** rides every poll of a loop (`output.rs:136`).
- **`ReadResponse.lines`** is derivable from the content it accompanies (`output.rs:35`).
- **JSON is pretty-printed** (`output.rs:183`, `serde_json::to_string_pretty`), so every response pays for indentation.

Two of those fields are also **wrong**. `PaneInfo.host` is populated from `#{pane_title}` (`pane.rs:78`, `extract_hostname` at `pane.rs:240`), which on a Claude Code pane is the current task description. `PaneInfo.cmd` is `#{pane_current_command}` (`pane.rs:60`), which on the same panes reports a version string. Observed live:

```
"host": "✳ Execute phase 6 backup plane implementation plan",
"cmd": "2.1.220",
```

This has a second-order effect worth recording: `normalize_cmd("2.1.220")` returns `"2"` (`pane_kind.rs:25` treats a digit-led suffix as a version separator), so such panes only classify correctly because `alternate_on` forces `PaneKind::Tui` first. Command-name detection is not reliable for these panes — which is why tranche D′ resolves agent panes from a process registry rather than the command name.

`tb run` already gates `before`/`after` behind `--verbose` (`output.rs:109`). That is the right pattern; this tranche generalises it and makes lean the default.

## Decisions taken

- **The lean payload is the new default**, not an opt-in flag. An agent that must remember a flag will not remember it, so an opt-in version would leave real-world calls fat. This is a breaking change to the JSON contract and ships as a plugin major bump.
- Verbosity is a **repeatable count flag**, replacing the current boolean `--verbose` (`main.rs:21`).
- Output **format is chosen per command shape** by default, with an explicit override.

## Scope of changes

### 1. Verbosity ladder

Replace the global boolean `--verbose` (`main.rs:21`) with a repeatable global `-v` count. Level 0 is the default.

**Exact clap behaviour**, because the obvious formulation is ambiguous:

- `-v` is `ArgAction::Count`, short form only. `-v` = 1, `-vv` = 2, `-vvv` = 3. Counts above 3 clamp to 3.
- The long form `--verbose` is a **separate boolean flag** retained for compatibility, and maps to level 2. It is not `-v`'s long alias, because a count flag whose long form means "2" is incoherent.
- If both are given, the effective level is the higher of the two.

| Level | Adds to the response |
|---|---|
| 0 | Decision scalars + the primary payload only |
| 1 (`-v`) | Current pane screen, where the command has one |
| 2 (`-vv`) | `before` / `after` captures |
| 3 (`-vvv`) | Full `PaneInfo` object, timings, capture mechanism detail |

Levels are cumulative. `-vv` implies everything at `-v`.

Level 2 matches the current `--verbose` meaning ("include full before/after pane capture + mechanism detail"), so existing usage keeps working.

### 2. Level-0 payload per command

`pane` collapses to a **bare string** at level 0 — the registered codeword, or the `stable_id` (`%N`) when the pane is unregistered. The full `PaneInfo` object returns at level 3.

| Command | Level-0 fields |
|---|---|
| `list` | tabular: `name`, `stable_id`, `kind`, `cwd` |
| `find` | tabular: `name`, `stable_id`, `matched_line` |
| `read` | content; plus `view` and `delta` once tranche B lands |
| `send` | `status`; plus `view`, `delta`, and the delta body once tranche B lands |
| `run` | `exit_code`, `diff`; `redacted` **only when nonzero** |
| `start` | `handle` |
| `poll` | `status`, `stabilized`, `diff`, `exit_code` |
| `await` | `status`, `diff`, `exit_code` |
| `cancel` | `status`, `diff`, `exit_code` |
| `watch` (tranche B) | `view`, `delta`, `output`, `matched` when `--until` fired |
| `status` | `kind`, `host`, `cwd`, `ssh_target`, `vault_running`; plus `peer`, `peer_status` once tranche D′ lands |
| `mark` / `unmark` / `clear` / `prune` | `status` and the affected names |
| `vault list` | tabular: `name`, `ttl`, `pane` |

**Forced agent-pane responses carry `peer`.** Once tranche D′ lands, any command that proceeded on an agent pane because `--force` was passed — `read`, `send`, `run`, `start`, `watch` — adds `peer` and `peer_status` to its level-0 fields. `tb start` is the sole exception in `text` format, per §3. This is additive to every row above and is not repeated in each.

**`list` now reports `kind`, and it must stay free.** `list_panes` (`pane.rs:58`) already costs **four** subprocess calls per pane: three `get_pane_option` lookups (`@tb_name`, `@tb_lock`, `@tb_ns`) plus `extract_hostname`, which runs its own `display-message` (`pane.rs:240`). Classification must not add a fifth. Extend the existing `list-panes` format string (`pane.rs:60`) with `#{alternate_on}` and `#{pane_in_mode}` — the two flags `classify` needs beyond `pane_current_command`, which the string already carries — and classify locally from data already fetched.

The same format string should absorb `#{pane_title}` while it is being edited, retiring the per-pane `extract_hostname` call and taking `list` from four subprocess calls per pane to three. That is not required by this tranche, but it is free at the point the string changes and directly serves the same goal.

**Scope of the "free" guarantee.** It covers classification into `shell`, `ssh`, `repl`, `tui`, and `unknown`, all of which fall out of data the format string already returns. It does **not** cover `agent`, which tranche D′ adds: that needs the session registry lookup, which costs one `ps` call per `tb list` invocation. That cost is per invocation, not per pane — see tranche D′ §3.

Notes on specific removals:

- **`send` no longer returns the pre-send screen at level 0.** It moves to level 1, where it *is* the ladder's "current pane screen" for this command — `send` has no other screen to show, since it never captures after transmitting (tranche B §4a). It is not a level-2 `before`/`after` pair; there is no `after`. The safety purpose it was added for (`commit 2e15a5e`, detecting an unexpected dialog before driving further) is better served by tranche B's delta and by tranche D′'s guard; a caller that genuinely wants the whole screen asks with `-v`.
- **`StatusResponse.screen` is deleted outright.** It is not a pane capture: `status.rs:53` sets it to the literal string `"normal"`, unconditionally. It is a vestige of the probe/mode work, superseded by `tb mode`, and carries no information. Removing it is part of the breaking change; `tb status` gains no screen at any verbosity level, and a caller wanting the screen uses `tb read`.
- **`status` keeps `vault_running` at level 0** — it is a decision scalar, since a caller must know whether secrets can be sent. **`secrets_available` moves to level 1**: it is a list whose length grows with the vault, and a caller that needs it can ask.
- **`redacted` is suppressed when zero** but always present when nonzero. Redaction is security-relevant and must stay visible whenever it fired.
- **`elapsed`** moves to level 3. It is diagnostic, not a decision scalar.
- **`command`** echo is dropped from `run`/`start` responses — the caller supplied it.

### 3. Output formats

New global `--format text|csv|json`. Default is chosen by command shape:

- **Tabular commands** (`list`, `find`, `vault list`) default to **CSV** with a header row. Values must be written by a real CSV writer, not string concatenation: pane titles and `cwd` are arbitrary user text and will contain commas and quotes.
- **Every other command** defaults to **text**: one `key=value` line per scalar, in the order the level-0 table lists them, then a blank line, then the primary payload verbatim. One scalar per line, never several packed onto one. Example shape for `tb run`:

  ```
  exit_code=0

  <diff>
  ```

  `await` and `watch` are distinct commands and both appear in the table above: `tb await <handle>` blocks on an async handle, `tb watch <pane>` blocks on a pane predicate. See tranche B §4.

- `--format json` produces the structured form for programmatic use. JSON output switches from `to_string_pretty` to compact serialisation; `--report` files stay pretty-printed since they are read by humans and by Grep.
- `--plain` is retained as an alias for `--format text`. It appears in SKILL.md examples and is already in use; keeping it costs one match arm.

**`tb start` text output must stay a bare handle and nothing else.** SKILL.md documents `HANDLE=$(tb start build "cargo build --release" --plain)`, and `start.rs:21` currently prints the bare id. Under the new default the same must hold with no flag at all, and no `key=value` header line — a header would silently corrupt every captured handle. This is the one command where text output is a single scalar with no framing.

This exemption is **absolute and outranks every other rule in these three specs**, including tranche D′'s forced-`peer` decoration. In `text` format `tb start` emits the handle and nothing else, at every verbosity level, agent pane or not. A caller needing `peer` from a forced `start` asks for `--format json`. Anything printed to stdout beside the handle breaks command substitution, which is the documented way to use the command.

### 4. `PaneInfo` correction

- Add **`title`** — the raw `#{pane_title}`. This is what `host` currently holds.
- Redefine **`host`** — the ssh `user@host` when the pane is an ssh session, otherwise the local hostname. The existing `parse_user_host` helper (`pane.rs:217`) supplies the ssh case; the local case is a `hostname` lookup, cached per process.
- Audit **`cmd`**. Establish what `#{pane_current_command}` actually returns for a Claude Code pane — observed live as the version string `2.1.220` — and add the answer as a code comment beside the format string at `pane.rs:60`, so the next reader does not re-derive it. `cmd` keeps carrying the raw tmux value; the correction is that nothing may treat it as authoritative for classification, which `pane_kind::classify` already avoids by giving `alternate_on` precedence.
- When `PaneInfo` rides on **another command's** response, `title`, `host`, `cmd`, `ns`, `locked`, and `id` are level-3 fields; only `name` / `stable_id` surface below that. `tb status` is the exception — pane metadata is its entire purpose, so it reports `host`, `cwd`, and `kind` at level 0 per §2.

### 5. `--report` interaction

`--report` is unchanged in mechanism: full JSON spilled to `$TMPDIR/tb-reports/`, compact summary inline with a `report` path. Two adjustments:

- The `BULKY_KEYS` drop list (`output.rs:191`) is now largely redundant at level 0, since the lean response has already omitted those fields. Keep the list — it still applies when `--report` is combined with `-v` or higher.
- The spilled file always contains the **full** response (level-3 equivalent) regardless of the caller's verbosity, so `--report` remains a complete escape hatch.
- **The inline summary honours `--format`**, exactly as the same command would without `--report`, with one added `report` field carrying the path. It is not forced to JSON. The spilled **file** is always JSON regardless of `--format`, because `report-structure.json` documents it as JSON and the skill tells the agent to Grep it.
- **`tb start` is exempt in `text` format.** Its level-0 payload is a single scalar with no bulky field, so there is nothing for `--report` to spill. `tb start --report` in text format prints the bare handle and adds no `report` line, because any second line breaks `HANDLE=$(tb start …)`. Under `--format json` it behaves like every other command. This follows from the absolute rule in §3 and is restated here so the two sections cannot be read as conflicting.

### 6. Coordinated documentation and version bump

The following must change in the **same commit** as the code, because they document field names the agent relies on:

- `plugin/skills/tmux-bridge/SKILL.md` — command table, all worked examples, the `--report` section, and a new section describing the verbosity ladder and formats.
- `plugin/skills/tmux-bridge/report-structure.json` — the report shape.
- `plugin/.claude-plugin/plugin.json` — version `2.1.0` → `3.0.0`.

## Testing

The existing integration suite (`src/cli/crates/tb/tests/integration/`) asserts JSON field names throughout and will need rewriting. This is a substantial share of the tranche's work, not an afterthought.

- **Golden tests per command per level.** For each command, assert the exact field set at levels 0, 1, 2, 3. These are the regression net for the whole tranche.
- **CSV quoting.** Test on fields the tabular output actually emits. `cwd` is the level-0 field that can carry a comma, a double quote, or a newline; at level 3 `title` joins it. Both must round-trip through a CSV parser.
- **`tb start` handle capture.** `HANDLE=$(tb start …)` with no flags yields exactly the handle id, no header, no trailing framing.
- **`redacted` visibility.** A vault-stored secret in command output is still redacted, and `redacted` is present and nonzero at level 0.
- **`--plain` alias.** Produces byte-identical output to `--format text`.
- **`--report` completeness.** The spilled file contains the full response even when the caller ran at level 0.
- **Backwards flag.** A single `--verbose` yields level 2.

## Verification criteria

1. `tb run <shell> "false"` at level 0 returns `exit_code` and `diff` and nothing else; no `pane` object, no `command` echo, no `elapsed`.
2. `tb send <pane> "x"` at level 0 does not include a pane screen; `tb send -v` does.
3. `tb status <pane>` includes no `screen` field at any verbosity level; it reports `vault_running` at level 0 and `secrets_available` only at level 1 and above.
4. `tb list` with no flags emits CSV with a header row, and a pane title containing a comma parses correctly.
5. `tb list --format json` emits compact JSON, not pretty-printed.
6. `tb --verbose run …` (boolean form) returns `before` and `after`, matching level 2.
7. A pane whose command output contains a stored secret still reports a nonzero `redacted` at level 0.
8. `tb read --report` at level 0 prints a `report` path in the caller's chosen format, and the JSON file at that path contains the full screen.
9. `HANDLE=$(tb start <pane> "<cmd>")` with no flags captures exactly the handle id.
10. `PaneInfo.host` on an ssh pane is `user@host`; on a local Claude pane it is the local hostname, and the task description appears under `title`.
11. `plugin.json` is at `3.0.0` and SKILL.md contains no reference to a removed field, including `screen`.

## Non-goals

- Changing what tb captures. This tranche changes only what it *reports*.
- Delta or cursor semantics for `read`/`send` — that is tranche B.
- Any agent-pane awareness — that is tranche D′.
- A model-based summarisation layer. Trimming the payload to decision scalars (§2) is as far as this tranche goes; routing captures through a cheap model to summarise them would add an API dependency to a binary that currently has none, and is deferred until there is evidence the trimmed payload is still too big.
