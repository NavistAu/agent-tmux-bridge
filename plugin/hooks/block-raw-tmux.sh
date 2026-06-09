#!/bin/bash
# PreToolUse(Bash) hook: deny raw `tmux` invocations and redirect to the tb CLI.
# Raw tmux pane titles/ids are unreliable; tb gives ground truth.
set -euo pipefail

input="$(cat)"
cmd="$(printf '%s' "$input" \
  | python3 -c 'import json,sys; print(json.load(sys.stdin).get("tool_input",{}).get("command",""))' \
  2>/dev/null || true)"

# Match `tmux` as a command token: at start, or after a separator (; | & && ||),
# followed by whitespace or end. `tb` never matches.
if printf '%s' "$cmd" | grep -qE '(^|[;&|]|&&|\|\|)[[:space:]]*tmux([[:space:]]|$)'; then
  cat <<'JSON'
{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"Don't drive tmux directly — raw pane titles and ids are unreliable. Use the tb CLI (tb list / tb status / tb run / tb send) per the claude-tmux-bridge skill."}}
JSON
  exit 0
fi
exit 0
