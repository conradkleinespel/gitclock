use crate::commands::r#override::{
    Confirmation, OverrideAction, run_override_command_with_confirmation,
};
use crate::config::{Config, ConfigData, ConfigFile};
use chrono::{DateTime, Utc};
use rtoolbox::env::MockEnv;
use std::cell::RefCell;
use tempfile::TempDir;

struct AlwaysAcceptConfirmation;

impl Confirmation for AlwaysAcceptConfirmation {
    fn confirm(&self, _prompt: &str) -> bool {
        true
    }
}

thread_local! {
    // Keeps each test's TempDir alive for the whole test: test_config returns a Config that only
    // stores the config file path, so dropping the TempDir there would delete the directory before
    // the test runs. The entries are cleaned up when the thread-local is dropped.
    static TEMP_DIRS: RefCell<Vec<TempDir>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn test_config(data: ConfigData) -> Config {
    let temp_dir = tempfile::tempdir().unwrap();
    let config_file = ConfigFile::new(temp_dir.path().join("config.toml"));
    config_file.save(&data).unwrap();
    TEMP_DIRS.with(|dirs| dirs.borrow_mut().push(temp_dir));
    Config::create_from_conf(config_file).unwrap()
}

pub(crate) fn set_override(
    config: &Config,
    now: DateTime<Utc>,
    duration: &str,
    push: bool,
    env: &MockEnv,
) {
    let exit_code = run_override_command_with_confirmation(
        now,
        OverrideAction::Set {
            duration: duration.to_string(),
            reason: "test".to_string(),
            push,
        },
        config,
        env,
        &AlwaysAcceptConfirmation,
    );
    assert_eq!(exit_code, 0);
}
