#!/usr/bin/env bash
# Probe: send 10 separate send_keys calls with no delay, check ordering and completeness.
source /opt/probe/harness.sh

PROBE_NAME="send-keys/09-rapid-fire"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
before="$(capture_pane)"

# Send 10 separate send_keys calls with no delay
send_keys "$PROBE_PANE" "0"
send_keys "$PROBE_PANE" "1"
send_keys "$PROBE_PANE" "2"
send_keys "$PROBE_PANE" "3"
send_keys "$PROBE_PANE" "4"
send_keys "$PROBE_PANE" "5"
send_keys "$PROBE_PANE" "6"
send_keys "$PROBE_PANE" "7"
send_keys "$PROBE_PANE" "8"
send_keys "$PROBE_PANE" "9"

# Wait for content to stabilize
wait_stable "$PROBE_PANE" 2000

# Capture after
after="$(capture_pane)"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

expected_diff=""

emit_result \
    "description=Send 10 separate send-keys -l calls (digits 0-9) with no delay between them" \
    "setup=pane at idle shell prompt" \
    "action=10x tmux send-keys -l with single digits, no delay" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes=Tests ordering preservation and completeness under rapid-fire sends"
