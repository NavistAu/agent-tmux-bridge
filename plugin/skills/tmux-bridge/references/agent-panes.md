# Agent Panes

`tb status`/`tb list` classify a pane `agent`, above every other kind, when it resolves to a live Claude Code session in the session registry — `peer` is the name to `SendMessage`. `send`/`read`/`run`/`start`/`watch`/`submit` refuse on it (core rule 2); `signal`/`status`/`list`/`mark`/`unmark`/`clear`/`prune` never check for a peer at all. `watch`/`submit` are guarded for the same reason as the others — watching or driving a pane's screen is exactly what an agent pane should route through `SendMessage` for instead.

## Workflow: discover, message, poll — don't wait on silence

1. `tb status <name>` — if `kind` is `agent`, that's your signal to reach the pane with `SendMessage`, not `tb send`/`read`/`run`/`start`/`watch`/`submit`.
2. `SendMessage`, addressed to `peer` (the session name from step 1).
3. **Do not treat silence as progress.** A blocked agent cannot tell you it is blocked — it just never replies, which looks identical to "still working." Poll `tb status` again and read `peer_status`, `peer_waiting_for`, and `peer_in_state_secs` (all level 0, next to `peer_status`) instead of waiting on a reply that may never come.
4. `peer_waiting_for` present, or a large `peer_in_state_secs`, means the peer is wedged, not busy — say so and get a human, rather than continuing to poll. Real case: a session sat at `waitingFor: "permission prompt"` for `peer_in_state_secs: 150656` (almost 42 hours) with nobody aware, because nothing about a silent pane distinguishes "about to reply" from "stuck since yesterday."
5. Need to know what the peer actually did, off-screen? `peer_transcript` (level 1, `-v`) is the path to its full JSONL transcript — read or grep it directly, no polling required.
6. If the worker runs unattended in `bypassPermissions` mode, set `crossSessionInbound: accept` in its settings first (see below) — otherwise your `SendMessage` sits behind an approval dialog nobody answers.

## `--force`'s second meaning

The global `--force` flag already means "operate on an unregistered pane"; on `send`/`read`/`run`/`start`/`watch`/`submit` it additionally bypasses the agent-pane refusal, driving the pane's screen directly instead of messaging it:

- **`--force` no longer writes to an unregistered pane.** It opens *reads* on a raw `%N`; `send`/`run`/`start`/`submit`/`signal` still require a codeword. It was only ever specced as an admin escape hatch, and it is not one you have.
- **`--force` is not a scope escape.** It does nothing at all to the window scope. An out-of-scope pane refuses with or without it, and no combination of flags changes that — only a grant from the user does.
- It gates only `send`/`read`/`run`/`start`/`watch`/`submit`. `tb signal` is **never** gated, forced or not — sending `C-c`/`Escape` to a stuck agent is legitimate and has no messaging equivalent.
- A forced `tb start` in **text** format still prints only the bare handle — it does NOT show `peer`, even though the send it performs succeeded on an agent pane. That asymmetry is deliberate: `HANDLE=$(tb start …)` breaks on any second line. Pass `--format json` if you need `peer` on a forced `start`.
- Legitimate reasons to force: driving the target session's own TUI menus, or answering a dialog `SendMessage` can't reach.

## Setup: `crossSessionInbound`

A receiving session running in `bypassPermissions` mode holds inbound messages for the user's approval by default — and worker panes commonly run in bypass. If `SendMessage` to a worker pane seems to go nowhere, the worker's own settings need `crossSessionInbound: accept` for unattended driver-to-worker messaging to land.

## Detection limits

**This detection is not exhaustive.** A `kind` other than `agent` does NOT mean the pane isn't a Claude session — only that it isn't *currently resolvable*. A session mid-turn, or running a Claude Code version predating cross-session messaging, has no session-registry entry, so it won't be detected or guarded. Don't treat an absent `peer` as proof a pane is safe to screen-scrape.

**The guard can only ever fire on a marked pane.** An unmarked pane addressed by raw `%N` is rejected by the registration gate ("not registered — use `tb mark` first") before the agent guard is ever reached, and clearing that gate requires `--force` — which also bypasses the guard, per its second meaning above. So a caller reaching for a raw `%N` has already stepped around the guard; only the documented mark-then-use workflow gets its protection.

That hole is closed on the write side: a raw `%N` with `--force` cannot be driven at all, only read, so there is no unguarded write path onto an unmarked pane. Reads on an unmarked pane remain forced-only and ungated by the agent-pane guard — treat an absent `peer` as unproven, not as permission.
