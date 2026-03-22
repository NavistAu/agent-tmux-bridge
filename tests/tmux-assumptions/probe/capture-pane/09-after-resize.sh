#!/usr/bin/env bash
# Probe: capture before and after pane resize. Shows how resize affects capture content.
source /opt/probe/harness.sh

PROBE_NAME="capture-pane/09-after-resize"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before
before="$(capture_pane)"

# Resize the pane
tmux resize-pane -t "$PROBE_PANE" -x 80 -y 24

# Wait for resize effects to settle
wait_stable "$PROBE_PANE" 3000

# Capture after
after="$(capture_pane)"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

expected_diff=""

emit_result \
    "description=Capture before/after resize-pane to 80x24 — observe resize effects" \
    "setup=pane at idle shell prompt" \
    "action=tmux resize-pane -t \$PROBE_PANE -x 80 -y 24" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes="
