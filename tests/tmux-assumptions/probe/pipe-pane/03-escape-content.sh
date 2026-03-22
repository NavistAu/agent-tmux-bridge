#!/usr/bin/env bash
# Probe: compare pipe-pane raw escape sequences vs capture-pane -e output.
source /opt/probe/harness.sh

PROBE_NAME="pipe-pane/03-escape-content"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before (with escapes)
before="$(capture_pane)"
before_esc="$(capture_pane_escapes)"

# Prepare output file and start pipe-pane
> /tmp/pipe-output
tmux pipe-pane -t "$PROBE_PANE" "cat > /tmp/pipe-output"

# Send command that generates colored output
send_keys "$PROBE_PANE" "ls --color=always"
send_keys_raw "$PROBE_PANE" Enter

# Wait for output to stabilize
wait_stable "$PROBE_PANE" 2000

# Stop pipe-pane
tmux pipe-pane -t "$PROBE_PANE" ""

# Capture after (with escapes)
after="$(capture_pane)"
after_esc="$(capture_pane_escapes)"

# Read pipe output
pipe_output="$(cat /tmp/pipe-output)"

# Compute hex representations for comparison
pipe_hex="$(printf '%s' "$pipe_output" | hex_encode)"
capture_esc_hex="$(printf '%s' "$after_esc" | hex_encode)"

expected_diff=""

emit_result \
    "description=Send 'ls --color=always', compare raw pipe-pane escapes vs capture-pane -e" \
    "setup=pane at idle shell prompt" \
    "action=pipe-pane start, send 'ls --color=always' + Enter, wait_stable, pipe-pane stop" \
    "capture_before=$before" \
    "capture_after=$after" \
    "expected_diff=$expected_diff" \
    "pipe_pane_output=$pipe_output" \
    "notes=pipe_hex: ${pipe_hex}; capture_esc_hex: ${capture_esc_hex}"
