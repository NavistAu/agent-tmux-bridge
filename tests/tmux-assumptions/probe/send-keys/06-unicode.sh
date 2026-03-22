#!/usr/bin/env bash
# Probe: send unicode characters (emoji, CJK, combining) via send-keys -l.
source /opt/probe/harness.sh

PROBE_NAME="send-keys/06-unicode"
# Emoji, CJK, combining character (e + combining acute = é)
TEXT="$(printf '\xf0\x9f\x8e\x89 \xe6\x97\xa5\xe6\x9c\xac\xe8\xaa\x9e \x65\xcc\x81')"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
before="$(capture_pane)"

# Send literal unicode text
send_keys "$PROBE_PANE" "$TEXT"

# Wait for content to stabilize
wait_stable "$PROBE_PANE" 2000

# Capture after
after="$(capture_pane)"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

expected_diff=""

emit_result \
    "description=Send unicode: emoji (party popper), CJK (Japanese), combining char (e + acute)" \
    "setup=pane at idle shell prompt" \
    "action=tmux send-keys -l with emoji, CJK, and combining characters" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes="
