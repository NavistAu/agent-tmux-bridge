#!/usr/bin/env bash
# Probe: capture, sleep 500ms, capture again. Any diff means scrollback is unstable.
# This is the key p10k test — p10k can rewrite prompt lines asynchronously.
source /opt/probe/harness.sh

PROBE_NAME="capture-pane/03-scrollback-stability"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# First capture
capture1="$(capture_pane)"

# Sleep 500ms
sleep 0.5

# Second capture
capture2="$(capture_pane)"

# Compute diff
diff_text="$(compute_diff "$capture1" "$capture2")"

expected_diff=""

emit_result \
    "description=Capture twice with 500ms gap — detect async prompt rewrites (p10k)" \
    "setup=pane at idle shell prompt, already stable" \
    "action=capture, sleep 500ms, capture again" \
    "capture_before=$capture1" \
    "capture_after=$capture2" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes=Non-empty diff indicates unstable scrollback (e.g. p10k async prompt rewrite)"
