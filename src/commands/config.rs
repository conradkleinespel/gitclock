use crate::config::Config;
use rtoolbox::env::Env;

pub struct ConfigOptions {
    pub edit: bool,
    pub allow_push_outside_timeslot: Option<bool>,
    pub timezone: Option<String>,
}

pub fn run_config_command(config: &mut Config, options: ConfigOptions, env: &dyn Env) -> i32 {
    if options.edit {
        let path = config.get_file_path();

        let editor = env.var("EDITOR").unwrap_or_else(|_| {
            if cfg!(windows) {
                "notepad".to_string()
            } else {
                "vi".to_string()
            }
        });

        return match std::process::Command::new(editor).arg(path).status() {
            Ok(status) if status.success() => 0,
            Ok(status) => {
                eprintln!("Editor exited with error status: {}", status);
                1
            }
            Err(e) => {
                eprintln!("Error starting editor: {}", e);
                1
            }
        };
    }

    if let Some(allow_push) = options.allow_push_outside_timeslot {
        if let Err(e) = config.set_allow_push_outside_timeslot(allow_push) {
            eprintln!("Error setting allow_push_outside_timeslot: {}", e);
            return 1;
        }
        println!("Setting allow_push_outside_timeslot = {}.", allow_push);
    }

    if let Some(timezone) = options.timezone {
        if let Err(e) = config.set_timezone(timezone.clone()) {
            eprintln!("Error setting timezone: {}", e);
            return 1;
        }
        println!("Setting timezone = {}.", timezone);
    }

    println!("Done.");
    println!();
    println!("To view your configuration, open:");
    println!("  {}", config.get_file_path().display());

    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigData;
    use crate::test_support::test_config;
    use rtoolbox::env::MockEnv;

    #[test]
    fn sets_timezone_when_it_is_in_options() {
        let mut config = test_config(ConfigData::default());
        assert_eq!(config.get_timezone(), "UTC");

        let options = ConfigOptions {
            edit: false,
            allow_push_outside_timeslot: None,
            timezone: Some("Europe/Paris".to_string()),
        };
        run_config_command(&mut config, options, &MockEnv::new());
        assert_eq!(config.get_timezone(), "Europe/Paris");
    }

    #[test]
    fn sets_allow_push_outside_timeslot_when_it_is_in_options() {
        let mut config = test_config(ConfigData::default());
        assert!(!config.get_allow_push_outside_timeslot());

        let options = ConfigOptions {
            edit: false,
            allow_push_outside_timeslot: Some(true),
            timezone: None,
        };
        run_config_command(&mut config, options, &MockEnv::new());
        assert!(config.get_allow_push_outside_timeslot());

        let options2 = ConfigOptions {
            edit: false,
            allow_push_outside_timeslot: Some(false),
            timezone: None,
        };
        run_config_command(&mut config, options2, &MockEnv::new());
        assert!(!config.get_allow_push_outside_timeslot());
    }

    #[test]
    fn does_not_set_anything_when_options_are_empty() {
        let mut config = test_config(ConfigData::default());
        let options = ConfigOptions {
            edit: false,
            allow_push_outside_timeslot: None,
            timezone: None,
        };
        run_config_command(&mut config, options, &MockEnv::new());
        assert_eq!(config.get_timezone(), "UTC");
        assert!(!config.get_allow_push_outside_timeslot());
    }

    #[test]
    fn edit_returns_error_when_editor_cannot_start() {
        let mut config = test_config(ConfigData::default());
        let options = ConfigOptions {
            edit: true,
            allow_push_outside_timeslot: None,
            timezone: None,
        };
        let env = MockEnv::new().with_var("EDITOR", "definitely-not-a-real-editor-binary");
        assert_eq!(run_config_command(&mut config, options, &env), 1);
    }

    #[test]
    fn run_config_command_returns_0_when_options_are_empty() {
        let mut config = test_config(ConfigData::default());
        let options = ConfigOptions {
            edit: false,
            allow_push_outside_timeslot: None,
            timezone: None,
        };
        assert_eq!(run_config_command(&mut config, options, &MockEnv::new()), 0);
        assert_eq!(config.get_timezone(), "UTC");
        assert!(!config.get_allow_push_outside_timeslot());
    }
}
