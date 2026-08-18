#!/bin/bash
# PreToolUse(Bash) hook: deny raw `tmux` and redirect to the tb CLI.
#
# tb bounds which panes are reachable (see tb-core's `scope` module). Raw tmux
# does not, so a raw invocation is a scope escape — which is exactly how an
# agent once fired commands into panes it had never been pointed at.
#
# This hook carries NO bypass instruction. The escape hatch is `tb grant
# raw-tmux`, which cannot be self-issued: it displays a confirmation code on
# the user's screen and requires that code back. See
# docs/plans/scope-and-grants.md.
#
# Honest limits, stated rather than papered over: a bash regex is a guardrail,
# not a sandbox. It cannot see through arbitrary shell obfuscation, it governs
# the Bash tool only, and same-uid code can edit this file. It raises cost and
# makes violations legible; it does not make them impossible.
set -euo pipefail

input="$(cat)"
cmd="$(printf '%s' "$input" \
  | python3 -c 'import json,sys; print(json.load(sys.stdin).get("tool_input",{}).get("command",""))' \
  2>/dev/null || true)"

# Fast path: no standalone `tmux` token, nothing to decide.
#
# A *substring* test is wrong here and was a real bug: `tmux` appears inside
# `tmux-bridge`, `block-raw-tmux.sh` and `~/.tmux.conf`, so a substring gate
# sent every command touching this repo's own paths into the rules below — and
# the interpreter rule then denied any `python3 …` that merely mentioned a
# file path. Every rule below only ever fires on a real token, so requiring one
# up front costs nothing and stops the over-blocking at the door.
#
# `-` and `.` count as word characters, which is what keeps `tmux-bridge` and
# `tmux.conf` out. Path separators and quotes do not, so `/usr/bin/tmux ` and
# `['tmux']` are still tokens.
printf '%s' "$cmd" | grep -qE '(^|[^[:alnum:]_.-])tmux([^[:alnum:]_.-]|$)' || exit 0

emit() { # emit <allow|deny|ask> <reason>
  # Compact separators so the payload keeps the exact shape this hook has
  # always emitted (`"permissionDecision":"deny"`, no spaces) — the spec and
  # anything else reading it match on that literal string.
  python3 -c '
import json,sys
print(json.dumps({"hookSpecificOutput":{
  "hookEventName":"PreToolUse",
  "permissionDecision":sys.argv[1],
  "permissionDecisionReason":sys.argv[2]}}, separators=(",",":")))' "$1" "$2"
  exit 0
}

DENY_REASON="Raw tmux is denied. tb bounds which panes you may reach; raw tmux does not, so this would step outside your scope entirely.

Use the tb CLI (tb list / tb status / tb read / tb run / tb send) per the claude-tmux-bridge skill.

If you genuinely need raw tmux, you cannot grant it to yourself. Ask the user to approve it:
  they run nothing — you run \`tb grant raw-tmux --for 10m\`, which puts a confirmation code on THEIR screen,
  then you ask them to read it out and run \`tb grant --confirm <CODE>\`.
Do not proceed until they have."

# --- Command-position tmux, in every spelling this can reasonably catch ---
# Any leading path (/usr/local/bin/tmux), and behind a wrapper word
# (env/command/exec/sudo/...), at the start of the command or after any
# separator.
wrappers='(env|command|exec|sudo|doas|nohup|time|builtin|stdbuf|nice|setsid)'
lead='(^|[;&|`(]|\$\()[[:space:]]*'
cmd_pos="${lead}(${wrappers}[[:space:]]+(-[^[:space:]]+[[:space:]]+)*)*([^[:space:];&|]*/)?tmux([[:space:]]|$)"

# --- Interpreter invocations ---
# A bash regex cannot parse a Python or Perl one-liner, so any interpreter
# invocation in a command that also mentions tmux is refused whole. Over-broad
# on purpose: the alternative is pretending to inspect something we cannot.
interp="${lead}([^[:space:];&|]*/)?(python[0-9.]*|perl|ruby|node|deno|bun|php|osascript|expect|awk)([[:space:]]|\$)"
shell_c="${lead}([^[:space:];&|]*/)?(sh|bash|zsh|dash|ksh|fish)[[:space:]]+(-[a-zA-Z]*c)([[:space:]]|\$)"

