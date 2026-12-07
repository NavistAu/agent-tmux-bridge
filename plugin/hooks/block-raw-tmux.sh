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
parsed="$(printf '%s' "$input" \
  | python3 -c '
import json, sys
d = json.load(sys.stdin)
if isinstance(d.get("toolCall"), dict):
    print("agy")
    print(d["toolCall"].get("args", {}).get("CommandLine", ""))
else:
    print("claude")
    print(d.get("tool_input", {}).get("command", ""))
' 2>/dev/null || true)"
if [[ "$parsed" == *$'\n'* ]]; then
  harness="${parsed%%$'\n'*}"
  cmd="${parsed#*$'\n'}"
else
  harness="${parsed:-claude}"
  cmd=""
fi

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
  if [ "${harness:-claude}" = "agy" ]; then
    python3 -c '
import json,sys
print(json.dumps({"decision":sys.argv[1],"reason":sys.argv[2]}, separators=(",",":")))' "$1" "$2"
  else
    python3 -c '
import json,sys
print(json.dumps({"hookSpecificOutput":{
  "hookEventName":"PreToolUse",
  "permissionDecision":sys.argv[1],
  "permissionDecisionReason":sys.argv[2]}}, separators=(",",":")))' "$1" "$2"
  fi
  exit 0
}

DENY_REASON="Raw tmux is denied. tb bounds which panes you may reach; raw tmux does not, so this would step outside your scope entirely.

Use the tb CLI (tb list / tb status / tb read / tb run / tb send) per the tmux-bridge skill.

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
# The only narrowing is the quote-aware pass below, and it exempts nothing but
# tools that cannot run commands.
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

# --- Quote-aware refinement of the interpreter rule ---
# The regexes above cannot tell a command word from text inside a quoted
# argument, so `grep -E 'a|python3 tmux' f` or `rg tmux src && python3 -V` were
# refused as interpreter invocations. `ANALYZER` below tokenizes the command
# the way the shell would and reports one of:
#
#   unknown   it could not (command substitution, heredoc, subshell, process
#             substitution, unbalanced quote). The regex verdict above stands.
#   clear     no segment can execute tmux. Overrides the regex verdict ONLY
#             when every segment carrying a tmux token is a tool that cannot
#             run commands (grep/rg/ag, cat/head/tail/ls, jq, plain sed, ...)
#             and none of them pipes into anything.
#   interp    some segment is an interpreter / `sh -c` / eval / `$var` command
#             word, or a wrapper, find/fd -exec, `sed e`, `rg --pre` that
#             reaches tmux, or tmux text is piped into one of those.
#   tmuxexec  as `interp`, and a wrapper (env FOO=1, xargs -I{}, ...) ends up
#             running tmux itself in a way `cmd_pos` cannot see.
#
# An analyzer failure (python missing, a bug) degrades to `unknown`, i.e. to the
# old behaviour, never to an allow.
# (`read -d ''` rather than `$(cat <<EOF)`: macOS's /bin/bash 3.2 mis-parses a
# heredoc with unbalanced quotes or parentheses inside a command substitution.)
IFS= read -r -d '' ANALYZER <<'PY' || true
import re, sys

cmd = sys.stdin.read()
TOK = re.compile(r'(^|[^A-Za-z0-9_.-])tmux([^A-Za-z0-9_.-]|$)')


def scan(s):
    """Split into (words, raw, separator) segments, or None if not analyzable."""
    segs, words, w = [], [], None
    start, i, n = 0, 0, len(s)

    def flush():
        nonlocal w
        if w is not None:
            words.append(w)
            w = None

    def end(sep, at):
        nonlocal words, start
        flush()
        segs.append((words, s[start:at], sep))
        words = []
        start = at + len(sep)

    while i < n:
        c = s[i]
        nxt = s[i + 1] if i + 1 < n else ''
        if c == "'":
            j = s.find("'", i + 1)
            if j < 0:
                return None
            w = (w or '') + s[i + 1:j]
            i = j + 1
        elif c == '"':
            j, buf = i + 1, ''
            while j < n and s[j] != '"':
                if s[j] == '\\' and j + 1 < n:
                    buf += s[j + 1]
                    j += 2
                    continue
                if s[j] == '`' or s.startswith('$(', j):
                    return None
                buf += s[j]
                j += 1
            if j >= n:
                return None
            w = (w or '') + buf
            i = j + 1
        elif c == '\\':
            if nxt == '\n':
                i += 2
            else:
                w = (w or '') + nxt
                i += 2
        elif c in ' \t':
            flush()
            i += 1
        elif c == '\n':
            end('\n', i)
            i += 1
        elif c == ';':
            end(';', i)
            i += 1
        elif c == '|':
            sep = '||' if nxt == '|' else '|&' if nxt == '&' else '|'
            end(sep, i)
            i += len(sep)
        elif c == '&':
            if nxt == '&':
                end('&&', i)
                i += 2
            elif nxt == '>' or (i > 0 and s[i - 1] in '<>'):
                w = (w or '') + c
                i += 1
            else:
                end('&', i)
                i += 1
        elif c in '<>':
            if nxt == '(' or (c == '<' and nxt == '<'):
                return None
            w = (w or '') + c
            i += 1
        elif c == '`' or c in '()' or (c == '$' and nxt == '('):
            return None
        else:
            w = (w or '') + c
            i += 1
    end('', n)
    return segs


INTERP = re.compile(
    r'(python[0-9.]*|perl|ruby|node|deno|bun|php|osascript|expect|awk|gawk|mawk|nawk|'
    r'lua|luajit|tclsh|wish|Rscript|julia|jshell|eval)')
