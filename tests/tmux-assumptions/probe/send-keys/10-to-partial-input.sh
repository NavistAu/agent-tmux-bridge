#!/usr/bin/env bash
# Probe: send partial input, wait, then append more text.
source /opt/probe/harness.sh

PROBE_NAME="send-keys/10-to-partial-input"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Send first part of input
send_keys "$PROBE_PANE" "echo "

# Wait for first part to appear
wait_stable "$PROBE_PANE" 2000

# Capture before (with partial input on prompt)
before="$(capture_pane)"

# Send second part
send_keys "$PROBE_PANE" "hello"

# Wait for content to stabilize
wait_stable "$PROBE_PANE" 2000

# Capture after
after="$(capture_pane)"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

expected_diff=""

emit_result \
    "description=Send 'echo ' first, wait, then send 'hello' — tests appending to existing input" \
    "setup=pane with 'echo ' already typed on prompt" \
    "action=tmux send-keys -l 'hello' appended to existing partial input" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes="