# Assigning tmux to a variable and invoking it indirectly (`x=tmux; $x ls`) is
# the one obfuscation worth catching by rule: it is deterministic to spot, and
# it is the shape a caller reaches for first when a plain invocation is
# refused. Deeper obfuscation (`eval "$(printf 'tm''ux')"`) is not covered —
# see the header. Prose does not match this: `X=tmux` needs the assignment.
assign='(^|[;&|`(]|\$\()[[:space:]]*[A-Za-z_][A-Za-z0-9_]*=([^[:space:];&|]*/)?tmux([[:space:]]|;|$)'

# Kept separate from `is_cmd_pos` on purpose. The allowlist below scans the
# invocations that `cmd_pos` extracted; an assignment produces no such
# invocation, so folding the two into one flag left the scan with nothing to
# check and its "everything was allowed" default standing.
is_assign=0
printf '%s' "$cmd" | grep -qE "$assign" && is_assign=1

is_cmd_pos=0
printf '%s' "$cmd" | grep -qE "$cmd_pos" && is_cmd_pos=1

is_interp=0
if printf '%s' "$cmd" | grep -qE "$interp" || printf '%s' "$cmd" | grep -qE "$shell_c"; then
  is_interp=1
fi

# --- Pure-config allowlist ---
# Only subcommands that CANNOT take a `-t` target. `show-options`, `show-hooks`
# and `show-environment` are deliberately NOT here: `tmux show-options -p -t %N
# @tb_name` reads a pane the caller may have no scope for, which makes the
# allowlist a scope leak. Reading tb's own state is what `tb grant --status` is
# for.
allowed='list-keys|lsk|list-commands|lscm'

all_allowed=0
if [ "$is_cmd_pos" -eq 1 ] && [ "$is_interp" -eq 0 ] && [ "$is_assign" -eq 0 ]; then
  invocations="$(printf '%s' "$cmd" \
    | grep -oE "${cmd_pos}[^;&|]*" || true)"
  # No invocations extracted despite cmd_pos matching means the two patterns
  # disagree — a parse failure, not a clean bill of health. Fail closed.
  [ -n "$invocations" ] && all_allowed=1
  while IFS= read -r inv; do
    [ -n "$inv" ] || continue
    # Drop everything up to and including the tmux word itself, leaving the
    # arguments. Handles the path-qualified form too.
    args="${inv##*tmux}"
    # shellcheck disable=SC2086  # deliberate word split into positional params
    set -- $args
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
fi

[ "$all_allowed" -eq 1 ] && exit 0

# --- A live grant overrides the denial, and spends a use ---
# Located the same way `ensure-binary.sh` installs it, falling back to PATH.
tb_bin=""
if [ -n "${CLAUDE_PLUGIN_DATA:-}" ] && [ -x "${CLAUDE_PLUGIN_DATA}/bin/tb" ]; then
  tb_bin="${CLAUDE_PLUGIN_DATA}/bin/tb"
elif command -v tb >/dev/null 2>&1; then
  tb_bin="$(command -v tb)"
fi
if [ "$is_cmd_pos" -eq 1 ] || [ "$is_interp" -eq 1 ] || [ "$is_assign" -eq 1 ]; then
  if [ -n "$tb_bin" ] && "$tb_bin" grant --consume-raw-tmux >/dev/null 2>&1; then
    exit 0
  fi
fi

if [ "$is_interp" -eq 1 ]; then
  emit deny "An interpreter invocation that mentions tmux cannot be inspected by this hook, so it is refused whole.

$DENY_REASON"
fi

if [ "$is_assign" -eq 1 ]; then
  emit deny "Assigning tmux to a variable to invoke it indirectly is denied.

$DENY_REASON"
fi

if [ "$is_cmd_pos" -eq 1 ]; then
  emit deny "$DENY_REASON"
fi

# --- Everything else: allow ---
# What is left is a `tmux` token that is not in command position, not behind an
# interpreter, and not assigned to a variable — `git commit -m "fix tmux hook"`,
# `echo "run tmux later"`, a path, a comment. It is not an invocation by any
# spelling above.
#
# An earlier revision returned `ask` here. That was a mistake: it fired on
# prose (`echo "(outside tmux)"` in this repo's own test commands), and asking
# a human to classify a shell string is exactly the work this hook exists to
# take off them. A prompt that mostly cries wolf teaches reflexive approval,
# which erodes the deny that matters.
exit 0
