#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
RESULTS_DIR="$SCRIPT_DIR/results"
MATRIX="$RESULTS_DIR/matrix.json"

if [[ ! -f "$MATRIX" ]]; then
    echo "Error: $MATRIX not found. Run run-probes.sh first." >&2
    exit 1
fi

# ============================================================
# matrix.md — grid of probe results across environments
# ============================================================

generate_matrix_md() {
    local outfile="$RESULTS_DIR/matrix.md"

    # Extract sorted unique environments and probes
    local envs probes
    envs="$(jq -r '.results[].environment' "$MATRIX" | sort -u)"
    probes="$(jq -r '.results[].probe' "$MATRIX" | sort -u)"

    # Build header row
    local header="| Probe |"
    local sep="|-------|"
    local env_name
    while IFS= read -r env_name; do
        header="$header $env_name |"
        sep="$sep------|"
    done <<< "$envs"

    {
        echo "# Assumption Matrix"
        echo ""
        echo "Generated: $(jq -r '.timestamp' "$MATRIX")"
        echo ""
        echo "$header"
        echo "$sep"

        # One row per probe
        local probe_name
        while IFS= read -r probe_name; do
            local row="| $probe_name |"

            while IFS= read -r env_name; do
                # Look up the result for this probe+env
                local cell
                cell="$(jq -r --arg p "$probe_name" --arg e "$env_name" '
                    .results[] | select(.probe == $p and .environment == $e) |
                    if .status == "error" then "ERR"
                    elif .status == "setup_failure" then "N/A"
                    elif .assumption_holds == true then "Y"
                    elif .assumption_holds == false then "N"
                    elif .assumption_holds == null then "?"
                    else "?"
                    end
                ' "$MATRIX")"

                # If no matching result found, mark as not run
                if [[ -z "$cell" ]]; then
                    cell="-"
                fi

                row="$row $cell |"
            done <<< "$envs"

            echo "$row"
        done <<< "$probes"

        echo ""
        echo "Legend: Y=holds, N=broken, ?=observation/no expected, ERR=error, N/A=setup failure, -=not run"
    } > "$outfile"

    echo "Wrote $outfile"
}

# ============================================================
# discoveries.md — broken assumptions with full detail
# ============================================================

generate_discoveries_md() {
    local outfile="$RESULTS_DIR/discoveries.md"

    local broken_count
    broken_count="$(jq '[.results[] | select(.assumption_holds == false)] | length' "$MATRIX")"

    local error_count
    error_count="$(jq '[.results[] | select(.status == "error")] | length' "$MATRIX")"

    {
        echo "# Discoveries — Broken Assumptions"
        echo ""
        echo "Generated: $(jq -r '.timestamp' "$MATRIX")"
        echo ""

        if [[ "$broken_count" -eq 0 ]]; then
            echo "No broken assumptions found."
        else
            echo "Found **$broken_count** broken assumption(s)."
            echo ""

            # Emit each broken assumption
            jq -r '.results[] | select(.assumption_holds == false) |
                @base64' "$MATRIX" | while IFS= read -r encoded; do
                local entry
                entry="$(echo "$encoded" | base64 -d)"

                local probe env description setup action
                probe="$(echo "$entry" | jq -r '.probe')"
                env="$(echo "$entry" | jq -r '.environment')"
                description="$(echo "$entry" | jq -r '.description // ""')"
                setup="$(echo "$entry" | jq -r '.setup // ""')"
                action="$(echo "$entry" | jq -r '.action // ""')"

                echo "---"
                echo ""
                echo "## $probe ($env)"
                echo ""

                if [[ -n "$description" ]]; then
                    echo "**Description:** $description"
                    echo ""
                fi
                if [[ -n "$setup" ]]; then
                    echo "**Setup:** $setup"
                    echo ""
                fi
                if [[ -n "$action" ]]; then
                    echo "**Action:** $action"
                    echo ""
                fi

                local expected_diff actual_diff
                expected_diff="$(echo "$entry" | jq -r '.expected_diff // ""')"
                actual_diff="$(echo "$entry" | jq -r '.diff // ""')"

                echo "### Expected diff"
                echo ""
                echo '```'
                echo "$expected_diff"
                echo '```'
                echo ""
                echo "### Actual diff"
                echo ""
                echo '```'
                echo "$actual_diff"
                echo '```'
                echo ""

                local before_hex after_hex
                before_hex="$(echo "$entry" | jq -r '.capture_before_hex // ""')"
                after_hex="$(echo "$entry" | jq -r '.capture_after_hex // ""')"

                if [[ -n "$before_hex" || -n "$after_hex" ]]; then
                    echo "### Hex dumps"
                    echo ""
                    echo "**Before:**"
                    echo '```'
                    echo "$before_hex"
                    echo '```'
                    echo ""
                    echo "**After:**"
                    echo '```'
                    echo "$after_hex"
                    echo '```'
                    echo ""
                fi

                local tmux_opts
                tmux_opts="$(echo "$entry" | jq -r '.tmux_options // {} | to_entries | map("\(.key): \(.value)") | join(", ")')"
                if [[ -n "$tmux_opts" ]]; then
                    echo "**tmux options:** $tmux_opts"
                    echo ""
                fi

                local notes
                notes="$(echo "$entry" | jq -r '.notes // ""')"
                if [[ -n "$notes" ]]; then
                    echo "**Notes:** $notes"
                    echo ""
                fi
            done
        fi

        # Errors section
        if [[ "$error_count" -gt 0 ]]; then
            echo ""
            echo "---"
            echo ""
            echo "# Errors"
            echo ""
            echo "Found **$error_count** probe error(s)."
            echo ""

            jq -r '.results[] | select(.status == "error") |
                @base64' "$MATRIX" | while IFS= read -r encoded; do
                local entry
                entry="$(echo "$encoded" | base64 -d)"

                local probe env error_msg raw_output
                probe="$(echo "$entry" | jq -r '.probe')"
                env="$(echo "$entry" | jq -r '.environment')"
                error_msg="$(echo "$entry" | jq -r '.error // ""')"
                raw_output="$(echo "$entry" | jq -r '.raw_output // ""')"

                echo "## $probe ($env)"
                echo ""
                echo "**Error:** $error_msg"
                echo ""
                if [[ -n "$raw_output" ]]; then
                    echo '```'
                    echo "$raw_output"
                    echo '```'
                    echo ""
                fi
            done
        fi
    } > "$outfile"

    echo "Wrote $outfile"
}

