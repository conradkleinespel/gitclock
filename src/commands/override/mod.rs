mod confirm;

use crate::config::Config;
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use clap::Subcommand;
#[cfg(test)]
use confirm::parse_confirmation_answer;
pub use confirm::{Confirmation, StdinConfirmation};
use rtoolbox::env::Env;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use tracing::debug;

const CLEAR_REASON: &str = "cleared via gitclock override clear";
const REPLACE_CLEAR_REASON: &str = "cleared because a new override is being applied";

#[derive(Subcommand)]
pub enum OverrideCommands {
    /// Set a temporary override
    Set {
        /// Duration such as 15m, 2h, 3d, or 1h30m
        duration: String,
        /// Reason for the override
        #[arg(long)]
        reason: String,
        /// Allow pushes while the override is active. Pass exactly one of --push or --no-push.
        #[arg(
            long,
            action = clap::ArgAction::SetTrue,
            required_unless_present = "no_push",
            conflicts_with = "no_push"
        )]
        push: bool,
        /// Disallow pushes while the override is active. Pass exactly one of --push or --no-push.
        #[arg(
            long = "no-push",
            action = clap::ArgAction::SetTrue,
            required_unless_present = "push"
        )]
        no_push: bool,
    },
    /// Show the active override
    Status,
    /// Clear the active override
    Clear,
}

pub enum OverrideAction {
    Set {
        duration: String,
        reason: String,
        push: bool,
    },
    Status,
    Clear,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OverrideRecord {
    Set {
        started_at: DateTime<Utc>,
        expires_at: DateTime<Utc>,
        push_allowed: bool,
        reason: String,
    },
    Clear {
        cleared_at: DateTime<Utc>,
        reason: String,
    },
}

#[derive(Debug, Clone)]
pub struct ActiveOverride {
    pub started_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub push_allowed: bool,
    pub reason: String,
}

pub fn run_override_command(
    now: DateTime<Utc>,
    command: OverrideCommands,
    config: &Config,
    env: &dyn Env,
    confirmation: &dyn Confirmation,
) -> i32 {
    let overrides_file_path = match config.get_overrides_file(env) {
        Ok(path) => path,
        Err(err) => {
            eprintln!("Error getting overrides file path: {}", err);
            return 1;
        }
    };

    let timezone = &config.get_timezone();
    let action = to_override_action(command);

    match action {
        OverrideAction::Set {
            duration,
            reason,
            push,
        } => override_set(
            now,
            &duration,
            &reason,
            push,
            &overrides_file_path,
            timezone,
            confirmation,
        ),
        OverrideAction::Status => override_status(now, &overrides_file_path, timezone),
        OverrideAction::Clear => override_clear(now, &overrides_file_path, timezone),
    }
}

fn to_override_action(action: OverrideCommands) -> OverrideAction {
    match action {
        OverrideCommands::Set {
            duration,
            reason,
            push,
            no_push,
        } => OverrideAction::Set {
            duration,
            reason,
            push: push && !no_push,
        },
        OverrideCommands::Status => OverrideAction::Status,
        OverrideCommands::Clear => OverrideAction::Clear,
    }
}

fn parse_duration(input: &str) -> anyhow::Result<chrono::Duration> {
    if input.is_empty() {
        anyhow::bail!("Duration must not be empty");
    }

    let std_duration = humantime::parse_duration(input)
        .map_err(|err| anyhow::anyhow!("Invalid duration: {input} ({err})"))?;
    if std_duration.is_zero() {
        anyhow::bail!("Duration must be greater than zero");
    }

    chrono::Duration::from_std(std_duration).map_err(|_| anyhow::anyhow!("Duration is too large"))
}

pub fn format_display_date(date: DateTime<Utc>, timezone: &str) -> String {
    match timezone.parse::<Tz>() {
        Ok(tz) => date.with_timezone(&tz).to_rfc3339(),
        Err(_) => date.to_rfc3339(),
    }
}

pub(crate) fn active_override(now: DateTime<Utc>, path: &Path) -> Option<ActiveOverride> {
    active_override_in_records(now, &load_records(path))
}

fn active_override_in_records(
    now: DateTime<Utc>,
    records: &[OverrideRecord],
) -> Option<ActiveOverride> {
    let mut active: Option<ActiveOverride> = None;
    for record in records {
        match record {
            OverrideRecord::Set {
                started_at,
                expires_at,
                push_allowed,
                reason,
            } => {
                if *started_at <= now {
                    active = Some(ActiveOverride {
                        started_at: *started_at,
                        expires_at: *expires_at,
                        push_allowed: *push_allowed,
                        reason: reason.clone(),
                    });
                }
            }
            OverrideRecord::Clear { cleared_at, .. } => {
                if *cleared_at <= now {
                    active = None;
                }
            }
        }
    }
    active.filter(|override_record| override_record.expires_at > now)
}

fn load_records(path: &Path) -> Vec<OverrideRecord> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(err) => {
            debug!(?path, error = %err, "Failed to read overrides file");
            return Vec::new();
        }
    };

    contents
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() {
                return None;
            }
            match serde_json::from_str::<OverrideRecord>(line) {
                Ok(record) => Some(record),
                Err(err) => {
                    debug!(error = %err, "Skipping malformed override record");
                    None
                }
            }
        })
        .collect()
}

