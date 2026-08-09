use thiserror::Error;

#[derive(Error, Debug)]
pub enum TcbError {
    #[error("tmux pane '{0}' not found")]
    PaneNotFound(String),

    #[error("pane '{0}' is not registered — use `tb mark` first")]
    PaneNotRegistered(String),

    #[error("codeword '{0}' not found — use `tb list` to see registered panes")]
    CodewordNotFound(String),

    #[error("codeword '{0}' is already in use by pane {1}")]
    CodewordTaken(String, String),

    #[error("codeword '{0}' is ambiguous — matches panes {1} (run `tb prune`/`tb clear` to fix)")]
    CodewordAmbiguous(String, String),

    #[error("pane '{0}' is locked by session {1}")]
    PaneLocked(String, String),

    #[error("command timed out after {0}s")]
    Timeout(u64),

    #[error("capture failed: {0}")]
    CaptureError(String),

    #[error("handle '{0}' not found")]
    HandleNotFound(String),

    #[error("vault error: {0}")]
    VaultError(String),

    #[error("tmux command failed: {0}")]
    TmuxCommand(String),

    #[error("tmux is not running")]
    TmuxNotRunning,

    #[error("unsupported command form: {0}")]
    UnsupportedCommand(String),

    /// The soft guard (spec §4): pane `.0` has a resolved Claude peer named
    /// `.1` with registry status `.2` ("unknown" when the registry's
    /// `status` was null), and `--force` was not passed. Raised by
    /// `session::guard_agent_pane`, which also hands back the peer's full
    /// `Session` alongside this error so `output::print_agent_guard_error`
    /// can report structured `peer`/`peer_status` fields — this variant
    /// itself carries only display strings, kept simple for `thiserror`'s
    /// message interpolation.
    #[error(
        "pane '{0}' is Claude session '{1}' ({2})\n       use SendMessage to reach it, or --force to drive the TUI directly"
    )]
    AgentPaneGuarded(String, String, String),

    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, TcbError>;
