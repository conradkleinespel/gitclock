use crate::config::Config;
use clap::Subcommand;

#[derive(Subcommand)]
pub enum TimeslotCommands {
    /// Add a timeslot, defined by --days, --start and --end
    Add {
        /// Days this timeslot applies to, eg 1-5 for Monday through Friday or 6-7 for Saturday and Sunday
        #[arg(long)]
        days: String,
        /// Start time, eg 0900 for 9am or 1730 for 5:30pm
        #[arg(long)]
        start: String,
        /// End time, eg 0900 for 9am or 1730 for 5:30pm
        #[arg(long)]
        end: String,
    },
    /// List timeslots
    List,
}

pub fn run_timeslot_command(command: TimeslotCommands, config: &mut Config) -> i32 {
    match command {
        TimeslotCommands::Add { days, start, end } => timeslot_add(days, start, end, config),
        TimeslotCommands::List => timeslot_list(config),
    }
}

fn timeslot_add(days: String, start: String, end: String, config: &mut Config) -> i32 {
    if let Err(err) = config.add_timeslot(days, start, end) {
        eprintln!("Error: {}", err);
        return 1;
    }

    println!("Timeslot added.");
    println!();
    println!("To remove a timeslot, edit:");
    println!("  {}", config.get_file_path().display());
    0
}

fn timeslot_list(config: &Config) -> i32 {
    let timeslots = config.get_timeslots();
    if timeslots.is_empty() {
        println!("No timeslots.");
        return 0;
    }

    println!("Current timeslots:");
    for t in timeslots {
        println!("{}", t);
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ConfigData, TimeslotConfig};
    use crate::test_support::test_config;

    #[test]
    fn timeslot_add_success() {
        let mut config = test_config(ConfigData::default());
        let command = TimeslotCommands::Add {
            days: "1-5".to_string(),
            start: "0900".to_string(),
            end: "1700".to_string(),
        };
        let exit_code = run_timeslot_command(command, &mut config);
        assert_eq!(exit_code, 0);
        assert_eq!(config.data.timeslots.len(), 1);
    }

    #[test]
    fn timeslot_add_rejects_invalid_timeslot() {
        let mut config = test_config(ConfigData::default());
        let command = TimeslotCommands::Add {
            days: "invalid".to_string(),
            start: "0900".to_string(),
            end: "1700".to_string(),
        };
        assert_eq!(run_timeslot_command(command, &mut config), 1);
        assert!(config.data.timeslots.is_empty());
    }

    #[test]
    fn timeslot_list_works() {
        let mut config = test_config(ConfigData {
            timeslots: vec![TimeslotConfig {
                days: "1-5".to_string(),
                start: "0900".to_string(),
                end: "1700".to_string(),
            }],
            ..ConfigData::default()
        });
        assert_eq!(run_timeslot_command(TimeslotCommands::List, &mut config), 0);
    }

    #[test]
    fn timeslot_list_no_timeslots() {
        let mut config = test_config(ConfigData::default());
        assert_eq!(run_timeslot_command(TimeslotCommands::List, &mut config), 0);
    }
}
