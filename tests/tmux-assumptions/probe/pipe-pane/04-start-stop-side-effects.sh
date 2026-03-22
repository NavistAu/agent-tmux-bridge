#!/usr/bin/env bash
# Probe: does starting/stopping pipe-pane affect the pane display?
source /opt/probe/harness.sh

PROBE_NAME="pipe-pane/04-start-stop-side-effects"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture 1: before pipe-pane
cap1="$(capture_pane)"

# Start pipe-pane
> /tmp/pipe-output
tmux pipe-pane -t "$PROBE_PANE" "cat > /tmp/pipe-output"
sleep 0.1

# Capture 2: while pipe-pane is running
cap2="$(capture_pane)"

# Stop pipe-pane
tmux pipe-pane -t "$PROBE_PANE" ""
sleep 0.1

# Capture 3: after pipe-pane stopped
cap3="$(capture_pane)"

# Compute diffs
diff_1_2="$(compute_diff "$cap1" "$cap2")"
diff_2_3="$(compute_diff "$cap2" "$cap3")"
diff_1_3="$(compute_diff "$cap1" "$cap3")"

expected_diff=""

emit_result \
    "description=Check if pipe-pane start/stop affects pane display" \
    "setup=pane at idle shell prompt" \
    "action=capture, start pipe-pane, capture, stop pipe-pane, capture, diff all three" \
    "capture_before=$cap1" \
    "capture_after=$cap3" \
    "diff=$diff_1_3" \
    "expected_diff=$expected_diff" \
    "notes=diff_before_vs_during: ${diff_1_2:-<empty>}; diff_during_vs_after: ${diff_2_3:-<empty>}; diff_before_vs_after: ${diff_1_3:-<empty>}"
