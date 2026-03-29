#!/bin/bash
# tb-wrapper.sh — thin wrapper for Claude Code skill integration
# Locates and runs the tb binary, handling PATH resolution.
set -uo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SKILL_DIR="$(dirname "$SCRIPT_DIR")"

# Look for tb binary in order:
# 1. $SKILL_DIR/bin/tb (symlink to release build)
# 2. $SKILL_DIR/src/cli/target/release/tb (direct release)
# 3. $SKILL_DIR/src/cli/target/debug/tb (dev build)
# 4. PATH
find_tb() {
    local bin="$SKILL_DIR/bin/tb"
    local release="$SKILL_DIR/src/cli/target/release/tb"
    local debug="$SKILL_DIR/src/cli/target/debug/tb"

    if [[ -x "$bin" ]]; then
        echo "$bin"
    elif [[ -x "$release" ]]; then
        echo "$release"
    elif [[ -x "$debug" ]]; then
        echo "$debug"
    elif command -v tb &>/dev/null; then
        command -v tb
    else
        echo "Error: tb binary not found" >&2
        echo "Build with: cd $SKILL_DIR/src/cli && cargo build --release" >&2
        exit 1
    fi
}

TB="$(find_tb)"
exec "$TB" "$@"
