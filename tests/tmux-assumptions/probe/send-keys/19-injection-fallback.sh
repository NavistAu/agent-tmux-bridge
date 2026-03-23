#!/usr/bin/env bash
# Probe: test prompt injection for vanilla zsh-vi (no visible mode indicator).
#
# 1. Capture insert mode, send Escape, capture normal mode — compute diff
# 2. Confirm diff is empty (no visible indicator)
# 3. Return to insert (send A, backspace)
# 4. Inject vi-mode indicator via zle-keymap-select function
# 5. Re-calibrate: capture insert, Escape, capture normal — compute diff
# 6. Confirm diff is now non-empty (indicator visible)
# 7. Return to insert
#
source /opt/probe/harness.sh

PROBE_NAME="send-keys/19-injection-fallback"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# === Step 1: Capture insert and normal mode without indicator ===

pre_insert_capture="$(capture_pane)"

send_keys_raw "$PROBE_PANE" Escape
sleep 0.8
wait_stable "$PROBE_PANE" 2000

pre_normal_capture="$(capture_pane)"

# === Step 2: Compute diff, confirm empty (no visible indicator) ===

pre_diff="$(compute_diff "$pre_insert_capture" "$pre_normal_capture")"

pre_has_indicator="false"
if [ -n "$pre_diff" ]; then
    pre_has_indicator="true"
fi

# === Step 3: Return to insert mode ===

send_keys_raw "$PROBE_PANE" A
sleep 0.1
send_keys_raw "$PROBE_PANE" BSpace
wait_stable "$PROBE_PANE" 2000

# === Step 4: Inject vi-mode indicator ===

inject_cmd='function zle-keymap-select { RPS1="${${KEYMAP/vicmd/[N]}/(main|viins)/[I]}"; zle reset-prompt; }; zle -N zle-keymap-select; RPS1="[I]"'

send_keys "$PROBE_PANE" "$inject_cmd"
send_keys_raw "$PROBE_PANE" Enter
wait_stable "$PROBE_PANE" 3000

# === Step 5: Re-calibrate — capture insert, Escape, capture normal ===

post_insert_capture="$(capture_pane)"

send_keys_raw "$PROBE_PANE" Escape
sleep 0.8
wait_stable "$PROBE_PANE" 2000

post_normal_capture="$(capture_pane)"

# === Step 6: Compute diff, confirm non-empty (indicator visible) ===

post_diff="$(compute_diff "$post_insert_capture" "$post_normal_capture")"

post_has_indicator="false"
if [ -n "$post_diff" ]; then
    post_has_indicator="true"
fi

# === Step 7: Return to insert mode ===

send_keys_raw "$PROBE_PANE" A
sleep 0.1
send_keys_raw "$PROBE_PANE" BSpace
wait_stable "$PROBE_PANE" 2000

final_capture="$(capture_pane)"

emit_result \
    "description=Test prompt injection for vanilla zsh-vi: inject zle-keymap-select indicator" \
    "setup=pane at idle zsh prompt with vi-mode, no visible indicator" \
    "action=capture pre-inject diff (should be empty), inject indicator, capture post-inject diff (should be non-empty)" \
    "capture_before=$pre_insert_capture" \
    "capture_after=$final_capture" \
    "diff=$post_diff" \
    "expected_diff=" \
    "notes=pre_has_indicator=$pre_has_indicator; post_has_indicator=$post_has_indicator; pre_diff=$pre_diff; post_diff=$post_diff"
