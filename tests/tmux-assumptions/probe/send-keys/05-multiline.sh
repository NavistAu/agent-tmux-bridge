#!/usr/bin/env bash
# Probe: send text containing a literal newline character via send-keys -l.
source /opt/probe/harness.sh

PROBE_NAME="send-keys/05-multiline"
TEXT="$(printf 'line one\nline two')"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
before="$(capture_pane)"

# Send literal text with embedded newline
send_keys "$PROBE_PANE" "$TEXT"

# Wait for content to stabilize
wait_stable "$PROBE_PANE" 2000

# Capture after
after="$(capture_pane)"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

expected_diff=""

emit_result \
    "description=Send text with embedded literal newline via send-keys -l" \
    "setup=pane at idle shell prompt" \
    "action=tmux send-keys -l 'line one\\nline two'" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes=Newline constructed via printf to embed a real 0x0a byte"
