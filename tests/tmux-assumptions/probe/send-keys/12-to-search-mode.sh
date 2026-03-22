#!/usr/bin/env bash
# Probe: enter reverse-i-search mode (Ctrl-R), then send literal text.
source /opt/probe/harness.sh

PROBE_NAME="send-keys/12-to-search-mode"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before entering search mode
before_search="$(capture_pane)"

# Send Ctrl-R to enter reverse-i-search
send_keys_raw "$PROBE_PANE" C-r
wait_stable "$PROBE_PANE" 3000

# Check if reverse search activated
after_ctrl_r="$(capture_pane)"
search_diff="$(compute_diff "$before_search" "$after_ctrl_r")"

if [[ -z "$search_diff" ]]; then
    setup_failed "Reverse-i-search did not activate (no change after C-r)"
    exit 0
fi

# Capture before sending literal text
before="$(capture_pane)"

# Send literal text while in reverse search mode
send_keys "$PROBE_PANE" "echo"

# Wait for content to stabilize
wait_stable "$PROBE_PANE" 2000

# Capture after
after="$(capture_pane)"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

expected_diff=""

emit_result \
    "description=Send literal text while in reverse-i-search mode (Ctrl-R)" \
    "setup=pane in reverse-i-search mode after C-r" \
    "action=tmux send-keys -l 'echo' while reverse search is active" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes="
