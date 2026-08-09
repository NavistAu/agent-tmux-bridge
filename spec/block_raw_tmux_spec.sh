Describe 'block-raw-tmux hook'
  hook="plugin/hooks/block-raw-tmux.sh"

  call_hook() { printf '%s' "$1" | "$hook"; }

  It 'denies a raw tmux command'
    json='{"tool_input":{"command":"tmux list-panes"}}'
    When call call_hook "$json"
    The output should include '"permissionDecision":"deny"'
  End

  It 'denies tmux after a separator'
    json='{"tool_input":{"command":"cd /tmp && tmux send-keys foo"}}'
    When call call_hook "$json"
    The output should include 'deny'
  End

  It 'allows a tb command'
    json='{"tool_input":{"command":"tb list"}}'
    When call call_hook "$json"
    The output should equal ''
  End

  It 'allows commands that merely contain tmux as a substring'
    json='{"tool_input":{"command":"echo tmuxfoo"}}'
    When call call_hook "$json"
    The output should equal ''
  End

  It 'allows read-only config introspection'
    json='{"tool_input":{"command":"tmux list-keys | grep switch-client"}}'
    When call call_hook "$json"
    The output should equal ''
  End

  It 'allows introspection behind global flags'
    json='{"tool_input":{"command":"tmux -S /tmp/sock show-options -g"}}'
    When call call_hook "$json"
    The output should equal ''
  End

  It 'denies when one invocation in a chain is not introspection'
    json='{"tool_input":{"command":"tmux list-keys; tmux kill-pane"}}'
    When call call_hook "$json"
    The output should include 'deny'
  End

  It 'denies bare tmux with no subcommand'
    json='{"tool_input":{"command":"tmux"}}'
    When call call_hook "$json"
    The output should include 'deny'
  End

  It 'allows an absolute-path escape hatch'
    json='{"tool_input":{"command":"/opt/homebrew/bin/tmux list-panes"}}'
    When call call_hook "$json"
    The output should equal ''
  End

  It 'names the absolute-path escape hatch in the denial'
    json='{"tool_input":{"command":"tmux list-panes"}}'
    When call call_hook "$json"
    The output should include 'absolute path'
  End
End
