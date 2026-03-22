#!/usr/bin/env bash
# Probe: start a heredoc (cat <<EOF), then send literal text to the continuation prompt.
source /opt/probe/harness.sh

PROBE_NAME="send-keys/13-to-heredoc-prompt"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Start a heredoc
send_keys "$PROBE_PANE" "cat <<EOF"
send_keys_raw "$PROBE_PANE" Enter

# Wait for continuation prompt
wait_stable "$PROBE_PANE" 3000

# Capture before sending text to heredoc
before="$(capture_pane)"

# Send literal text to the continuation prompt
send_keys "$PROBE_PANE" "hello from heredoc"

# Wait for content to stabilize
wait_stable "$PROBE_PANE" 2000

# Capture after
after="$(capture_pane)"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

expected_diff=""

emit_result \
    "description=Send literal text to a heredoc continuation prompt (cat <<EOF)" \
    "setup=pane at heredoc continuation prompt after 'cat <<EOF' + Enter" \
    "action=tmux send-keys -l 'hello from heredoc' at continuation prompt" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes="
