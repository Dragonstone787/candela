//! `candela theme reset`: the way back from a theme that makes the website hard
//! to use, from a terminal (docs/guide/appearance.md, "Get the normal look back"). It asks the running service to
//! reset the appearance (`POST /api/appearance/reset`, as the tray menu's Reset
//! theme and the website do); when no service answers, it changes the settings
//! file, which the service reads at its next start.

use crate::ask::{Failed, Service};
use crate::config::Config;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

const USAGE: &str = "\
Usage: candela theme reset [--config PATH] [--bind ADDR]

Puts the control website's look back to Candela Light and Dark, following
Windows' light or dark mode, with the themes' own accent and custom CSS off.
Your themes are kept.

It asks the running service. When none runs, it changes the settings file
instead, and the service starts with Candela's own look.

Options:
  --config PATH   The settings file of the service (default: <config dir>/candela/config.json)
  --bind ADDR     The address of the service (default: where this account's runs)
  -h, --help      Show this help
";

/// What reset it.
#[derive(Debug, PartialEq)]
pub enum Done {
    /// The running service, at this address.
    Service(SocketAddr),
    /// The settings file at this path: no service runs.
    File(PathBuf),
    /// Nothing: no service runs, and the settings file at this path has Candela's
    /// own look already, or isn't there.
    Nothing(PathBuf),
}

/// `candela theme …`; returns the exit code.
pub fn command(args: &[String]) -> i32 {
    let mut config = None;
    let mut bind = None;
    let mut rest = args.iter();
    match rest.next().map(String::as_str) {
        Some("reset") => {}
        Some("-h" | "--help") => {
            print!("{USAGE}");
            return 0;
        }
        None => {
            eprint!("{USAGE}");
            return 2;
        }
        Some(other) => {
            eprintln!("error: unknown theme command {other}\n\n{USAGE}");
            return 2;
        }
    }
    while let Some(arg) = rest.next() {
        let value = match arg.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return 0;
            }
            "--config" | "--bind" => match rest.next() {
                Some(v) => v.clone(),
                None => {
                    eprintln!("error: {arg} needs a value");
                    return 2;
                }
            },
            other => {
                eprintln!("error: unknown option {other}\n\n{USAGE}");
                return 2;
            }
        };
        if arg == "--config" {
            config = Some(PathBuf::from(value));
        } else {
            bind = Some(value);
        }
    }
    match reset(config, bind) {
        Ok(Done::Service(addr)) => {
            println!(
                "Reset: the service at {addr} shows Candela Light and Dark, like the system, with custom CSS off. Your themes are kept."
            );
            0
        }
        Ok(Done::File(path)) => {
            println!(
                "No Candela service answers, so the setting was changed in {}: the service starts with Candela Light and Dark, like the system, with custom CSS off. Your themes are kept.",
                path.display()
            );
            0
        }
        Ok(Done::Nothing(path)) if !path.exists() => {
            println!("No Candela service answers, and there's no settings file at {}: Candela starts with its own look.", path.display());
            0
        }
        Ok(Done::Nothing(path)) => {
            println!("No Candela service answers, and {} already has Candela's own look.", path.display());
            0
        }
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

/// Resets the appearance of the service that uses `config` (this account's by
/// default), at `bind` if given.
pub fn reset(config: Option<PathBuf>, bind: Option<String>) -> Result<Done, String> {
    let path = config.clone().unwrap_or_else(Config::default_path);
    // As `candela open`: the service recovers a file that can't be read, and until then
    // listens at the default address.
    let saved = || {
        let read = Config::load(&path).unwrap_or_else(|e| {
            eprintln!("warning: {e:#}");
            Config::default()
        });
        read.bind
    };
    match Service::find(config.as_deref(), bind.as_deref(), saved) {
        Some(service) => post_reset(&service).map(|()| Done::Service(service.addr)),
        None => reset_file(&path).map(|changed| if changed { Done::File(path) } else { Done::Nothing(path) }),
    }
}

/// `POST /api/appearance/reset`.
fn post_reset(service: &Service) -> Result<(), String> {
    match service.ask("POST", "/api/appearance/reset", None, Duration::from_secs(5)) {
        Ok(_) => Ok(()),
        Err(Failed::NoAnswer(why)) => Err(why),
        Err(Failed::Refused(why)) => Err(format!("the service at {} didn't reset the theme: {why}", service.addr)),
    }
}

/// Resets the appearance in the settings file at `path`; whether that changed it.
/// A file that isn't there has Candela's own look already.
fn reset_file(path: &Path) -> Result<bool, String> {
    if !path.exists() {
        return Ok(false);
    }
    let mut config = Config::load(path).map_err(|e| format!("{e:#}"))?;
    let next = config.appearance.after_reset();
    if next == config.appearance {
        return Ok(false);
    }
    config.appearance = next;
    config.save(path).map_err(|e| format!("{e:#}"))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::themes::appearance::{Accent, Appearance, Mode};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("candela-theme-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn with_no_service_the_settings_file_is_reset_and_the_rest_kept() {
        let dir = temp_dir("file");
        let path = dir.join("config.json");
        // Nothing there: nothing to reset, and no file made.
        assert_eq!(reset_file(&path), Ok(false));
        assert!(!path.exists());
        let parts = [("candela.text3".to_string(), "#bd93f9ff".to_string())].into();
        let c = Config {
            fps: 42.0,
            appearance: Appearance {
                mode: Mode::Dark,
                dark: "dracula".into(),
                accent: Accent::Graphite,
                custom_css: true,
                parts: [("dracula".to_string(), parts)].into(),
                ..Appearance::default()
            },
            ..Config::default()
        };
        c.save(&path).unwrap();
        // No service answers at the address given: the file.
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let done = reset(Some(path.clone()), Some(free.to_string())).unwrap();
        assert_eq!(done, Done::File(path.clone()));
        let after = Config::load(&path).unwrap();
        assert_eq!(after.fps, 42.0);
        assert_eq!((after.appearance.mode, after.appearance.dark.as_str()), (Mode::System, "candela-dark"));
        assert_eq!(after.appearance.accent, Accent::Theme);
        assert!(!after.appearance.custom_css);
        // The themes' own parts stay; only Candela Light's and Dark's are cleared.
        assert!(after.appearance.parts.contains_key("dracula"));
        assert_eq!(reset(Some(path.clone()), Some(free.to_string())), Ok(Done::Nothing(path)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_running_service_is_asked_and_its_refusal_said() {
        use crate::ask::tests::answer;
        let (addr, seen) = answer("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
        let auth = crate::local_token_file::header_line(&"ab".repeat(32));
        assert_eq!(post_reset(&Service::at(addr, &auth)), Ok(()));
        let request = seen.recv().unwrap();
        assert!(request.starts_with("POST /api/appearance/reset HTTP/1.0\r\n"));
        assert!(request.contains(&format!("\r\n{auth}")), "signed in: {request}");
        let (addr, _) = answer("HTTP/1.1 403 Forbidden\r\nContent-Length: 27\r\n\r\n{\"error\":\"from this PC only\"}");
        assert_eq!(
            post_reset(&Service::at(addr, "")),
            Err(format!("the service at {addr} didn't reset the theme: from this PC only"))
        );
    }

    #[test]
    fn the_command_line_is_read() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(command(&args(&["--help"])), 0);
        assert_eq!(command(&args(&[])), 2);
        assert_eq!(command(&args(&["undo"])), 2);
        assert_eq!(command(&args(&["reset", "--bind"])), 2);
        assert_eq!(command(&args(&["reset", "--colour", "red"])), 2);
    }
}
