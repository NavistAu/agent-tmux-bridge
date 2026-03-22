#!/usr/bin/env bash
# Probe: compare visible-only capture vs capture with scrollback history.
source /opt/probe/harness.sh

PROBE_NAME="capture-pane/04-scrollback-vs-visible"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture visible region only (default)
visible="$(tmux capture-pane -p -t "$PROBE_PANE")"

# Capture with scrollback (up to 500 lines back)
scrollback="$(tmux capture-pane -p -S -500 -t "$PROBE_PANE")"

# Compute diff
diff_text="$(compute_diff "$visible" "$scrollback")"

expected_diff=""

emit_result \
    "description=Compare visible-only capture vs scrollback capture (-S -500)" \
    "setup=pane at idle shell prompt" \
    "action=capture-pane -p vs capture-pane -p -S -500" \
    "capture_before=$visible" \
    "capture_after=$scrollback" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes=capture_before=visible only, capture_after=with scrollback"
