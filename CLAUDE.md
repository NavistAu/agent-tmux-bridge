# tmux-claude-bridge

## Toolchain

This project uses **mise** for toolchain management (see `mise.toml`).

- All mise commands (`mise install`, `mise exec`, `mise ls`, etc.) work inside the sandbox
- Tools activated via mise shell hooks are on PATH — use `cargo`, `rustc`, `shellspec`, etc. directly
- `mise exec -- <cmd>` also works if needed
- Run `mise install` if a required tool version is missing
