#!/usr/bin/env bash
# Probe: send non-printing characters (ZWSP, ZWJ, PUA, BEL) via send-keys -l.
source /opt/probe/harness.sh

PROBE_NAME="send-keys/07-nonprinting"
# Zero-width space (U+200B), zero-width joiner (U+200D), PUA char (U+E000), BEL (0x07)
TEXT="$(printf '\xe2\x80\x8b\xe2\x80\x8d\xee\x80\x80\x07')"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before (use hex to detect invisible chars)
before="$(capture_pane)"
before_hex="$(capture_hex)"

# Send literal text with non-printing characters
send_keys "$PROBE_PANE" "$TEXT"

# Wait for content to stabilize
wait_stable "$PROBE_PANE" 2000

# Capture after
after="$(capture_pane)"
after_hex="$(capture_hex)"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

expected_diff=""

emit_result \
    "description=Send non-printing chars: ZWSP (U+200B), ZWJ (U+200D), PUA (U+E000), BEL (0x07)" \
    "setup=pane at idle shell prompt" \
    "action=tmux send-keys -l with zero-width space, zero-width joiner, PUA char, and BEL" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes=Non-printing chars may not be visible in capture_pane text; compare hex captures"
