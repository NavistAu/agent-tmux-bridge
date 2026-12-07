# Output, Deltas, Submission Verification & Reports

## Verbosity and output format

**Verbosity** is a ladder, cumulative from level 0 (the default):

| Flag | Level | Adds |
|---|---|---|
| *(none)* | 0 | decision scalars + the primary payload only |
| `-v` | 1 | the current pane screen, where the command has one (e.g. `tb send`'s pre-send screen) |
| `-vv` | 2 | `before`/`after` pane captures |
| `-vvv` | 3 | the full pane object (`title`, `host`, `cmd`, `ns`, `locked`, `id`), timings, capture mechanism detail |

`-v` is a repeatable, short-only count (`-vvv` = level 3; more than three `v`s clamps to 3). `--verbose` is a separate boolean equal to level 2, kept for compatibility — if both are given, the higher wins.

**Format** is `--format text|csv|json` (global flag). `--plain` is a retained alias for `--format text`; an explicit `--format` wins if both are given. Without either, the command's own shape picks the default: `tb list`, `tb find`, and `tb vault list` are CSV (with a header row); every other command is plain text (`key=value` lines, a blank line, then the primary payload verbatim).

**`tb start`'s text output is a bare handle and nothing else — no `handle=` prefix, no framing — at every verbosity level, with or without `--report`.** This is deliberate: `HANDLE=$(tb start <name> "<cmd>")` is the documented way to capture a handle, and any second line would silently corrupt it. Ask for `--format json` if you need `handle` as a JSON field (e.g. alongside a forced-agent-pane `peer`).

Reach for `--format json` whenever you need to parse a field programmatically rather than eyeball it — level 0 in text is meant for you to read directly, not to `jq`.

## Screen deltas: `--as` and `tb watch`

`read`, `send`, `watch`, and `submit` accept `--as <view>` — a name for tb's memory of the last screen it showed *this caller* for *this pane*. Pass a name you've used before and you get the delta since then (`delta=none|append|diff` plus `output`); omit it and tb mints one, returning `view=<name>` in the response for you to thread into the next call. `--full` (on `read`/`send`) returns the whole screen and resets the named view.

**Thread the name or get nothing.** A caller that drops the returned `view` — never passing `--as` again — gets a full screen (or a fresh `delta=none`) every single call, the same cost as before this existed. The mechanism itself is safe under concurrency: two agents driving the same pane hold separate views, and neither steals the other's baseline. Getting the savings is purely a matter of carrying the name forward — tb can't enforce that part.

Measured on a real pane: first `tb read` 7,782 bytes; a second `tb read` against the same view with the screen unchanged, 40 bytes (`delta=none`). A ten-call poll loop drops from roughly 78 KB to 8 KB. Don't expect `delta=append` often against a live terminal, though — a real capture ends on the cursor row, which is itself mutating, so most genuine changes come back as `diff` rather than `append`. `diff` is still far smaller than a whole screen, and `delta=none` — the common case when polling a settled pane — is where most of the saving actually comes from.

**`send` is deliberately asymmetric with `read`/`watch`.** A first `send` on a fresh view returns `delta=none` and an *empty* body — it captures the pre-send screen as the new baseline but does not print it, because `send` is not a read command and dumping a screen on every send defeats the point. `read` and `watch` on a fresh view return the full screen instead, since content is what they're for. Want the pre-send screen anyway? `-v` still returns it.

## Did it actually submit?

**`status=sent` only ever meant "the transmit call succeeded" — it never meant "the pane acted on it."** Some TUIs (verified live against the ratatui-based OpenAI Codex CLI) treat an Enter that arrives immediately after a burst of text as a pasted newline, not a submit keystroke — the text sits unconfirmed in the input box while the old `tb send` reported success and moved on. This is TUI-dependent, not universal (a plain shell always submits; Gemini/antigravity's CLI accepted the identical send fine) — but you can't tell which situation you're in just from `status=sent`.

`tb send` (no `--no-enter`) now composes a verification step automatically and returns `submit_status`: `submitted`, `not_submitted`, or `unclear`. **Check it — don't assume success from `status=sent` alone.** `unclear` is a real, honest outcome (nothing was pending to check, most often after `--no-enter`, or the check genuinely couldn't tell) — never treat it as either success or failure. On `not_submitted`, `tb` does **not** auto-retry (re-sending Enter to a TUI that actually did submit risks firing a second, empty prompt) — decide the remediation yourself: a plain `tb submit <name>` retry, or falling back to whatever the specific TUI expects.

`submit_status` is absent (not present at all) when you passed `--no-enter` — nothing was transmitted yet, so there was nothing to verify. Reach for `tb submit <name>` directly once you're ready to confirm.

## Keeping results out of context: `--report`

Any command accepts `--report`. With it, tb writes the full response (every field, regardless of the verbosity level you asked for) to a `$TMPDIR/tb-reports/*.json` file, and the inline output stays exactly the shape your `--format`/verbosity would otherwise produce, plus two added fields: `report` (the file path) and `tokens_est` (an approximate token count for the spilled payload — treat it as a rough budget signal, not an exact cost). Read or grep that file for the bulky parts (`diff`, `before`, `after`, `output`, `panes`, `matches`) and for pane detail (`title`, `host`, `cmd`, `ns`, `locked`, `id`, `kind`) that inline output only carries at `-vvv`.

`--report` combined with `--format csv` is rejected — CSV has no field to carry the path. `tb start` in text format is exempt from even the `report` line: it stays a bare handle, because a second line would break `HANDLE=$(tb start …)`.

The report format is documented in `../report-structure.json` — read it once so you never jq-probe to discover field names.

Reports older than 1 hour are swept automatically.
