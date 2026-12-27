use crate::commands::r#override::active_override;
use crate::config::Config;
use chrono::{DateTime, Utc};
use rtoolbox::env::Env;

pub fn run_pre_rebase_hook_command(now: DateTime<Utc>, config: &Config, env: &dyn Env) -> i32 {
    println!("Running gitclock pre-rebase-hook...");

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
        eprintln!("Cannot rebase outside timeslot. Use `gitclock rebase`.");
        return 1;
    }

    println!("Pre-rebase hook finished successfully.");
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ConfigData, TimeslotConfig};
    use crate::test_support::{set_override, test_config};
    use chrono::Datelike;
    use rtoolbox::env::MockEnv;

    #[test]
    fn run_pre_rebase_hook_command_returns_1_without_timeslots() {
        let config = test_config(ConfigData::default());
        assert_eq!(
            run_pre_rebase_hook_command(Utc::now(), &config, &MockEnv::new()),
            1
        );
    }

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

        assert_eq!(
            run_pre_rebase_hook_command(now, &config, &MockEnv::new()),
            1
        );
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

        assert_eq!(
            run_pre_rebase_hook_command(now, &config, &MockEnv::new()),
            0
        );
    }

    #[test]
    fn fails_when_no_timeslots_even_with_gitclock_env() {
        let now = Utc::now();
        let config = test_config(ConfigData::default());
        assert_eq!(
            run_pre_rebase_hook_command(now, &config, &MockEnv::new().with_var("GITCLOCK", "1")),
            1
        );
    }

    #[test]
    fn succeeds_with_gitclock_env_even_if_outside_timeslot() {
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

        assert_eq!(
            run_pre_rebase_hook_command(now, &config, &MockEnv::new().with_var("GITCLOCK", "1")),
            0
        );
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

        assert_eq!(run_pre_rebase_hook_command(now, &config, &env), 0);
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

        assert_eq!(run_pre_rebase_hook_command(now, &config, &env), 1);
    }
}
