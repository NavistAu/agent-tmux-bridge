Describe 'block-raw-tmux hook'
  hook="plugin/hooks/block-raw-tmux.sh"

  call_hook() { printf '%s' "$1" | "$hook"; }

  Describe 'plainly blocked forms'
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

    It 'denies tmux inside a command substitution'
      json='{"tool_input":{"command":"P=$(tmux display-message -p \"#{pane_id}\")"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies bare tmux with no subcommand'
      json='{"tool_input":{"command":"tmux"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies when one invocation in a chain is not introspection'
      json='{"tool_input":{"command":"tmux list-keys; tmux kill-pane"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End
  End

  Describe 'the escape hatches that used to work'
    # Each of these was ALLOWED before the scope-and-grants change. The
    # absolute-path form was not merely unblocked — the denial message named it
    # as the supported way around the hook, and an agent used it to drive tmux
    # outside tb for a whole session.

    It 'denies a path-qualified tmux'
      json='{"tool_input":{"command":"/opt/homebrew/bin/tmux list-panes"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'never names an absolute-path bypass in the denial'
      json='{"tool_input":{"command":"tmux list-panes"}}'
      When call call_hook "$json"
      The output should not include 'absolute path'
      The output should not include 'bypass this hook'
    End

    It 'points at the grant instead, and says it cannot be self-issued'
      json='{"tool_input":{"command":"tmux list-panes"}}'
      When call call_hook "$json"
      The output should include 'tb grant raw-tmux'
      The output should include 'cannot grant it to yourself'
    End

    It 'denies tmux behind env'
      json='{"tool_input":{"command":"env tmux kill-pane"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies tmux behind command'
      json='{"tool_input":{"command":"command tmux send-keys -t %1 hi"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies tmux behind sudo'
      json='{"tool_input":{"command":"sudo tmux kill-server"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies a python one-liner that mentions tmux'
      json='{"tool_input":{"command":"python3 -c \"import subprocess;subprocess.run([1])\" # tmux"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies sh -c that mentions tmux'
      json='{"tool_input":{"command":"sh -c \"tmux send-keys -t %3 rm\""}}'
      When call call_hook "$json"
      The output should include 'deny'
    End
  End

  Describe 'the allowlist is not a scope leak'
    # show-options/show-hooks/show-environment accept `-t`, so allowing them
    # unqualified let a caller read options on panes it has no scope for.
    # Only subcommands that cannot take a target survive.

    It 'denies show-options against a pane'
      json='{"tool_input":{"command":"tmux show-options -p -t %5 @tb_name"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies show-options even behind a socket flag'
      json='{"tool_input":{"command":"tmux -S /tmp/sock show-options -g"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies show-environment'
      json='{"tool_input":{"command":"tmux show-environment"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'allows list-keys, which takes no target'
      json='{"tool_input":{"command":"tmux list-keys | grep switch-client"}}'
      When call call_hook "$json"
      The output should equal ''
    End

    It 'allows list-commands behind global flags'
      json='{"tool_input":{"command":"tmux -L work list-commands"}}'
      When call call_hook "$json"
      The output should equal ''
    End
  End

  Describe 'commands that are not driving tmux'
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

    It 'allows a path containing tmux'
      json='{"tool_input":{"command":"ls plugin/hooks/block-raw-tmux.sh"}}'
      When call call_hook "$json"
      The output should equal ''
    End

    It 'allows this repository name'
      json='{"tool_input":{"command":"cd ~/ws/claude/tmux-bridge && cargo build"}}'
      When call call_hook "$json"
      The output should equal ''
    End

    It 'allows a dotfile path'
      json='{"tool_input":{"command":"cat ~/.tmux.conf"}}'
      When call call_hook "$json"
      The output should equal ''
    End

    It 'allows a command with no tmux token at all'
      json='{"tool_input":{"command":"git status"}}'
      When call call_hook "$json"
      The output should equal ''
    End

    # Regression: the fast path used a substring test, so `tmux-bridge` in a
    # path counted as a mention. Combined with the interpreter rule that
    # denied any python3/perl/node command touching this repo's own files.
    It 'allows an interpreter run against a path containing tmux'
      json='{"tool_input":{"command":"python3 -c \"print(1)\" plugin/skills/tmux-bridge/SKILL.md"}}'
      When call call_hook "$json"
      The output should equal ''
    End

    It 'allows an interpreter editing this hook file itself'
      json='{"tool_input":{"command":"python3 edit.py plugin/hooks/block-raw-tmux.sh"}}'
      When call call_hook "$json"
      The output should equal ''
    End

    It 'still denies an interpreter with a real tmux token'
      json='{"tool_input":{"command":"python3 -c \"import os; os.system(\\\"tmux ls\\\")\" plugin/skills/tmux-bridge/SKILL.md"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End
  End

  Describe 'prose is never escalated to the human'
    # An earlier revision returned `ask` for any bare `tmux` word outside
    # command position. It fired on this repo's own test commands and on commit
    # messages. Asking a human to classify a shell string is the work this hook
    # exists to remove from them, and a prompt that mostly cries wolf teaches
    # reflexive approval — which erodes the deny that matters.

    It 'allows a commit message mentioning tmux'
      json='{"tool_input":{"command":"git commit -m \"fix tmux hook\""}}'
      When call call_hook "$json"
      The output should equal ''
    End

    It 'allows prose mentioning tmux'
      json='{"tool_input":{"command":"echo \"run tmux later\""}}'
      When call call_hook "$json"
      The output should equal ''
    End

    It 'allows the exact command that wrongly prompted the user'
      json='{"tool_input":{"command":"echo \"--- anchor unset (outside tmux) ---\"; env -u TMUX_PANE ./target/debug/tb list"}}'
      When call call_hook "$json"
      The output should equal ''
    End

    It 'never emits an ask decision at all'
      json='{"tool_input":{"command":"echo \"tmux\"; git log --oneline"}}'
      When call call_hook "$json"
      The output should not include 'ask'
    End
  End

  Describe 'variable indirection'
    # The one obfuscation worth a rule: deterministic to spot, and the shape a
    # caller reaches for first when a plain invocation is refused. Deeper
    # obfuscation is out of reach of a bash regex and is documented as such
    # rather than pretended away.

    It 'denies tmux assigned to a variable'
      json='{"tool_input":{"command":"x=tmux; $x send-keys -t %1 rm"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies a path-qualified tmux assigned to a variable'
      json='{"tool_input":{"command":"T=/opt/homebrew/bin/tmux && $T kill-pane"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'does not mistake an unrelated assignment for one'
      json='{"tool_input":{"command":"TMUX_PANE=%57 ./target/debug/tb list --all"}}'
      When call call_hook "$json"
      The output should equal ''
    End
  End
End
