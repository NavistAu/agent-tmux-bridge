#!/bin/bash
set -euo pipefail

# ensure-binary.sh — SessionStart hook for tmux-bridge
# Installs/updates the tb and tb-vault binaries using their per-release,
# checksum-verified installers (tb-installer.sh, tb-vault-installer.sh,
# published alongside each GitHub release). Floats to the highest available
# patch of plugin.json's major.minor, checked at most once/day. Never fails
# session start: any problem here just means tb/tb-vault are unavailable
# this session, retried next time.

PLUGIN_ROOT="${PLUGIN_ROOT:-${CLAUDE_PLUGIN_ROOT:-${CODEX_PLUGIN_ROOT:-$(cd "$(dirname "$0")/.." && pwd)}}}"
DATA_DIR="${PLUGIN_DATA:-${CLAUDE_PLUGIN_DATA:-${XDG_DATA_HOME:-$HOME/.local/share}/agent-plugins/tmux-bridge}}"
REPO="navistau/claude-tmux-bridge"
BIN_DIR="${DATA_DIR}/bin"
VERSION_FILE="${DATA_DIR}/.binary-version"
LAST_CHECK="${DATA_DIR}/.last-check"

warn() {
  echo "ensure-binary: $1 — tmux-bridge binaries unavailable this session (will retry next session)." >&2
}

# Expose the installed binaries on PATH. The installer honors NO_MODIFY_PATH, so
# `tb`/`tb-vault` land in DATA_DIR/bin — off PATH, so the bare `tb` the skill
# tells the agent to type would not resolve. Symlink them into ~/.local/bin (the
# conventional per-user bin dir, assumed on PATH). Best-effort: a failure here
# never fails session start, it just means the binaries are reachable only by
# full path.
link_on_path() {
  local link_dir="${HOME}/.local/bin"
  mkdir -p "$link_dir" 2>/dev/null || return 0
  ln -sf "${BIN_DIR}/tb"       "${link_dir}/tb"       2>/dev/null || true
  ln -sf "${BIN_DIR}/tb-vault" "${link_dir}/tb-vault" 2>/dev/null || true
}

mkdir -p "$BIN_DIR"

# Dogfooding: if DATA_DIR/dev-target names a cargo release dir (e.g. a
# checkout's src/cli/target/release), use that build instead of a GitHub
# release. The binaries are symlinked, so each `cargo build --release` is live
# without a session restart. DATA_DIR is per install, so only the install you
# put the file in is affected.
DEV_TARGET=""
[ -f "${DATA_DIR}/dev-target" ] && DEV_TARGET="$(cat "${DATA_DIR}/dev-target")"
if [ -n "$DEV_TARGET" ] && [ -x "${DEV_TARGET}/tb" ] && [ -x "${DEV_TARGET}/tb-vault" ]; then
  ln -sf "${DEV_TARGET}/tb"       "${BIN_DIR}/tb"
  ln -sf "${DEV_TARGET}/tb-vault" "${BIN_DIR}/tb-vault"
  link_on_path
  exit 0
fi

PLUGIN_VERSION=$(python3 -c "import json; print(json.load(open('${PLUGIN_ROOT}/.claude-plugin/plugin.json'))['version'])" 2>/dev/null) \
  || { warn "could not read version from plugin.json"; exit 0; }
MAJOR_MINOR="${PLUGIN_VERSION%.*}"
MAJOR_MINOR_RE=$(printf '%s' "$MAJOR_MINOR" | sed 's/\./\\./g')

INSTALLED=""
[ -f "$VERSION_FILE" ] && INSTALLED="$(cat "$VERSION_FILE")"

RESOLVED="$PLUGIN_VERSION"
if [ -x "${BIN_DIR}/tb" ] && [ -x "${BIN_DIR}/tb-vault" ] && [ -n "$INSTALLED" ] && [ -f "$LAST_CHECK" ] \
  && [ -n "$(find "$LAST_CHECK" -mtime -1 2>/dev/null)" ]; then
  RESOLVED="$INSTALLED"
