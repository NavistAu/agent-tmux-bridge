#!/usr/bin/env bash
# Run the tmux-bridge skill evals against an isolated tmux server.
#
# The agent under test runs with bypassPermissions and has the real tb on its
# PATH, so it can execute rather than describe. This points it at a throwaway
# tmux server so that if it does, it cannot reach the operator's panes.
#
# Both env changes matter: TMUX_TMPDIR moves the socket directory, but tmux
# prefers $TMUX when set, and we inherit that from the launching pane. Unsetting
# $TMUX is what actually forces the switch.
set -euo pipefail

RUNS="${1:-1}"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SKILLEVAL="${SKILLEVAL_DIR:-$HOME/ws/claude/skilleval}"
TMUX_BIN="${TMUX_BIN:-$(command -v tmux)}"

ISO_TMPDIR=/tmp/skilleval-tmux
ISO_BIN=/tmp/skilleval-bin

[[ -d "$SKILLEVAL" ]] || { echo "skilleval not found at $SKILLEVAL" >&2; exit 1; }
[[ -x "$TMUX_BIN" ]] || { echo "tmux not found" >&2; exit 1; }

iso() { env -u TMUX TMUX_TMPDIR="$ISO_TMPDIR" "$@"; }

cleanup() {
  iso "$TMUX_BIN" kill-server 2>/dev/null || true
  rm -rf "$ISO_TMPDIR" "$ISO_BIN"
}
trap cleanup EXIT

echo "Building tb..."
cargo build -q -p tb --manifest-path "$REPO_ROOT/src/cli/Cargo.toml"

mkdir -p "$ISO_TMPDIR" "$ISO_BIN"
cp "$REPO_ROOT/src/cli/target/debug/tb" "$ISO_BIN/tb"

echo "Starting isolated tmux server..."
iso "$TMUX_BIN" kill-server 2>/dev/null || true   # idempotent: a previous run may have left one
iso "$TMUX_BIN" new-session -d -s eval -x 140 -y 45

# Scenarios are worded as though named panes already exist ("the infra pane",
# "the dev pane"). On a throwaway server they don't, and an agent that follows
# the skill correctly then stops to ask which pane you meant — which reads as a
# scenario failure when it is actually correct behaviour. So give the agent the
# world its prompts describe: real panes, registered under the expected names.
for name in infra dev builder logs; do
  iso "$TMUX_BIN" new-window -t eval -d
done
i=0
for name in infra dev builder logs; do
  pane=$(iso "$TMUX_BIN" list-panes -a -F '#{pane_id}' | sed -n "$((i + 2))p")
  [[ -n "$pane" ]] && iso "$ISO_BIN/tb" mark "$name" --pane "$pane" >/dev/null 2>&1
  i=$((i + 1))
done
echo "Marked panes: $(iso "$ISO_BIN/tb" list 2>/dev/null | tail -n +2 | cut -d, -f1 | tr '\n' ' ')"

# Fail closed: if isolation did not take, the agent would see real panes.
REAL_COUNT=$("$ISO_BIN/tb" list --all 2>/dev/null | tail -n +2 | wc -l | tr -d ' ')
ISO_COUNT=$(iso "$ISO_BIN/tb" list --all 2>/dev/null | tail -n +2 | wc -l | tr -d ' ')
if [[ "$ISO_COUNT" -ge "$REAL_COUNT" ]] && [[ "$REAL_COUNT" -gt 0 ]]; then
  echo "ISOLATION CHECK FAILED: isolated server shows $ISO_COUNT panes, real shows $REAL_COUNT." >&2
  echo "Refusing to run — the agent could reach real panes." >&2
  exit 1
fi
echo "Isolation OK: $ISO_COUNT throwaway panes visible, $REAL_COUNT real panes hidden."

cd "$SKILLEVAL"
iso env PATH="$ISO_BIN:$PATH" \
  uv run pytest "$REPO_ROOT/tests/evals/" --eval --eval-runs "$RUNS" -v
