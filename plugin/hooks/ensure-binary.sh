#!/bin/bash
set -euo pipefail

PLUGIN_ROOT="${CLAUDE_PLUGIN_ROOT}"
DATA_DIR="${CLAUDE_PLUGIN_DATA}"
REPO="navistau/claude-tmux-bridge"
INSTALLER_URL="https://raw.githubusercontent.com/navistau/claude-plugins/main/install-gh-release.sh"

VERSION=$(python3 -c "import json; print(json.load(open('${PLUGIN_ROOT}/.claude-plugin/plugin.json'))['version'])")

# Check local dev version file first (gitignored, manually created)
LOCAL_VERSION_FILE="${PLUGIN_ROOT}/data/.binary-version"
if [[ -f "$LOCAL_VERSION_FILE" ]] && [[ "$(cat "$LOCAL_VERSION_FILE")" == "$VERSION" ]]; then
  exit 0
fi

VERSION_FILE="${DATA_DIR}/.binary-version"
if [[ -f "${DATA_DIR}/bin/tb" ]] && [[ -f "${DATA_DIR}/bin/tb-vault" ]] && [[ -f "$VERSION_FILE" ]] && [[ "$(cat "$VERSION_FILE")" == "$VERSION" ]]; then
  exit 0
fi

echo "Installing tmux-bridge binaries v${VERSION}..."
mkdir -p "${DATA_DIR}/bin"

for BINARY in tb tb-vault; do
  curl -fsSL "$INSTALLER_URL" | bash -s -- \
    --repo "$REPO" \
    --binary "$BINARY" \
    --version "$VERSION" \
    --dest "${DATA_DIR}/bin"
done

echo "$VERSION" > "$VERSION_FILE"
