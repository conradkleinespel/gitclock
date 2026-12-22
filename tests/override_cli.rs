use chrono::{DateTime, Utc};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;

const REPLACE_CLEAR_REASON: &str = "cleared because a new override is being applied";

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

    fn run_with_stdin(&self, args: &[&str], input: &str) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_gitclock"))
            .args(args)
            .env("HOME", self.dir.path())
            .env("XDG_CONFIG_HOME", self.dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn gitclock binary");
        let mut stdin = child.stdin.take().expect("stdin is piped");
        stdin
            .write_all(input.as_bytes())
            .expect("write gitclock stdin");
        drop(stdin);
        child.wait_with_output().expect("wait for gitclock binary")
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

    let output = home.run(&["override", "set", "5x", "--reason", "bad", "--no-push"]);
    assert!(
        !output.status.success(),
        "invalid duration should exit non-zero"
    );
    assert!(!home.overrides_file().exists());
}

#[test]
fn override_set_requires_one_of_push_flags() {
    let home = IsolatedHome::new();

    let output = home.run(&["override", "set", "1h", "--reason", "missing push"]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("error:") && stderr.contains("--push") && stderr.contains("--no-push"),
        "expected clap usage error, got: {stderr}"
    );
    assert!(!home.overrides_file().exists());
}

#[test]
fn override_set_rejects_both_push_flags() {
    let home = IsolatedHome::new();

    let output = home.run(&[
        "override",
        "set",
        "1h",
        "--reason",
        "conflicting",
        "--push",
        "--no-push",
    ]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("error:") && stderr.contains("--no-push"),
        "expected clap conflict error, got: {stderr}"
    );
    assert!(!home.overrides_file().exists());
}

#[test]
fn override_set_help_mentions_push_choice() {
    let home = IsolatedHome::new();

    let output = home.run(&["override", "set", "--help"]);
    assert!(
        output.status.success(),
        "override set --help failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("--push") && stdout.contains("--no-push"),
        "expected help to mention --push and --no-push, got: {stdout}"
    );
}

#[test]
fn override_set_no_push_without_active_writes_single_set() {
    let home = IsolatedHome::new();

    let output = home.run(&["override", "set", "1h", "--reason", "quiet", "--no-push"]);
    assert!(
        output.status.success(),
        "override set failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let overrides_file = home.overrides_file();
    assert_eq!(record_kinds(&overrides_file), vec!["set"]);
    let contents = fs::read_to_string(&overrides_file).unwrap();
    let record: serde_json::Value =
        serde_json::from_str(contents.lines().next().unwrap()).unwrap();
    assert_eq!(record["push_allowed"], false);
    assert_eq!(record["reason"], "quiet");
}

#[test]
fn override_set_decline_and_eof_leave_active_override_unchanged() {
    let home = IsolatedHome::new();
    let initial = home.run(&["override", "set", "1h", "--reason", "first", "--push"]);
    assert!(
        initial.status.success(),
        "initial override set failed: {}",
        String::from_utf8_lossy(&initial.stderr)
    );
    let overrides_file = home.overrides_file();
    let original = fs::read(&overrides_file).unwrap();

    let decline = home.run_with_stdin(
        &["override", "set", "30m", "--reason", "second", "--no-push"],
        "n\n",
    );
    assert_eq!(decline.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&decline.stderr)
            .contains("Aborted; existing override left active.")
    );
    assert_eq!(fs::read(&overrides_file).unwrap(), original);

    let eof = home.run(&["override", "set", "30m", "--reason", "second", "--no-push"]);
    assert_eq!(eof.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&eof.stderr)
            .contains("Aborted; existing override left active.")
    );
    assert_eq!(fs::read(&overrides_file).unwrap(), original);

    let status = home.run(&["override", "status"]);
    assert!(status.status.success());
    let stdout = String::from_utf8_lossy(&status.stdout);
    assert!(stdout.contains("Override is active."));
    assert!(stdout.contains("Reason: first"));
}

#[test]
fn override_set_accept_replaces_active_override() {
    let home = IsolatedHome::new();
    let initial = home.run(&["override", "set", "1h", "--reason", "first", "--push"]);
    assert!(
        initial.status.success(),
        "initial override set failed: {}",
        String::from_utf8_lossy(&initial.stderr)
    );
    let overrides_file = home.overrides_file();

    let output = home.run_with_stdin(
        &["override", "set", "30m", "--reason", "second", "--no-push"],
        "y\n",
    );
    assert!(
        output.status.success(),
        "override replacement failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        record_kinds(&overrides_file),
        vec!["set", "clear", "set"]
    );

    let contents = fs::read_to_string(&overrides_file).unwrap();
    let records: Vec<serde_json::Value> = contents
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(records.len(), 3);
    assert_eq!(records[0]["reason"], "first");
    assert_eq!(records[1]["kind"], "clear");
    assert_eq!(records[1]["reason"], REPLACE_CLEAR_REASON);
    assert_eq!(records[2]["kind"], "set");
    assert_eq!(records[2]["reason"], "second");
    assert_eq!(records[2]["push_allowed"], false);
    let started: DateTime<Utc> = records[2]["started_at"].as_str().unwrap().parse().unwrap();
    let expires: DateTime<Utc> = records[2]["expires_at"].as_str().unwrap().parse().unwrap();
    assert_eq!(expires - started, chrono::Duration::minutes(30));
}
