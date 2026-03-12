# tcb shell integration — compatible with bash and zsh
# Source via: eval "$(tcb shell-init)"

__tcb_exec() {
    local seq="$1"
    shift
    local outfile="/tmp/tcb-out-${seq}"
    local old_umask
    old_umask=$(umask)
    umask 077

    # Execute command, capture stdout+stderr to file
    eval "$*" > "$outfile" 2>&1
    local rc=$?

    # Write exit code to companion file
    printf '%d' "$rc" > "${outfile}.rc"

    # Restore umask
    umask "$old_umask"

    # Signal completion to tcb
    tmux wait-for -S "tcb-${seq}"

    return "$rc"
}

# Register capture mode with tmux so tcb can auto-detect
if [ -n "$TMUX_PANE" ]; then
    tmux set-option -p -t "$TMUX_PANE" "@tcb_mode" "shell-integration" 2>/dev/null
fi
