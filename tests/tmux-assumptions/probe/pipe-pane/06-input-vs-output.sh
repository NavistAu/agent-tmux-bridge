#!/usr/bin/env bash
# Probe: does pipe-pane capture typed input (send-keys without Enter) or only program output?
source /opt/probe/harness.sh

PROBE_NAME="pipe-pane/06-input-vs-output"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
before="$(capture_pane)"

# Prepare output file and start pipe-pane
> /tmp/pipe-output
tmux pipe-pane -t "$PROBE_PANE" "cat > /tmp/pipe-output"

# Send text without Enter — just type, don't execute
send_keys "$PROBE_PANE" "hello"

# Wait for content to stabilize
wait_stable "$PROBE_PANE" 2000

# Stop pipe-pane
tmux pipe-pane -t "$PROBE_PANE" ""

# Capture after
after="$(capture_pane)"

# Read pipe output
pipe_output="$(cat /tmp/pipe-output)"

expected_diff=""

emit_result \
    "description=Send text via send-keys without Enter, check if typed input appears in pipe-pane" \
    "setup=pane at idle shell prompt" \
    "action=pipe-pane start, send-keys -l 'hello' (no Enter), wait_stable, pipe-pane stop" \
    "capture_before=$before" \
    "capture_after=$after" \
    "expected_diff=$expected_diff" \
    "pipe_pane_output=$pipe_output" \
    "notes=Typed 'hello' without Enter. pipe-pane output length: ${#pipe_output}. Contains 'hello': $(if echo "$pipe_output" | grep -q 'hello'; then echo yes; else echo no; fi)"
