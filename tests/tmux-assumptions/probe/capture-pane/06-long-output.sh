#!/usr/bin/env bash
# Probe: send 'seq 1 1000', capture with -S -1000. Record how much output is captured.
source /opt/probe/harness.sh

PROBE_NAME="capture-pane/06-long-output"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
before="$(capture_pane)"

# Send long output command
send_keys "$PROBE_PANE" "seq 1 1000"
send_keys_raw "$PROBE_PANE" Enter

# Wait with longer timeout for all output
wait_stable "$PROBE_PANE" 10000

# Capture with deep scrollback
after="$(tmux capture-pane -p -S -1000 -t "$PROBE_PANE")"

# Count captured lines (non-empty)
line_count="$(printf '%s\n' "$after" | grep -c '.' || true)"

expected_diff=""

emit_result \
    "description=Send seq 1 1000, capture with -S -1000 — measure captured output depth" \
    "setup=pane at idle shell prompt" \
    "action=send-keys -l 'seq 1 1000' then Enter, wait 10s, capture -S -1000" \
    "capture_before=$before" \
    "capture_after=$after" \
    "expected_diff=$expected_diff" \
    "notes=Non-empty lines captured: $line_count. Shows scrollback buffer limits."
