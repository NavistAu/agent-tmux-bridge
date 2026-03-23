#!/usr/bin/env bash
# Probe: full calibration round-trip test.
#
# 1. Run A123 trick — detect mode, capture insert/normal signatures
# 2. Fast mode check: compare current last line against stored normal signature
#    (we should be in normal mode after calibration phase 2)
# 3. Return to insert mode (send A, backspace)
# 4. Fast mode check: compare against insert signature
# 5. Record: has_indicator, fast_check_insert pass/fail, fast_check_normal pass/fail
#
source /opt/probe/harness.sh

PROBE_NAME="send-keys/17-calibration-round-trip"
PROBE_TEXT="A123"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# === Phase 1: Detect mode and calibrate (same as probe 15) ===

before="$(capture_pane)"

send_keys "$PROBE_PANE" "$PROBE_TEXT"
wait_stable "$PROBE_PANE" 2000
after_probe="$(capture_pane)"

detected_mode="unknown"
if echo "$after_probe" | grep -qF "A123"; then
    detected_mode="insert"
elif echo "$after_probe" | grep -qF "123"; then
    detected_mode="normal"
fi

# Clean up typed chars — we're in insert mode either way
if [ "$detected_mode" = "insert" ]; then
    send_keys_raw "$PROBE_PANE" BSpace BSpace BSpace BSpace
else
    send_keys_raw "$PROBE_PANE" BSpace BSpace BSpace
fi
wait_stable "$PROBE_PANE" 2000

# === Phase 2: Calibrate mode signatures ===
# We are now in insert mode. Capture insert signature.

insert_capture="$(capture_pane)"
insert_last_line="$(echo "$insert_capture" | sed '/^[[:space:]]*$/d' | tail -1)"

# Switch to normal mode
send_keys_raw "$PROBE_PANE" Escape
sleep 0.8
wait_stable "$PROBE_PANE" 2000

normal_capture="$(capture_pane)"
normal_last_line="$(echo "$normal_capture" | sed '/^[[:space:]]*$/d' | tail -1)"

# Compute mode signature diff
mode_signature_diff="$(compute_diff "$insert_capture" "$normal_capture")"

# Determine if there's a visible mode indicator
has_indicator="false"
if [ -n "$mode_signature_diff" ]; then
    has_indicator="true"
fi

# === Phase 3: Fast mode check — should be in normal mode now ===

current_capture="$(capture_pane)"
current_last_line="$(echo "$current_capture" | sed '/^[[:space:]]*$/d' | tail -1)"

fast_check_normal="fail"
if [ "$current_last_line" = "$normal_last_line" ]; then
    fast_check_normal="pass"
fi

# === Phase 4: Return to insert mode (A then backspace) ===

send_keys_raw "$PROBE_PANE" A
sleep 0.1
send_keys_raw "$PROBE_PANE" BSpace
wait_stable "$PROBE_PANE" 2000

# === Phase 5: Fast mode check — should be in insert mode now ===

current_capture2="$(capture_pane)"
current_last_line2="$(echo "$current_capture2" | sed '/^[[:space:]]*$/d' | tail -1)"

fast_check_insert="fail"
if [ "$current_last_line2" = "$insert_last_line" ]; then
    fast_check_insert="pass"
fi

emit_result \
    "description=Full calibration round-trip: detect, calibrate, fast-check normal, return to insert, fast-check insert" \
    "setup=pane at idle prompt, unknown mode" \
    "action=A123 detect, calibrate insert/normal, fast-check normal, A+BSpace, fast-check insert" \
    "capture_before=$before" \
    "capture_after=$current_capture2" \
    "diff=$mode_signature_diff" \
    "expected_diff=" \
    "notes=detected_mode=$detected_mode; has_indicator=$has_indicator; fast_check_normal=$fast_check_normal; fast_check_insert=$fast_check_insert; insert_last_line=$insert_last_line; normal_last_line=$normal_last_line"
