#!/usr/bin/env bash
# Container entrypoint: starts tmux, runs the probe script, exits.
set -euo pipefail

PROBE_SCRIPT="$1"
export PROBE_ENV="${PROBE_ENV:-unknown}"
export PROBE_NAME="${PROBE_NAME:-unknown}"

# Start tmux server
tmux new-session -d -s probe -x 120 -y 40

export PROBE_PANE="probe:0.0"

# Wait for the shell/program in the pane to be ready.
# Poll capture-pane until content stabilizes — two consecutive identical
# captures 500ms apart. Timeout after 30s (covers p10k gitstatusd download).
TIMEOUT=30
ELAPSED=0
PREV=""
while [ "$ELAPSED" -lt "$TIMEOUT" ]; do
    sleep 0.5
    ELAPSED=$((ELAPSED + 1))
    CURR="$(tmux capture-pane -p -t "$PROBE_PANE" 2>/dev/null || echo "")"
    # Skip captures that contain spinner/loading indicators
    if echo "$CURR" | grep -q "fetching gitstatusd\|Initializing\|\.\. [-\\|/]"; then
        PREV=""
        continue
    fi
    if [ -n "$CURR" ] && [ "$CURR" = "$PREV" ]; then
        break
    fi
    PREV="$CURR"
done

if [ "$ELAPSED" -ge "$TIMEOUT" ]; then
    echo "WARNING: pane did not stabilize within ${TIMEOUT}s" >&2
fi

bash "$PROBE_SCRIPT"
