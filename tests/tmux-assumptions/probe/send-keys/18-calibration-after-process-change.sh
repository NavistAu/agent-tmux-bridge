#!/usr/bin/env bash
# Probe: test that signatures for different processes coexist.
#
# 1. Capture shell signature (last line at idle)
# 2. Start python3 in the pane
# 3. Wait, confirm pane_current_command changed
# 4. Capture python signature (last line)
# 5. Exit python
# 6. Wait for shell to return, confirm process changed back
# 7. Check shell signature still matches current last line
#
source /opt/probe/harness.sh

PROBE_NAME="send-keys/18-calibration-after-process-change"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# === Step 1: Capture shell signature ===

shell_capture="$(capture_pane)"
shell_last_line="$(echo "$shell_capture" | sed '/^[[:space:]]*$/d' | tail -1)"
shell_process="$(tmux display-message -p -t "$PROBE_PANE" '#{pane_current_command}')"

# === Step 2: Start python3 ===

send_keys "$PROBE_PANE" "python3"
send_keys_raw "$PROBE_PANE" Enter
wait_stable "$PROBE_PANE" 3000

# === Step 3: Confirm process changed ===

python_process="$(tmux display-message -p -t "$PROBE_PANE" '#{pane_current_command}')"
process_changed="false"
if [ "$python_process" != "$shell_process" ]; then
    process_changed="true"
fi

# === Step 4: Capture python signature ===

python_capture="$(capture_pane)"
python_last_line="$(echo "$python_capture" | sed '/^[[:space:]]*$/d' | tail -1)"

# === Step 5: Exit python ===

send_keys "$PROBE_PANE" "exit()"
send_keys_raw "$PROBE_PANE" Enter
wait_stable "$PROBE_PANE" 3000

# === Step 6: Confirm shell returned ===

returned_process="$(tmux display-message -p -t "$PROBE_PANE" '#{pane_current_command}')"
process_returned="false"
if [ "$returned_process" = "$shell_process" ]; then
    process_returned="true"
fi

# === Step 7: Check shell signature matches ===

final_capture="$(capture_pane)"
final_last_line="$(echo "$final_capture" | sed '/^[[:space:]]*$/d' | tail -1)"

shell_sig_matches="false"
if [ "$final_last_line" = "$shell_last_line" ]; then
    shell_sig_matches="true"
fi

emit_result \
    "description=Test that process-specific signatures coexist: shell → python3 → shell" \
    "setup=pane at idle shell prompt" \
    "action=capture shell sig, start python3, capture python sig, exit, verify shell sig restored" \
    "capture_before=$shell_capture" \
    "capture_after=$final_capture" \
    "notes=shell_process=$shell_process; python_process=$python_process; process_changed=$process_changed; returned_process=$returned_process; process_returned=$process_returned; shell_last_line=$shell_last_line; python_last_line=$python_last_line; final_last_line=$final_last_line; shell_sig_matches=$shell_sig_matches"
