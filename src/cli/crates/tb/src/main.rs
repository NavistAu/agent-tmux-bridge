use clap::Parser;

mod commands;

#[derive(Parser)]
#[command(name = "tb", about = "tmux-claude-bridge: shared workspace CLI")]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    /// Output plain text instead of JSON
    #[arg(long, global = true)]
    plain: bool,

    /// Operate on unregistered panes (use raw pane ID)
    #[arg(long, global = true)]
    force: bool,

    /// Include full before/after pane capture + mechanism detail (debugging)
    #[arg(long, global = true)]
    verbose: bool,

    /// Spill bulky output to a $TMPDIR/tb-reports/ file; print a compact
    /// summary with a `report` path to Read/Grep instead of a large blob.
    #[arg(long, global = true)]
    report: bool,

    /// Operate on a specific namespace (default: the unnamespaced set)
    #[arg(long, global = true)]
    ns: Option<String>,

    /// Operate across all namespaces
    #[arg(long, global = true)]
    all_ns: bool,
}

#[derive(clap::Subcommand)]
enum Commands {
    /// Show registered panes (or all with --all)
    List {
        /// Show all panes, not just registered ones
        #[arg(long)]
        all: bool,
    },

    /// Read pane contents
    Read {
        /// Pane codeword (defaults to current pane)
        target: Option<String>,

        /// Number of scrollback lines to capture
        #[arg(long, short = 'n', default_value = "50")]
        lines: u32,
    },

    /// Search pane content for a pattern
    Find {
        /// Text pattern to search for (case-insensitive)
        pattern: String,
    },

    /// Show pane status (host, cwd, process, etc.)
    Status {
        /// Pane codeword (defaults to current pane)
        target: Option<String>,
    },

    /// Send text to a pane
    Send {
        /// Pane codeword (or raw ID with --force)
        target: String,

        /// Text to send
        text: String,

        /// Don't send Enter after text
        #[arg(long)]
        no_enter: bool,
    },

    /// Send a signal key (C-c, C-d, Escape, etc.)
    Signal {
        /// Pane codeword (or raw ID with --force)
        target: String,

        /// Key to send (e.g. C-c, C-d, Escape)
        key: String,
    },

    /// Register a pane with a codeword
    Mark {
        /// Codeword to assign
        name: String,

        /// Raw pane ID (defaults to current pane)
        #[arg(long)]
        pane: Option<String>,
    },

    /// Unregister a pane
    Unmark {
        /// Codeword to remove (defaults to current pane if omitted)
        name: Option<String>,
    },

    /// Unregister all panes
    Clear,

    /// Unregister marks for panes that no longer exist
    Prune,

    /// Start a command asynchronously, return a handle
    Start {
        /// Pane codeword (or raw ID with --force)
        target: String,
        /// Command to execute
        command: String,
    },

    /// Check status of an async command
    Poll {
        /// Handle ID from tb start
        handle: String,
    },

    /// Block until an async command completes
    Await {
        /// Handle ID from tb start
        handle: String,
        /// Timeout in seconds
        #[arg(long, default_value = "30")]
        timeout: u64,
    },

    /// Cancel a running async command
    Cancel {
        /// Handle ID from tb start
        handle: String,
    },

    /// Manage secrets via the vault daemon
    Vault {
        #[command(subcommand)]
        action: VaultAction,
    },

    /// Calibrate mode detection for a pane
    Probe {
        /// Pane codeword (or raw ID with --force)
        target: String,

        /// Key character for detection: A (append, default) or i (insert)
        #[arg(long, default_value = "A")]
        key: String,

        /// End in normal mode instead of insert mode
        #[arg(long)]
        normal: bool,
    },

    /// Check current vi mode of a pane (requires prior probe)
    Mode {
        /// Pane codeword (or raw ID with --force)
        target: String,
    },

    /// Execute a command in a pane and capture output
    Run {
        /// Pane codeword (or raw ID with --force)
        target: String,

        /// Command to execute
        command: String,

        /// Timeout in seconds
        #[arg(long, default_value = "30")]
        timeout: u64,
    },

    /// Print shell integration to source (enables invisible exit-code capture)
    Init {
        #[arg(long)] zsh: bool,
        #[arg(long)] bash: bool,
        #[arg(long)] fish: bool,
    },
}

