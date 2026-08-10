# tb — Peer heartbeat and transcript path (tranche E)

Date: 2026-08-11
Status: Implemented

## Problem

An agent that gets blocked never replies. Silence is indistinguishable from progress: a caller driving another Claude Code session over `SendMessage` has no way to tell "still working" from "wedged" just by the absence of a reply.

Observed live on this machine while designing this tranche, via the session registry tranche D′ (`docs/superpowers/specs/2026-08-09-tb-agent-pane-routing-design.md`) already reads:

```
example-proj-9a   status=waiting   waitingFor='permission prompt'   in-state=150656s
```

That session had been blocked on a permission prompt for **nearly 42 hours** and nobody knew, because a blocked agent cannot tell you it is blocked — it can only fail to reply, which looks exactly like a session mid-turn.

Claude Code already publishes the answer in its own session registry (`session.rs`, added in tranche D′). `tb` parsed that file and **discarded the two fields that mattered most**: `waitingFor` and `statusUpdatedAt`. `session::Session` carried only `name`, `status`, `session_id`, `kind`, `cwd`.

Separately, the registry gives a caller no way to see what the peer actually *did* short of asking it (which is the very channel that may be blocked) or scraping its screen (which tb's whole agent-pane guard exists to prevent, per tranche D′ §4). Each session writes a full JSONL transcript to disk regardless of whether it can currently reply.

## The three registry fields

Verified live, alongside the fields tranche D′ already documented:

| Field | Type | Meaning |
|---|---|---|
| `status` | string | `idle`, `shell`, `waiting` — open set, already parsed pre-tranche-E |
| `waitingFor` | string or null | **what it is blocked on**, e.g. `"permission prompt"` — new to tranche E |
| `statusUpdatedAt` | epoch millis | when `status` last changed — new to tranche E |

Both new fields are treated as optional and degrade silently when absent or `null` — `session.rs`'s module doc already warns "the schema has already drifted once under this project," and tranche D′'s own doc comment on `RegistryEntry` flagged `statusUpdatedAt`/`waitingFor` as fields that existed in live entries but were deliberately left undeclared at the time. Tranche E declares them, `Option`-typed, no `deny_unknown_fields`, consistent with every other field on `RegistryEntry`.

Together, `peer_waiting_for` and `peer_in_state_secs` (derived from `statusUpdatedAt`, computed at render time rather than stored) turn "it hasn't replied" into "it has been blocked on a permission prompt for 150656 seconds" for roughly a hundred bytes of JSON. That is the entire point of the tranche: a caller polls `tb status` instead of reading a 7.8 KB screen (the same order-of-magnitude cost tranche B's screen-delta work was built to avoid) or, worse, guessing.

## Transcript lookup: scan, don't compute the slug

Each session writes its full turn-by-turn history to:

```
~/.claude/projects/<cwd-slug>/<sessionId>.jsonl
```

**The `<cwd-slug>` mangling is lossy and undocumented.** Empirically, `/home/alice/ws/example.proj` becomes `-home-alice-ws-example-proj` — both `/` and `.` collapse to `-`. That collision is not reversible: `/home/alice/ws/example.proj` and a hypothetical `/home/alice/ws/example-proj` would mangle to the identical slug, so there is no function from slug back to path, and therefore no way to compute the directory tb would need to open the file directly.

The fix taken: **do not compute the slug.** `session::resolve_transcript(session_id)` instead scans `<config_dir>/projects/*/` — one level of `read_dir`, non-recursive — for a file literally named `<session_id>.jsonl`. `session_id` is a UUID, so it is unique across every project directory; the first (and only) match is unambiguous. Verified working for all four live sessions checked during implementation. A missing `projects/` directory, an unreadable entry, or no matching file all degrade to `None`, the same silent-degrade rule the rest of `session.rs` already follows for the registry scan itself.

This gives a caller the peer's full off-screen history — no ANSI, no wrapping, no chrome, no risk of tripping the agent-pane guard by reading the pane directly — via `Read` or `Grep` on the resolved path, without a round trip through `SendMessage` and without touching the pane at all.

## Field-to-level assignment

Following `output.rs`'s established `Render` ladder (level 0 = decision scalars, level 1+ = detail a caller asks for deliberately):

| Field | Level | Rationale |
|---|---|---|
| `peer_waiting_for` | 0, next to `peer_status` | An open string, verbatim from the registry, never a closed enum — the registry has already added fields tb didn't expect once. This is exactly the kind of thing a caller branches on immediately: present at all means "wedged," not "idle." |
| `peer_in_state_secs` | 0, next to `peer_status` | Integer seconds since `statusUpdatedAt`, computed at render time (not stored) so it reflects "now," not "when the registry file was last written." `Scalar::Int`, never a stringified number — the codebase's existing rule for every numeric field. |
| `peer_transcript` | 1 (`-v`) | A path a caller follows *deliberately*, via a separate `Read`/`Grep` call — not a decision scalar a caller branches on inline, unlike `peer_waiting_for`. Joins `session_id`/`peer_cwd`, the other level-1 peer detail fields tranche D′ already established. |

Both level-0 additions are **omitted when their registry source is absent**, not rendered as `Scalar::Null`. This differs from `peer_status`'s own `opt_cell` (which keeps the key present-but-null so JSON shape never depends on registry content) and instead matches `WatchResponse.matched`'s precedent: on a single-response struct, "the registry didn't report this" and "there is nothing to report" are the same fact, so the key simply doesn't appear. `peer_transcript` follows the same omit-not-null rule when no transcript file is found.

These fields land in the two places `session::Session` already reaches at level 0/1: `extend_peer` (covers `tb status` unconditionally, and `send`/`read`/`run`/`start`/`watch` when `--force` bypassed the agent-pane guard) and `AgentGuardErrorResponse` (the guard's own refusal, which already carried `peer`/`peer_status` and, at level 1, `session_id`/`peer_cwd` — the heartbeat and transcript fields join the same two ladders rather than inventing a third).

## Non-goals

- **Changing how the registry scan itself works.** Tranche E adds two fields to the existing `RegistryEntry`/`Session` parse; the scan, cache, and reachability rules from tranche D′ are untouched.
- **Following the transcript live.** `peer_transcript` returns a path, once, at the moment of the call — not a tail/watch primitive. A caller wanting to know what changed re-resolves it (cheap: a UUID-named file doesn't move) and re-reads.
- **A closed enum for `waitingFor`.** Same reasoning as `status` in tranche D′: the registry is undocumented and already known to drift, so an unrecognised value must resolve and report verbatim rather than being rejected or normalized.
