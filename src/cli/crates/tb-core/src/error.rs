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

    /// An empty (or all-whitespace) codeword. tmux stores it as an empty
    /// `@tb_name`, which reads back as "no name at all", so accepting one
    /// would mark a pane that tb can then neither list nor unmark. See
    /// `pane::mark_pane`.
    #[error(
        "codeword must not be empty — give the pane a name, e.g. `tb mark infra --pane %3`\n       to unregister a pane instead, use `tb unmark`"
    )]
    CodewordEmpty,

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

    /// Pane `.0` exists but sits outside the current scope (`.1`). `.2` is the
    /// next level up, so the message can name the exact grant to ask for.
    /// Deliberately says nothing about *where* the target actually lives —
    /// see `scope::Scope::refusal`.
    #[error(
        "pane '{0}' is outside your {1} scope\n       ask the user to run: tb grant scope {2} --for 10m"
    )]
    ScopeRefused(String, String, String),

    /// No `$TMUX_PANE`, so there is no window to scope to and nothing is
    /// reachable. Distinct from `ScopeRefused` because no grant short of
    /// `server` can fix it.
    ///
    /// The message names the variable rather than concluding "not inside
    /// tmux": a `tmux run-shell` job (how a key binding invokes tb) has
    /// `$TMUX` set and `$TMUX_PANE` unset, so it lands here while sitting
    /// inside tmux. Such a caller fixes it by passing the anchor —
    /// `TMUX_PANE=#{pane_id} tb …` — not by asking for a server grant.
    #[error(
        "pane '{0}' is unreachable — $TMUX_PANE is not set, so tb has no anchor window\n       from a tmux run-shell/key binding, pass the anchor: TMUX_PANE=#{{pane_id}} tb ...\n       otherwise ask the user to run: tb grant scope server --for 10m"
    )]
    ScopeNoAnchor(String),

    /// A write was aimed at a pane with no codeword. `--force` opens reads on
    /// an unregistered pane, never writes — see `pane::require_designated`.
    #[error(
        "pane '{0}' has no codeword, so it is not a pane you may write to\n       --force lets you read an unregistered pane; it does not let you drive one\n       ask the user which pane they mean, then `tb mark <name> --pane <id>`"
    )]
    PaneNotDesignated(String),

    /// Look-before-touch: the caller holds no observation of this pane, so a
    /// write would be fired blind. See `crate::freshness`.
    #[error(
        "you have not read pane '{0}' — run `tb read {0}` first, then act on what it shows\n       (tb refuses writes to a pane you have not looked at)"
    )]
    NotLooked(String),

    /// The caller looked, but the pane has moved on since. The delta rides in
    /// the message so the refusal itself re-informs them.
    #[error(
        "pane '{0}' has changed since you read it — re-read it and decide again\n       what changed: {1}"
    )]
    ScreenMoved(String, String),

    #[error(
        "pane '{0}' is still changing — something is running or drawing\n       wait for it with `tb watch {0} --idle 500`, or `tb await <handle>` if you started it"
    )]
    PaneUnsettled(String),

    /// The pane is in a tmux mode (copy-mode, view-mode, ...). Keys sent to it
    /// run as that mode's key bindings, not as input to the program, and some
    /// of those bindings open blocking prompts that capture the user's client.
    #[error(
        "pane '{0}' is in tmux {1} — keys sent now would run as {1} bindings, not reach the program\n       ask the user to leave it (q in the pane), then `tb read {0}` and try again"
    )]
    PaneInMode(String, String),

    #[error("{0}")]
    GrantBadLimit(String),

    #[error(
        "no tmux client is attached, so the confirmation code cannot be shown to anyone — grant refused"
    )]
    GrantNoClient,

    #[error("no grant is awaiting confirmation — run `tb grant <kind>` first to get a code")]
    GrantNoPending,

    #[error("that confirmation code expired — ask the user to request a fresh one")]
    GrantChallengeExpired,

    #[error("wrong confirmation code — the pending grant has been cleared, start over")]
    GrantBadCode,

    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, TcbError>;
