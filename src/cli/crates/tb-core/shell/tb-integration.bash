# tb shell integration (bash) — source via: source <(tb init --bash)
if [ -n "$TMUX_PANE" ] && [ -z "$_tb_loaded" ]; then
  _tb_loaded=1
  _tb_nonce=""
  _tb_in_cmd=""
  _tb_prev_debug="$(trap -p DEBUG | sed -n "s/^trap -- '\(.*\)' DEBUG$/\1/p")"
  _tb_preexec() {
    [ -n "$COMP_LINE" ] && return
    [ -n "$_tb_prev_debug" ] && eval "$_tb_prev_debug"
    if [ -z "$_tb_in_cmd" ]; then
      _tb_in_cmd=1
      _tb_nonce=$(tmux show -p -v @tb_pending 2>/dev/null)
      [ -n "$_tb_nonce" ] && tmux set -p -u @tb_pending 2>/dev/null
    fi
  }
  _tb_precmd() {
    local ec=$?
    _tb_in_cmd=""
    if [ -n "$_tb_nonce" ]; then
      tmux set -p "@tb_exit_${_tb_nonce}" "$ec" 2>/dev/null
      tmux set -p "@tb_done_${_tb_nonce}" 1 2>/dev/null
      tmux wait-for -S "tb_done_${_tb_nonce}" 2>/dev/null
      _tb_nonce=""
    fi
    return $ec   # restore $? so the user's later PROMPT_COMMAND sees the real status
  }
  trap '_tb_preexec' DEBUG
  case "$PROMPT_COMMAND" in
    *_tb_precmd*) : ;;
    *) PROMPT_COMMAND="_tb_precmd${PROMPT_COMMAND:+; $PROMPT_COMMAND}" ;;
  esac
  tmux set -p @tb_integrated 1 2>/dev/null
fi
