#!/usr/bin/env bash
# Probe: send literal text then Enter key to execute a command.
source /opt/probe/harness.sh

PROBE_NAME="send-keys/04-newline"
TEXT="echo hello"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
before="$(capture_pane)"

# Send literal text
send_keys "$PROBE_PANE" "$TEXT"

# Send Enter to execute
send_keys_raw "$PROBE_PANE" Enter

# Wait for content to stabilize
wait_stable "$PROBE_PANE" 2000

# Capture after
after="$(capture_pane)"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

expected_diff=""

emit_result \
    "description=Send 'echo hello' via send-keys -l then Enter via send-keys to execute" \
    "setup=pane at idle shell prompt" \
    "action=tmux send-keys -l 'echo hello' followed by send-keys Enter" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes="
