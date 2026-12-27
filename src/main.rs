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
use crate::config::{Config, ConfigFile};
use crate::git::{GitShell, RealGitShell};
use chrono::{DateTime, Utc};
use clap::{Parser, Subcommand};
use rtoolbox::env::{Env, RealEnv};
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
        #[command(subcommand)]
        action: commands::timeslot::TimeslotCommands,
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
    let stdin_input = if matches!(&cli.command, Commands::PrePushHook) {
        let mut input = String::new();
        std::io::stdin().read_to_string(&mut input).ok();
        input
    } else {
        String::new()
    };
    let exit_code = dispatch_command(cli.command, &mut config, now, &env, &shell, &stdin_input);

    std::process::exit(exit_code);
}

fn dispatch_command(
    command: Commands,
    config: &mut Config,
    now: DateTime<Utc>,
    env: &dyn Env,
    shell: &dyn GitShell,
    stdin_input: &str,
) -> i32 {
    match command {
        Commands::Info => commands::info::run_info_command(config),
        Commands::Config {
            edit,
            timezone,
            allow_push_outside_timeslot,
        } => commands::config::run_config_command(
            config,
            ConfigOptions {
                edit,
                allow_push_outside_timeslot,
                timezone,
            },
            env,
        ),
        Commands::Timeslot { action } => commands::timeslot::run_timeslot_command(action, config),
        Commands::Commit { args } => {
            commands::commit::commit_with_shell(now, shell, &args, config, env)
        }
        Commands::Push { args } => commands::push::push_with_shell(now, shell, &args, config, env),
        Commands::Rebase { args } => commands::rebase::rebase_with_shell(shell, &args, config, env),
        Commands::RewriteHistory { commit } => {
            commands::rewrite_history::run_rewrite_history_command(
                now,
                shell,
                commit.as_deref(),
                config,
                env,
            )
        }
        Commands::Override { action } => commands::r#override::run_override_command(
            now,
            action,
            config,
            env,
            &commands::r#override::StdinConfirmation,
        ),
        Commands::PreCommitHook => {
            commands::pre_commit_hook::run_pre_commit_hook_command(now, shell, config, env)
        }
        Commands::PrePushHook => {
            commands::pre_push_hook::run_pre_push_hook_command(now, shell, config, stdin_input, env)
        }
        Commands::PreRebaseHook => {
            commands::pre_rebase_hook::run_pre_rebase_hook_command(now, config, env)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::r#override::OverrideCommands;
    use crate::commands::timeslot::TimeslotCommands;
    use crate::config::{ConfigData, TimeslotConfig};
    use crate::git::{MockGitShell, SpawnResult};
    use crate::test_support::test_config;
    use chrono::TimeZone;
    use rtoolbox::env::MockEnv;

    fn fixed_now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2023, 7, 4, 10, 0, 0).unwrap()
    }

    fn always_open_timeslot_config() -> Config {
        test_config(ConfigData {
            timeslots: vec![TimeslotConfig {
                days: "1-7".to_string(),
                start: "0000".to_string(),
                end: "2359".to_string(),
            }],
            timezone: Some("UTC".to_string()),
            ..ConfigData::default()
        })
    }

    #[test]
    fn dispatches_info_to_info_command() {
        let mut config = test_config(ConfigData::default());
        let exit_code = dispatch_command(
            Commands::Info,
            &mut config,
            fixed_now(),
            &MockEnv::new(),
            &MockGitShell::new(),
            "",
        );
        assert_eq!(exit_code, 0);
    }

    #[test]
    fn dispatches_config_to_config_command() {
        let mut config = test_config(ConfigData::default());
        let command = Commands::Config {
            edit: false,
            timezone: Some("Europe/Paris".to_string()),
            allow_push_outside_timeslot: None,
        };
        let exit_code = dispatch_command(
            command,
            &mut config,
            fixed_now(),
            &MockEnv::new(),
            &MockGitShell::new(),
            "",
        );
        assert_eq!(exit_code, 0);
        assert_eq!(config.get_timezone(), "Europe/Paris");
    }

    #[test]
    fn dispatches_timeslot_add_to_timeslot_command() {
        let mut config = test_config(ConfigData::default());
        let command = Commands::Timeslot {
            action: TimeslotCommands::Add {
                days: "1-5".to_string(),
                start: "0900".to_string(),
                end: "1700".to_string(),
            },
        };
        let exit_code = dispatch_command(
            command,
            &mut config,
            fixed_now(),
            &MockEnv::new(),
            &MockGitShell::new(),
            "",
        );
        assert_eq!(exit_code, 0);
        assert_eq!(config.data.timeslots.len(), 1);
    }

    #[test]
    fn dispatches_timeslot_list_to_timeslot_command() {
        let mut config = test_config(ConfigData {
            timeslots: vec![TimeslotConfig {
                days: "1-5".to_string(),
                start: "0900".to_string(),
                end: "1700".to_string(),
            }],
            ..ConfigData::default()
        });
        let command = Commands::Timeslot {
            action: TimeslotCommands::List,
        };
        let exit_code = dispatch_command(
            command,
            &mut config,
            fixed_now(),
            &MockEnv::new(),
            &MockGitShell::new(),
            "",
        );
        assert_eq!(exit_code, 0);
        assert_eq!(config.data.timeslots.len(), 1);
        assert_eq!(config.data.timeslots[0].days, "1-5");
        assert_eq!(config.data.timeslots[0].start, "0900");
        assert_eq!(config.data.timeslots[0].end, "1700");
    }

    #[test]
    fn dispatches_commit_to_commit_command() {
        let mut config = test_config(ConfigData::default());
        let command = Commands::Commit { args: vec![] };
        let exit_code = dispatch_command(
            command,
            &mut config,
            fixed_now(),
            &MockEnv::new(),
            &MockGitShell::new(),
            "",
        );
        assert_eq!(exit_code, 1);
    }

    #[test]
    fn dispatches_push_to_push_command() {
        let mut config = test_config(ConfigData::default());
        let command = Commands::Push { args: vec![] };
        let exit_code = dispatch_command(
            command,
            &mut config,
            fixed_now(),
            &MockEnv::new(),
            &MockGitShell::new(),
            "",
        );
        assert_eq!(exit_code, 1);
    }

    #[test]
    fn dispatches_rebase_to_rebase_command() {
        let mut config = test_config(ConfigData::default());
        let command = Commands::Rebase { args: vec![] };
        let exit_code = dispatch_command(
            command,
            &mut config,
            fixed_now(),
            &MockEnv::new(),
            &MockGitShell::new(),
            "",
        );
        assert_eq!(exit_code, 1);
    }

    #[test]
    fn dispatches_rewrite_history_to_rewrite_history_command() {
        let mut config = test_config(ConfigData::default());
        let command = Commands::RewriteHistory { commit: None };
        let exit_code = dispatch_command(
            command,
            &mut config,
            fixed_now(),
            &MockEnv::new(),
            &MockGitShell::new(),
            "",
        );
        assert_eq!(exit_code, 1);
    }

    #[test]
    fn dispatches_override_to_override_command() {
        let mut config = test_config(ConfigData::default());
        let command = Commands::Override {
            action: OverrideCommands::Status,
        };
        let exit_code = dispatch_command(
            command,
            &mut config,
            fixed_now(),
            &MockEnv::new(),
            &MockGitShell::new(),
            "",
        );
        assert_eq!(exit_code, 0);
    }

    #[test]
    fn dispatches_pre_commit_hook_to_pre_commit_hook_command() {
        let mut config = test_config(ConfigData::default());
        let exit_code = dispatch_command(
            Commands::PreCommitHook,
            &mut config,
            fixed_now(),
            &MockEnv::new(),
            &MockGitShell::new(),
            "",
        );
        assert_eq!(exit_code, 1);
    }

    #[test]
    fn dispatches_pre_push_hook_to_pre_push_hook_command_with_stdin_input() {
        let mut config = always_open_timeslot_config();
        let now = fixed_now();
        let future_date = (now + chrono::Duration::days(1)).to_rfc3339();
        let mut shell = MockGitShell::new();
        shell.expect_spawn_async().returning(move |_, _, _, _| {
            Ok(SpawnResult {
                code: 0,
                stdout: future_date.clone(),
                stderr: String::new(),
            })
        });
        let stdin_input = format!(
            "{} {} refs/heads/master {}",
            "0".repeat(40),
            "1".repeat(40),
            "2".repeat(40)
        );
        let exit_code = dispatch_command(
            Commands::PrePushHook,
            &mut config,
            now,
            &MockEnv::new(),
            &shell,
            &stdin_input,
        );
        assert_eq!(exit_code, 1);
    }

    #[test]
    fn dispatches_pre_rebase_hook_to_pre_rebase_hook_command() {
        let mut config = test_config(ConfigData::default());
        let exit_code = dispatch_command(
            Commands::PreRebaseHook,
            &mut config,
            fixed_now(),
            &MockEnv::new(),
            &MockGitShell::new(),
            "",
        );
        assert_eq!(exit_code, 1);
    }
}
