#!/usr/bin/env bash
# Probe: send 'sleep 5' + Enter, immediately capture without wait_stable.
# Records what appears during command execution and pane_current_command.
source /opt/probe/harness.sh

PROBE_NAME="capture-pane/07-mid-command"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
before="$(capture_pane)"

# Send a long-running command
send_keys "$PROBE_PANE" "sleep 5"
send_keys_raw "$PROBE_PANE" Enter

# Brief pause to let the command start (but not finish)
sleep 0.2

# Capture immediately — command should still be running
after="$(capture_pane)"

# Record pane_current_command while sleep is running
running_cmd="$(tmux display-message -p -t "$PROBE_PANE" '#{pane_current_command}' 2>/dev/null || echo "unknown")"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

expected_diff=""

emit_result \
    "description=Capture during 'sleep 5' execution — observe mid-command pane state" \
    "setup=pane at idle shell prompt" \
    "action=send-keys -l 'sleep 5' then Enter, sleep 0.2, capture" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes=pane_current_command during sleep: $running_cmd"
