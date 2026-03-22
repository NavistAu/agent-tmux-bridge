#!/usr/bin/env bash
# Probe: capture before and after 'clear' command. Shows what clear does to pane content.
source /opt/probe/harness.sh

PROBE_NAME="capture-pane/08-after-clear"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
before="$(capture_pane)"

# Send clear command
send_keys "$PROBE_PANE" "clear"
send_keys_raw "$PROBE_PANE" Enter

# Wait for clear to take effect
wait_stable "$PROBE_PANE" 3000

# Capture after
after="$(capture_pane)"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

expected_diff=""

emit_result \
    "description=Capture before/after 'clear' — observe effect on pane content" \
    "setup=pane at idle shell prompt" \
    "action=send-keys -l 'clear' then Enter" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes="
