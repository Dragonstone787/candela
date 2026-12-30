//! `candela probe capture`: whether device capture's USB tracing works on this
//! PC ([`candela_capture::etw::diagnose`]). Read-only: it writes nothing and keeps
//! no transfer data.

pub const USAGE: &str = "\
candela probe capture: whether device capture works on this PC, without capturing.

Usage: candela probe capture [--json] [--seconds N]

Windows: starts Windows' own USB tracing for a few seconds (as a capture does),
then shows whether it started, which providers and keywords it enabled, how
many USB events of each kind arrived and how large they were, whether the
transfers came with their data (\"Transfer data: none received\" or for how
many), which of the events that carry data arrived and how Windows describes
them (field names and types), the USB devices the trace describes and where
each device Candela lists is in it. Use a USB device
while it runs (move the mouse) so there are transfers to count. Needs a command
prompt opened with \"Run as administrator\", like capturing does.

Read-only: transfers are only counted, their data is never kept or shown, and
no file is written. Other systems: says how they capture.

Options:
  --json         Machine-readable output (JSON)
  --seconds N    How long to count events, 1 to 30 (default 5)
  -h, --help     Show this help
";

/// `candela probe capture ARGS`: prints the report and returns the exit code.
pub fn command(args: &[String]) -> i32 {
    let mut json = false;
    let mut seconds = 5u64;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" => json = true,
            "--seconds" => match it.next().and_then(|v| v.parse::<u64>().ok()) {
                Some(n) if (1..=30).contains(&n) => seconds = n,
                _ => {
                    eprintln!("error: --seconds needs a number from 1 to 30\n\n{USAGE}");
                    return 2;
                }
            },
            "-h" | "--help" => {
                print!("{USAGE}");
                return 0;
            }
            other => {
                eprintln!("error: unknown option {other}\n\n{USAGE}");
                return 2;
            }
        }
    }
    if !json {
        eprintln!("Tracing USB for about {seconds} s: move the mouse meanwhile…");
    }
    let d = candela_capture::etw::diagnose::run(seconds);
    if json {
        match serde_json::to_string_pretty(&d) {
            Ok(text) => println!("{text}"),
            Err(e) => {
                eprintln!("error: {e}");
                return 1;
            }
        }
    } else {
        print!("{}", d.text());
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_checked_before_anything_runs() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(command(&args(&["--help"])), 0);
        assert_eq!(command(&args(&["--seconds", "0"])), 2);
        assert_eq!(command(&args(&["--seconds", "x"])), 2);
        assert_eq!(command(&args(&["--seconds"])), 2);
        assert_eq!(command(&args(&["--frobnicate"])), 2);
        assert!(USAGE.contains("Run as administrator") && USAGE.contains("never kept"));
        assert!(USAGE.contains("Transfer data: none received"));
    }
}
