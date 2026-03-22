#!/usr/bin/env bash
# Container entrypoint: starts tmux, runs the probe script, exits.
set -euo pipefail

PROBE_SCRIPT="$1"
export PROBE_ENV="${PROBE_ENV:-unknown}"
export PROBE_NAME="${PROBE_NAME:-unknown}"

# Start tmux server
tmux new-session -d -s probe -x 120 -y 40

# Wait for tmux to be ready
sleep 0.5

# Source harness and run probe
export PROBE_PANE="probe:0.0"
bash "$PROBE_SCRIPT"
