#!/usr/bin/env bash
# Probe: what does pipe-pane capture on an idle pane with no activity?
source /opt/probe/harness.sh

PROBE_NAME="pipe-pane/01-idle"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
before="$(capture_pane)"

# Prepare output file and start pipe-pane
> /tmp/pipe-output
tmux pipe-pane -t "$PROBE_PANE" "cat > /tmp/pipe-output"

# Wait 1 second on idle prompt
sleep 1

# Stop pipe-pane
tmux pipe-pane -t "$PROBE_PANE" ""

# Capture after
after="$(capture_pane)"

# Read pipe output
pipe_output="$(cat /tmp/pipe-output)"

expected_diff=""

emit_result \
    "description=Start pipe-pane on idle pane, wait 1s, stop. Record what comes through." \
    "setup=pane at idle shell prompt" \
    "action=tmux pipe-pane start, sleep 1, pipe-pane stop" \
    "capture_before=$before" \
    "capture_after=$after" \
    "expected_diff=$expected_diff" \
    "pipe_pane_output=$pipe_output" \
    "notes=Idle pane pipe-pane output length: ${#pipe_output} bytes"
