//! `candela report`: the problem report from a terminal. The running service makes
//! it (`GET /api/report`), as it knows the devices; without one it is made from the
//! settings file and the log files.

use super::{Report, SECTIONS};
use crate::config::Config;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

const USAGE: &str = "\
Usage: candela report [--out FILE] [--without SECTION]... [--config PATH] [--bind ADDR]

Prints a problem report: versions, modules, devices with their state and last
error, the settings, the log's parts and the threads, without passwords, tokens,
addresses, serial numbers and names of yours. Read it, then paste it into an
issue. Candela sends it nowhere.

It asks the running service. When none runs, the report is made from the
settings file and the log, without the devices and threads.

Options:
  --out FILE         Write it to FILE (never over a file that is there)
  --without SECTION  Leave a section out (repeatable): versions, modules, devices,
                     settings, log, threads
  --config PATH      The settings file of the service (default: <config dir>/candela/config.json)
  --bind ADDR        The address of a service run with --open-local-api (default: this
                     account's own service, wherever it runs)
  -h, --help         Show this help
";

#[derive(Debug, Default, PartialEq)]
struct Options {
    out: Option<PathBuf>,
    without: Vec<String>,
    config: Option<PathBuf>,
    bind: Option<String>,
}

/// The options, or `None` for the help.
fn parse(args: &[String]) -> Result<Option<Options>, String> {
    let mut o = Options::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if matches!(arg.as_str(), "-h" | "--help") {
            return Ok(None);
        }
        let mut value = || args.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--out" => o.out = Some(value()?.into()),
            "--config" => o.config = Some(value()?.into()),
            "--bind" => o.bind = Some(value()?),
            "--without" => {
                let id = value()?;
                if !SECTIONS.iter().any(|(s, _)| *s == id) {
                    return Err(format!("no section {id}"));
                }
                o.without.push(id);
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(Some(o))
}

/// `candela report …`; returns the exit code.
pub fn command(args: &[String]) -> i32 {
    let options = match parse(args) {
        Ok(Some(o)) => o,
        Ok(None) => {
            print!("{USAGE}");
            return 0;
        }
        Err(e) => {
            eprintln!("error: {e}\n\n{USAGE}");
            return 2;
        }
    };
    match run(&options) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

fn run(o: &Options) -> Result<(), String> {
    let text = make(o)?.text(&o.without);
    let Some(path) = &o.out else {
        // A reader that closes early (`| head`) is no error.
        let _ = std::io::stdout().write_all(text.as_bytes());
        return Ok(());
    };
    let mut file = std::fs::File::create_new(path).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    file.write_all(text.as_bytes()).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    println!("Written to {}. Read it before you send it.", path.display());
    Ok(())
}

/// From the service that uses this settings file, else from the files.
fn make(o: &Options) -> Result<Report, String> {
    let own = o.bind.is_none() && o.config.as_ref().is_none_or(|p| *p == Config::default_path());
    let path = o.config.clone().unwrap_or_else(Config::default_path);
    let config = Config::load(&path).unwrap_or_else(|e| {
        eprintln!("warning: {e:#}");
        Config::default()
    });
    // The account's own service, once it proves it is that one, gets the local token
    // (as `candela theme reset`).
    let (addr, auth) = if own {
        (crate::instance::local_data().and_then(|local| crate::instance::running(&local)), crate::local_token::auth_line())
    } else {
        let bind = o.bind.clone().unwrap_or_else(|| config.bind.clone());
        (crate::desktop::connect_addr(&bind).filter(|_| crate::desktop::service_running(&bind)), String::new())
    };
    match addr {
        Some(addr) => ask(addr, &auth),
        None if o.bind.is_some() => Err("no Candela service answers there".into()),
        None => Ok(super::from_files(&config, &path)),
    }
}

/// `GET /api/report` at `addr`, signed in with `auth` (a header line or nothing).
fn ask(addr: SocketAddr, auth: &str) -> Result<Report, String> {
    // It looks at the threads for a second and reads up to 15 MB of log.
    let timeout = Duration::from_secs(20);
    let fail = |e: std::io::Error| format!("the service at {addr} didn't answer: {e}");
    let mut stream = TcpStream::connect_timeout(&addr, timeout).map_err(fail)?;
    stream.set_read_timeout(Some(timeout)).map_err(fail)?;
    stream.set_write_timeout(Some(timeout)).map_err(fail)?;
    let host = match addr {
        SocketAddr::V6(a) => format!("[{}]:{}", a.ip(), a.port()),
        a => a.to_string(),
    };
    let request = format!("GET /api/report HTTP/1.0\r\nHost: {host}\r\n{auth}Connection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).map_err(fail)?;
    let mut reply = Vec::new();
    stream.take(4 << 20).read_to_end(&mut reply).map_err(fail)?;
    let reply = String::from_utf8_lossy(&reply);
    let (head, body) = reply.split_once("\r\n\r\n").unwrap_or((&reply, ""));
    let status = head.lines().next().unwrap_or_default();
    if status.split(' ').nth(1) != Some("200") {
        let why = serde_json::from_str::<serde_json::Value>(body)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
            .unwrap_or_else(|| status.to_string());
        return Err(format!("the service at {addr} made no report: {why}"));
    }
    serde_json::from_str(body).map_err(|e| format!("the service at {addr} answered something else: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn reads_its_options() {
        let o = parse(&args("--out r.txt --without log --without threads --bind 127.0.0.1:1")).unwrap().unwrap();
        assert_eq!(o.out, Some("r.txt".into()));
        assert_eq!(o.without, ["log", "threads"]);
        assert_eq!(o.bind.as_deref(), Some("127.0.0.1:1"));
        assert_eq!(parse(&args("--help")), Ok(None));
        for bad in ["--without all", "--out", "--send"] {
            assert!(parse(&args(bad)).is_err(), "{bad}");
        }
        // The help names every section.
        assert!(SECTIONS.iter().all(|(id, _)| USAGE.contains(id)));
    }

    #[test]
    fn a_report_is_made_from_the_files_and_never_over_one() {
        let dir = std::env::temp_dir().join(format!("candela-report-cli-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config = dir.join("config.json");
        // A port nothing listens on.
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        std::fs::write(&config, format!(r#"{{"bind":"127.0.0.1:{port}","fps":42,"pairing_code":"WXYZ-7788"}}"#)).unwrap();
        let out = dir.join("report.txt");
        let o = Options { out: Some(out.clone()), without: vec!["log".into()], config: Some(config), bind: None };
        run(&o).unwrap();
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(text.contains("== Versions ==") && text.contains("== Settings ==") && !text.contains("== Log =="), "{text}");
        assert!(text.contains("fps: 42") && text.contains("pairing_code: [set]") && !text.contains("WXYZ"), "{text}");
        assert!(run(&o).is_err(), "the file is there");
        assert_eq!(std::fs::read_to_string(&out).unwrap(), text);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
