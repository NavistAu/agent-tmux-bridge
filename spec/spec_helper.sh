#!/bin/bash
# shellspec spec helper

# ShellSpec sets $SHELLSPEC_PROJECT_ROOT to the directory containing .shellspec
SKILL_DIR="$SHELLSPEC_PROJECT_ROOT"
TMUX_EXEC="$SKILL_DIR/tmux-exec"

# Create a temp dir for test config files
setup_temp_config() {
  TEST_DIR=$(mktemp -d)
  cp "$TMUX_EXEC" "$TEST_DIR/tmux-exec"
  chmod +x "$TEST_DIR/tmux-exec"
}

cleanup_temp_config() {
  [[ -n "${TEST_DIR:-}" ]] && rm -rf "$TEST_DIR"
}
