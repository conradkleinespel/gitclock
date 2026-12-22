mod config;
mod git;
mod spawn_async;
#[cfg(test)]
mod test_support;
mod timeslot;
mod commands {
    pub mod commit;
    pub mod config;
    pub mod info;
    pub mod r#override;
    pub mod pre_commit_hook;
    pub mod pre_push_hook;
    pub mod pre_rebase_hook;
    pub mod push;
    pub mod rebase;
    pub mod rewrite_history;
    pub mod timeslot;
}

use crate::commands::config::ConfigOptions;
use crate::commands::timeslot::TimeslotOptions;
use crate::config::{Config, ConfigFile};
use crate::git::RealGitShell;
use chrono::Utc;
use clap::{Parser, Subcommand};
use rtoolbox::env::RealEnv;
use std::io::Read;
use tracing_subscriber::{EnvFilter, fmt, prelude::*};

#[derive(Parser)]
#[command(name = "gitclock")]
#[command(about = "A CLI to schedule Git commits", version = "1.0.0")]
struct Cli {
    /// Enable verbose (debug) logging
    #[arg(short, long, global = true)]
    verbose: bool,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// View the location of your config file
    Info,
    /// Set configuration options
    Config {
        /// Open the configuration file in your default editor
        #[arg(long, conflicts_with_all = &["timezone", "allow_push_outside_timeslot"])]
        edit: bool,
        /// Set a specific, fixed, timezone to prevent leaking your system timezone
        #[arg(long)]
        timezone: Option<String>,
        /// Allow push command outside timeslots, may trigger CI runs
        #[arg(long)]
        allow_push_outside_timeslot: Option<bool>,
    },
    /// Manage timeslots in which to commit
    Timeslot {
        /// Add a timeslot, defined by --days, --start and --end
        #[arg(short, long)]
        add: bool,
        /// Days this timeslot applies to, eg 1-5 for Monday through Friday or 6-7 for Saturday and Sunday
        #[arg(long)]
        days: Option<String>,
        /// Start time, eg 0900 for 9am or 1730 for 5:30pm
        #[arg(long)]
        start: Option<String>,
        /// End time, eg 0900 for 9am or 1730 for 5:30pm
        #[arg(long)]
        end: Option<String>,
        /// List timeslots
        #[arg(short, long)]
        list: bool,
    },
    /// Run git commit with modified times
    Commit {
        /// Arguments to pass to git commit
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Run git push ensuring no commits are in the future
    Push {
        /// Arguments to pass to git push
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Run git rebase with the pre-commit hook
    Rebase {
        /// Arguments to pass to git rebase
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Rewrite git history with dates within timeslots
    RewriteHistory {
        /// Optional commit hash to rewrite history from
        #[arg(value_name = "COMMIT")]
        commit: Option<String>,
    },
    /// Temporarily override timeslot restrictions
    Override {
        #[command(subcommand)]
        action: commands::r#override::OverrideCommands,
    },
    /// Prevents mistakenly committing outside timeslots
    PreCommitHook,
    /// Prevents mistakenly pushing outside timeslots
    PrePushHook,
    /// Prevents mistakenly rebasing outside timeslots
    PreRebaseHook,
}

fn main() {
    let cli = Cli::parse();

    let env_filter = if cli.verbose {
        EnvFilter::from_default_env().add_directive(tracing::Level::DEBUG.into())
    } else {
        EnvFilter::from_default_env().add_directive(tracing::Level::INFO.into())
    };

    tracing_subscriber::registry()
        .with(fmt::layer().with_writer(std::io::stdout))
        .with(env_filter)
        .init();

    let mut config = match ConfigFile::from_confy("gitclock")
        .map_err(anyhow::Error::from)
        .and_then(Config::create_from_conf)
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Error loading config: {}", e);
            std::process::exit(1);
        }
    };

    if let Err(e) = config.check_config() {
        eprintln!("Configuration error: {}", e);
        println!();
        println!("To fix your configuration, edit:");
        println!("  {}", config.get_file_path().display());
        std::process::exit(2);
    }

    let now = Utc::now();
    let env = RealEnv;
    let shell = RealGitShell;
    let exit_code = match cli.command {
        Commands::Info => commands::info::run_info_command(&config),
        Commands::Config {
            edit,
            timezone,
            allow_push_outside_timeslot,
        } => commands::config::run_config_command(
            &mut config,
            ConfigOptions {
                edit,
                allow_push_outside_timeslot,
                timezone,
            },
            &env,
        ),
        Commands::Timeslot {
            add,
            days,
            start,
            end,
            list,
        } => commands::timeslot::run_timeslot_command(
            TimeslotOptions {
                add,
                list,
                days,
                start,
                end,
            },
            &mut config,
        ),
        Commands::Commit { args } => {
            commands::commit::commit_with_shell(now, &shell, &args, &config, &env)
        }
        Commands::Push { args } => {
            commands::push::push_with_shell(now, &shell, &args, &config, &env)
        }
        Commands::Rebase { args } => {
            commands::rebase::rebase_with_shell(&shell, &args, &config, &env)
        }
        Commands::RewriteHistory { commit } => {
            commands::rewrite_history::rewrite_history_with_shell(
                now,
                &shell,
                commit.as_deref(),
                &config,
                &env,
            )
        }
        Commands::Override { action } => {
            commands::r#override::run_cli_override(now, action, &config, &env)
        }
        Commands::PreCommitHook => {
            commands::pre_commit_hook::pre_commit_hook_with_shell(now, &shell, &config, &env)
        }
        Commands::PrePushHook => {
            let mut stdin_input = String::new();
            std::io::stdin().read_to_string(&mut stdin_input).ok();
            commands::pre_push_hook::pre_push_hook_with_shell(
                now,
                &shell,
                &config,
                &stdin_input,
                &env,
            )
        }
        Commands::PreRebaseHook => {
            commands::pre_rebase_hook::run_pre_rebase_hook_command(now, &config, &env)
        }
    };

    std::process::exit(exit_code);
}
