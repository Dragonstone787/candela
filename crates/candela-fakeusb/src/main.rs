//! `candela-fakeusb`: fake USB HID devices served over USB/IP, so a Windows (or
//! Linux) test machine can attach them as if they were plugged in and Candela's
//! real drivers can be tested against them. A development tool, never shipped.
//! See `docs/develop/fake-usb-devices.md`.

mod devices;
mod http;
mod server;
mod usb;
mod usbip;

use server::{Log, Server, Slot};
use std::net::TcpListener;
use std::sync::Arc;

const USAGE: &str = "\
candela-fakeusb: fake USB devices over USB/IP (development tool)

usage:
  candela-fakeusb list
  candela-fakeusb serve --device <name> [--device <name> ...]
                        [--bind 0.0.0.0:3240] [--http 127.0.0.1:7841|off]
                        [--log packets.jsonl] [--verbose]

serve: devices get bus ids 1-1, 1-2, ... in the order given. The state is at
  http://<--http>/ (readable), /state (JSON) and /state/<busid or name>.
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("list") => {
            for k in devices::KINDS {
                println!(
                    "{:<20} {:04x}:{:04x}  {}",
                    k.id, k.spec.vid, k.spec.pid, k.description
                );
            }
            Ok(())
        }
        Some("serve") => serve(&args[1..]),
        _ => {
            eprint!("{USAGE}");
            std::process::exit(2);
        }
    };
    if let Err(e) = result {
        eprintln!("candela-fakeusb: {e}");
        std::process::exit(1);
    }
}

fn serve(args: &[String]) -> Result<(), String> {
    let mut names = Vec::new();
    let mut bind = "0.0.0.0:3240".to_string();
    let mut http = Some("127.0.0.1:7841".to_string());
    let mut log = None;
    let mut verbose = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--device" | "-d" => names.push(value()?),
            "--bind" => bind = value()?,
            "--http" => http = Some(value()?).filter(|v| v != "off"),
            "--log" => log = Some(value()?),
            "--verbose" | "-v" => verbose = true,
            other => return Err(format!("unknown argument {other}\n\n{USAGE}")),
        }
    }
    if names.is_empty() {
        return Err(format!("no --device given\n\n{USAGE}"));
    }
    let mut slots = Vec::new();
    for (n, name) in names.iter().enumerate() {
        let kind = devices::kind(name).ok_or(format!(
            "unknown device {name} (see `candela-fakeusb list`)"
        ))?;
        let index = names[..n].iter().filter(|m| *m == name).count();
        slots.push(Arc::new(Slot::new(kind, n, index)));
    }
    let file = match &log {
        Some(path) => Some(
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .map_err(|e| format!("{path}: {e}"))?,
        ),
        None => None,
    };
    let server = Arc::new(Server {
        slots,
        log: Log::new(file, verbose),
    });
    let listener = TcpListener::bind(&bind).map_err(|e| format!("USB/IP on {bind}: {e}"))?;
    if let Some(addr) = http {
        let l = TcpListener::bind(&addr).map_err(|e| format!("HTTP on {addr}: {e}"))?;
        eprintln!("state on http://{addr}/");
        let s = Arc::clone(&server);
        std::thread::spawn(move || http::run(s, l));
    }
    eprintln!("USB/IP on {bind}:");
    for s in &server.slots {
        eprintln!(
            "  {} {} ({:04x}:{:04x})",
            s.busid, s.kind.id, s.kind.spec.vid, s.kind.spec.pid
        );
    }
    server.run(listener).map_err(|e| e.to_string())
}
