use clap::Parser;
use tb_core::output::OutputCtx;
use tb_core::render::Format;

mod commands;

#[derive(Parser)]
#[command(name = "tb", about = "tmux-claude-bridge: shared workspace CLI")]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    /// Output plain text instead of JSON (alias for --format text)
    #[arg(long, global = true)]
    plain: bool,

    /// Operate on unregistered panes (use raw pane ID)
    #[arg(long, global = true)]
    force: bool,

    /// Increase verbosity: -v, -vv, -vvv (levels 1-3; repeats beyond 3 clamp
    /// to 3). The higher of this and --verbose wins.
    #[arg(short = 'v', action = clap::ArgAction::Count, global = true)]
    v: u8,

    /// Include full before/after pane capture + mechanism detail (debugging).
    /// Compatibility flag equivalent to verbosity level 2.
    #[arg(long, global = true)]
    verbose: bool,

    /// Output format
    #[arg(long, global = true, value_name = "FORMAT")]
    format: Option<Format>,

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

/// Resolve the effective verbosity level (0..=3) from `-v`'s occurrence
/// count and `--verbose`'s bool. `-v` clamps at 3; `--verbose` maps to 2;
/// when both are given the higher of the two wins (spec §1).
fn resolve_level(v_count: u8, verbose: bool) -> u8 {
    let from_v = v_count.min(3);
    let from_verbose = if verbose { 2 } else { 0 };
    from_v.max(from_verbose)
}

/// Resolve the effective output format. An explicit `--format` wins
/// outright over `--plain` — `--format` is the more specific, newer flag,
/// so a caller that types it should get it regardless of a `--plain` also
/// present (e.g. from a wrapper script's default flags). Absent `--format`,
/// `--plain` acts as its documented alias for `--format text`. Absent both,
/// the command's own shape picks the default: CSV for tabular commands
/// (`list`, `find`, `vault list`), text for everything else.
fn resolve_format(explicit: Option<Format>, plain: bool, tabular: bool) -> Format {
    if let Some(f) = explicit {
        return f;
    }
    if plain {
        return Format::Text;
    }
    if tabular { Format::Csv } else { Format::Text }
}

/// Build the `OutputCtx` for a command, given whether it is one of the
/// tabular commands (CSV-by-default).
///
/// Takes the individual (`Copy`) flag fields rather than `&Cli`: `main`
/// matches on `cli.command` by value to destructure subcommand payloads,
/// which partially moves `cli` and would make a later `&cli` borrow illegal
/// even though every field this function needs is untouched by that move.
fn output_ctx(
    format: Option<Format>,
    plain: bool,
    v_count: u8,
    verbose: bool,
    report: bool,
    tabular: bool,
) -> OutputCtx {
    OutputCtx {
        format: resolve_format(format, plain, tabular),
        level: resolve_level(v_count, verbose),
        report,
    }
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

        /// Named view to delta against; minted and returned if omitted
        #[arg(long = "as")]
        as_name: Option<String>,

        /// Return the whole screen and reset the named view
        #[arg(long)]
        full: bool,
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

        /// Named view to delta against; minted and returned if omitted
        #[arg(long = "as")]
        as_name: Option<String>,

        /// Return the whole screen and reset the named view
        #[arg(long)]
        full: bool,
    },

    /// Transmit Enter and report whether the pending text from the last
    /// `send` was actually submitted (tranche F) — `send` composes this
    /// automatically unless `--no-enter` was passed.
    Submit {
        /// Pane codeword (or raw ID with --force)
        target: String,

        /// Timeout in seconds
        #[arg(long, default_value = "60")]
        timeout: u64,

        /// Named view to judge/advance; minted and returned if omitted
        #[arg(long = "as")]
        as_name: Option<String>,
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
        /// Regex to match against the captured screen; returns as soon as a
        /// line matches, racing the handle's own completion signal — the
        /// signal a `Diff`-strategy handle (repl/tui/unknown pane) otherwise
        /// lacks against a pane that never goes idle. No effect on
        /// `Integration`/`Sentinel` handles, which already have an exact
        /// exit code.
        #[arg(long)]
        until: Option<String>,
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

    /// Block until a pane's screen matches a predicate (await a handle,
    /// watch a pane — see `tb await` for the former)
    Watch {
        /// Pane codeword (or raw ID with --force)
        target: String,

        /// Regex to match against the captured screen; returns once a line
        /// matches
        #[arg(long)]
        until: Option<String>,

        /// Return once the screen has been stable for this many
        /// milliseconds (spinner/clock lines are tolerated)
        #[arg(long)]
        idle: Option<u64>,

        /// Timeout in seconds
        #[arg(long, default_value = "60")]
        timeout: u64,

        /// Named view to delta against; minted and returned if omitted
        #[arg(long = "as")]
        as_name: Option<String>,
    },

    /// Print shell integration to source (enables invisible exit-code capture)
    Init {
        #[arg(long)]
        zsh: bool,
        #[arg(long)]
        bash: bool,
        #[arg(long)]
        fish: bool,
    },

    /// Widen tb past its defaults (window scope, raw tmux denied).
    ///
    /// Requesting a grant displays a confirmation code on the user's screen and
    /// grants nothing. Ask the user to read the code out, then
    /// `tb grant --confirm <CODE>`. You cannot grant yourself anything.
    Grant {
        #[command(subcommand)]
        action: Option<GrantAction>,

        /// Exchange a code the user read out for the grant it stands for
        #[arg(long, value_name = "CODE")]
        confirm: Option<String>,

        /// Show what is currently granted
        #[arg(long)]
        status: bool,

        /// Drop all grants immediately
        #[arg(long)]
        revoke_all: bool,

        /// Spend one raw-tmux use; exit 0 if a grant was live. For the
        /// PreToolUse hook, not for interactive use.
        #[arg(long, hide = true)]
        consume_raw_tmux: bool,

        /// When requesting: how long to wait for the user to be viewing this
        /// window before giving up (30s, 10m)
        #[arg(long, value_name = "DURATION", default_value = "60s", global = true)]
        timeout: String,
    },
}

