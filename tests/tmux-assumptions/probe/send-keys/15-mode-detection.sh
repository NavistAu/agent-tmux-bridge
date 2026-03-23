#!/usr/bin/env bash
# Probe: detect whether the pane is in insert mode or normal mode (vi-mode)
# by sending a known sequence and checking what appears in the diff.
#
# Method:
#   1. Capture before
#   2. Send "A123" via send-keys -l
#   3. Capture after, compute diff
#   4. If diff contains "A123" → was in insert mode (all chars typed as-is)
#   5. If diff contains "123" but not "A123" → was in normal mode
#      (A = append-after-cursor, entered insert mode, then 123 was typed)
#   6. Clean up: backspace 3 times to remove "123", then optionally Escape
#   7. Capture final state to confirm cleanup worked
#
# The probe ends with the pane in insert mode (no Escape sent) unless
# the environment doesn't have vi-mode, in which case it's always insert.
source /opt/probe/harness.sh

PROBE_NAME="send-keys/15-mode-detection"
PROBE_TEXT="A123"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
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

# Clean up: remove the typed characters and end in insert mode.
# In both cases we're now in insert mode (either we were already, or A entered it).
# insert mode: "A123" on line, 4 backspaces
# normal→insert: "123" on line, 3 backspaces
if [ "$detected_mode" = "insert" ]; then
    send_keys_raw "$PROBE_PANE" BSpace BSpace BSpace BSpace
else
    send_keys_raw "$PROBE_PANE" BSpace BSpace BSpace
fi

# Wait for cleanup to settle
wait_stable "$PROBE_PANE" 2000

# Capture final state to verify cleanup
final="$(capture_pane)"
cleanup_diff="$(compute_diff "$before" "$final")"

# Did cleanup restore buffer content? Compare everything except the last line
# (status bar) since mode change legitimately changes it.
before_content="$(echo "$before" | sed '$d')"
final_content="$(echo "$final" | sed '$d')"
if [ "$before_content" = "$final_content" ]; then
    cleanup_ok="true"
else
    cleanup_ok="false"
fi

emit_result \
    "description=Detect vi insert/normal mode by sending A123 and checking diff" \
    "setup=pane at idle prompt, unknown mode" \
    "action=send A123, check what appears, backspace to clean up" \
    "capture_before=$before" \
    "capture_after=$final" \
    "diff=$diff_text" \
    "expected_diff=" \
    "notes=detected_mode=$detected_mode; cleanup_ok=$cleanup_ok; after_probe=$after; cleanup_diff=$cleanup_diff"
