#!/usr/bin/env bash
# Probe: capture at idle, analyze which line the prompt is on.
# Checks if it's the last non-empty line. Records line number and content.
source /opt/probe/harness.sh

PROBE_NAME="capture-pane/11-prompt-detection"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture the idle pane
capture="$(capture_pane)"

# Find the last non-empty line number and content
last_nonempty_line=""
last_nonempty_num=0
line_num=0
while IFS= read -r line; do
    line_num=$(( line_num + 1 ))
    if [[ -n "${line// /}" ]]; then
        last_nonempty_line="$line"
        last_nonempty_num=$line_num
    fi
done <<< "$capture"

# Count total lines
total_lines=$line_num

expected_diff=""

emit_result \
    "description=Capture at idle — detect prompt line position and content" \
    "setup=pane at idle shell prompt" \
    "action=none (capture and analyze)" \
    "capture_before=$capture" \
    "capture_after=" \
    "diff=" \
    "expected_diff=$expected_diff" \
    "notes=last_nonempty_line_num: $last_nonempty_num / $total_lines | content: $last_nonempty_line"
