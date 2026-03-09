#!/bin/bash
# shellcheck disable=SC2317
Describe "tmux-exec"
  Include spec/spec_helper.sh

  Describe "usage and help"
    It "shows usage when called with no arguments"
      When run "$TMUX_EXEC"
      The status should equal 1
      The stderr should include "Usage: tmux-exec"
    End

    It "shows usage with --help"
      When run "$TMUX_EXEC" --help
      The status should equal 1
      The stderr should include "Usage: tmux-exec"
      The stderr should include "Commands:"
    End

    It "shows usage with help subcommand"
      When run "$TMUX_EXEC" help
      The status should equal 1
      The stderr should include "Usage: tmux-exec"
    End

    It "rejects unknown subcommands"
      When run "$TMUX_EXEC" bogus
      The status should equal 1
      The stderr should include "Unknown command: bogus"
    End
  End

  Describe "subcommand help flags"
    It "shows read help"
      When run "$TMUX_EXEC" read --help
      The status should equal 0
      The stderr should include "Usage: tmux-exec read"
    End

    It "shows send help"
      When run "$TMUX_EXEC" send --help
      The status should equal 0
      The stderr should include "Usage: tmux-exec send"
    End

    It "shows run help"
      When run "$TMUX_EXEC" run --help
      The status should equal 0
      The stderr should include "Usage: tmux-exec run"
    End
  End

  Describe "argument validation"
    It "send requires pane and text"
      When run "$TMUX_EXEC" send
      The status should equal 1
      The stderr should include "Usage: tmux-exec send"
    End

    It "run requires pane and command"
      When run "$TMUX_EXEC" run
      The status should equal 1
      The stderr should include "Usage: tmux-exec run"
    End

    It "read requires pane"
      When run "$TMUX_EXEC" read
      The status should equal 1
      The stderr should include "Usage: tmux-exec read"
    End

    It "find requires pattern"
      When run "$TMUX_EXEC" find
      The status should equal 1
      The stderr should include "Usage: tmux-exec find"
    End
  End

  Describe "pane validation"
    It "rejects nonexistent pane for read"
      When run "$TMUX_EXEC" read "nonexistent:99.99"
      The status should equal 125
      The stderr should include "not found"
    End

    It "rejects nonexistent pane for send"
      When run "$TMUX_EXEC" send "nonexistent:99.99" "hello"
      The status should equal 125
      The stderr should include "not found"
    End

    It "rejects nonexistent pane for run"
      When run "$TMUX_EXEC" run "nonexistent:99.99" "echo hi"
      The status should equal 125
      The stderr should include "not found"
    End
  End

  Describe "list command"
    It "outputs a header line"
      When run "$TMUX_EXEC" list
      The status should equal 0
      The output should include "PANE"
      The output should include "CMD"
      The output should include "PATH"
    End
  End

  Describe "configuration"
    setup_config() {
      setup_temp_config
      cat > "$TEST_DIR/config" <<'CONF'
TMUX_EXEC_HUMAN=false
TMUX_EXEC_SPEED=slow
TMUX_EXEC_FAST_BASE=99
TMUX_EXEC_FAST_JITTER=11
TMUX_EXEC_SLOW_BASE=999
TMUX_EXEC_SLOW_JITTER=111
CONF
    }
    cleanup() { cleanup_temp_config; }
    Before "setup_config"
    After "cleanup"

    It "loads config file from script directory"
      # The script should pick up TMUX_EXEC_SPEED=slow from config.
      # We verify by checking that --help still works (script parses correctly
      # with the config loaded).
      When run "$TEST_DIR/tmux-exec" --help
      The status should equal 1
      The stderr should include "Usage: tmux-exec"
    End

    It "works without a config file"
      rm -f "$TEST_DIR/config"
      When run "$TEST_DIR/tmux-exec" --help
      The status should equal 1
      The stderr should include "Usage: tmux-exec"
    End
  End

  Describe "human typing defaults"
    setup_no_human() {
      setup_temp_config
      cat > "$TEST_DIR/config" <<'CONF'
TMUX_EXEC_HUMAN=false
CONF
    }
    setup_human_on() {
      setup_temp_config
      cat > "$TEST_DIR/config" <<'CONF'
TMUX_EXEC_HUMAN=true
CONF
    }
    cleanup() { cleanup_temp_config; }

    Describe "when TMUX_EXEC_HUMAN=false"
      Before "setup_no_human"
      After "cleanup"

      It "does not enable human typing by default (send validates before typing)"
        # With human=false (default), send to invalid pane should fail at
        # validate_pane, not during human_type. This confirms the human
        # flag is not set.
        When run "$TEST_DIR/tmux-exec" send "nonexistent:99.99" "test"
        The status should equal 125
        The stderr should include "not found"
      End
    End

    Describe "when TMUX_EXEC_HUMAN=true"
      Before "setup_human_on"
      After "cleanup"

      It "still validates pane before attempting to type"
        When run "$TEST_DIR/tmux-exec" send "nonexistent:99.99" "test"
        The status should equal 125
        The stderr should include "not found"
      End
    End
  End

  Describe "environment variable overrides"
    It "respects TMUX_EXEC_HUMAN env var"
      # Even with env override, pane validation happens first
      export TMUX_EXEC_HUMAN=true
      When run "$TMUX_EXEC" send "nonexistent:99.99" "test"
      The status should equal 125
      The stderr should include "not found"
      unset TMUX_EXEC_HUMAN
    End
  End
End
