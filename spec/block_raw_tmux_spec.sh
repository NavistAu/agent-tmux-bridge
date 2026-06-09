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
End
