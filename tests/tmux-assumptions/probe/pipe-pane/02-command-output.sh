#!/usr/bin/env bash
# Probe: compare pipe-pane output vs capture-pane output for a simple command.
source /opt/probe/harness.sh

PROBE_NAME="pipe-pane/02-command-output"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
before="$(capture_pane)"

# Prepare output file and start pipe-pane
> /tmp/pipe-output
tmux pipe-pane -t "$PROBE_PANE" "cat > /tmp/pipe-output"

# Send command
send_keys "$PROBE_PANE" "echo hello"
send_keys_raw "$PROBE_PANE" Enter

# Wait for output to stabilize
wait_stable "$PROBE_PANE" 2000

# Stop pipe-pane
tmux pipe-pane -t "$PROBE_PANE" ""

# Capture after
after="$(capture_pane)"

# Read pipe output
pipe_output="$(cat /tmp/pipe-output)"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

expected_diff=""

emit_result \
    "description=Send 'echo hello', compare pipe-pane output vs capture-pane output" \
    "setup=pane at idle shell prompt" \
    "action=pipe-pane start, send 'echo hello' + Enter, wait_stable, pipe-pane stop" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "pipe_pane_output=$pipe_output" \
    "notes=pipe-pane output length: ${#pipe_output}; capture-pane diff length: ${#diff_text}"
