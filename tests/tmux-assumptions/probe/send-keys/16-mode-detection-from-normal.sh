#!/usr/bin/env bash
# Probe: same as 15 but first sends Escape to enter normal mode (vi-mode shells).
# Tests whether the A123 trick detects normal mode correctly.
source /opt/probe/harness.sh

PROBE_NAME="send-keys/16-mode-detection-from-normal"
PROBE_TEXT="A123"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Enter normal mode by sending Escape
send_keys_raw "$PROBE_PANE" Escape
sleep 0.3

# Capture before (should be at prompt in normal mode)
before="$(capture_pane)"

# Send the detection sequence
send_keys "$PROBE_PANE" "$PROBE_TEXT"

# Wait for it to land
wait_stable "$PROBE_PANE" 2000

# Capture after
after="$(capture_pane)"

# Determine mode from what appeared
diff_text="$(compute_diff "$before" "$after")"

detected_mode="unknown"
if echo "$after" | grep -qF "A123"; then
    detected_mode="insert"
elif echo "$after" | grep -qF "123"; then
    detected_mode="normal-entered-insert"
else
    detected_mode="unknown"
fi

# Clean up: remove the typed characters
if [ "$detected_mode" = "insert" ]; then
    send_keys_raw "$PROBE_PANE" BSpace BSpace BSpace BSpace
else
    send_keys_raw "$PROBE_PANE" BSpace BSpace BSpace
fi

# Wait for cleanup to settle
wait_stable "$PROBE_PANE" 2000

# Capture final state
final="$(capture_pane)"
cleanup_diff="$(compute_diff "$before" "$final")"

cleanup_ok="false"
if [ -z "$cleanup_diff" ]; then
    cleanup_ok="true"
fi

emit_result \
    "description=Detect mode after sending Escape (should be normal mode in vi shells)" \
    "setup=pane at idle prompt, Escape sent to enter normal mode" \
    "action=send Escape, then A123, check what appears, backspace to clean up" \
    "capture_before=$before" \
    "capture_after=$final" \
    "diff=$diff_text" \
    "expected_diff=" \
    "notes=detected_mode=$detected_mode; cleanup_ok=$cleanup_ok; after_probe=$after; cleanup_diff=$cleanup_diff"
