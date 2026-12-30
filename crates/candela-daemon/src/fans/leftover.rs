//! `candela --hand-back-fans`: the fans and pumps a service left at Candela's last
//! speed when it ended without handing them back (a crash, ended from Task
//! Manager). `candelaw`, which outlives the service, runs this once (not for
//! people), with the service's own arguments. It is the emergency service's rescue
//! (`guard/rescue.rs`): the motherboard's headers and the graphics cards' fans
//! handed back, and the fan and pump channels on USB given what their records say,
//! so whichever of the two gets the hardware claim first does everything and the
//! other finds nothing left.
//!
//! What was left is on disk ([`candela_sensors::superio::RECORDS_FILE`],
//! [`super::gpu::FILE`] and `guard::records::FILE`); without any of them nothing is
//! opened. While another Candela holds the hardware claim (one started again
//! meanwhile), it does nothing: that one's start does the same. Nor while Setup or
//! the uninstaller replace or remove Candela's files (they end every program in the
//! folder, `candelaw` and the service included): that is no crash.

use crate::guard::rescue;

/// The option `candelaw` starts it with (as in `bin/candelaw.rs`).
pub const ARG: &str = "--hand-back-fans";

/// Runs it: the exit code.
pub fn command(args: &[String]) -> i32 {
    let (job, demo) = rescue::Job::from_args(args);
    // (A demo records nothing; the guard's test switch is the guard's.)
    if demo || job.demo || !job.anything() {
        return 0;
    }
    rescue::hard_stop();
    let done = rescue::run(&job, true);
    if !done.nothing && !done.held_elsewhere && !done.stood_down {
        tracing::warn!("Candela ended without handing its fans back: they were rescued");
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_sensors::superio;
    use std::path::PathBuf;

    #[test]
    fn it_reads_the_services_arguments() {
        let args = |a: &[&str]| rescue::Job::from_args(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let (plain, demo) = args(&["--background"]);
        assert!(!demo && !plain.no_hid && !plain.experimental && !plain.demo);
        assert_eq!(plain.config, crate::config::Config::default_path());
        assert_eq!(
            args(&["--background", "--bind", "127.0.0.1:1", "--config", "/x/config.json", "--no-hid"]),
            (
                rescue::Job { config: PathBuf::from("/x/config.json"), no_hid: true, ..Default::default() },
                false
            )
        );
        let (job, demo) = args(&["--demo", "--experimental", crate::guard::DEMO_ARG]);
        assert!(demo && job.demo && job.experimental);
    }

    /// Nothing left on disk, or a demo: nothing is opened, nothing claimed.
    #[test]
    fn it_does_nothing_without_a_record() {
        let dir = std::env::temp_dir().join(format!("candela-leftover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config = dir.join("config.json").display().to_string();
        assert_eq!(command(&["--config".into(), config.clone()]), 0);
        std::fs::write(dir.join(superio::RECORDS_FILE), "[]").unwrap();
        std::fs::write(dir.join(crate::guard::records::FILE), "{}").unwrap();
        assert_eq!(command(&["--config".into(), config, "--demo".into()]), 0);
        assert!(crate::logging::file().is_none(), "not even a log");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
