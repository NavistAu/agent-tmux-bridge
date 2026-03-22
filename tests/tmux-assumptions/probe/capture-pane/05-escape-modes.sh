#!/usr/bin/env bash
# Probe: compare plain capture (-p) vs escape capture (-e). Shows what escapes are stripped.
source /opt/probe/harness.sh

PROBE_NAME="capture-pane/05-escape-modes"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture without escapes (plain)
plain="$(capture_pane)"

# Capture with escapes
escaped="$(capture_pane_escapes)"

# Compute diff
diff_text="$(compute_diff "$plain" "$escaped")"

expected_diff=""

emit_result \
    "description=Compare plain capture (-p) vs escape capture (-p -e)" \
    "setup=pane at idle shell prompt" \
    "action=capture-pane -p vs capture-pane -p -e" \
    "capture_before=$plain" \
    "capture_after=$escaped" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes=capture_before=plain, capture_after=with escapes. Diff shows escape sequences normally stripped."
