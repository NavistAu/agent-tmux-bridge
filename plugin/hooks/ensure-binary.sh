#!/bin/bash
set -euo pipefail

# ensure-binary.sh — SessionStart hook for tmux-bridge
# Installs/updates the tb and tb-vault binaries from this repo's own GitHub
# Releases. Floats to the highest available patch of plugin.json's
# major.minor (git ls-remote --tags), checked at most once/day, with an
# optional gh attestation verify tier. Never fails session start: any
# problem here just means tb is unavailable this session, retried next time.
#
# Mirrors the ensure-binary.sh convention from claude-stenographer (REPO,
# floating-version discovery, once/day throttle, warn-not-fail, attestation)
# adapted for two binaries and this repo's plain tar.gz release artifacts
# rather than a cargo-dist-generated installer script.

PLUGIN_ROOT="${CLAUDE_PLUGIN_ROOT}"
DATA_DIR="${CLAUDE_PLUGIN_DATA}"
REPO="navistau/claude-tmux-bridge"
BIN_DIR="${DATA_DIR}/bin"
VERSION_FILE="${DATA_DIR}/.binary-version"
LAST_CHECK="${DATA_DIR}/.last-check"

warn() {
  echo "ensure-binary: $1 — tmux-bridge binaries unavailable this session (will retry next session)." >&2
}

mkdir -p "$BIN_DIR"

PLUGIN_VERSION=$(python3 -c "import json; print(json.load(open('${PLUGIN_ROOT}/.claude-plugin/plugin.json'))['version'])" 2>/dev/null) \
  || { warn "could not read version from plugin.json"; exit 0; }

# Check local dev version file first (gitignored, manually created)
LOCAL_VERSION_FILE="${PLUGIN_ROOT}/data/.binary-version"
if [[ -f "$LOCAL_VERSION_FILE" ]] && [[ "$(cat "$LOCAL_VERSION_FILE")" == "$PLUGIN_VERSION" ]] \
  && [[ -x "${BIN_DIR}/tb" ]] && [[ -x "${BIN_DIR}/tb-vault" ]]; then
  exit 0
fi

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
    | sed -n "s#.*refs/tags/\\(v${MAJOR_MINOR_RE}[.0-9a-zA-Z.-]*\\)\$#\\1#p" \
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
  touch "$LAST_CHECK" 2>/dev/null || true
  exit 0
fi

# Map host to this repo's release target triple
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) TARGET="aarch64-apple-darwin" ;;
  Darwin-x86_64) TARGET="x86_64-apple-darwin" ;;
  Linux-x86_64) TARGET="x86_64-unknown-linux-gnu" ;;
  Linux-aarch64|Linux-arm64) TARGET="aarch64-unknown-linux-gnu" ;;
  *) warn "unsupported platform $(uname -s)-$(uname -m)"; exit 0 ;;
esac

TMP=$(mktemp -d) || { warn "could not create a temp dir"; exit 0; }
trap 'rm -rf "$TMP"' EXIT

for BINARY in tb tb-vault; do
  ASSET="${BINARY}-${TARGET}.tar.gz"
  URL="https://github.com/${REPO}/releases/download/v${RESOLVED}/${ASSET}"
  if ! curl -fsSL --proto '=https' --tlsv1.2 --connect-timeout 10 -m 60 "$URL" -o "${TMP}/${ASSET}"; then
    warn "download of ${ASSET} v${RESOLVED} failed"
    exit 0
  fi

  if command -v gh >/dev/null 2>&1; then
    ATTEST_OUT=$(gh attestation verify "${TMP}/${ASSET}" --repo "$REPO" 2>&1) && ATTEST_RC=0 || ATTEST_RC=$?
    if [ "$ATTEST_RC" -ne 0 ] && printf '%s' "$ATTEST_OUT" | grep -qi "does not match\|digest mismatch"; then
      warn "attestation verification reported ${ASSET} v${RESOLVED} does not match its signed digest"
      exit 0
    fi
    # Any other outcome (no attestations published, rate-limited, gh not
    # authenticated, ...) is inconclusive, not a tamper signal — proceed.
  fi

  tar xzf "${TMP}/${ASSET}" -C "$TMP" "$BINARY"
  mv "${TMP}/${BINARY}" "${BIN_DIR}/${BINARY}"
  chmod 755 "${BIN_DIR}/${BINARY}"
done

echo "$RESOLVED" > "$VERSION_FILE"
touch "$LAST_CHECK" 2>/dev/null || true
