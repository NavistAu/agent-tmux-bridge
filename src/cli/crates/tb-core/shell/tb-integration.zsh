# tb shell integration (zsh) — source via: source <(tb init --zsh)
if [ -n "$TMUX_PANE" ]; then
  typeset -g _tb_nonce=""
  _tb_preexec() {
    _tb_nonce=$(tmux show -p -v @tb_pending 2>/dev/null)
    [ -n "$_tb_nonce" ] && tmux set -p -u @tb_pending 2>/dev/null
  }
  _tb_precmd() {
    local ec=$?
    if [ -n "$_tb_nonce" ]; then
      tmux set -p "@tb_exit_${_tb_nonce}" "$ec" 2>/dev/null
      tmux set -p "@tb_done_${_tb_nonce}" 1 2>/dev/null
      tmux wait-for -S "tb_done_${_tb_nonce}" 2>/dev/null
      _tb_nonce=""
    fi
  }
  autoload -Uz add-zsh-hook
  add-zsh-hook preexec _tb_preexec
  add-zsh-hook precmd _tb_precmd
  tmux set -p @tb_integrated 1 2>/dev/null
fi
