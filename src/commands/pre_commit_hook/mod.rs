use crate::commands::r#override::active_override;
use crate::config::Config;
use crate::git::{GitShell, get_last_commit_date_with_shell};
use chrono::{DateTime, Utc};
use rtoolbox::env::Env;

pub fn run_pre_commit_hook_command(
    now: DateTime<Utc>,
    shell: &dyn GitShell,
    config: &Config,
    env: &dyn Env,
) -> i32 {
    println!("Running gitclock pre-commit-hook...");

    let timeslots = config.get_timeslots();
    if timeslots.is_empty() {
        eprintln!("No timeslots found. Please add timeslots.");
        return 1;
    }

    let has_override = config
        .get_overrides_file(env)
        .ok()
        .is_some_and(|path| active_override(now, &path).is_some());
    let is_within_timeslot = timeslots.iter().any(|t| t.is_date_within(now)) || has_override;
    let gitclock_env = env.var("GITCLOCK").unwrap_or_default();

    if gitclock_env != "1" && !is_within_timeslot {
        eprintln!("Cannot commit outside timeslot. Use gitclock to create your commit.");
        return 1;
    }

    let last_commit_date = match get_last_commit_date_with_shell(shell, now) {
        Ok(date) => date,
        Err(e) => {
            eprintln!("Error checking last commit date: {}", e);
            return 1;
        }
    };

    if gitclock_env != "1" && env.var("GIT_COMMITTER_DATE").is_err() && last_commit_date > now {
        eprintln!(
            "Cannot commit with current date, because last commit is in the future. Use `gitclock commit`."
        );
        return 1;
    }

    println!("Pre-commit hook finished successfully.");
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::r#override::OverrideRecord;
    use crate::config::{ConfigData, TimeslotConfig};
    use crate::git::{MockGitShell, SpawnResult};
    use crate::test_support::{set_override, test_config};
    use chrono::Datelike;
    use rtoolbox::env::MockEnv;

    #[test]
    fn fails_when_outside_timeslot_and_no_gitclock_env() {
        let now = Utc::now();
        let weekday = now.weekday().number_from_monday();
        let other_weekday = if weekday == 7 { 1 } else { weekday + 1 };

        let config = test_config(ConfigData {
            timeslots: vec![TimeslotConfig {
                days: format!("{}-{}", other_weekday, other_weekday),
                start: "0900".to_string(),
                end: "1200".to_string(),
            }],
            timezone: Some("UTC".to_string()),
            ..ConfigData::default()
        });

        let env = MockEnv::new();
        let mut shell = MockGitShell::new();
        shell.expect_spawn_async().returning(|_, _, _, _| {
            Ok(SpawnResult {
                code: 0,
                stdout: Utc::now().to_rfc3339(),
                stderr: "".to_string(),
            })
        });
        assert_eq!(run_pre_commit_hook_command(now, &shell, &config, &env), 1);
    }

    #[test]
    fn fails_when_last_commit_is_in_future_and_no_gitclock_env() {
        let now = Utc::now();
        let config = test_config(ConfigData {
            timeslots: vec![TimeslotConfig {
                days: "1-7".to_string(),
                start: "0000".to_string(),
                end: "2359".to_string(),
            }],
            timezone: Some("UTC".to_string()),
            ..ConfigData::default()
        });

        let env = MockEnv::new();

        let mut shell = MockGitShell::new();
        let future_date = (now + chrono::Duration::days(1)).to_rfc3339();
        shell.expect_spawn_async().returning(move |_, _, _, _| {
            Ok(SpawnResult {
                code: 0,
                stdout: future_date.clone(),
                stderr: "".to_string(),
            })
        });

        assert_eq!(run_pre_commit_hook_command(now, &shell, &config, &env), 1);
    }

    #[test]
    fn succeeds_when_within_timeslot_and_no_gitclock_env() {
        let now = Utc::now();
        let config = test_config(ConfigData {
            timeslots: vec![TimeslotConfig {
                days: "1-7".to_string(),
                start: "0000".to_string(),
                end: "2359".to_string(),
            }],
            timezone: Some("UTC".to_string()),
            ..ConfigData::default()
        });

        let env = MockEnv::new();
        let mut shell = MockGitShell::new();
        shell.expect_spawn_async().returning(move |_, _, _, _| {
            Ok(SpawnResult {
                code: 0,
                stdout: (now - chrono::Duration::days(1)).to_rfc3339(),
                stderr: "".to_string(),
            })
        });

        assert_eq!(run_pre_commit_hook_command(now, &shell, &config, &env), 0);
    }

    #[test]
    fn fails_when_no_timeslots_even_with_gitclock_env() {
        let now = Utc::now();
        let config = test_config(ConfigData::default());
        let env = MockEnv::new().with_var("GITCLOCK", "1");
        let mut shell = MockGitShell::new();
        shell.expect_spawn_async().returning(move |_, _, _, _| {
            Ok(SpawnResult {
                code: 0,
                stdout: now.to_rfc3339(),
                stderr: "".to_string(),
            })
        });
        assert_eq!(run_pre_commit_hook_command(now, &shell, &config, &env), 1);
    }

    #[test]
    fn succeeds_with_gitclock_env_even_if_outside_timeslot_or_future_commit() {
        let now = Utc::now();
        let weekday = now.weekday().number_from_monday();
        let other_weekday = if weekday == 7 { 1 } else { weekday + 1 };

        let config = test_config(ConfigData {
            timeslots: vec![TimeslotConfig {
                days: format!("{}-{}", other_weekday, other_weekday),
                start: "0900".to_string(),
                end: "1200".to_string(),
            }],
            timezone: Some("UTC".to_string()),
            ..ConfigData::default()
        });

        let env = MockEnv::new().with_var("GITCLOCK", "1");
        let mut shell = MockGitShell::new();
        shell.expect_spawn_async().returning(move |_, _, _, _| {
            Ok(SpawnResult {
                code: 0,
                stdout: now.to_rfc3339(),
                stderr: "".to_string(),
            })
        });

        assert_eq!(run_pre_commit_hook_command(now, &shell, &config, &env), 0);
    }

    #[test]
    fn succeeds_outside_timeslot_with_active_override() {
        let now = Utc::now();
        let weekday = now.weekday().number_from_monday();
        let other_weekday = if weekday == 7 { 1 } else { weekday + 1 };

        let config = test_config(ConfigData {
            timeslots: vec![TimeslotConfig {
                days: format!("{}-{}", other_weekday, other_weekday),
                start: "0900".to_string(),
                end: "1200".to_string(),
            }],
            timezone: Some("UTC".to_string()),
            ..ConfigData::default()
        });

        let env = MockEnv::new();
        set_override(&config, now, "1h", false, &env);

        let mut shell = MockGitShell::new();
        let past_date = (now - chrono::Duration::days(1)).to_rfc3339();
        shell.expect_spawn_async().returning(move |_, _, _, _| {
            Ok(SpawnResult {
                code: 0,
                stdout: past_date.clone(),
                stderr: "".to_string(),
            })
        });
        assert_eq!(run_pre_commit_hook_command(now, &shell, &config, &env), 0);
    }

    #[test]
    fn fails_outside_timeslot_with_expired_override() {
        let now = Utc::now();
        let weekday = now.weekday().number_from_monday();
        let other_weekday = if weekday == 7 { 1 } else { weekday + 1 };

        let config = test_config(ConfigData {
            timeslots: vec![TimeslotConfig {
                days: format!("{}-{}", other_weekday, other_weekday),
                start: "0900".to_string(),
                end: "1200".to_string(),
            }],
            timezone: Some("UTC".to_string()),
            ..ConfigData::default()
        });

        let env = MockEnv::new();
        set_override(&config, now - chrono::Duration::hours(2), "1h", false, &env);

        let shell = MockGitShell::new();
        assert_eq!(run_pre_commit_hook_command(now, &shell, &config, &env), 1);
    }

    #[test]
    fn fails_when_last_commit_is_in_future_even_with_active_override() {
        let now = Utc::now();
        let config = test_config(ConfigData {
            timeslots: vec![TimeslotConfig {
                days: "1-7".to_string(),
                start: "0000".to_string(),
                end: "2359".to_string(),
            }],
            timezone: Some("UTC".to_string()),
            ..ConfigData::default()
        });

        let env = MockEnv::new();
        set_override(&config, now, "1h", false, &env);

        let mut shell = MockGitShell::new();
        let future_date = (now + chrono::Duration::days(1)).to_rfc3339();
        shell.expect_spawn_async().returning(move |_, _, _, _| {
            Ok(SpawnResult {
                code: 0,
                stdout: future_date.clone(),
                stderr: "".to_string(),
            })
        });
        assert_eq!(run_pre_commit_hook_command(now, &shell, &config, &env), 1);
    }

    #[test]
    fn succeeds_outside_timeslot_with_override_resolved_from_injected_home() {
        let now = Utc::now();
        let weekday = now.weekday().number_from_monday();
        let other_weekday = if weekday == 7 { 1 } else { weekday + 1 };

        let temp_dir = tempfile::tempdir().unwrap();
        let overrides_path = temp_dir.path().join("overrides.jsonl");
        let record = OverrideRecord::Set {
            started_at: now - chrono::Duration::minutes(1),
            expires_at: now + chrono::Duration::hours(1),
            push_allowed: false,
            reason: "test".to_string(),
        };
        std::fs::write(
            &overrides_path,
            format!("{}\n", serde_json::to_string(&record).unwrap()),
        )
        .unwrap();

        let config = test_config(ConfigData {
            timeslots: vec![TimeslotConfig {
                days: format!("{}-{}", other_weekday, other_weekday),
                start: "0900".to_string(),
                end: "1200".to_string(),
            }],
            timezone: Some("UTC".to_string()),
            overrides_file: Some("~/overrides.jsonl".to_string()),
            ..ConfigData::default()
        });

        let home = temp_dir.path().to_string_lossy().to_string();
        let env = MockEnv::new().with_var("HOME", &home);

        let mut shell = MockGitShell::new();
        let past_date = (now - chrono::Duration::days(1)).to_rfc3339();
        shell.expect_spawn_async().returning(move |_, _, _, _| {
            Ok(SpawnResult {
                code: 0,
                stdout: past_date.clone(),
                stderr: "".to_string(),
            })
        });

        assert_eq!(run_pre_commit_hook_command(now, &shell, &config, &env), 0);
    }

    #[test]
    fn pre_commit_hook_returns_1_without_timeslots() {
        let config = test_config(ConfigData::default());
        let shell = MockGitShell::new();
        assert_eq!(
            run_pre_commit_hook_command(Utc::now(), &shell, &config, &MockEnv::new()),
            1
        );
    }

    #[test]
    fn succeeds_with_future_last_commit_when_git_committer_date_env_is_set() {
        let now = Utc::now();
        let config = test_config(ConfigData {
            timeslots: vec![TimeslotConfig {
                days: "1-7".to_string(),
                start: "0000".to_string(),
                end: "2359".to_string(),
            }],
            timezone: Some("UTC".to_string()),
            ..ConfigData::default()
        });

        let env = MockEnv::new().with_var("GIT_COMMITTER_DATE", "1");

        let mut shell = MockGitShell::new();
        let future_date = (now + chrono::Duration::days(1)).to_rfc3339();
        shell.expect_spawn_async().returning(move |_, _, _, _| {
            Ok(SpawnResult {
                code: 0,
                stdout: future_date.clone(),
                stderr: "".to_string(),
            })
        });

        assert_eq!(run_pre_commit_hook_command(now, &shell, &config, &env), 0);
    }
}
