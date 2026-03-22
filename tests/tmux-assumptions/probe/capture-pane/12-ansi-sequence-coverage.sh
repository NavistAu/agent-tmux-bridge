#!/usr/bin/env bash
# Probe: capture with -e flag, extract and categorize all escape sequences found.
# Reports categories (CSI, OSC, charset, etc.) and their counts.
source /opt/probe/harness.sh

PROBE_NAME="capture-pane/12-ansi-sequence-coverage"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture with escapes
escaped="$(capture_pane_escapes)"

# Also capture plain for reference
plain="$(capture_pane)"

# Categorize escape sequences using hex encoding to safely handle binary escapes
escaped_hex="$(printf '%s' "$escaped" | hex_encode)"

# Count CSI sequences (ESC [ ... ) — hex 1b5b
csi_count="$(printf '%s' "$escaped" | grep -oP '\x1b\[' | wc -l || true)"

# Count OSC sequences (ESC ] ... ) — hex 1b5d
osc_count="$(printf '%s' "$escaped" | grep -oP '\x1b\]' | wc -l || true)"

# Count charset sequences (ESC ( or ESC ) )
charset_count="$(printf '%s' "$escaped" | grep -oP '\x1b[\(\)]' | wc -l || true)"

# Count SGR sequences (CSI ... m) — a subset of CSI
sgr_count="$(printf '%s' "$escaped" | grep -oP '\x1b\[[0-9;]*m' | wc -l || true)"

# Count cursor movement (CSI ... H, A, B, C, D, etc.)
cursor_count="$(printf '%s' "$escaped" | grep -oP '\x1b\[[0-9;]*[HABCDJK]' | wc -l || true)"

# Total escape sequences (anything starting with ESC)
total_esc="$(printf '%s' "$escaped" | grep -oP '\x1b' | wc -l || true)"

# Compute diff between plain and escaped
diff_text="$(compute_diff "$plain" "$escaped")"

expected_diff=""

emit_result \
    "description=Capture with -e flag — categorize all escape sequences found" \
    "setup=pane at idle shell prompt" \
    "action=capture-pane -p -e, then categorize escape sequences" \
    "capture_before=$plain" \
    "capture_after=$escaped" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes=total_esc: $total_esc | CSI: $csi_count | OSC: $osc_count | SGR: $sgr_count | cursor: $cursor_count | charset: $charset_count"
