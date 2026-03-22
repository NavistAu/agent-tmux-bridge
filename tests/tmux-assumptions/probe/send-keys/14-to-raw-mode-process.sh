#!/usr/bin/env bash
# Probe: send literal text (same as 01) — designed for raw-mode process environments.
source /opt/probe/harness.sh

PROBE_NAME="send-keys/14-to-raw-mode-process"
TEXT="hello world"

# Wait for shell/process to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
before="$(capture_pane)"

# Send literal text
send_keys "$PROBE_PANE" "$TEXT"

# Wait for content to stabilize
wait_stable "$PROBE_PANE" 2000

# Capture after
after="$(capture_pane)"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

expected_diff=""

emit_result \
    "description=Send plain ASCII 'hello world' via send-keys -l (for raw-mode process environments)" \
    "setup=pane with raw-mode process running (cat, python, vim, etc.)" \
    "action=tmux send-keys -l 'hello world'" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes=Same text as probe 01 but environment context differs (raw-mode process vs idle shell)"
