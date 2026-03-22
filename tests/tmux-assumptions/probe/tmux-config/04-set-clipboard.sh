#!/usr/bin/env bash
# Probe: how does set-clipboard affect OSC 52 clipboard sequence handling?
source /opt/probe/harness.sh

PROBE_NAME="tmux-config/04-set-clipboard"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Save original set-clipboard
orig_clipboard="$(tmux show-options -gv set-clipboard 2>/dev/null || echo external)"

# OSC 52 clipboard sequence (set clipboard to base64 of "test")
# printf '\e]52;c;dGVzdA==\e\\'
osc52="$(printf '\e]52;c;dGVzdA==\e\\')"

results=""

for val in on off external; do
    tmux set-option -g set-clipboard "$val"
    sleep 0.2

    before="$(capture_pane)"
    before_esc="$(capture_pane_escapes)"

    send_keys "$PROBE_PANE" "$osc52"
    wait_stable "$PROBE_PANE" 2000

    after="$(capture_pane)"
    after_esc="$(capture_pane_escapes)"
    diff_val="$(compute_diff "$before" "$after")"

    results="${results}set-clipboard=${val}: diff_empty=$([ -z "$diff_val" ] && echo yes || echo no); "

    # Clean up: send Enter to get fresh prompt if needed
    send_keys_raw "$PROBE_PANE" Enter
    wait_stable "$PROBE_PANE" 2000
done

# Restore original setting
tmux set-option -g set-clipboard "$orig_clipboard"

# Final capture for the record
final_after="$(capture_pane)"

expected_diff=""

emit_result \
    "description=Test OSC 52 clipboard sequence with set-clipboard on vs off vs external" \
    "setup=pane at idle shell prompt, testing three set-clipboard values" \
    "action=For each value: set set-clipboard, send OSC 52 sequence, capture pane" \
    "capture_before=" \
    "capture_after=$final_after" \
    "expected_diff=$expected_diff" \
    "notes=${results}"
