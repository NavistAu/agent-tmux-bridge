#!/usr/bin/env bash
# Probe: send shell metacharacters via send-keys -l and check if they arrive intact.
source /opt/probe/harness.sh

PROBE_NAME="send-keys/02-special-characters"
TEXT='echo "hello" | cat; ls '\''foo'\'' $HOME \n \\'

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

expected_diff=""

emit_result \
    "description=Send shell metacharacters via send-keys -l (quotes, pipe, semicolon, dollar, backslash)" \
    "setup=pane at idle shell prompt" \
    "action=tmux send-keys -l with shell metacharacters" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes="
