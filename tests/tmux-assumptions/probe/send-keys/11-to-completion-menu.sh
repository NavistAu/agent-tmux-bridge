#!/usr/bin/env bash
# Probe: trigger tab completion menu, then send literal text.
source /opt/probe/harness.sh

PROBE_NAME="send-keys/11-to-completion-menu"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Type "ls " to set up for completion
send_keys "$PROBE_PANE" "ls "
wait_stable "$PROBE_PANE" 2000

# Capture before triggering completion
before_completion="$(capture_pane)"

# Send Tab Tab to trigger completion menu
send_keys_raw "$PROBE_PANE" Tab Tab
wait_stable "$PROBE_PANE" 3000

# Check if completion menu appeared
after_tab="$(capture_pane)"
completion_diff="$(compute_diff "$before_completion" "$after_tab")"

if [[ -z "$completion_diff" ]]; then
    setup_failed "Tab completion menu did not appear (no change after Tab Tab)"
    exit 0
fi

# Capture before sending literal text
before="$(capture_pane)"

# Send literal text while completion menu is active
send_keys "$PROBE_PANE" "abc"

# Wait for content to stabilize
wait_stable "$PROBE_PANE" 2000

# Capture after
after="$(capture_pane)"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

expected_diff=""

emit_result \
    "description=Send literal text while tab completion menu is active" \
    "setup=pane with 'ls ' typed and completion menu triggered via Tab Tab" \
    "action=tmux send-keys -l 'abc' while completion menu is displayed" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes="