# ============================================================
# diff-from-last.md — changes from previous run
# ============================================================

generate_diff_md() {
    local outfile="$RESULTS_DIR/diff-from-last.md"
    local prev="$RESULTS_DIR/matrix.prev.json"

    {
        echo "# Diff from Last Run"
        echo ""
        echo "Generated: $(jq -r '.timestamp' "$MATRIX")"
        echo ""

        if [[ ! -f "$prev" ]]; then
            echo "No previous run found (matrix.prev.json does not exist). Nothing to compare."
        else
            local prev_ts
            prev_ts="$(jq -r '.timestamp' "$prev")"
            echo "Comparing against previous run: $prev_ts"
            echo ""

            # Build a lookup of probe+env -> assumption_holds for both runs
            # Output lines of: probe|env|old_value|new_value where values differ
            local changes
            changes="$(jq -r -n \
                --slurpfile curr "$MATRIX" \
                --slurpfile prev "$prev" '
                # Build maps: key = "probe|env" -> assumption_holds as string
                def holds_str:
                    if . == true then "Y"
                    elif . == false then "N"
                    elif . == null then "?"
                    else "?"
                    end;

                ($curr[0].results | map({key: "\(.probe)|\(.environment)", value: .assumption_holds | holds_str}) | from_entries) as $curr_map |
                ($prev[0].results | map({key: "\(.probe)|\(.environment)", value: .assumption_holds | holds_str}) | from_entries) as $prev_map |

                # Union of all keys
                (($curr_map | keys) + ($prev_map | keys) | unique) as $all_keys |

                [$all_keys[] |
                    . as $k |
                    ($prev_map[$k] // "-") as $old |
                    ($curr_map[$k] // "-") as $new |
                    select($old != $new) |
                    "\($k)|\($old)|\($new)"
                ] | .[]
            ')"

            if [[ -z "$changes" ]]; then
                echo "No changes in assumption_holds values."
            else
                echo "| Probe | Environment | Previous | Current |"
                echo "|-------|-------------|----------|---------|"

                while IFS='|' read -r probe env old_val new_val; do
                    echo "| $probe | $env | $old_val | $new_val |"
                done <<< "$changes"
            fi
        fi
    } > "$outfile"

    echo "Wrote $outfile"

    # Copy current matrix as the baseline for next run
    cp "$MATRIX" "$RESULTS_DIR/matrix.prev.json"
    echo "Copied matrix.json -> matrix.prev.json"
}

# ============================================================
# Main
# ============================================================

generate_matrix_md
generate_discoveries_md
generate_diff_md

echo "---"
echo "All reports generated in $RESULTS_DIR/"
