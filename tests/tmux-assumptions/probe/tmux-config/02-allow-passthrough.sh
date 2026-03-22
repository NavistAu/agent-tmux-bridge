#!/usr/bin/env bash
# Probe: how does allow-passthrough affect DCS sequence handling?
source /opt/probe/harness.sh

PROBE_NAME="tmux-config/02-allow-passthrough"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Save original allow-passthrough
orig_passthrough="$(tmux show-options -gv allow-passthrough 2>/dev/null || echo off)"

# DCS passthrough sequence
dcs_seq="$(printf '\ePtmux;\e\e[31mtest\e\\')"

# --- Test with allow-passthrough=off ---
tmux set-option -g allow-passthrough off
sleep 0.2

before_off="$(capture_pane)"
send_keys "$PROBE_PANE" "$dcs_seq"
send_keys_raw "$PROBE_PANE" Enter
wait_stable "$PROBE_PANE" 2000
after_off="$(capture_pane)"
after_off_esc="$(capture_pane_escapes)"
diff_off="$(compute_diff "$before_off" "$after_off")"

# Clean up prompt
send_keys_raw "$PROBE_PANE" Enter
wait_stable "$PROBE_PANE" 2000

# --- Test with allow-passthrough=on ---
tmux set-option -g allow-passthrough on
sleep 0.2

before_on="$(capture_pane)"
send_keys "$PROBE_PANE" "$dcs_seq"
send_keys_raw "$PROBE_PANE" Enter
wait_stable "$PROBE_PANE" 2000
after_on="$(capture_pane)"
after_on_esc="$(capture_pane_escapes)"
diff_on="$(compute_diff "$before_on" "$after_on")"

# Restore original setting
tmux set-option -g allow-passthrough "$orig_passthrough"

expected_diff=""

emit_result \
    "description=Test DCS passthrough sequence with allow-passthrough off vs on" \
    "setup=pane at idle shell prompt, testing two allow-passthrough values" \
    "action=For each value: set allow-passthrough, send DCS sequence, capture" \
    "capture_before=$before_off" \
    "capture_after=$after_on" \
    "expected_diff=$expected_diff" \
    "notes=allow-passthrough=off: diff=${diff_off}; capture_esc=${after_off_esc} ||| allow-passthrough=on: diff=${diff_on}; capture_esc=${after_on_esc}"