/// Grant limits. Exactly one is required — an unbounded grant is the state
/// this whole mechanism exists to prevent.
#[derive(clap::Args, Debug)]
struct GrantLimitArgs {
    /// Bound the grant to N invocations
    #[arg(long, value_name = "N")]
    uses: Option<u32>,

    /// Bound the grant to a duration: 30s, 10m, 2h
    #[arg(long = "for", value_name = "DURATION")]
    for_spec: Option<String>,

    /// Bound the grant to a wall-clock time today: 15:00
    #[arg(long, value_name = "HH:MM")]
    until: Option<String>,
}

#[derive(clap::Subcommand)]
enum GrantAction {
    /// Widen which panes tb may reach
    Scope {
        /// window (the default), session, or server
        level: String,

        #[command(flatten)]
        limit: GrantLimitArgs,
    },
    /// Allow raw tmux invocations from the Bash tool
    RawTmux {
        #[command(flatten)]
        limit: GrantLimitArgs,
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
        Commands::List { all } => {
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, true);
            commands::list::run(all, &ctx, cli.ns.as_deref(), cli.all_ns)
        }
        Commands::Read {
            target,
            lines,
            as_name,
            full,
        } => {
            let target = resolve_target_or_current(target.as_deref());
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
            commands::read::run(&target, lines, as_name.as_deref(), full, cli.force, &ctx)
        }
        Commands::Find { pattern } => {
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, true);
            commands::find::run(&pattern, &ctx)
        }
        Commands::Status { target } => {
            // Captured before resolution: a bare `tb status` (no explicit
            // target) is the "self" invocation the self-check runs on —
            // see docs/plans/2026-08-19-status-self-check.md. The
            // self-check "has nothing to do with which pane was targeted",
            // so unlike every other command this must not hard-error just
            // because the current pane isn't `tb mark`ed yet —
            // `resolve_self_target` falls back to the raw pane id (forced)
            // instead of `resolve_target_or_current`'s unconditional error.
            let is_self = target.is_none();
            let (target, force) = match target {
                Some(t) => (t, cli.force),
                None => commands::mark::resolve_self_target(cli.force),
            };
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
            commands::status::run(&target, force, is_self, &ctx)
        }
        Commands::Send {
            target,
            text,
            no_enter,
            as_name,
            full,
        } => {
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
            commands::send::run(
                &target,
                &text,
                no_enter,
                as_name.as_deref(),
                full,
                cli.force,
                &ctx,
            )
        }
        Commands::Submit {
            target,
            timeout,
            as_name,
        } => {
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
            commands::submit::run(&target, timeout, as_name.as_deref(), cli.force, &ctx)
        }
        Commands::Signal { target, key } => {
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
            commands::signal::run(&target, &key, cli.force, &ctx)
        }
        Commands::Mark { name, pane } => {
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
            commands::mark::run_mark(&name, pane.as_deref(), &ctx)
        }
        Commands::Unmark { name } => {
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
            commands::mark::run_unmark(name.as_deref(), &ctx)
        }
        Commands::Clear => {
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
            commands::mark::run_clear(cli.ns.as_deref(), cli.all_ns, &ctx)
        }
        Commands::Prune => {
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
            commands::mark::run_prune(cli.ns.as_deref(), cli.all_ns, &ctx)
        }
        Commands::Start { target, command } => {
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
            commands::start::run(&target, &command, cli.force, &ctx)
        }
        Commands::Poll { handle } => {
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
            commands::poll::run(&handle, &ctx)
        }
        Commands::Await {
            handle,
            until,
            timeout,
        } => {
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
            commands::await_cmd::run(&handle, until.as_deref(), timeout, &ctx)
        }
        Commands::Cancel { handle } => {
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
            commands::cancel::run(&handle, &ctx)
        }
        Commands::Vault { action } => match action {
            VaultAction::Store { name, pane, ttl } => {
                let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
                commands::vault::run_store(&name, &pane, ttl.as_deref(), &ctx)
            }
            VaultAction::Capture {
                name,
                pane,
                prompt,
                ttl,
            } => {
                let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
                commands::vault::run_capture(&name, &pane, &prompt, ttl.as_deref(), cli.force, &ctx)
            }
            VaultAction::Send { name, pane } => {
                let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
                commands::vault::run_send(&name, &pane, cli.force, &ctx)
            }
            VaultAction::List => {
                let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, true);
                commands::vault::run_list(&ctx)
            }
            VaultAction::Purge { name, all } => {
                let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
                commands::vault::run_purge(name.as_deref(), all, &ctx)
            }
        },
        Commands::Probe {
            target,
            key,
            normal,
        } => {
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
            commands::probe::probe(&target, cli.force, Some(key), normal, &ctx);
        }
        Commands::Mode { target } => {
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
            commands::mode::mode(&target, cli.force, &ctx);
        }
        Commands::Run {
            target,
            command,
            timeout,
        } => {
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
            commands::run::run(&target, &command, timeout, cli.force, &ctx)
        }
        Commands::Watch {
            target,
            until,
            idle,
            timeout,
            as_name,
        } => {
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
            commands::watch::run(
                &target,
                until.as_deref(),
                idle,
                timeout,
                as_name.as_deref(),
                cli.force,
                &ctx,
            )
        }
        Commands::Init { zsh, bash, fish } => {
            let shell = if zsh {
                Some("zsh")
            } else if bash {
                Some("bash")
            } else if fish {
                Some("fish")
            } else {
                None
            };
            commands::init::run(shell);
        }
        Commands::Grant {
            action,
            confirm,
            status,
            revoke_all,
            consume_raw_tmux,
            timeout,
        } => {
            // The hook path exits directly on a status code and never renders,
            // so it is checked before anything builds an OutputCtx.
            if consume_raw_tmux {
                commands::grant::consume_raw_tmux();
            }
            let ctx = output_ctx(cli.format, cli.plain, cli.v, cli.verbose, cli.report, false);
            if let Some(code) = confirm {
                commands::grant::confirm(&code, &ctx);
            } else if revoke_all {
                commands::grant::revoke(None, &ctx);
            } else if status || action.is_none() {
                // Bare `tb grant` reports rather than doing anything. A
                // typo'd grant request must not silently become a no-op that
                // the caller reads as success.
                commands::grant::status(&ctx);
            } else {
                let (kind, limit_args) = match action.unwrap() {
                    GrantAction::Scope { level, limit } => {
                        let parsed = match level.parse::<tb_core::scope::ScopeLevel>() {
                            Ok(l) => l,
                            Err(e) => tb_core::output::print_error(&e.to_string()),
                        };
                        (commands::grant::scope_kind(parsed), limit)
                    }
                    GrantAction::RawTmux { limit } => (tb_core::grant::GrantKind::RawTmux, limit),
                };
                let limit = match tb_core::grant::parse_limit(
                    limit_args.uses,
                    limit_args.for_spec.as_deref(),
                    limit_args.until.as_deref(),
                ) {
                    Ok(l) => l,
                    Err(e) => tb_core::output::print_error(&e.to_string()),
                };
                let wait_secs = match tb_core::grant::parse_duration(&timeout) {
                    Ok(s) => s,
                    Err(e) => tb_core::output::print_error(&e.to_string()),
                };
                commands::grant::request(kind, limit, wait_secs, &ctx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbosity_level_resolution() {
        let cases: &[(u8, bool, u8)] = &[
            (0, false, 0),
            (1, false, 1),
            (2, false, 2),
            (3, false, 3),
            (4, false, 3),
            (0, true, 2),
            (3, true, 3),
        ];
        for &(v_count, verbose, expected) in cases {
            assert_eq!(
                resolve_level(v_count, verbose),
                expected,
                "v_count={v_count} verbose={verbose}"
            );
        }
    }

    #[test]
    fn explicit_format_wins_over_plain() {
        assert_eq!(
            resolve_format(Some(Format::Json), true, false),
            Format::Json
        );
    }

    #[test]
    fn plain_aliases_to_text_format() {
        assert_eq!(resolve_format(None, true, false), Format::Text);
        assert_eq!(resolve_format(None, true, true), Format::Text);
    }

    #[test]
    fn default_format_is_shape_based() {
        assert_eq!(resolve_format(None, false, true), Format::Csv);
        assert_eq!(resolve_format(None, false, false), Format::Text);
    }
}
