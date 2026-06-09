# tb shell integration (bash) — source via: source <(tb init --bash)
if [ -n "$TMUX_PANE" ] && [ -z "$_tb_loaded" ]; then
  _tb_loaded=1
  _tb_nonce=""
  _tb_in_cmd=""
  _tb_in_precmd=""
  _tb_prev_debug="$(trap -p DEBUG | sed -n "s/^trap -- '\(.*\)' DEBUG$/\1/p")"
  _tb_preexec() {
    [ -n "$COMP_LINE" ] && return
    [ -n "$_tb_prev_debug" ] && eval "$_tb_prev_debug"
    # Skip when inside _tb_precmd to prevent re-entrancy from clobbering _tb_nonce.
    [ -n "$_tb_in_precmd" ] && return
    if [ -z "$_tb_in_cmd" ]; then
      # Only lock _tb_in_cmd and capture nonce when there is actually a pending
      # nonce — this prevents PROMPT_COMMAND sub-commands (e.g. a coexisting
      # 'echo mark') from setting _tb_in_cmd=1 when no command is in flight,
      # which would cause the NEXT user command's preexec to be skipped.
      local _tb_p
      _tb_p=$(tmux show -p -t "$TMUX_PANE" -v @tb_pending 2>/dev/null)
      if [ -n "$_tb_p" ]; then
        _tb_in_cmd=1
        _tb_nonce=$_tb_p
        tmux set -p -t "$TMUX_PANE" -u @tb_pending 2>/dev/null
      fi
    fi
  }
  _tb_precmd() {
    local ec=$?
    _tb_in_precmd=1
    _tb_in_cmd=""
    if [ -n "$_tb_nonce" ]; then
      tmux set -p -t "$TMUX_PANE" "@tb_exit_${_tb_nonce}" "$ec" 2>/dev/null
      tmux set -p -t "$TMUX_PANE" "@tb_done_${_tb_nonce}" 1 2>/dev/null
      tmux wait-for -S "tb_done_${_tb_nonce}" 2>/dev/null
      _tb_nonce=""
    fi
    _tb_in_precmd=""
    return $ec   # restore $? so the user's later PROMPT_COMMAND sees the real status
  }
  trap '_tb_preexec' DEBUG
  case "$PROMPT_COMMAND" in
    *_tb_precmd*) : ;;
    *) PROMPT_COMMAND="_tb_precmd${PROMPT_COMMAND:+; $PROMPT_COMMAND}" ;;
  esac
  tmux set -p -t "$TMUX_PANE" @tb_integrated 1 2>/dev/null
fi
