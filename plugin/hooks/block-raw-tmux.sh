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
if ! printf '%s' "$cmd" | grep -qE '(^|[;&|]|&&|\|\|)[[:space:]]*tmux([[:space:]]|$)'; then
  exit 0
fi

# Read-only introspection of config, bindings and options. tb models panes and
# sessions, not the config surface, so there is nothing to redirect these to.
allowed='list-keys|lsk|show-options|show|show-hooks|list-commands|lscm|show-environment|showenv'

invocations="$(printf '%s' "$cmd" \
  | grep -oE '(^|[;&|])[[:space:]]*tmux([[:space:]][^;&|]*)?' || true)"

all_allowed=1
while IFS= read -r inv; do
  [ -n "$inv" ] || continue
  # shellcheck disable=SC2086  # deliberate word split into positional params
  set -- ${inv#*tmux}
  while [ $# -gt 0 ]; do
    case "$1" in
      -S | -L | -f) shift 2 || break ;;
      -*) shift ;;
      *) break ;;
    esac
  done
  if [ $# -eq 0 ] || ! printf '%s' "$1" | grep -qE "^($allowed)$"; then
    all_allowed=0
    break
  fi
done <<EOF
$invocations
EOF

[ "$all_allowed" -eq 1 ] && exit 0

tmux_path="$(command -v tmux 2>/dev/null || echo /usr/local/bin/tmux)"
printf '%s\n' "{\"hookSpecificOutput\":{\"hookEventName\":\"PreToolUse\",\"permissionDecision\":\"deny\",\"permissionDecisionReason\":\"Don't drive tmux directly — raw pane titles and ids are unreliable. Use the tb CLI (tb list / tb status / tb run / tb send) per the claude-tmux-bridge skill. Read-only config introspection (list-keys, show-options, show-hooks, list-commands) is already allowed unqualified. If you need something else from raw tmux, call it by absolute path to bypass this hook: $tmux_path ...\"}}"
exit 0