SHELLS = {'sh', 'bash', 'zsh', 'dash', 'ksh', 'fish'}
WRAPPERS = {'env', 'command', 'exec', 'sudo', 'doas', 'nohup', 'time', 'builtin',
            'stdbuf', 'nice', 'setsid', 'timeout', 'watch', 'parallel', 'xargs'}
DATA = {'grep', 'egrep', 'fgrep', 'zgrep', 'rg', 'ag', 'ack', 'cat', 'bat', 'less',
        'more', 'head', 'tail', 'ls', 'jq', 'wc', 'sort', 'uniq', 'cut', 'tr', 'stat',
        'file', 'diff', 'cmp', 'echo', 'printf', 'sed', 'fd', 'find'}
RESERVED = {'!', 'if', 'then', 'else', 'elif', 'fi', 'do', 'done', 'while', 'until',
            '{', '}', 'case', 'esac'}
ASSIGN = re.compile(r'[A-Za-z_][A-Za-z0-9_]*=')
REDIR = re.compile(r'[0-9]*(&>|>>?|<)')
# sed's `e` command / `s///e` flag execute text. `-f` scripts cannot be seen.
SED_E = re.compile(
    r'(^|[;{}\s!0-9$/])e($|[\s;}])'
    r'|s(.)(?:(?!\2)[^\\]|\\.)*\2(?:(?!\2)[^\\]|\\.)*\2[0-9gIiMmpw]*e')


def command_index(words):
    i = 0
    while i < len(words):
        x = words[i]
        if ASSIGN.match(x) or x in RESERVED:
            i += 1
        elif REDIR.fullmatch(x):
            i += 2
        elif REDIR.match(x):
            i += 1
        else:
            return i
    return None


def resolve(words, depth=0):
    """Class of the command a segment runs: TMUX, INTERP, DATA, EXECSEG or OTHER."""
    i = command_index(words)
    if i is None or depth > 8:
        return 'OTHER'
    w = words[i]
    rest = words[i + 1:]
    base = w.rsplit('/', 1)[-1]
    if '$' in w:
        return 'INTERP'
    if base == 'tmux':
        return 'TMUX'
    if INTERP.fullmatch(base):
        return 'INTERP'
    if base in SHELLS:
        return 'INTERP' if any(re.fullmatch(r'-[a-zA-Z]*c[a-zA-Z]*', a) for a in rest) else 'OTHER'
    if base in WRAPPERS:
        k = 0
        while k < len(rest) and (rest[k].startswith('-') or ASSIGN.match(rest[k])
                                 or re.fullmatch(r'[0-9.]+[smhd]?|\{\}', rest[k])):
            k += 1
        if k >= len(rest):
            return 'OTHER'
        inner = resolve(rest[k:], depth + 1)
        return 'EXECSEG' if inner in ('OTHER', 'EXECSEG') else inner
    if base in ('find', 'fd'):
        for k, a in enumerate(rest):
            if a in ('-exec', '-execdir', '-ok', '-okdir', '-x', '-X', '--exec', '--exec-batch'):
                inner = resolve(rest[k + 1:], depth + 1)
                return 'EXECSEG' if inner in ('OTHER', 'EXECSEG') else inner
        return 'DATA'
    if base == 'rg' and any(a.startswith('--pre') for a in rest):
        return 'EXECSEG'
    if base == 'sed':
        if any(a in ('-f', '--file') or a.startswith('--file=') for a in rest):
            return 'EXECSEG'
        return 'EXECSEG' if any(SED_E.search(a) for a in rest) else 'DATA'
    return 'DATA' if base in DATA else 'OTHER'


def analyze():
    segs = scan(cmd)
    if segs is None:
        return 'unknown'
    classes = [resolve(w) for w, _, _ in segs]
    has = [bool(TOK.search(raw)) for _, raw, _ in segs]
    if not any(has):
        return 'unknown'
    piped = [sep in ('|', '|&') for _, _, sep in segs]
    # Is a tmux-bearing segment earlier in the same pipeline?
    fed = []
    seen = False
    for i in range(len(segs)):
        fed.append(seen)
        seen = (seen or has[i]) if piped[i] else False
    out = set()
    for i, c in enumerate(classes):
        # A plain `tmux ...` at the start of a segment is the regex rules' job
        # (they also own the list-keys allowlist). Anything else that ends up
        # running tmux (env FOO=1 tmux, xargs tmux, FOO=1 tmux) is ours.
        if c == 'TMUX' and segs[i][0][0].rsplit('/', 1)[-1] != 'tmux':
            out.add('tmuxexec')
        if c == 'EXECSEG' and (has[i] or fed[i]):
            out.add('interp')
    # An executor fed tmux text through a pipe: `grep tmux f | xargs -I{} sh -c {}`.
    for i, c in enumerate(classes):
        if c == 'INTERP' and fed[i]:
            out.add('interp')
    if 'INTERP' in classes:
        exempt = all(classes[i] == 'DATA' and not piped[i] for i in range(len(segs)) if has[i])
        if not exempt:
            out.add('interp')
    return ' '.join(sorted(out)) if out else 'clear'


try:
    print(analyze())
except Exception:
    print('unknown')
PY

verdict="$(printf '%s' "$cmd" | python3 -c "$ANALYZER" 2>/dev/null || echo unknown)"
force_deny=0
case "$verdict" in
  unknown | '') ;; # the regex verdict stands
  clear) is_interp=0 ;;
  *)
    case "$verdict" in
      *interp*) is_interp=1 ;;
      *) is_interp=0 ;;
    esac
    case "$verdict" in
      *tmuxexec*)
        is_cmd_pos=1
        force_deny=1
        ;;
    esac
    ;;
esac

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

[ "$force_deny" -eq 1 ] && all_allowed=0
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
