use crate::config::Config;

pub fn run_info_command(config: &Config) -> i32 {
    let path = config.get_file_path();
    println!("Config file: {}", path.display());
    println!("Timezone: {}", config.get_timezone());
    println!(
        "Allow push outside timeslot: {}",
        config.get_allow_push_outside_timeslot()
    );
    if config.data.timeslots.is_empty() {
        println!("Timeslots: None, add a timeslot with `gitclock timeslot add`");
    } else {
        println!("Timeslots:");
        for timeslot in &config.data.timeslots {
            println!(
                "  - Days: {}, Start: {}, End: {}",
                timeslot.days, timeslot.start, timeslot.end
            );
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigData;
    use crate::test_support::test_config;

    #[test]
    fn test_info_returns_0() {
        use crate::config::TimeslotConfig;
        let config = test_config(ConfigData {
            timeslots: vec![TimeslotConfig {
                days: "1-5".to_string(),
                start: "0900".to_string(),
                end: "1700".to_string(),
            }],
            allow_push_outside_timeslot: Some(true),
            timezone: Some("UTC".to_string()),
            ..ConfigData::default()
        });
        assert_eq!(run_info_command(&config), 0);
    }

    #[test]
    fn run_info_command_returns_0_when_timeslots_are_empty() {
        let config = test_config(ConfigData::default());
        assert_eq!(run_info_command(&config), 0);
    }
}
