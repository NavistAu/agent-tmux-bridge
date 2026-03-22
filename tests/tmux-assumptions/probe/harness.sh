#!/usr/bin/env bash
set -euo pipefail

# --- Globals with defaults ---
PROBE_NAME="${PROBE_NAME:-unknown}"
PROBE_ENV="${PROBE_ENV:-default}"
PROBE_PANE="${PROBE_PANE:-%0}"

# Used by wait_stable to signal timeout without returning non-zero
WAIT_STABLE_TIMED_OUT=0

# ============================================================
# tmux wrappers
# ============================================================

capture_pane() {
    local pane_id="${1:-$PROBE_PANE}"
    tmux capture-pane -p -t "$pane_id"
}

capture_pane_escapes() {
    local pane_id="${1:-$PROBE_PANE}"
    tmux capture-pane -p -e -t "$pane_id"
}

capture_hex() {
    local pane_id="${1:-$PROBE_PANE}"
    tmux capture-pane -p -t "$pane_id" | hex_encode
}

send_keys() {
    local pane_id="$1"
    local text="$2"
    tmux send-keys -t "$pane_id" -l "$text"
}

send_keys_raw() {
    local pane_id="$1"
    shift
    tmux send-keys -t "$pane_id" "$@"
}

# ============================================================
# Stabilization
# ============================================================

wait_stable() {
    local pane_id="${1:-$PROBE_PANE}"
    local timeout_ms="${2:-2000}"
    local poll_interval_ms=50
    local elapsed_ms=0

    WAIT_STABLE_TIMED_OUT=0

    local prev
    prev="$(tmux capture-pane -p -t "$pane_id")"

    while (( elapsed_ms < timeout_ms )); do
        sleep 0.050
        elapsed_ms=$(( elapsed_ms + poll_interval_ms ))

        local curr
        curr="$(tmux capture-pane -p -t "$pane_id")"

        if [[ "$curr" == "$prev" ]]; then
            return 0
        fi
        prev="$curr"
    done

    WAIT_STABLE_TIMED_OUT=1
    return 0
}

# ============================================================
# Diff
# ============================================================

compute_diff() {
    local before="$1"
    local after="$2"
    diff -u <(printf '%s\n' "$before") <(printf '%s\n' "$after") || true
}

# ============================================================
# Utilities
# ============================================================

