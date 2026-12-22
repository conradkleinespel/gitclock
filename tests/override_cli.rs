use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

struct IsolatedHome {
    dir: TempDir,
}

impl IsolatedHome {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("create isolated home directory");
        Self { dir }
    }

    fn overrides_file(&self) -> PathBuf {
        self.dir.path().join("gitclock").join("overrides.jsonl")
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_gitclock"))
            .args(args)
            .env("HOME", self.dir.path())
            .env("XDG_CONFIG_HOME", self.dir.path())
            .output()
            .expect("run gitclock binary")
    }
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
fn override_set_status_clear_round_trip() {
    let home = IsolatedHome::new();

    let set_output = home.run(&["override", "set", "1h", "--reason", "e2e test", "--push"]);
    assert!(
        set_output.status.success(),
        "override set failed: {}",
        String::from_utf8_lossy(&set_output.stderr)
    );
    let overrides_file = home.overrides_file();
    assert_eq!(record_kinds(&overrides_file), vec!["set"]);

    let status_output = home.run(&["override", "status"]);
    assert!(
        status_output.status.success(),
        "override status failed: {}",
        String::from_utf8_lossy(&status_output.stderr)
    );
    assert!(String::from_utf8_lossy(&status_output.stdout).contains("Override is active."));

    let clear_output = home.run(&["override", "clear"]);
    assert!(
        clear_output.status.success(),
        "override clear failed: {}",
        String::from_utf8_lossy(&clear_output.stderr)
    );
    assert_eq!(record_kinds(&overrides_file), vec!["set", "clear"]);

    let second_clear = home.run(&["override", "clear"]);
    assert!(
        second_clear.status.success(),
        "second override clear failed: {}",
        String::from_utf8_lossy(&second_clear.stderr)
    );
    assert_eq!(record_kinds(&overrides_file), vec!["set", "clear"]);
    assert!(
        String::from_utf8_lossy(&second_clear.stderr)
            .contains("Warning: no active override to clear.")
    );
}

#[test]
fn override_clear_with_no_overrides_file_warns_and_writes_nothing() {
    let home = IsolatedHome::new();

    let output = home.run(&["override", "clear"]);
    assert!(
        output.status.success(),
        "override clear failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Warning: no active override to clear.")
    );
    assert!(!home.overrides_file().exists());
}

#[test]
fn override_set_rejects_invalid_duration() {
    let home = IsolatedHome::new();

    let output = home.run(&["override", "set", "5x", "--reason", "bad"]);
    assert!(
        !output.status.success(),
        "invalid duration should exit non-zero"
    );
    assert!(!home.overrides_file().exists());
}
