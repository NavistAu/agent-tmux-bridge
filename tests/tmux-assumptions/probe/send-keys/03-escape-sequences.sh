#!/usr/bin/env bash
# Probe: send CSI color escape sequence via send-keys -l and check if escape bytes survive.
source /opt/probe/harness.sh

PROBE_NAME="send-keys/03-escape-sequences"
TEXT="$(printf '\x1b[31mred\x1b[0m')"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
before="$(capture_pane)"

# Send literal text containing escape sequences
send_keys "$PROBE_PANE" "$TEXT"

# Wait for content to stabilize
wait_stable "$PROBE_PANE" 2000

# Capture after
after="$(capture_pane)"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

expected_diff=""

emit_result \
    "description=Send CSI color escape sequence (ESC[31m red ESC[0m) via send-keys -l" \
    "setup=pane at idle shell prompt" \
    "action=tmux send-keys -l with ANSI color escape sequence" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes="
