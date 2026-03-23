#!/usr/bin/env bash
# Integration test entrypoint: starts tmux with 2 panes, runs the test script.
# The test script is passed as $1 (mounted at runtime).
# Pane IDs are exported as PANE1 and PANE2.
set -euo pipefail

TEST_SCRIPT="$1"

# Start tmux with a session and two panes
tmux new-session -d -s test -x 120 -y 40
tmux split-window -t test -h

# Wait for shells to initialize
sleep 0.5

export PANE1="test:0.0"
export PANE2="test:0.1"

bash "$TEST_SCRIPT"
