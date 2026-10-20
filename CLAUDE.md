# tmux-claude-bridge

## Toolchain

**mise** manages the toolchain (`mise.toml`): `cargo`, `rustc`, `shellspec` are on PATH via mise shell hooks, and
mise commands work inside the sandbox.

## Pane identity

Panes have two representations:

- `PaneId` (`%N`) — stable within a tmux server's lifetime, never reused. The canonical identity. Defined in `tb-core::pane_id::PaneId` (`src/cli/crates/tb-core/src/pane_id.rs`).
- `session:window.pane` coordinate — unstable (window renumbering, pane reordering, move-pane all shift it). Display-only.

All internal APIs, persisted files (`/tmp/tb-handles/*.json`), and cross-process payloads (vault socket) use `PaneId`. `PaneInfo.id` is the coordinate (for human-readable output); `PaneInfo.stable_id` is the `PaneId`. Functions that target a pane in tmux take `&PaneId`, not `&str` — enforced at compile time.

Persisted `Handle` records also store `server_pid` so that `Handle::load` rejects (and deletes) handles whose tmux server has restarted — `%N` ids reset on restart. `tb start` runs `Handle::gc_stale()` at entry to reap orphans.
