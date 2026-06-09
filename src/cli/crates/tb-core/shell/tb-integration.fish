# tb shell integration (fish) — source via: tb init --fish | source
if set -q TMUX_PANE
    set -g _tb_nonce ""
    function _tb_preexec --on-event fish_preexec
        set -g _tb_nonce (tmux show -p -v @tb_pending 2>/dev/null)
        test -n "$_tb_nonce"; and tmux set -p -u @tb_pending 2>/dev/null
    end
    function _tb_postexec --on-event fish_postexec
        set -l ec $status
        if test -n "$_tb_nonce"
            tmux set -p "@tb_exit_$_tb_nonce" $ec 2>/dev/null
            tmux set -p "@tb_done_$_tb_nonce" 1 2>/dev/null
            tmux wait-for -S "tb_done_$_tb_nonce" 2>/dev/null
            set -g _tb_nonce ""
        end
    end
    tmux set -p @tb_integrated 1 2>/dev/null
end
