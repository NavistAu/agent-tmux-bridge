#!/bin/bash
# tcb-wrapper.sh — thin wrapper for Claude Code skill integration
# Locates and runs the tcb binary, handling PATH resolution.
set -uo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SKILL_DIR="$(dirname "$SCRIPT_DIR")"

# Look for tcb binary in order:
# 1. $SKILL_DIR/bin/tcb (symlink to release build)
# 2. $SKILL_DIR/src/cli/target/release/tcb (direct release)
# 3. $SKILL_DIR/src/cli/target/debug/tcb (dev build)
# 4. PATH
find_tcb() {
    local bin="$SKILL_DIR/bin/tcb"
    local release="$SKILL_DIR/src/cli/target/release/tcb"
    local debug="$SKILL_DIR/src/cli/target/debug/tcb"

    if [[ -x "$bin" ]]; then
        echo "$bin"
    elif [[ -x "$release" ]]; then
        echo "$release"
    elif [[ -x "$debug" ]]; then
        echo "$debug"
    elif command -v tcb &>/dev/null; then
        command -v tcb
    else
        echo "Error: tcb binary not found" >&2
        echo "Build with: cd $SKILL_DIR/src/cli && cargo build --release" >&2
        exit 1
    fi
}

TCB="$(find_tcb)"
exec "$TCB" "$@"
