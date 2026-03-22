#!/usr/bin/env bash
# Probe: capture the pane at idle with no action. Record what the prompt looks like.
source /opt/probe/harness.sh

PROBE_NAME="capture-pane/01-idle-prompt"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture the idle pane
capture="$(capture_pane)"

expected_diff=""

emit_result \
    "description=Capture pane at idle — observe prompt appearance" \
    "setup=pane at idle shell prompt" \
    "action=none (capture only)" \
    "capture_before=$capture" \
    "capture_after=" \
    "diff=" \
    "expected_diff=$expected_diff" \
    "notes="