#[derive(clap::Subcommand)]
enum VaultAction {
    /// Store a secret from stdin
    Store {
        /// Secret name
        name: String,
        /// Associated pane codewords
        #[arg(long, required = true, num_args = 1..)]
        pane: Vec<String>,
        /// Time-to-live (e.g. "1h", "30m", "3600")
        #[arg(long)]
        ttl: Option<String>,
    },
    /// Capture a credential from the user via a pane prompt
    Capture {
        /// Secret name
        name: String,
        /// Pane to prompt in
        #[arg(long)]
        pane: String,
        /// Prompt text to show the user
        #[arg(long, default_value = "Enter secret:")]
        prompt: String,
        /// Time-to-live
        #[arg(long)]
        ttl: Option<String>,
    },
    /// Send a stored secret to a pane
    Send {
        /// Secret name
        name: String,
        /// Target pane codeword
        pane: String,
    },
    /// List stored secrets (names and metadata only)
    List,
    /// Delete a secret or all secrets
    Purge {
        /// Secret name to purge (omit for --all)
        name: Option<String>,
        /// Purge all secrets
        #[arg(long)]
        all: bool,
    },
}

fn main() {
    use commands::mark::resolve_target_or_current;

    let cli = Cli::parse();
    match cli.command {
        Commands::List { all } => commands::list::run(all, cli.plain, cli.report, cli.ns.as_deref(), cli.all_ns),
        Commands::Read { target, lines } => {
            let target = resolve_target_or_current(target.as_deref());
            commands::read::run(&target, lines, cli.force, cli.plain, cli.report)
        }
        Commands::Find { pattern } => commands::find::run(&pattern, cli.plain, cli.report),
        Commands::Status { target } => {
            let target = resolve_target_or_current(target.as_deref());
            commands::status::run(&target, cli.force, cli.plain, cli.report)
        }
        Commands::Send {
            target,
            text,
            no_enter,
        } => commands::send::run(&target, &text, no_enter, cli.force, cli.plain, cli.report),
        Commands::Signal { target, key } => {
            commands::signal::run(&target, &key, cli.force, cli.plain)
        }
        Commands::Mark { name, pane } => commands::mark::run_mark(&name, pane.as_deref()),
        Commands::Unmark { name } => commands::mark::run_unmark(name.as_deref()),
        Commands::Clear => commands::mark::run_clear(cli.ns.as_deref(), cli.all_ns),
        Commands::Prune => commands::mark::run_prune(cli.ns.as_deref(), cli.all_ns),
        Commands::Start { target, command } => {
            commands::start::run(&target, &command, cli.force, cli.plain)
        }
        Commands::Poll { handle } => commands::poll::run(&handle, cli.plain, cli.verbose, cli.report),
        Commands::Await { handle, timeout } => commands::await_cmd::run(&handle, timeout, cli.plain, cli.verbose, cli.report),
        Commands::Cancel { handle } => commands::cancel::run(&handle, cli.plain, cli.verbose, cli.report),
        Commands::Vault { action } => match action {
            VaultAction::Store { name, pane, ttl } => {
                commands::vault::run_store(&name, &pane, ttl.as_deref(), cli.plain)
            }
            VaultAction::Capture {
                name,
                pane,
                prompt,
                ttl,
            } => commands::vault::run_capture(
                &name,
                &pane,
                &prompt,
                ttl.as_deref(),
                cli.force,
                cli.plain,
            ),
            VaultAction::Send { name, pane } => {
                commands::vault::run_send(&name, &pane, cli.force, cli.plain)
            }
            VaultAction::List => commands::vault::run_list(cli.plain),
            VaultAction::Purge { name, all } => {
                commands::vault::run_purge(name.as_deref(), all, cli.plain)
            }
        },
        Commands::Probe { target, key, normal } => {
            commands::probe::probe(&target, cli.force, Some(key), normal);
        }
        Commands::Mode { target } => {
            commands::mode::mode(&target, cli.force);
        }
        Commands::Run {
            target,
            command,
            timeout,
        } => commands::run::run(&target, &command, timeout, cli.force, cli.plain, cli.verbose, cli.report),
        Commands::Init { zsh, bash, fish } => {
            let shell = if zsh { Some("zsh") } else if bash { Some("bash") }
                        else if fish { Some("fish") } else { None };
            commands::init::run(shell);
        }
    }
}
