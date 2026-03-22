#!/usr/bin/env bash
# Probe: send 'echo hello' + Enter, then capture every 50ms for 2s.
# Records timestamps and whether content changed between captures.
source /opt/probe/harness.sh

PROBE_NAME="capture-pane/10-content-stabilization"

# Wait for shell to be ready
wait_stable "$PROBE_PANE" 3000

# Capture before command
before="$(capture_pane)"

# Send command
send_keys "$PROBE_PANE" "echo hello"
send_keys_raw "$PROBE_PANE" Enter

# Poll every 50ms for 2 seconds, recording changes
prev="$before"
samples=""
stabilized_at=""
iterations=40  # 40 * 50ms = 2000ms

for (( i=1; i<=iterations; i++ )); do
    sleep 0.050
    ts="$(date +%s%N)"
    curr="$(capture_pane)"
    if [[ "$curr" != "$prev" ]]; then
        changed="true"
        stabilized_at=""
    else
        changed="false"
        if [[ -z "$stabilized_at" ]]; then
            stabilized_at="$ts"
        fi
    fi
    samples="${samples}${ts}:${changed};"
    prev="$curr"
done

# Final capture
after="$prev"

# Compute diff
diff_text="$(compute_diff "$before" "$after")"

expected_diff=""

emit_result \
    "description=Poll capture every 50ms for 2s after 'echo hello' — measure stabilization time" \
    "setup=pane at idle shell prompt" \
    "action=send-keys -l 'echo hello' then Enter, poll 40 times at 50ms intervals" \
    "capture_before=$before" \
    "capture_after=$after" \
    "diff=$diff_text" \
    "expected_diff=$expected_diff" \
    "notes=samples(ts_ns:changed): $samples | stabilized_at_ns: ${stabilized_at:-never}"