hex_encode() {
    if [[ $# -gt 0 ]]; then
        printf '%s' "$1" | xxd -p | tr -d '\n'
    else
        xxd -p | tr -d '\n'
    fi
}

get_tmux_options() {
    local pane_id="${1:-$PROBE_PANE}"
    local escape_time default_terminal allow_passthrough set_clipboard

    escape_time="$(tmux show-options -gv escape-time 2>/dev/null || echo "unknown")"
    default_terminal="$(tmux show-options -gv default-terminal 2>/dev/null || echo "unknown")"
    allow_passthrough="$(tmux show-options -gv allow-passthrough 2>/dev/null || echo "unknown")"
    set_clipboard="$(tmux show-options -gv set-clipboard 2>/dev/null || echo "unknown")"

    jq -n \
        --arg escape_time "$escape_time" \
        --arg default_terminal "$default_terminal" \
        --arg allow_passthrough "$allow_passthrough" \
        --arg set_clipboard "$set_clipboard" \
        '{
            "escape-time": $escape_time,
            "default-terminal": $default_terminal,
            "allow-passthrough": $allow_passthrough,
            "set-clipboard": $set_clipboard
        }'
}

# ============================================================
# JSON output
# ============================================================

emit_result() {
    local description="" setup="" action=""
    local capture_before="" capture_after=""
    local diff_val="" expected_diff="" assumption_holds=""
    local pipe_pane_output="" notes="" status="ok"

    # Parse key=value arguments
    local arg key val
    for arg in "$@"; do
        key="${arg%%=*}"
        val="${arg#*=}"
        case "$key" in
            description)       description="$val" ;;
            setup)             setup="$val" ;;
            action)            action="$val" ;;
            capture_before)    capture_before="$val" ;;
            capture_after)     capture_after="$val" ;;
            diff)              diff_val="$val" ;;
            expected_diff)     expected_diff="$val" ;;
            assumption_holds)  assumption_holds="$val" ;;
            pipe_pane_output)  pipe_pane_output="$val" ;;
            notes)             notes="$val" ;;
            status)            status="$val" ;;
        esac
    done

    # Auto-compute hex values
    local capture_before_hex="" capture_after_hex=""
    if [[ -n "$capture_before" ]]; then
        capture_before_hex="$(printf '%s' "$capture_before" | hex_encode)"
    fi
    if [[ -n "$capture_after" ]]; then
        capture_after_hex="$(printf '%s' "$capture_after" | hex_encode)"
    fi

    # Auto-compute diff if not provided
    if [[ -z "$diff_val" && -n "$capture_before" && -n "$capture_after" ]]; then
        diff_val="$(compute_diff "$capture_before" "$capture_after")"
    fi

    # Auto-determine assumption_holds from diff comparison if not set
    if [[ -z "$assumption_holds" && -n "$diff_val" ]]; then
        if [[ -n "$expected_diff" ]]; then
            if [[ "$diff_val" == "$expected_diff" ]]; then
                assumption_holds="true"
            else
                assumption_holds="false"
            fi
        fi
    fi

    # Auto-compute pipe_pane hex
    local pipe_pane_output_hex=""
    if [[ -n "$pipe_pane_output" ]]; then
        pipe_pane_output_hex="$(printf '%s' "$pipe_pane_output" | hex_encode)"
    fi

    # Query pane_current_command
    local pane_current_command=""
    pane_current_command="$(tmux display-message -p -t "$PROBE_PANE" '#{pane_current_command}' 2>/dev/null || echo "unknown")"

    # Query tmux options
    local tmux_options
    tmux_options="$(get_tmux_options "$PROBE_PANE")"

    # Build JSON with jq
    jq -n \
        --arg probe_name "$PROBE_NAME" \
        --arg probe_env "$PROBE_ENV" \
        --arg description "$description" \
        --arg setup "$setup" \
        --arg action "$action" \
        --arg capture_before "$capture_before" \
        --arg capture_before_hex "$capture_before_hex" \
        --arg capture_after "$capture_after" \
        --arg capture_after_hex "$capture_after_hex" \
        --arg diff "$diff_val" \
        --arg expected_diff "$expected_diff" \
        --arg assumption_holds "$assumption_holds" \
        --arg pipe_pane_output "$pipe_pane_output" \
        --arg pipe_pane_output_hex "$pipe_pane_output_hex" \
        --arg pane_current_command "$pane_current_command" \
        --argjson tmux_options "$tmux_options" \
        --arg notes "$notes" \
        --arg status "$status" \
        --arg timed_out "$WAIT_STABLE_TIMED_OUT" \
        '{
            probe: $probe_name,
            environment: $probe_env,
            description: $description,
            setup: $setup,
            action: $action,
            capture_before: $capture_before,
            capture_before_hex: $capture_before_hex,
            capture_after: $capture_after,
            capture_after_hex: $capture_after_hex,
            diff: $diff,
            expected_diff: $expected_diff,
            assumption_holds: (if $assumption_holds == "true" then true elif $assumption_holds == "false" then false else null end),
            pipe_pane_output: $pipe_pane_output,
            pipe_pane_output_hex: $pipe_pane_output_hex,
            pane_current_command: $pane_current_command,
            tmux_options: $tmux_options,
            notes: $notes,
            status: $status,
            wait_stable_timed_out: ($timed_out == "1")
        }'
}

setup_failed() {
    local reason="${1:-unknown failure}"

    # Query tmux options (best effort)
    local tmux_options
    tmux_options="$(get_tmux_options "$PROBE_PANE" 2>/dev/null || echo '{}')"

    local pane_current_command=""
    pane_current_command="$(tmux display-message -p -t "$PROBE_PANE" '#{pane_current_command}' 2>/dev/null || echo "unknown")"

    jq -n \
        --arg probe_name "$PROBE_NAME" \
        --arg probe_env "$PROBE_ENV" \
        --arg reason "$reason" \
        --arg pane_current_command "$pane_current_command" \
        --argjson tmux_options "$tmux_options" \
        '{
            probe: $probe_name,
            environment: $probe_env,
            description: "",
            setup: "",
            action: "",
            capture_before: "",
            capture_before_hex: "",
            capture_after: "",
            capture_after_hex: "",
            diff: "",
            expected_diff: "",
            assumption_holds: null,
            pipe_pane_output: "",
            pane_current_command: $pane_current_command,
            tmux_options: $tmux_options,
            notes: $reason,
            status: "setup_failure",
            wait_stable_timed_out: false
        }'
}
