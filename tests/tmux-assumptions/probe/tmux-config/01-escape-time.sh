#!/usr/bin/env bash
# Probe: how does escape-time affect handling of escape sequences?
source /opt/probe/harness.sh

PROBE_NAME="tmux-config/01-escape-time"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Save original escape-time
orig_escape_time="$(tmux show-options -gv escape-time 2>/dev/null || echo 500)"

# Prepare the escape sequence to send (red "test" then reset)
esc_seq="$(printf '\x1b[31mtest\x1b[0m')"

# --- Test with escape-time=0 ---
tmux set-option -g escape-time 0
sleep 0.2

before_0="$(capture_pane)"
send_keys "$PROBE_PANE" "$esc_seq"
send_keys_raw "$PROBE_PANE" Enter
wait_stable "$PROBE_PANE" 2000
after_0="$(capture_pane)"
after_0_esc="$(capture_pane_escapes)"
diff_0="$(compute_diff "$before_0" "$after_0")"

# Clean up: send Enter to get a fresh prompt
send_keys_raw "$PROBE_PANE" Enter
wait_stable "$PROBE_PANE" 2000

# --- Test with escape-time=500 ---
tmux set-option -g escape-time 500
sleep 0.2

before_500="$(capture_pane)"
send_keys "$PROBE_PANE" "$esc_seq"
send_keys_raw "$PROBE_PANE" Enter
wait_stable "$PROBE_PANE" 3000
after_500="$(capture_pane)"
after_500_esc="$(capture_pane_escapes)"
diff_500="$(compute_diff "$before_500" "$after_500")"

# Restore original setting
tmux set-option -g escape-time "$orig_escape_time"

expected_diff=""

emit_result \
    "description=Test escape sequence handling with escape-time=0 vs escape-time=500" \
    "setup=pane at idle shell prompt, testing two escape-time values" \
    "action=For each value: set escape-time, send ESC[31mtest ESC[0m, capture" \
    "capture_before=$before_0" \
    "capture_after=$after_500" \
    "expected_diff=$expected_diff" \
    "notes=escape-time=0: diff=${diff_0}; capture_esc=${after_0_esc} ||| escape-time=500: diff=${diff_500}; capture_esc=${after_500_esc}"
