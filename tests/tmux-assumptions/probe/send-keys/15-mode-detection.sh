#!/usr/bin/env bash
# Probe: detect whether the pane is in insert mode or normal mode (vi-mode),
# calibrate what each mode looks like on screen, and finish in insert mode.
#
# Phase 1 — Detect current mode:
#   1. Capture before
#   2. Send "A123" via send-keys -l
#   3. If diff contains "A123" → was in insert mode
#   4. If diff contains "123" but not "A123" → was in normal mode
#      (A = append-after-cursor, entered insert mode, then 123 was typed)
#   5. Backspace to clean up (4 if insert, 3 if normal)
#   → We are now in insert mode regardless of starting mode
#
# Phase 2 — Calibrate mode signatures:
#   6. Capture in known insert mode (insert_signature)
#   7. Send Escape
#   8. Capture in known normal mode (normal_signature)
#   9. Diff between them = the visual indicator of mode change
#   → We are now in normal mode
#
# Phase 3 — Return to insert mode:
#   10. Send "i" to re-enter insert mode
#   11. Capture to confirm
#   → Pane is in insert mode (deterministic end state)
#
source /opt/probe/harness.sh

PROBE_NAME="send-keys/15-mode-detection"
PROBE_TEXT="A123"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# === Phase 1: Detect current mode ===

before="$(capture_pane)"

send_keys "$PROBE_PANE" "$PROBE_TEXT"
wait_stable "$PROBE_PANE" 2000
after_probe="$(capture_pane)"

detection_diff="$(compute_diff "$before" "$after_probe")"

detected_mode="unknown"
if echo "$after_probe" | grep -qF "A123"; then
    detected_mode="insert"
elif echo "$after_probe" | grep -qF "123"; then
    detected_mode="normal"
else
    detected_mode="unknown"
fi

# Clean up typed chars — we're in insert mode either way
if [ "$detected_mode" = "insert" ]; then
    send_keys_raw "$PROBE_PANE" BSpace BSpace BSpace BSpace
else
    send_keys_raw "$PROBE_PANE" BSpace BSpace BSpace
fi
wait_stable "$PROBE_PANE" 2000

# Verify cleanup restored buffer content (exclude status line)
cleaned="$(capture_pane)"
before_content="$(echo "$before" | sed '$d')"
cleaned_content="$(echo "$cleaned" | sed '$d')"
if [ "$before_content" = "$cleaned_content" ]; then
    cleanup_ok="true"
else
    cleanup_ok="false"
fi

# === Phase 2: Calibrate mode signatures ===
# We are now in insert mode. Capture what insert mode looks like.

insert_capture="$(capture_pane)"

# Switch to normal mode
# Note: tmux escape-time (default 500ms) delays Escape delivery.
# We must wait longer than escape-time before capturing.
send_keys_raw "$PROBE_PANE" Escape
sleep 0.8
wait_stable "$PROBE_PANE" 2000

normal_capture="$(capture_pane)"

# The diff between insert and normal captures is the mode signature
mode_signature_diff="$(compute_diff "$insert_capture" "$normal_capture")"

# === Phase 3: Return to insert mode ===

send_keys "$PROBE_PANE" "i"
sleep 0.1
wait_stable "$PROBE_PANE" 2000

final="$(capture_pane)"

# Confirm we're back in insert mode — should match insert_capture
final_content="$(echo "$final" | sed '$d')"
insert_content="$(echo "$insert_capture" | sed '$d')"
if [ "$final_content" = "$insert_content" ]; then
    final_mode="insert"
else
    final_mode="unknown"
fi

emit_result \
    "description=Detect mode, calibrate insert/normal signatures, finish in insert mode" \
    "setup=pane at idle prompt, unknown mode" \
    "action=A123 detect, backspace cleanup, capture insert, Escape, capture normal, i to return" \
    "capture_before=$before" \
    "capture_after=$final" \
    "diff=$detection_diff" \
    "expected_diff=" \
    "notes=detected_mode=$detected_mode; cleanup_ok=$cleanup_ok; final_mode=$final_mode; insert_last_line=$(echo "$insert_capture" | tail -1); normal_last_line=$(echo "$normal_capture" | tail -1); mode_signature_diff=$mode_signature_diff"
