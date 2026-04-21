# tmux-claude-bridge

## Toolchain

This project uses **mise** for toolchain management (see `mise.toml`).

- All mise commands (`mise install`, `mise exec`, `mise ls`, etc.) work inside the sandbox
- Tools activated via mise shell hooks are on PATH — use `cargo`, `rustc`, `shellspec`, etc. directly
- `mise exec -- <cmd>` also works if needed
- Run `mise install` if a required tool version is missing

## Pane identity invariant

Panes have two representations:

- `PaneId` (`%N`) — stable within a tmux server's lifetime, never reused. This is the canonical identity. Defined in `tb-core::pane_id::PaneId`.
- `session:window.pane` coordinate — unstable (window renumbering, pane reordering, move-pane all shift it). Display-only.

All internal APIs, persisted files (`/tmp/tb-handles/*.json`), and cross-process payloads (vault socket) use `PaneId`. `PaneInfo.id` is the coordinate (for human-readable output); `PaneInfo.stable_id` is the `PaneId`. Functions that target a pane in tmux take `&PaneId`, not `&str` — this is enforced at compile time.

Persisted `Handle` records also store `server_pid` so that `Handle::load` rejects (and deletes) handles whose tmux server has restarted — `%N` ids reset on restart and would otherwise silently alias to different panes. `tb start` runs `Handle::gc_stale()` at entry to reap orphans.

When adding a new persistence path or inter-process channel that references a pane, use `PaneId`. Never persist the coordinate form.
