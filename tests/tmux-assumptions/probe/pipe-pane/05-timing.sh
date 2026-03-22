#!/usr/bin/env bash
# Probe: measure timing of pipe-pane output capture.
source /opt/probe/harness.sh

PROBE_NAME="pipe-pane/05-timing"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
before="$(capture_pane)"

# Record timestamps around each operation
ts_before_start="$(date +%s%N)"

# Prepare output file and start pipe-pane
> /tmp/pipe-output
tmux pipe-pane -t "$PROBE_PANE" "cat > /tmp/pipe-output"

ts_after_start="$(date +%s%N)"

# Send command
send_keys "$PROBE_PANE" "echo hello"
send_keys_raw "$PROBE_PANE" Enter

ts_after_send="$(date +%s%N)"

# Wait for output to stabilize
wait_stable "$PROBE_PANE" 2000

ts_after_stable="$(date +%s%N)"

# Stop pipe-pane
tmux pipe-pane -t "$PROBE_PANE" ""

ts_after_stop="$(date +%s%N)"

# Capture after
after="$(capture_pane)"

# Read pipe output
pipe_output="$(cat /tmp/pipe-output)"

expected_diff=""

emit_result \
    "description=Measure timing of pipe-pane capture relative to send-keys" \
    "setup=pane at idle shell prompt" \
    "action=timestamp, start pipe-pane, timestamp, send echo hello, timestamp, wait_stable, timestamp, stop, timestamp" \
    "capture_before=$before" \
    "capture_after=$after" \
    "expected_diff=$expected_diff" \
    "pipe_pane_output=$pipe_output" \
    "notes=ts_before_start: ${ts_before_start}; ts_after_start: ${ts_after_start}; ts_after_send: ${ts_after_send}; ts_after_stable: ${ts_after_stable}; ts_after_stop: ${ts_after_stop}"
