#!/usr/bin/env bash
# Probe: how does default-terminal affect escape sequences in capture-pane -e?
source /opt/probe/harness.sh

PROBE_NAME="tmux-config/03-default-terminal"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Save original default-terminal
orig_terminal="$(tmux show-options -gv default-terminal 2>/dev/null || echo screen-256color)"

# --- Test with default-terminal=screen-256color ---
tmux set-option -g default-terminal "screen-256color"
sleep 0.2

before_screen="$(capture_pane)"
send_keys "$PROBE_PANE" "ls --color=always"
send_keys_raw "$PROBE_PANE" Enter
wait_stable "$PROBE_PANE" 2000
after_screen="$(capture_pane)"
after_screen_esc="$(capture_pane_escapes)"
after_screen_esc_hex="$(printf '%s' "$after_screen_esc" | hex_encode)"
diff_screen="$(compute_diff "$before_screen" "$after_screen")"

# Clean up prompt
send_keys_raw "$PROBE_PANE" Enter
wait_stable "$PROBE_PANE" 2000

# --- Test with default-terminal=tmux-256color ---
tmux set-option -g default-terminal "tmux-256color"
sleep 0.2

before_tmux="$(capture_pane)"
send_keys "$PROBE_PANE" "ls --color=always"
send_keys_raw "$PROBE_PANE" Enter
wait_stable "$PROBE_PANE" 2000
after_tmux="$(capture_pane)"
after_tmux_esc="$(capture_pane_escapes)"
after_tmux_esc_hex="$(printf '%s' "$after_tmux_esc" | hex_encode)"
diff_tmux="$(compute_diff "$before_tmux" "$after_tmux")"

# Restore original setting
tmux set-option -g default-terminal "$orig_terminal"

expected_diff=""

emit_result \
    "description=Test capture-pane -e output with default-terminal screen-256color vs tmux-256color" \
    "setup=pane at idle shell prompt, testing two default-terminal values" \
    "action=For each value: set default-terminal, send 'ls --color=always', capture with -e" \
    "capture_before=$before_screen" \
    "capture_after=$after_tmux" \
    "expected_diff=$expected_diff" \
    "notes=screen-256color: esc_hex=${after_screen_esc_hex} ||| tmux-256color: esc_hex=${after_tmux_esc_hex}"
