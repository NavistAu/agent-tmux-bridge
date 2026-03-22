#!/usr/bin/env bash
# Probe: send a 200-character string (longer than 120-col terminal) via send-keys -l.
source /opt/probe/harness.sh

PROBE_NAME="send-keys/08-long-text"
# Generate a 200-character string: repeating pattern
TEXT="$(printf 'ABCDEFGHIJ%.0s' {1..20})"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
before="$(capture_pane)"

# Send literal long text
send_keys "$PROBE_PANE" "$TEXT"

# Wait for content to stabilize
wait_stable "$PROBE_PANE" 2000

# Capture after
after="$(capture_pane)"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

expected_diff=""

emit_result \
    "description=Send 200-character string via send-keys -l (exceeds 120-col terminal width)" \
    "setup=pane at idle shell prompt" \
    "action=tmux send-keys -l with 200-char repeating string" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes=Tests line wrapping behavior when text exceeds terminal width"
