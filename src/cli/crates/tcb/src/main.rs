use clap::Parser;

#[derive(Parser)]
#[command(name = "tcb", about = "tmux-claude-bridge: shared workspace CLI")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(clap::Subcommand)]
enum Commands {
    /// Show registered panes
    List,
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        Commands::List => {
            eprintln!("tcb list: not yet implemented");
            std::process::exit(1);
        }
    }
}