fn append_records(path: &Path, records: &[OverrideRecord]) -> anyhow::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let mut contents = String::new();
    for record in records {
        let line = serde_json::to_string(record)?;
        contents.push_str(&line);
        contents.push('\n');
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(contents.as_bytes())?;
    Ok(())
}

fn append_record(path: &Path, record: &OverrideRecord) -> anyhow::Result<()> {
    append_records(path, std::slice::from_ref(record))
}

fn override_set(
    now: DateTime<Utc>,
    duration: &str,
    reason: &str,
    push: bool,
    path: &Path,
    timezone: &str,
    confirmation: &dyn Confirmation,
) -> i32 {
    let reason = reason.trim();
    if reason.is_empty() {
        eprintln!("Error: --reason must not be empty.");
        return 1;
    }

    let duration = match parse_duration(duration) {
        Ok(duration) => duration,
        Err(err) => {
            eprintln!("Error: {}", err);
            return 1;
        }
    };
    let expires_at = match now.checked_add_signed(duration) {
        Some(expires_at) => expires_at,
        None => {
            eprintln!("Error: Duration is too large.");
            return 1;
        }
    };
    let record = OverrideRecord::Set {
        started_at: now,
        expires_at,
        push_allowed: push,
        reason: reason.to_string(),
    };

    let mut records = Vec::new();
    if active_override(now, path).is_some() {
        if !confirmation.confirm("An override is already active. Replace it? [y/N] ") {
            eprintln!("Aborted; existing override left active.");
            return 1;
        }
        records.push(OverrideRecord::Clear {
            cleared_at: now,
            reason: REPLACE_CLEAR_REASON.to_string(),
        });
    }
    records.push(record);

    if let Err(err) = append_records(path, &records) {
        eprintln!("Error saving override: {}", err);
        return 1;
    }

    println!(
        "Override set until {}.",
        format_display_date(expires_at, timezone)
    );
    println!("Reason: {}", reason);
    println!("Push allowed: {}", push);
    0
}

fn override_status(now: DateTime<Utc>, path: &Path, timezone: &str) -> i32 {
    print!("{}", status_output(now, path, timezone));
    0
}

fn status_output(now: DateTime<Utc>, path: &Path, timezone: &str) -> String {
    match active_override(now, path) {
        Some(active) => format!(
            "Override is active.\nReason: {}\nStarted at: {}\nExpires at: {}\nPush allowed: {}\n",
            active.reason,
            format_display_date(active.started_at, timezone),
            format_display_date(active.expires_at, timezone),
            active.push_allowed
        ),
        None => "No active override.\n".to_string(),
    }
}

