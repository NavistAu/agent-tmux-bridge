use clap::Parser;

mod commands;

#[derive(Parser)]
#[command(name = "tcb", about = "tmux-claude-bridge: shared workspace CLI")]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    /// Output plain text instead of JSON
    #[arg(long, global = true)]
    plain: bool,

    /// Operate on unregistered panes (use raw pane ID)
    #[arg(long, global = true)]
    force: bool,
}

#[derive(clap::Subcommand)]
enum Commands {
    /// Show all panes (registered and unregistered)
    List,

    /// Read pane contents
    Read {
        /// Pane codeword (or raw ID with --force)
        target: String,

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
        /// Pane codeword (or raw ID with --force)
        target: String,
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
        /// Codeword to remove
        name: String,
    },

    /// Output shell integration script for sourcing
    #[command(name = "shell-init")]
    ShellInit {
        /// Shell type (bash, zsh). Auto-detected from $SHELL if not specified.
        #[arg(long)]
        shell: Option<String>,
    },

    /// Start a command asynchronously, return a handle
    Start {
        /// Pane codeword (or raw ID with --force)
        target: String,
        /// Command to execute
        command: String,
    },

    /// Check status of an async command
    Poll {
        /// Handle ID from tcb start
        handle: String,
    },

    /// Block until an async command completes
    Await {
        /// Handle ID from tcb start
        handle: String,
        /// Timeout in seconds
        #[arg(long, default_value = "30")]
        timeout: u64,
    },

    /// Cancel a running async command
    Cancel {
        /// Handle ID from tcb start
        handle: String,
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
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        Commands::List => commands::list::run(cli.plain),
        Commands::Read { target, lines } => {
            commands::read::run(&target, lines, cli.force, cli.plain)
        }
        Commands::Find { pattern } => commands::find::run(&pattern, cli.plain),
        Commands::Status { target } => commands::status::run(&target, cli.force, cli.plain),
        Commands::Send {
            target,
            text,
            no_enter,
        } => commands::send::run(&target, &text, no_enter, cli.force, cli.plain),
        Commands::Signal { target, key } => {
            commands::signal::run(&target, &key, cli.force, cli.plain)
        }
        Commands::Mark { name, pane } => commands::mark::run_mark(&name, pane.as_deref()),
        Commands::Unmark { name } => commands::mark::run_unmark(&name),
        Commands::ShellInit { shell } => commands::shell_init::run(shell.as_deref()),
        Commands::Start { target, command } => {
            commands::start::run(&target, &command, cli.force, cli.plain)
        }
        Commands::Poll { handle } => commands::poll::run(&handle, cli.plain),
        Commands::Await { handle, timeout } => commands::await_cmd::run(&handle, timeout, cli.plain),
        Commands::Cancel { handle } => commands::cancel::run(&handle, cli.plain),
        Commands::Run {
            target,
            command,
            timeout,
        } => commands::run::run(&target, &command, timeout, cli.force, cli.plain),
    }
}
