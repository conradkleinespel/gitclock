use crate::timeslot::Timeslot;
use rtoolbox::env::Env;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tracing::debug;

#[derive(Serialize, Deserialize, Debug, Default)]
pub struct ConfigData {
    pub timeslots: Vec<TimeslotConfig>,
    pub allow_push_outside_timeslot: Option<bool>,
    pub timezone: Option<String>,
    #[serde(default)]
    pub overrides_file: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct TimeslotConfig {
    pub days: String,
    pub start: String,
    pub end: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigFileError {
    #[error("Failed to get config path: {0}")]
    ConfigPath(#[source] confy::ConfyError),
    #[error("Failed to load config: {0}")]
    Load(#[source] confy::ConfyError),
    #[error("Failed to save config: {0}")]
    Save(#[source] confy::ConfyError),
    #[error("Failed to determine config directory")]
    MissingConfigDirectory,
}

pub struct ConfigFile {
    path: PathBuf,
}

impl ConfigFile {
    pub fn from_confy(name: &str) -> Result<Self, ConfigFileError> {
        Self::from_confy_path(confy::get_configuration_file_path(name, Some(name)))
    }

    fn from_confy_path(path: Result<PathBuf, confy::ConfyError>) -> Result<Self, ConfigFileError> {
        let path = path.map_err(ConfigFileError::ConfigPath)?;
        Ok(Self::new(path))
    }

    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Result<ConfigData, ConfigFileError> {
        debug!(path = %self.path.display(), "Loading config");
        let data: ConfigData = confy::load_path(&self.path).map_err(ConfigFileError::Load)?;
        debug!(?data, "Config loaded successfully");
        Ok(data)
    }

    pub fn save(&self, data: &ConfigData) -> Result<(), ConfigFileError> {
        debug!(path = %self.path.display(), "Saving config");
        confy::store_path(&self.path, data).map_err(ConfigFileError::Save)?;
        debug!("Config saved successfully");
        Ok(())
    }
}

pub struct Config {
    pub data: ConfigData,
    config_file: ConfigFile,
}

impl Config {
    pub fn create_from_conf(config_file: ConfigFile) -> anyhow::Result<Self> {
        let data = config_file.load()?;
        Ok(Self { data, config_file })
    }

    pub fn save(&self) -> anyhow::Result<()> {
        Ok(self.config_file.save(&self.data)?)
    }

    pub fn get_timeslots(&self) -> Vec<Timeslot> {
        let timezone = self.get_timezone();
        self.data
            .timeslots
            .iter()
            .filter_map(|t| Timeslot::new(&t.days, &t.start, &t.end, &timezone).ok())
            .collect()
    }

    pub fn add_timeslot(&mut self, days: String, start: String, end: String) -> anyhow::Result<()> {
        let timezone = self.get_timezone();
        let timeslot = Timeslot::new(&days, &start, &end, &timezone)?;
        debug!(?timeslot, "Created new Timeslot");
        self.data
            .timeslots
            .push(TimeslotConfig { days, start, end });
        self.save()
    }

    pub fn get_allow_push_outside_timeslot(&self) -> bool {
        self.data.allow_push_outside_timeslot.unwrap_or(false)
    }

    pub fn set_allow_push_outside_timeslot(&mut self, value: bool) -> anyhow::Result<()> {
        self.data.allow_push_outside_timeslot = Some(value);
        self.save()
    }

    pub fn get_timezone(&self) -> String {
        self.data.timezone.clone().unwrap_or_else(|| {
            // This is a simplification, but good enough for now
            "UTC".to_string()
        })
    }

    pub fn set_timezone(&mut self, value: String) -> anyhow::Result<()> {
        self.validate_timezone(value.clone())?;
        self.data.timezone = Some(value);
        self.save()
    }

    pub fn get_file_path(&self) -> PathBuf {
        self.config_file.path().to_path_buf()
    }

    pub fn get_overrides_file(&self, env: &dyn Env) -> anyhow::Result<PathBuf> {
        match &self.data.overrides_file {
            Some(configured) => resolve_overrides_path(configured, env, self.config_file.path()),
            None => default_overrides_path(self.config_file.path()),
        }
    }

    pub fn check_config(&self) -> anyhow::Result<()> {
        let timezone = self.get_timezone();
        self.validate_timezone(timezone.clone())?;
        for t in &self.data.timeslots {
            Timeslot::new(&t.days, &t.start, &t.end, &timezone)?;
        }
        Ok(())
    }

    fn validate_timezone(&self, value: String) -> anyhow::Result<()> {
        use chrono_tz::Tz;
        use std::str::FromStr;
        Tz::from_str(&value).map_err(|_| {
            anyhow::anyhow!(
                "Timezone is invalid, expected something like Europe/Paris, but got {}.",
                value
            )
        })?;
        Ok(())
    }
}

fn default_overrides_path(config_file_path: &Path) -> anyhow::Result<PathBuf> {
    Ok(config_dir_from_path(config_file_path)?.join("overrides.jsonl"))
}

fn config_dir_from_path(config_path: &Path) -> Result<PathBuf, ConfigFileError> {
    config_path
        .parent()
        .map(PathBuf::from)
        .ok_or(ConfigFileError::MissingConfigDirectory)
}

fn resolve_overrides_path(
    value: &str,
    env: &dyn Env,
    config_file_path: &Path,
) -> anyhow::Result<PathBuf> {
    if value == "~" || value.starts_with("~/") {
        let home = match env.var_os("HOME") {
            Some(home) => PathBuf::from(home),
            None => config_dir_from_path(config_file_path)?,
        };
        return Ok(expand_tilde_with_home(value, &home));
    }
    Ok(PathBuf::from(value))
}

fn expand_tilde_with_home(value: &str, home: &Path) -> PathBuf {
    if value == "~" {
        return home.to_path_buf();
    }
    match value.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_config;
    use rtoolbox::env::MockEnv;

    #[test]
    fn get_timeslots_converts_to_timeslot_instances() {
        let config = test_config(ConfigData {
            timeslots: vec![
                TimeslotConfig {
                    days: "1-5".to_string(),
                    start: "0900".to_string(),
                    end: "1700".to_string(),
                },
                TimeslotConfig {
                    days: "6-6".to_string(),
                    start: "0900".to_string(),
                    end: "1200".to_string(),
                },
            ],
            allow_push_outside_timeslot: None,
            timezone: Some("UTC".to_string()),
            ..ConfigData::default()
        });

        let timeslots = config.get_timeslots();
        assert_eq!(timeslots.len(), 2);
    }

    #[test]
    fn get_allow_push_outside_timeslot_returns_boolean() {
        let mut config = test_config(ConfigData::default());
        assert!(!config.get_allow_push_outside_timeslot());
        config.data.allow_push_outside_timeslot = Some(true);
        assert!(config.get_allow_push_outside_timeslot());
    }

    #[test]
    fn get_timezone_returns_default_or_set_value() {
        let mut config = test_config(ConfigData::default());
        assert_eq!(config.get_timezone(), "UTC");
        config.data.timezone = Some("Europe/Paris".to_string());
        assert_eq!(config.get_timezone(), "Europe/Paris");
    }

    #[test]
    fn set_timezone_throws_on_invalid_timezone() {
        let mut config = test_config(ConfigData::default());
        assert!(config.set_timezone("invalid".to_string()).is_err());
    }

    #[test]
    fn check_config_is_noop_when_valid() {
        let config = test_config(ConfigData {
            timeslots: vec![TimeslotConfig {
                days: "1-5".to_string(),
                start: "0900".to_string(),
                end: "1700".to_string(),
            }],
            allow_push_outside_timeslot: Some(true),
            timezone: Some("Europe/Paris".to_string()),
            ..ConfigData::default()
        });
        assert!(config.check_config().is_ok());
    }

    #[test]
    fn get_file_path_returns_injected_path() {
        let config1 = test_config(ConfigData::default());
        let config2 = test_config(ConfigData::default());

        let path1 = config1.get_file_path();
        let path2 = config2.get_file_path();

        assert_ne!(path1, path2, "Each test config should have a unique path");
    }

    #[test]
    fn set_allow_push_outside_timeslot_sets_value() {
        let mut config = test_config(ConfigData::default());
        let _ = config.set_allow_push_outside_timeslot(true);
        assert!(config.get_allow_push_outside_timeslot());
    }

    #[test]
    fn get_overrides_file_defaults_to_config_file_directory() {
        let config = test_config(ConfigData::default());
        let config_path = config.get_file_path();

        let path = config
            .get_overrides_file(&MockEnv::new())
            .expect("Should be able to get default overrides path");
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some("overrides.jsonl")
        );
        assert_eq!(path, config_path.parent().unwrap().join("overrides.jsonl"));
    }

    #[test]
    fn get_overrides_file_uses_configured_path() {
        let temp_dir = tempfile::tempdir().unwrap();
        let configured = temp_dir.path().join("configured_overrides.jsonl");
        let config = test_config(ConfigData {
            overrides_file: Some(configured.to_string_lossy().to_string()),
            ..ConfigData::default()
        });

        assert_eq!(
            config.get_overrides_file(&MockEnv::new()).unwrap(),
            configured
        );
    }

    #[test]
    fn get_overrides_file_expands_leading_tilde() {
        let expanded = expand_tilde_with_home(
            "~/custom/overrides.jsonl",
            std::path::Path::new("/home/example"),
        );
        assert_eq!(
            expanded,
            PathBuf::from("/home/example/custom/overrides.jsonl")
        );
    }

    #[test]
    fn get_overrides_file_expands_tilde_from_env() {
        let config = test_config(ConfigData {
            overrides_file: Some("~/custom/overrides.jsonl".to_string()),
            ..ConfigData::default()
        });
        let env = MockEnv::new().with_var("HOME", "/home/example");

        assert_eq!(
            config.get_overrides_file(&env).unwrap(),
            PathBuf::from("/home/example/custom/overrides.jsonl")
        );
    }

    #[test]
    fn get_overrides_file_falls_back_to_config_dir_without_home() {
        let config = test_config(ConfigData {
            overrides_file: Some("~/overrides.jsonl".to_string()),
            ..ConfigData::default()
        });
        let config_path = config.get_file_path();
        let expected = config_path
            .parent()
            .expect("config path should have a parent")
            .join("overrides.jsonl");

        assert_eq!(
            config
                .get_overrides_file(&MockEnv::new())
                .expect("Should be able to resolve overrides path"),
            expected
        );
    }

    #[test]
    fn expand_tilde_handles_bare_tilde_and_non_tilde_values() {
        let home = std::path::Path::new("/home/example");
        assert_eq!(expand_tilde_with_home("~", home), PathBuf::from(home));
        assert_eq!(
            expand_tilde_with_home("relative/overrides.jsonl", home),
            PathBuf::from("relative/overrides.jsonl")
        );
    }

    #[test]
    fn default_overrides_path_uses_config_file_dir() {
        let path = default_overrides_path(Path::new("/home/example/.config/gitclock/config.toml"))
            .unwrap();
        assert_eq!(
            path,
            PathBuf::from("/home/example/.config/gitclock/overrides.jsonl")
        );
    }

    #[test]
    fn default_overrides_path_reports_missing_config_dir() {
        let err = default_overrides_path(Path::new("/")).unwrap_err();
        assert_eq!(err.to_string(), "Failed to determine config directory");
    }

    #[test]
    fn resolve_overrides_path_resolves_tilde_with_home() {
        let config_path = Path::new("/unused/config.toml");
        let env = MockEnv::new().with_var("HOME", "/home/example");
        assert_eq!(
            resolve_overrides_path("~/custom/overrides.jsonl", &env, config_path).unwrap(),
            PathBuf::from("/home/example/custom/overrides.jsonl")
        );
        assert_eq!(
            resolve_overrides_path("~", &env, config_path).unwrap(),
            PathBuf::from("/home/example")
        );
    }

    #[test]
    fn resolve_overrides_path_falls_back_to_config_file_dir_without_home() {
        let env = MockEnv::new();
        let path = resolve_overrides_path(
            "~/custom/overrides.jsonl",
            &env,
            Path::new("/home/example/.config/gitclock/config.toml"),
        )
        .unwrap();
        assert_eq!(
            path,
            PathBuf::from("/home/example/.config/gitclock/custom/overrides.jsonl")
        );
    }

    #[test]
    fn resolve_overrides_path_reports_missing_config_dir_without_home() {
        let env = MockEnv::new();
        let err =
            resolve_overrides_path("~/custom/overrides.jsonl", &env, Path::new("/")).unwrap_err();
        assert_eq!(err.to_string(), "Failed to determine config directory");
    }

    #[test]
    fn resolve_overrides_path_keeps_non_tilde_values() {
        let env = MockEnv::new().with_var("HOME", "/home/example");
        assert_eq!(
            resolve_overrides_path("/tmp/custom.jsonl", &env, Path::new("/unused/config.toml"))
                .unwrap(),
            PathBuf::from("/tmp/custom.jsonl")
        );
    }

    #[test]
    fn config_file_loads_default_when_missing() {
        let temp_dir = tempfile::tempdir().unwrap();
        let config_file = ConfigFile::new(temp_dir.path().join("config.toml"));

        let data = config_file.load().unwrap();
        assert!(data.timeslots.is_empty());
        assert!(data.timezone.is_none());
        assert!(data.overrides_file.is_none());

        let config = Config::create_from_conf(config_file).unwrap();
        assert_eq!(config.get_file_path(), temp_dir.path().join("config.toml"));
    }

    #[test]
    fn config_file_save_and_load_round_trip() {
        let temp_dir = tempfile::tempdir().unwrap();
        let config_file = ConfigFile::new(temp_dir.path().join("nested/config.toml"));
        let data = ConfigData {
            timeslots: vec![TimeslotConfig {
                days: "1-5".to_string(),
                start: "0900".to_string(),
                end: "1700".to_string(),
            }],
            allow_push_outside_timeslot: Some(true),
            timezone: Some("Europe/Paris".to_string()),
            overrides_file: Some("~/overrides.jsonl".to_string()),
        };

        config_file.save(&data).unwrap();
        let loaded = config_file.load().unwrap();
        assert_eq!(loaded.timeslots.len(), 1);
        assert_eq!(loaded.timeslots[0].days, "1-5");
        assert_eq!(loaded.allow_push_outside_timeslot, Some(true));
        assert_eq!(loaded.timezone.as_deref(), Some("Europe/Paris"));
        assert_eq!(loaded.overrides_file.as_deref(), Some("~/overrides.jsonl"));
    }

    #[test]
    fn config_file_save_error_reports_failure() {
        let temp_dir = tempfile::tempdir().unwrap();
        let config_file = ConfigFile::new(temp_dir.path().to_path_buf());

        let err = config_file.save(&ConfigData::default()).unwrap_err();
        assert!(err.to_string().starts_with("Failed to save config:"));
    }

    #[test]
    fn config_file_load_error_reports_failure() {
        let temp_dir = tempfile::tempdir().unwrap();
        let invalid_path = temp_dir.path().join("config.toml");
        std::fs::write(&invalid_path, "not valid toml = [").unwrap();
        let config_file = ConfigFile::new(invalid_path);

        let err = config_file.load().unwrap_err();
        assert!(err.to_string().starts_with("Failed to load config:"));
    }

    #[test]
    fn create_from_conf_loads_injected_file() {
        let temp_dir = tempfile::tempdir().unwrap();
        let path = temp_dir.path().join("config.toml");
        let config_file = ConfigFile::new(path.clone());
        config_file
            .save(&ConfigData {
                timezone: Some("Europe/Paris".to_string()),
                ..ConfigData::default()
            })
            .unwrap();

        let config = Config::create_from_conf(config_file).unwrap();
        assert_eq!(config.get_timezone(), "Europe/Paris");
        assert_eq!(config.get_file_path(), path);
    }

    #[test]
    fn config_file_from_confy_returns_gitclock_toml_path() {
        let config_file = ConfigFile::from_confy("gitclock").unwrap();
        assert_eq!(
            config_file
                .path()
                .file_name()
                .and_then(|name| name.to_str()),
            Some("gitclock.toml")
        );
    }

    #[test]
    fn config_file_from_confy_path_error_maps_to_config_path() {
        let err = ConfigFile::from_confy_path(Err(confy::ConfyError::BadConfigDirectory(
            "bad".to_string(),
        )))
        .err()
        .expect("Should fail to get config path");
        assert!(matches!(err, ConfigFileError::ConfigPath(_)));
        assert_eq!(
            err.to_string(),
            "Failed to get config path: Bad configuration directory: bad"
        );
    }

    #[test]
    fn config_file_error_display_messages() {
        let confy_err = || confy::ConfyError::BadConfigDirectory("bad".to_string());
        assert_eq!(
            ConfigFileError::ConfigPath(confy_err()).to_string(),
            "Failed to get config path: Bad configuration directory: bad"
        );
        assert_eq!(
            ConfigFileError::Load(confy_err()).to_string(),
            "Failed to load config: Bad configuration directory: bad"
        );
        assert_eq!(
            ConfigFileError::Save(confy_err()).to_string(),
            "Failed to save config: Bad configuration directory: bad"
        );
        assert_eq!(
            ConfigFileError::MissingConfigDirectory.to_string(),
            "Failed to determine config directory"
        );
    }

    #[test]
    fn config_data_loads_without_overrides_file() {
        let data: ConfigData = serde_json::from_str(r#"{"timeslots": []}"#).unwrap();
        assert!(data.overrides_file.is_none());
    }

    #[test]
    fn add_timeslot_adds_and_validates() {
        let mut config = test_config(ConfigData::default());
        let _ = config.add_timeslot("1-5".to_string(), "0900".to_string(), "1700".to_string());
        assert_eq!(config.data.timeslots.len(), 1);
        assert_eq!(config.data.timeslots[0].days, "1-5");

        assert!(
            config
                .add_timeslot(
                    "invalid".to_string(),
                    "0900".to_string(),
                    "1700".to_string()
                )
                .is_err()
        );
        assert_eq!(config.data.timeslots.len(), 1);
    }
}
