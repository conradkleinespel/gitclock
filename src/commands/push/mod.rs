use crate::commands::r#override::active_override;
use crate::config::Config;
use crate::git::{
    GitShell, get_first_past_commit_hash_with_shell, get_tracking_remote_and_branch_with_shell,
    git_push_with_shell,
};
use chrono::{DateTime, Utc};
use rtoolbox::env::Env;

pub fn push_with_shell(
    now: DateTime<Utc>,
    shell: &dyn GitShell,
    args: &[String],
    config: &Config,
    env: &dyn Env,
) -> i32 {
    let timeslots = config.get_timeslots();
    if timeslots.is_empty() {
        println!("No timeslots found. Please add timeslots.");
        return 1;
    }

    let has_push_override = config
        .get_overrides_file(env)
        .ok()
        .and_then(|path| active_override(now, &path))
        .is_some_and(|active| active.push_allowed);
    let is_within_timeslot = timeslots.iter().any(|t| t.is_date_within(now)) || has_push_override;

    if !config.get_allow_push_outside_timeslot() && !is_within_timeslot {
        eprintln!("Cannot push outside timeslot. This could cause CI to trigger.");
        return 1;
    }

    let past_commit = match get_first_past_commit_hash_with_shell(shell, now) {
        Ok(pc) => pc,
        Err(err) => {
            eprintln!("Error: {}", err);
            return 1;
        }
    };
    let first_past_commit_hash = past_commit.commit_hash;

    let tracking = match get_tracking_remote_and_branch_with_shell(shell) {
        Ok(t) => t,
        Err(err) => {
            eprintln!("Error: {}", err);
            return 1;
        }
    };

    let mut push_args = args.to_vec();
    push_args.push(tracking.remote);
    push_args.push(format!(
        "{}:refs/heads/{}",
        first_past_commit_hash, tracking.branch
    ));

    git_push_with_shell(shell, &push_args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, ConfigData, TimeslotConfig};
    use crate::git::{MockGitShell, SpawnResult};
    use crate::test_support::{set_override, test_config};
    use chrono::Datelike;
    use rtoolbox::env::MockEnv;

    fn config_outside_timeslot(now: DateTime<Utc>) -> Config {
        let weekday = now.weekday().number_from_monday();
        let other_weekday = if weekday == 7 { 1 } else { weekday + 1 };
        test_config(ConfigData {
            timeslots: vec![TimeslotConfig {
                days: format!("{}-{}", other_weekday, other_weekday),
                start: "0900".to_string(),
                end: "1700".to_string(),
            }],
            timezone: Some("UTC".to_string()),
            allow_push_outside_timeslot: Some(false),
            ..ConfigData::default()
        })
    }

    fn expect_successful_push(shell: &mut MockGitShell, now: DateTime<Utc>) {
        let commit_hash = "c".repeat(40);
        let log_output = format!("{} {} {}", commit_hash, now.to_rfc3339(), now.to_rfc3339());
        shell
            .expect_spawn_async()
            .with(
                mockall::predicate::eq("git"),
                mockall::predicate::eq(vec![
                    "log".to_string(),
                    "--pretty=format:%H %aI %cI".to_string(),
                    "--reverse".to_string(),
                ]),
                mockall::predicate::always(),
                mockall::predicate::always(),
            )
            .returning(move |_, _, _, _| {
                Ok(SpawnResult {
                    code: 0,
                    stdout: log_output.clone(),
                    stderr: "".to_string(),
                })
            });

        shell
            .expect_spawn_async()
            .with(
                mockall::predicate::eq("git"),
                mockall::predicate::eq(vec![
                    "rev-parse".to_string(),
                    "--abbrev-ref".to_string(),
                    "@{push}".to_string(),
                ]),
                mockall::predicate::always(),
                mockall::predicate::always(),
            )
            .returning(|_, _, _, _| {
                Ok(SpawnResult {
                    code: 0,
                    stdout: "origin/my-branch".to_string(),
                    stderr: "".to_string(),
                })
            });

        let push_hash = commit_hash.clone();
        shell
            .expect_spawn_async()
            .with(
                mockall::predicate::eq("git"),
                mockall::predicate::eq(vec![
                    "push".to_string(),
                    "origin".to_string(),
                    format!("{}:refs/heads/my-branch", push_hash),
                ]),
                mockall::predicate::always(),
                mockall::predicate::always(),
            )
            .returning(|_, _, _, _| {
                Ok(SpawnResult {
                    code: 0,
                    stdout: "".to_string(),
                    stderr: "".to_string(),
                })
            });
    }

    #[test]
    fn returns_error_with_empty_timeslots_config() {
        let config = test_config(ConfigData::default());
        let shell = MockGitShell::new();
        let now = Utc::now();
        assert_eq!(
            push_with_shell(now, &shell, &[], &config, &MockEnv::new()),
            1
        );
    }

    #[test]
    fn returns_error_when_pushing_outside_timeslots() {
        let now = Utc::now();
        let config = config_outside_timeslot(now);
        let shell = MockGitShell::new();

        assert_eq!(
            push_with_shell(now, &shell, &[], &config, &MockEnv::new()),
            1
        );
    }

    #[test]
    fn pushes_commits_that_are_in_the_past() {
        let mut shell = MockGitShell::new();
        let commit_hash = "c".repeat(40);
        let now = Utc::now();
        let log_output = format!("{} {} {}", commit_hash, now.to_rfc3339(), now.to_rfc3339());
        shell
            .expect_spawn_async()
            .with(
                mockall::predicate::eq("git"),
                mockall::predicate::eq(vec![
                    "log".to_string(),
                    "--pretty=format:%H %aI %cI".to_string(),
                    "--reverse".to_string(),
                ]),
                mockall::predicate::always(),
                mockall::predicate::always(),
            )
            .returning(move |_, _, _, _| {
                Ok(SpawnResult {
                    code: 0,
                    stdout: log_output.clone(),
                    stderr: "".to_string(),
                })
            });

        shell
            .expect_spawn_async()
            .with(
                mockall::predicate::eq("git"),
                mockall::predicate::eq(vec![
                    "rev-parse".to_string(),
                    "--abbrev-ref".to_string(),
                    "@{push}".to_string(),
                ]),
                mockall::predicate::always(),
                mockall::predicate::always(),
            )
            .returning(|_, _, _, _| {
                Ok(SpawnResult {
                    code: 0,
                    stdout: "origin/my-branch".to_string(),
                    stderr: "".to_string(),
                })
            });

        shell
            .expect_spawn_async()
            .with(
                mockall::predicate::eq("git"),
                mockall::predicate::eq(vec![
                    "push".to_string(),
                    "origin".to_string(),
                    format!("{}:refs/heads/my-branch", commit_hash),
                ]),
                mockall::predicate::always(),
                mockall::predicate::always(),
            )
            .returning(|_, _, _, _| {
                Ok(SpawnResult {
                    code: 0,
                    stdout: "".to_string(),
                    stderr: "".to_string(),
                })
            });

        let config = test_config(ConfigData {
            timeslots: vec![TimeslotConfig {
                days: "1-7".to_string(),
                start: "0000".to_string(),
                end: "2359".to_string(),
            }],
            timezone: Some("Europe/Paris".to_string()),
            allow_push_outside_timeslot: Some(true),
            ..ConfigData::default()
        });

        assert_eq!(
            push_with_shell(now, &shell, &[], &config, &MockEnv::new()),
            0
        );
    }

    #[test]
    fn fails_gracefully_when_passing_invalid_git_push_options() {
        let mut shell = MockGitShell::new();
        let commit_hash = "c".repeat(40);
        let now = Utc::now();
        let log_output = format!("{} {} {}", commit_hash, now.to_rfc3339(), now.to_rfc3339());
        shell
            .expect_spawn_async()
            .returning(move |binary, args, _, _| {
                if binary == "git" && args[0] == "log" {
                    Ok(SpawnResult {
                        code: 0,
                        stdout: log_output.clone(),
                        stderr: "".to_string(),
                    })
                } else if binary == "git" && args[0] == "rev-parse" {
                    Ok(SpawnResult {
                        code: 0,
                        stdout: "origin/my-branch".to_string(),
                        stderr: "".to_string(),
                    })
                } else if binary == "git" && args[0] == "push" {
                    Ok(SpawnResult {
                        code: 1,
                        stdout: "".to_string(),
                        stderr: "".to_string(),
                    })
                } else {
                    Err(crate::spawn_async::SpawnError {
                        code: None,
                        stdout: "".to_string(),
                        stderr: "".to_string(),
                        message: "unexpected".to_string(),
                    })
                }
            });

        let config = test_config(ConfigData {
            timeslots: vec![TimeslotConfig {
                days: "1-7".to_string(),
                start: "0000".to_string(),
                end: "2359".to_string(),
            }],
            timezone: Some("Europe/Paris".to_string()),
            allow_push_outside_timeslot: Some(true),
            ..ConfigData::default()
        });

        assert_eq!(
            push_with_shell(now, &shell, &[], &config, &MockEnv::new()),
            1
        );
    }

    #[test]
    fn fails_gracefully_when_there_are_no_commits_at_all() {
        let mut shell = MockGitShell::new();
        let now = Utc::now();
        shell.expect_spawn_async().returning(|_, _, _, _| {
            Err(crate::spawn_async::SpawnError {
                code: Some(128),
                stdout: "".to_string(),
                stderr: "fatal: your current branch 'master' does not have any commits yet"
                    .to_string(),
                message: "".to_string(),
            })
        });

        let config = test_config(ConfigData {
            timeslots: vec![TimeslotConfig {
                days: "1-7".to_string(),
                start: "0000".to_string(),
                end: "2359".to_string(),
            }],
            timezone: Some("Europe/Paris".to_string()),
            allow_push_outside_timeslot: Some(true),
            ..ConfigData::default()
        });

        assert_eq!(
            push_with_shell(now, &shell, &[], &config, &MockEnv::new()),
            1
        );
    }

    #[test]
    fn fails_outside_timeslot_with_non_push_override() {
        let now = Utc::now();
        let config = config_outside_timeslot(now);
        let env = MockEnv::new();
        set_override(&config, now, "1h", false, &env);

        let shell = MockGitShell::new();
        assert_eq!(push_with_shell(now, &shell, &[], &config, &env), 1);
    }

    #[test]
    fn fails_outside_timeslot_with_expired_push_override() {
        let now = Utc::now();
        let config = config_outside_timeslot(now);
        let env = MockEnv::new();
        set_override(&config, now - chrono::Duration::hours(2), "1h", true, &env);

        let shell = MockGitShell::new();
        assert_eq!(push_with_shell(now, &shell, &[], &config, &env), 1);
    }

    #[test]
    fn pushes_outside_timeslot_with_push_override() {
        let now = Utc::now();
        let config = config_outside_timeslot(now);
        let env = MockEnv::new();
        set_override(&config, now, "1h", true, &env);

        let mut shell = MockGitShell::new();
        expect_successful_push(&mut shell, now);
        assert_eq!(push_with_shell(now, &shell, &[], &config, &env), 0);
    }
}
