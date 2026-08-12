#!/usr/bin/env bash
# Integration test entrypoint: builds a tmux layout, then runs the test script.
# The test script is passed as $1 (mounted at runtime).
#
# Layout, shaped by tb's scope model (see tb-core's `scope` module):
#
#   session "test"   window 0   pane 0  -> PANE1     <- same window,   in scope
#                               pane 1  -> PANE2     <- same window,   in scope
#                               pane 2  -> PANE_SELF <- the anchor
#                    window 1   pane 0  -> PANE3     <- same session,  OUT of scope
#   session "other"  window 0   pane 0  -> PANE4     <- other session, OUT of scope
#
# $TMUX_PANE is exported as PANE_SELF's %N — tb reads it to decide which window
# it is anchored to, and without it tb reaches nothing at all, which would make
# every test in the suite see an empty pane list.
#
# The anchor is its OWN pane, not PANE1. A Claude session is never its own peer
# (`session::resolve_peer` returns None for `$TMUX_PANE`), so anchoring on PANE1
# would silently disarm every agent-pane guard test that makes PANE1 a peer.
# PANE1 and PANE2 keep their original coordinates so existing tests are
# untouched.
set -euo pipefail

TEST_SCRIPT="$1"

tmux new-session -d -s test -x 120 -y 40
tmux split-window -t test:0 -h
tmux split-window -t test:0 -v
tmux new-window -t test
tmux new-session -d -s other -x 120 -y 40

# Wait for shells to initialize
sleep 0.5

export PANE1="test:0.0"
export PANE2="test:0.1"
export PANE_SELF="test:0.2"
export PANE3="test:1.0"
export PANE4="other:0.0"

# Stable %N forms, for tests that need to assert on identity rather than
# coordinates.
PANE1_ID="$(tmux display-message -t "$PANE1" -p '#{pane_id}')"
PANE2_ID="$(tmux display-message -t "$PANE2" -p '#{pane_id}')"
PANE3_ID="$(tmux display-message -t "$PANE3" -p '#{pane_id}')"
PANE4_ID="$(tmux display-message -t "$PANE4" -p '#{pane_id}')"
PANE_SELF_ID="$(tmux display-message -t "$PANE_SELF" -p '#{pane_id}')"
export PANE1_ID PANE2_ID PANE3_ID PANE4_ID PANE_SELF_ID

# The anchor. Everything tb can reach is decided from this.
export TMUX_PANE="$PANE_SELF_ID"

bash "$TEST_SCRIPT"
