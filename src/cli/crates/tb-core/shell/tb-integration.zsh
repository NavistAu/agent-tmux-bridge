# tb shell integration (zsh) — source via: source <(tb init --zsh)
if [ -n "$TMUX_PANE" ]; then
  typeset -g _tb_nonce=""
  _tb_preexec() {
    _tb_nonce=$(tmux show -p -t "$TMUX_PANE" -v @tb_pending 2>/dev/null)
    [ -n "$_tb_nonce" ] && tmux set -p -t "$TMUX_PANE" -u @tb_pending 2>/dev/null
  }
  _tb_precmd() {
    local ec=$?
    if [ -n "$_tb_nonce" ]; then
      tmux set -p -t "$TMUX_PANE" "@tb_exit_${_tb_nonce}" "$ec" 2>/dev/null
      tmux set -p -t "$TMUX_PANE" "@tb_done_${_tb_nonce}" 1 2>/dev/null
      tmux wait-for -S "tb_done_${_tb_nonce}" 2>/dev/null
      _tb_nonce=""
    fi
    return $ec   # restore $? so downstream precmd hooks see the real status
  }
  # Prepend (not add-zsh-hook, which appends): _tb_precmd must run BEFORE any
  # framework precmd hook (oh-my-zsh/starship) clobbers $? with a subcommand.
  precmd_functions=(_tb_precmd "${precmd_functions[@]}")
  preexec_functions=(_tb_preexec "${preexec_functions[@]}")
  tmux set -p -t "$TMUX_PANE" @tb_integrated 1 2>/dev/null
fi
