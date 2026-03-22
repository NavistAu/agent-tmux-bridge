#!/usr/bin/env bash
# Probe: send plain ASCII text via send-keys -l and check if it arrives intact.
source /opt/probe/harness.sh

PROBE_NAME="send-keys/01-literal-text"
TEXT="hello world"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
before="$(capture_pane)"

# Send literal text
send_keys "$PROBE_PANE" "$TEXT"

# Wait for content to stabilize
wait_stable "$PROBE_PANE" 2000

# Capture after
after="$(capture_pane)"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

# Expected: the text appears on the prompt line, nothing else changes
# On first run we don't know what the prompt looks like, so expected_diff
# is left empty — observation mode.
expected_diff=""

emit_result \
    "description=Send plain ASCII 'hello world' via send-keys -l" \
    "setup=pane at idle shell prompt" \
    "action=tmux send-keys -l 'hello world'" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes="
