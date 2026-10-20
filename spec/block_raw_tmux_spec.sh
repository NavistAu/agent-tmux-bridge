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

    It 'names the skill by its current name, not the pre-rename one'
      json='{"tool_input":{"command":"tmux list-panes"}}'
      When call call_hook "$json"
      The output should include 'per the tmux-bridge skill'
      The output should not include 'claude-tmux-bridge'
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

  Describe 'tmux as data to a tool that cannot run commands'
    # The interpreter rule used to fire on any command that held an interpreter
    # word anywhere (even inside a quoted grep pattern, or in a later `&&`
    # segment) plus a tmux token anywhere. A tool that cannot run commands and
    # only carries tmux as an argument does not need that refusal.

    It 'allows a grep pattern that happens to contain an interpreter word'
      json='{"tool_input":{"command":"grep -E \"a|python3 x tmux\" notes.txt"}}'
      When call call_hook "$json"
      The output should equal ''
    End

    It 'allows rg for tmux followed by an unrelated python run'
      json='{"tool_input":{"command":"rg -n tmux src && python3 --version"}}'
      When call call_hook "$json"
      The output should equal ''
    End

    It 'allows grep for tmux before an unrelated awk'
      json='{"tool_input":{"command":"grep -rn tmux README.md; awk \"BEGIN{print 1}\" README.md"}}'
      When call call_hook "$json"
      The output should equal ''
    End

    It 'allows ag with a tmux pattern before node'
      json='{"tool_input":{"command":"ag tmux . ; node --version"}}'
      When call call_hook "$json"
      The output should equal ''
    End

    It 'allows cat of a tmux config directory before a perl run'
      json='{"tool_input":{"command":"cat ~/.config/tmux/bindings.conf && perl -v"}}'
      When call call_hook "$json"
      The output should equal ''
    End

    It 'allows head, tail and ls on tmux paths before python'
      json='{"tool_input":{"command":"head -5 ~/.config/tmux/a; tail -5 ~/.config/tmux/b; ls ~/.config/tmux/; python3 -V"}}'
      When call call_hook "$json"
      The output should equal ''
    End

    It 'allows a jq filter that names tmux before python'
      json='{"tool_input":{"command":"jq \".tmux | length\" x.json && python3 -V"}}'
      When call call_hook "$json"
      The output should equal ''
    End

    It 'allows sed that only prints matching text, before python'
      json='{"tool_input":{"command":"sed -n \"/tmux/p\" notes.txt && python3 -V"}}'
      When call call_hook "$json"
      The output should equal ''
    End

    It 'allows an environment assignment in front of the later interpreter'
      json='{"tool_input":{"command":"rg tmux src && PYTHONPATH=. python3 -V"}}'
      When call call_hook "$json"
      The output should equal ''
    End
  End

  Describe 'everything that could execute tmux is still refused'
    # The security boundary. None of these may be narrowed by the data-tool
    # exemption above.

    It 'denies python -c with tmux in the program'
      json='{"tool_input":{"command":"python3 -c \"import os; os.system(\\\"tmux ls\\\")\""}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies python even when tmux is only a harmless-looking string'
      json='{"tool_input":{"command":"python3 -c \"print(\\\"tmux\\\")\""}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies node -e'
      json='{"tool_input":{"command":"node -e \"require(\\\"child_process\\\").exec(\\\"tmux ls\\\")\""}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies perl -e'
      json='{"tool_input":{"command":"perl -e \"system(q(tmux ls))\""}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies ruby -e'
      json='{"tool_input":{"command":"ruby -e \"system(%q(tmux ls))\""}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies bash -c'
      json='{"tool_input":{"command":"bash -c \"tmux ls\""}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies a login shell -lc'
      json='{"tool_input":{"command":"zsh -lc \"tmux ls\""}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies awk with system()'
      json='{"tool_input":{"command":"awk \"BEGIN{system(\\\"tmux ls\\\")}\""}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies sed with the s///e flag'
      json='{"tool_input":{"command":"echo x | sed \"s/x/tmux ls/e\""}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies the sed e command'
      json='{"tool_input":{"command":"sed \"1e tmux ls\" file"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies xargs tmux'
      json='{"tool_input":{"command":"echo %1 | xargs tmux kill-pane -t"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies xargs with options before tmux'
      json='{"tool_input":{"command":"echo %1 | xargs -I {} tmux kill-pane -t {}"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies env with an assignment before tmux'
      json='{"tool_input":{"command":"env FOO=1 tmux kill-server"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies find -exec tmux'
      json='{"tool_input":{"command":"find . -maxdepth 0 -exec tmux ls ;"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies eval with tmux'
      json='{"tool_input":{"command":"eval \"tmux ls\""}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies tmux text piped from grep into xargs sh'
      json='{"tool_input":{"command":"grep tmux cmds.txt | xargs -I{} sh -c {}"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies tmux text piped from echo into sed e'
      json='{"tool_input":{"command":"echo tmux ls | sed e"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies a data tool followed by python that has tmux itself'
      json='{"tool_input":{"command":"grep x f && python3 -c \"import os;os.system(\\\"tmux ls\\\")\""}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies tmux text sent into python through a pipe'
      json='{"tool_input":{"command":"grep tmux cmds.txt | python3 -c \"import os,sys;os.system(sys.stdin.read())\""}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies an interpreter reached through a variable'
      json='{"tool_input":{"command":"P=python3; $P -c \"import os;os.system(\\\"tmux ls\\\")\""}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies a command substitution that runs tmux inside a grep argument'
      json='{"tool_input":{"command":"grep \"$(tmux ls)\" f; python3 -V"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies a non-data command with tmux next to an interpreter'
      json='{"tool_input":{"command":"git commit -m \"tmux\" && python3 -V"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies an unbalanced quote hiding an interpreter segment'
      json='{"tool_input":{"command":"grep tmux f; python3 -c \"os.system(1)"}}'
      When call call_hook "$json"
      The output should include 'deny'
    End

    It 'denies ripgrep running a preprocessor'
      json='{"tool_input":{"command":"rg --pre tmux x ."}}'
      When call call_hook "$json"
      The output should include 'deny'
    End
  End
End