else
  LATEST=$(GIT_TERMINAL_PROMPT=0 timeout 10 git ls-remote --tags \
      "https://github.com/${REPO}.git" "v${MAJOR_MINOR}.*" 2>/dev/null \
    | grep -v '\^{}' \
    | sed -n "s#.*refs/tags/\\(v${MAJOR_MINOR_RE}\\.[0-9][0-9]*\\)\$#\\1#p" \
    | sort -V | tail -1) || LATEST=""
  if [ -n "$LATEST" ]; then
    RESOLVED="${LATEST#v}"
  elif [ -n "$INSTALLED" ] && [ "${INSTALLED%.*}" = "$MAJOR_MINOR" ]; then
    # Discovery failed (offline, timeout, ...): don't downgrade an already-
    # floated patch, but a plugin.json bump within the same major.minor still
    # wins if it's higher than what's installed.
    RESOLVED="$(printf '%s\n%s\n' "$INSTALLED" "$PLUGIN_VERSION" | sort -V | tail -1)"
  fi
fi

if [ -x "${BIN_DIR}/tb" ] && [ -x "${BIN_DIR}/tb-vault" ] && [ "$INSTALLED" = "$RESOLVED" ]; then
  # Confirmed installed (via discovery or the still-valid fallback above):
  # only now is it safe to start the once/day throttle clock.
  link_on_path
  touch "$LAST_CHECK" 2>/dev/null || true
  exit 0
fi

TMP=$(mktemp -d) || { warn "could not create a temp dir"; exit 0; }
trap 'rm -rf "$TMP"' EXIT

for SPEC in "tb:TB" "tb-vault:TB_VAULT"; do
  BINARY="${SPEC%%:*}"
  ENV_PREFIX="${SPEC##*:}"
  INSTALLER="${BINARY}-installer.sh"

  INSTALLER_URL="https://github.com/${REPO}/releases/download/v${RESOLVED}/${INSTALLER}"
  if ! curl -fsSL --proto '=https' --tlsv1.2 --connect-timeout 10 -m 30 "$INSTALLER_URL" -o "${TMP}/${INSTALLER}"; then
    warn "download of ${INSTALLER} v${RESOLVED} failed"
    exit 0
  fi

  if command -v gh >/dev/null 2>&1; then
    ATTEST_OUT=$(gh attestation verify "${TMP}/${INSTALLER}" --repo "$REPO" 2>&1) && ATTEST_RC=0 || ATTEST_RC=$?
    if [ "$ATTEST_RC" -ne 0 ] && printf '%s' "$ATTEST_OUT" | grep -qi "does not match\|digest mismatch"; then
      warn "attestation verification reported ${INSTALLER} v${RESOLVED} does not match its signed digest"
      exit 0
    fi
    # Any other outcome (no attestations published, rate-limited, gh not
    # authenticated, ...) is inconclusive, not a tamper signal — proceed.
  fi

  # <PREFIX>_INSTALL_DIR is a PREFIX, not the final bin dir — dist's
  # generated installer appends /bin itself. Pass ${DATA_DIR}, never
  # ${DATA_DIR}/bin, or binaries land one directory too deep.
  # XDG_CONFIG_HOME: the installer writes its receipt under it, and nothing
  # reads that receipt (install-updater is off), so keep it out of ~/.config.
  if ! env "XDG_CONFIG_HOME=${DATA_DIR}" "${ENV_PREFIX}_INSTALL_DIR=${DATA_DIR}" "${ENV_PREFIX}_NO_MODIFY_PATH=1" "${ENV_PREFIX}_PRINT_QUIET=1" \
      bash "${TMP}/${INSTALLER}"; then
    warn "${INSTALLER} v${RESOLVED} failed"
    exit 0
  fi
done

echo "$RESOLVED" > "$VERSION_FILE"
link_on_path
touch "$LAST_CHECK" 2>/dev/null || true