fn override_clear(now: DateTime<Utc>, path: &Path, timezone: &str) -> i32 {
    if active_override(now, path).is_none() {
        eprintln!("Warning: no active override to clear.");
        return 0;
    }

    let record = OverrideRecord::Clear {
        cleared_at: now,
        reason: CLEAR_REASON.to_string(),
    };
    if let Err(err) = append_record(path, &record) {
        eprintln!("Error clearing override: {}", err);
        return 1;
    }

    println!(
        "Override cleared at {}.",
        format_display_date(now, timezone)
    );
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigData;
    use crate::test_support::set_override;
    use chrono::TimeZone;
    use rtoolbox::env::MockEnv;
    use std::cell::RefCell;
    use std::os::unix::fs::PermissionsExt;

    struct FakeConfirmation {
        response: bool,
        prompts: RefCell<Vec<String>>,
    }

    impl FakeConfirmation {
        fn new(response: bool) -> Self {
            Self {
                response,
                prompts: RefCell::new(Vec::new()),
            }
        }

        fn prompt_count(&self) -> usize {
            self.prompts.borrow().len()
        }

        fn prompts(&self) -> Vec<String> {
            self.prompts.borrow().clone()
        }
    }

    impl Confirmation for FakeConfirmation {
        fn confirm(&self, prompt: &str) -> bool {
            self.prompts.borrow_mut().push(prompt.to_string());
            self.response
        }
    }

    fn run_set(
        now: DateTime<Utc>,
        duration: &str,
        reason: &str,
        push: bool,
        config: &Config,
        env: &MockEnv,
        confirmation: &dyn Confirmation,
    ) -> i32 {
        run_override_command(
            now,
            OverrideCommands::Set {
                duration: duration.to_string(),
                reason: reason.to_string(),
                push,
                no_push: !push,
            },
            config,
            env,
            confirmation,
        )
    }

    fn run_status(now: DateTime<Utc>, config: &Config, env: &MockEnv) -> i32 {
        run_override_command(
            now,
            OverrideCommands::Status,
            config,
            env,
            &FakeConfirmation::new(false),
        )
    }

    fn run_clear(now: DateTime<Utc>, config: &Config, env: &MockEnv) -> i32 {
        run_override_command(
            now,
            OverrideCommands::Clear,
            config,
            env,
            &FakeConfirmation::new(false),
        )
    }

    fn test_config() -> (Config, std::path::PathBuf) {
        let config = crate::test_support::test_config(ConfigData::default());
        let path = config.get_overrides_file(&MockEnv::new()).unwrap();
        (config, path)
    }

    fn record_kinds(path: &Path) -> Vec<String> {
        fs::read_to_string(path)
            .expect("read overrides file")
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                let record: serde_json::Value = serde_json::from_str(line).expect("parse record");
                record["kind"]
                    .as_str()
                    .expect("record has kind string")
                    .to_string()
            })
            .collect()
    }

    #[test]
    fn maps_override_set_to_override_action() {
        let action = to_override_action(OverrideCommands::Set {
            duration: "1h30m".to_string(),
            reason: "release".to_string(),
            push: true,
            no_push: false,
        });

        match action {
            OverrideAction::Set {
                duration,
                reason,
                push,
            } => {
                assert_eq!(duration, "1h30m");
                assert_eq!(reason, "release");
                assert!(push);
            }
            _ => panic!("expected Set override action"),
        }
    }

    #[test]
    fn maps_override_set_with_no_push_to_override_action() {
        let action = to_override_action(OverrideCommands::Set {
            duration: "1h30m".to_string(),
            reason: "release".to_string(),
            push: false,
            no_push: true,
        });

        match action {
            OverrideAction::Set { push, .. } => assert!(!push),
            _ => panic!("expected Set override action"),
        }
    }

    #[test]
    fn maps_override_status_to_override_action() {
        assert!(matches!(
            to_override_action(OverrideCommands::Status),
            OverrideAction::Status
        ));
    }

    #[test]
    fn maps_override_clear_to_override_action() {
        assert!(matches!(
            to_override_action(OverrideCommands::Clear),
            OverrideAction::Clear
        ));
    }

    #[test]
    fn run_override_command_handles_set_status_clear() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        let env = MockEnv::new();

        let set_code = run_override_command(
            now,
            OverrideCommands::Set {
                duration: "1h".to_string(),
                reason: "cli test".to_string(),
                push: true,
                no_push: false,
            },
            &config,
            &env,
            &FakeConfirmation::new(false),
        );
        assert_eq!(set_code, 0);
        assert!(active_override(now, &path).is_some());
        assert_eq!(record_kinds(&path), vec!["set"]);

        let status_code = run_status(now, &config, &env);
        assert_eq!(status_code, 0);

        let clear_code = run_clear(now, &config, &env);
        assert_eq!(clear_code, 0);
        assert!(active_override(now, &path).is_none());
        assert_eq!(record_kinds(&path), vec!["set", "clear"]);

        let second_clear_code = run_clear(now, &config, &env);
        assert_eq!(second_clear_code, 0);
        assert_eq!(record_kinds(&path), vec!["set", "clear"]);
    }

    #[test]
    fn run_override_command_set_no_push_writes_single_set() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        let env = MockEnv::new();

        let exit_code = run_override_command(
            now,
            OverrideCommands::Set {
                duration: "1h".to_string(),
                reason: "quiet".to_string(),
                push: false,
                no_push: true,
            },
            &config,
            &env,
            &FakeConfirmation::new(false),
        );
        assert_eq!(exit_code, 0);
        assert_eq!(record_kinds(&path), vec!["set"]);
        let contents = fs::read_to_string(&path).unwrap();
        let record: serde_json::Value =
            serde_json::from_str(contents.lines().next().unwrap()).unwrap();
        assert_eq!(record["push_allowed"], false);
        assert_eq!(record["reason"], "quiet");
    }

    #[test]
    fn parse_duration_accepts_single_and_compound_units() {
        assert_eq!(
            parse_duration("15m").unwrap(),
            chrono::Duration::minutes(15)
        );
        assert_eq!(parse_duration("2h").unwrap(), chrono::Duration::hours(2));
        assert_eq!(parse_duration("3d").unwrap(), chrono::Duration::days(3));
        assert_eq!(
            parse_duration("1h30m").unwrap(),
            chrono::Duration::minutes(90)
        );
    }

    #[test]
    fn parse_duration_rejects_invalid_values() {
        let invalid = [
            "",
            "0m",
            "0",
            "-5m",
            "abc",
            "10",
            "5x",
            "1h30",
            "1h-5m",
            "1H",
            "999999999999999999999999m",
        ];
        for input in invalid {
            assert!(
                parse_duration(input).is_err(),
                "expected duration to be rejected: {input}"
            );
        }
    }

    #[test]
    fn parse_duration_reports_specific_errors() {
        assert_eq!(
            parse_duration("").unwrap_err().to_string(),
            "Duration must not be empty"
        );
        assert_eq!(
            parse_duration("0m").unwrap_err().to_string(),
            "Duration must be greater than zero"
        );
        assert_eq!(
            parse_duration("9000000000000h").unwrap_err().to_string(),
            "Duration is too large"
        );
        for input in ["abc", "10", "5x", "1H", "999999999999999999999999m"] {
            let err = parse_duration(input).unwrap_err().to_string();
            assert!(
                err.contains("Invalid duration"),
                "unexpected error for {input}: {err}"
            );
        }
    }

    #[test]
    fn set_writes_expected_record_with_utc_timestamps() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();

        let exit_code = run_override_command(
            now,
            OverrideCommands::Set {
                duration: "1h30m".to_string(),
                reason: "release deadline".to_string(),
                push: true,
                no_push: false,
            },
            &config,
            &MockEnv::new(),
            &FakeConfirmation::new(false),
        );
        assert_eq!(exit_code, 0);

        let contents = fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = contents.lines().collect();
        assert_eq!(lines.len(), 1);
        let record: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(record["kind"], "set");
        assert_eq!(record["started_at"], "2024-04-17T10:00:00Z");
        assert_eq!(record["expires_at"], "2024-04-17T11:30:00Z");
        assert!(record["started_at"].as_str().unwrap().ends_with('Z'));
        assert!(record["expires_at"].as_str().unwrap().ends_with('Z'));
        assert_eq!(record["push_allowed"], true);
        assert_eq!(record["reason"], "release deadline");
    }

    #[test]
    fn set_rejects_empty_reason_without_writing() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();

        for reason in ["", "   ", "\t\n"] {
            let exit_code = run_override_command(
                now,
                OverrideCommands::Set {
                    duration: "15m".to_string(),
                    reason: reason.to_string(),
                    push: false,
                    no_push: false,
                },
                &config,
                &MockEnv::new(),
                &FakeConfirmation::new(false),
            );
            assert_eq!(exit_code, 1);
            assert!(!path.exists());
        }
    }

    #[test]
    fn set_rejects_invalid_duration_without_writing() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();

        for duration in ["0m", "5x"] {
            let exit_code = run_override_command(
                now,
                OverrideCommands::Set {
                    duration: duration.to_string(),
                    reason: "test".to_string(),
                    push: false,
                    no_push: false,
                },
                &config,
                &MockEnv::new(),
                &FakeConfirmation::new(false),
            );
            assert_eq!(exit_code, 1, "expected duration to be rejected: {duration}");
            assert!(!path.exists());
        }
    }

    #[test]
    fn clear_without_active_override_returns_zero_without_writing() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();

        let exit_code = run_clear(now, &config, &MockEnv::new());
        assert_eq!(exit_code, 0);
        assert!(!path.exists());
    }

    #[test]
    fn clear_preserves_history_and_deactivates_override() {
        let (config, path) = test_config();
        let set_time = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        let clear_time = Utc.with_ymd_and_hms(2024, 4, 17, 10, 5, 0).unwrap();
        let env = MockEnv::new();
        set_override(&config, set_time, "1h", false, &env);

        let original_line = fs::read_to_string(&path).unwrap();
        assert_eq!(run_clear(clear_time, &config, &env), 0);
        let contents = fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = contents.lines().collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], original_line.lines().next().unwrap());
        let clear_record: serde_json::Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(clear_record["kind"], "clear");
        assert_eq!(clear_record["cleared_at"], "2024-04-17T10:05:00Z");
        assert_eq!(clear_record["reason"], CLEAR_REASON);
        assert!(active_override(set_time, &path).is_some());
        assert!(active_override(clear_time, &path).is_none());
    }

    #[test]
    fn active_lookup_is_strict_at_expiration_boundary() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        let expires = Utc.with_ymd_and_hms(2024, 4, 17, 11, 0, 0).unwrap();
        set_override(&config, now, "1h", false, &MockEnv::new());

        assert!(active_override(now, &path).is_some());
        assert!(active_override(expires - chrono::Duration::seconds(1), &path).is_some());
        assert!(active_override(expires, &path).is_none());
        assert!(active_override(expires + chrono::Duration::seconds(1), &path).is_none());
    }

    #[test]
    fn missing_file_has_no_active_override() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();

        assert!(active_override(now, &path).is_none());
        assert_eq!(run_status(now, &config, &MockEnv::new()), 0);
    }

    #[test]
    fn malformed_and_blank_lines_are_ignored() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        set_override(&config, now, "1h", true, &MockEnv::new());
        let valid_line = fs::read_to_string(&path).unwrap();
        fs::write(
            &path,
            format!(
                "\nnot json\n{{\"kind\":\"set\"}}\n{}\n   \n",
                valid_line.trim()
            ),
        )
        .unwrap();

        let active = active_override(now, &path).unwrap();
        assert!(active.push_allowed);
    }

    #[test]
    fn latest_set_wins_until_cleared() {
        let (config, path) = test_config();
        let first = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        let second = Utc.with_ymd_and_hms(2024, 4, 17, 10, 10, 0).unwrap();
        let env = MockEnv::new();
        set_override(&config, first, "15m", false, &env);
        set_override(&config, second, "2h", true, &env);

        let active = active_override(second, &path).unwrap();
        assert!(active.push_allowed);
        assert_eq!(active.expires_at, second + chrono::Duration::hours(2));
    }

    #[test]
    fn applies_set_and_clear_at_now_boundary() {
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        let set_now = OverrideRecord::Set {
            started_at: now,
            expires_at: now + chrono::Duration::hours(1),
            push_allowed: true,
            reason: "boundary".to_string(),
        };

        let active = active_override_in_records(now, std::slice::from_ref(&set_now)).unwrap();
        assert_eq!(active.reason, "boundary");

        let clear_now = OverrideRecord::Clear {
            cleared_at: now,
            reason: "clear at boundary".to_string(),
        };
        assert!(active_override_in_records(now, &[set_now, clear_now]).is_none());
    }

    #[test]
    fn ignores_records_timestamped_after_now() {
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        let future = now + chrono::Duration::seconds(1);
        let records = vec![
            OverrideRecord::Set {
                started_at: now,
                expires_at: now + chrono::Duration::hours(1),
                push_allowed: false,
                reason: "current".to_string(),
            },
            OverrideRecord::Set {
                started_at: future,
                expires_at: now + chrono::Duration::hours(2),
                push_allowed: true,
                reason: "future".to_string(),
            },
            OverrideRecord::Clear {
                cleared_at: future,
                reason: "future clear".to_string(),
            },
        ];

        let active = active_override_in_records(now, &records).unwrap();
        assert_eq!(active.reason, "current");
        assert!(!active.push_allowed);
    }

    #[test]
    fn push_active_requires_push_allowed_flag() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();

        let env = MockEnv::new();
        set_override(&config, now, "1h", false, &env);
        assert!(active_override(now, &path).is_some());
        assert!(!active_override(now, &path).unwrap().push_allowed);
        let (config, path) = test_config();
        set_override(&config, now, "1h", true, &env);
        assert!(active_override(now, &path).unwrap().push_allowed);
        assert!(active_override(now + chrono::Duration::hours(1), &path).is_none());
    }

    #[test]
    fn status_output_reports_active_override() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        set_override(&config, now, "1h", true, &MockEnv::new());

        let output = status_output(now, &path, "UTC");
        assert!(output.contains("Override is active."));
        assert!(output.contains("Reason: test"));
        assert!(output.contains("Started at: 2024-04-17T10:00:00+00:00"));
        assert!(output.contains("Expires at: 2024-04-17T11:00:00+00:00"));
        assert!(output.contains("Push allowed: true"));
    }

    #[test]
    fn status_output_reports_no_active_override() {
        let (_config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();

        assert_eq!(status_output(now, &path, "UTC"), "No active override.\n");
    }

    #[test]
    fn load_records_ignores_non_not_found_read_errors() {
        let (_config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        fs::create_dir_all(&path).unwrap();

        assert!(load_records(&path).is_empty());
        assert!(active_override(now, &path).is_none());

        let _ = fs::remove_dir(&path);
    }

    #[test]
    fn set_rejects_overflowing_expiry_without_writing() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();

        let exit_code = run_override_command(
            now,
            OverrideCommands::Set {
                duration: "999999999d".to_string(),
                reason: "test".to_string(),
                push: false,
                no_push: false,
            },
            &config,
            &MockEnv::new(),
            &FakeConfirmation::new(false),
        );
        assert_eq!(exit_code, 1);
        assert!(!path.exists());
    }

    #[test]
    fn set_reports_append_failure() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        fs::create_dir_all(&path).unwrap();

        let exit_code = run_override_command(
            now,
            OverrideCommands::Set {
                duration: "1h".to_string(),
                reason: "test".to_string(),
                push: false,
                no_push: false,
            },
            &config,
            &MockEnv::new(),
            &FakeConfirmation::new(false),
        );
        assert_eq!(exit_code, 1);

        let _ = fs::remove_dir(&path);
    }

    #[test]
    fn clear_reports_append_failure() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        let env = MockEnv::new();
        set_override(&config, now, "1h", false, &env);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();

        assert_eq!(run_clear(now, &config, &env), 1);

        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    }

    #[test]
    fn parse_confirmation_answer_accepts_only_y_or_yes() {
        assert!(parse_confirmation_answer("y\n"));
        assert!(parse_confirmation_answer("YES \n"));
        assert!(parse_confirmation_answer(" Yes\t"));
        assert!(!parse_confirmation_answer("n\n"));
        assert!(!parse_confirmation_answer("\n"));
        assert!(!parse_confirmation_answer(""));
        assert!(!parse_confirmation_answer("ye\n"));
    }

    #[test]
    fn set_without_active_override_does_not_prompt() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        let env = MockEnv::new();
        let confirmation = FakeConfirmation::new(false);

        let exit_code = run_set(now, "1h", "direct", false, &config, &env, &confirmation);
        assert_eq!(exit_code, 0);
        assert_eq!(confirmation.prompt_count(), 0);
        let contents = fs::read_to_string(&path).unwrap();
        assert_eq!(contents.lines().count(), 1);
        let record: serde_json::Value =
            serde_json::from_str(contents.lines().next().unwrap()).unwrap();
        assert_eq!(record["kind"], "set");
        assert_eq!(record["reason"], "direct");
    }

    #[test]
    fn set_with_active_override_declined_leaves_file_unchanged() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        let later = now + chrono::Duration::minutes(10);
        let env = MockEnv::new();
        set_override(&config, now, "1h", true, &env);
        let original = fs::read(&path).unwrap();
        let confirmation = FakeConfirmation::new(false);

        let exit_code = run_set(later, "30m", "second", false, &config, &env, &confirmation);
        assert_eq!(exit_code, 1);
        assert_eq!(confirmation.prompt_count(), 1);
        assert_eq!(
            confirmation.prompts(),
            vec!["An override is already active. Replace it? [y/N] ".to_string()]
        );
        assert_eq!(fs::read(&path).unwrap(), original);
        let active = active_override(later, &path).unwrap();
        assert_eq!(active.reason, "test");
    }

    #[test]
    fn set_with_active_override_accepted_clears_then_sets() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        let later = now + chrono::Duration::minutes(10);
        let env = MockEnv::new();
        set_override(&config, now, "1h", true, &env);
        let confirmation = FakeConfirmation::new(true);

        let exit_code = run_set(later, "30m", "second", false, &config, &env, &confirmation);
        assert_eq!(exit_code, 0);
        assert_eq!(confirmation.prompt_count(), 1);

        let contents = fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = contents.lines().collect();
        assert_eq!(lines.len(), 3);
        let first: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        let clear: serde_json::Value = serde_json::from_str(lines[1]).unwrap();
        let second: serde_json::Value = serde_json::from_str(lines[2]).unwrap();
        assert_eq!(first["kind"], "set");
        assert_eq!(first["reason"], "test");
        assert_eq!(clear["kind"], "clear");
        assert_eq!(clear["cleared_at"], "2024-04-17T10:10:00Z");
        assert_eq!(clear["reason"], REPLACE_CLEAR_REASON);
        assert_eq!(second["kind"], "set");
        assert_eq!(second["started_at"], "2024-04-17T10:10:00Z");
        assert_eq!(second["expires_at"], "2024-04-17T10:40:00Z");
        assert_eq!(second["push_allowed"], false);
        assert_eq!(second["reason"], "second");
    }

    #[test]
    fn set_rejects_invalid_input_before_prompting_when_active() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        let env = MockEnv::new();
        set_override(&config, now, "1h", true, &env);
        let original = fs::read(&path).unwrap();

        for (duration, reason) in [("0m", "valid"), ("1h", "   ")] {
            let confirmation = FakeConfirmation::new(true);
            let exit_code = run_set(
                now + chrono::Duration::minutes(5),
                duration,
                reason,
                false,
                &config,
                &env,
                &confirmation,
            );
            assert_eq!(exit_code, 1);
            assert_eq!(confirmation.prompt_count(), 0);
            assert_eq!(fs::read(&path).unwrap(), original);
        }
    }

    #[test]
    fn replacement_accepted_when_file_read_only_fails_before_set() {
        let (config, path) = test_config();
        let now = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        let env = MockEnv::new();
        set_override(&config, now, "1h", true, &env);
        let original = fs::read_to_string(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        let confirmation = FakeConfirmation::new(true);

        let exit_code = run_set(
            now + chrono::Duration::minutes(5),
            "30m",
            "second",
            false,
            &config,
            &env,
            &confirmation,
        );
        assert_eq!(exit_code, 1);
        assert_eq!(confirmation.prompt_count(), 1);
        assert_eq!(fs::read_to_string(&path).unwrap(), original);

        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    }

    #[test]
    fn display_date_uses_configured_timezone() {
        let date = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        assert_eq!(
            format_display_date(date, "Africa/Nairobi"),
            "2024-04-17T13:00:00+03:00"
        );
        assert_eq!(
            format_display_date(date, "UTC"),
            "2024-04-17T10:00:00+00:00"
        );
    }

    #[test]
    fn display_date_falls_back_to_utc_for_invalid_timezone() {
        let date = Utc.with_ymd_and_hms(2024, 4, 17, 10, 0, 0).unwrap();
        assert_eq!(
            format_display_date(date, "Not/A_Zone"),
            "2024-04-17T10:00:00+00:00"
        );
    }
}
