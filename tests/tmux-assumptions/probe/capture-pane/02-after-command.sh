#!/usr/bin/env bash
# Probe: send 'echo hello' + Enter, wait for stabilization, capture before/after.
source /opt/probe/harness.sh

PROBE_NAME="capture-pane/02-after-command"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
before="$(capture_pane)"

# Send command
send_keys "$PROBE_PANE" "echo hello"
send_keys_raw "$PROBE_PANE" Enter

# Wait for output to stabilize
wait_stable "$PROBE_PANE" 3000

# Capture after
after="$(capture_pane)"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

expected_diff=""

emit_result \
    "description=Capture before/after 'echo hello' — observe command output in pane" \
    "setup=pane at idle shell prompt" \
    "action=send-keys -l 'echo hello' then send-keys Enter" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes="
