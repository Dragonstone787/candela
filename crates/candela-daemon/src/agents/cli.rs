//! `candela agent waiting|working|done|off [--name NAME]`: what the hooks of a coding
//! agent run (see [`super`]).
//!
//! It runs at every step of the agent, so it is small and quick, and never in the
//! agent's way: it prints nothing (some agents read what a hook prints), ends within two
//! seconds whatever happens, and its exit code is always 0 (Claude Code takes a 2 for
//! "don't do this"). Without a running Candela, or with the module off, nothing happens.
//! Only somebody who types it wrong in a terminal is told so.
//!
//! An agent hands its hooks a JSON object on standard input. Only the session's id is
//! kept of it, to tell two runs of the same agent apart, and a sub-agent's id
//! (`agent_id`), to tell it from the main agent of its session; the rest (the prompt,
//! the command it wants to run) is skipped while reading and goes nowhere.

use serde::Deserializer;
use serde::de::{IgnoredAny, MapAccess, Visitor};
use std::io::{BufReader, IsTerminal, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const USAGE: &str = "\
Usage: candela agent waiting|working|done|off [--name NAME]

Tells the running Candela what a coding agent does, for its lights: meant for the
hooks of Claude Code, Codex and others (Modules, Coding agents, shows the lines to
paste). Prints nothing and always ends with exit code 0, also when Candela doesn't
run. Of the JSON a hook gets on standard input it reads the session's and a
sub-agent's id only.
";

/// How long to wait for the hook's input, and for the service to take the report.
const INPUT_WAIT: Duration = Duration::from_millis(300);
const SEND_WAIT: Duration = Duration::from_millis(500);

/// `candela agent …`, with what follows `agent`.
pub fn command(args: &[String]) {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{USAGE}");
        return;
    }
    let Some((state, name)) = parse(args) else {
        if std::io::stderr().is_terminal() {
            eprint!("{USAGE}");
        }
        return;
    };
    let until = Instant::now() + INPUT_WAIT;
    let input = input();
    let ids = input.as_ref().and_then(|i| i.recv_timeout(INPUT_WAIT).ok()).unwrap_or_default();
    if let Some(addr) = crate::instance::local_data().and_then(|local| crate::instance::running(&local)) {
        let body = serde_json::json!({ "state": state, "name": name, "session": ids.session, "agent": ids.agent }).to_string();
        let _ = send(addr, &crate::local_token::auth_line(), &body);
    }
    // The agent may still be writing the rest: ending now would break its pipe.
    if let Some(input) = input {
        let _ = input.recv_timeout(until.saturating_duration_since(Instant::now()));
    }
}

/// The state and the name. What else an agent adds (Codex' `notify` adds a JSON
/// argument) is passed over.
fn parse(args: &[String]) -> Option<(&str, &str)> {
    let (mut state, mut name) = (None, "");
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        match arg {
            "--name" => name = args.next().unwrap_or_default(),
            "waiting" | "working" | "done" | "off" if state.is_none() => state = Some(arg),
            _ => name = arg.strip_prefix("--name=").unwrap_or(name),
        }
    }
    Some((state?, name))
}

/// The ids a hook's input holds: its session's, and a sub-agent's (empty for the main agent).
#[derive(Debug, Default, PartialEq)]
struct Ids {
    session: String,
    agent: String,
}

/// Reads the hook's input in a thread of its own, so an agent that never closes it can't
/// hold this up: gives the ids as soon as they are there, and hangs up at the end.
/// Nothing in a terminal, which has no input to give.
fn input() -> Option<Receiver<Ids>> {
    if std::io::stdin().is_terminal() {
        return None;
    }
    let (found, id) = channel();
    std::thread::spawn(move || read_session(std::io::stdin().lock(), found));
    Some(id)
}

/// Reads one JSON object, to its end but not further, and passes on its `session_id`
/// and `agent_id`: as soon as both are there (or the object ends, or is cut off), since
/// on Windows the rest can be cut off (`candelaw` is done before this is, and the agent
/// then stops writing).
fn read_session(input: impl Read, found: Sender<Ids>) {
    let mut ids = Ids::default();
    let _ = serde_json::Deserializer::from_reader(BufReader::new(input)).deserialize_map(Hook { ids: &mut ids, sent: &found, done: false });
    // Cut off or ended without both: what there is.
    if !ids.session.is_empty() {
        let _ = found.send(ids);
    }
}

struct Hook<'a> {
    ids: &'a mut Ids,
    sent: &'a Sender<Ids>,
    done: bool,
}

impl<'de> Visitor<'de> for Hook<'_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a hook's input")
    }

    fn visit_map<A: MapAccess<'de>>(mut self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "session_id" => self.ids.session = map.next_value()?,
                "agent_id" => self.ids.agent = map.next_value()?,
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
            if !self.done && !self.ids.session.is_empty() && !self.ids.agent.is_empty() {
                self.done = true;
                let _ = self.sent.send(std::mem::take(self.ids));
            }
        }
        Ok(())
    }
}

/// `POST /api/agents` at the service that has just proved to be this account's own.
fn send(addr: SocketAddr, auth: &str, body: &str) -> std::io::Result<()> {
    let mut stream = TcpStream::connect_timeout(&addr, SEND_WAIT)?;
    stream.set_read_timeout(Some(SEND_WAIT))?;
    stream.set_write_timeout(Some(SEND_WAIT))?;
    let host = match addr {
        SocketAddr::V6(a) => format!("[{}]:{}", a.ip(), a.port()),
        a => a.to_string(),
    };
    let request = format!(
        "POST /api/agents HTTP/1.0\r\nHost: {host}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes())?;
    // The answer says that it was taken; what it says doesn't matter here.
    stream.read(&mut [0; 64]).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split(' ').map(str::to_string).collect()
    }

    #[test]
    fn the_command_line() {
        for (line, expected) in [
            ("waiting", Some(("waiting", ""))),
            ("working --name Claude", Some(("working", "Claude"))),
            ("--name=Codex done", Some(("done", "Codex"))),
            // The first state counts, and what an agent adds is passed over.
            (r#"done --name Codex {"type":"agent-turn-complete"} off"#, Some(("done", "Codex"))),
            ("off --name", Some(("off", ""))),
            ("--name waiting", None),
            ("wait", None),
            ("", None),
        ] {
            assert_eq!(parse(&args(line)), expected, "{line}");
        }
    }

    #[test]
    fn only_the_session_and_a_sub_agent_are_read_of_a_hooks_input() {
        let read = |input: &str| {
            let (found, id) = channel();
            read_session(input.as_bytes(), found);
            id.try_iter().map(|i| (i.session, i.agent)).collect::<Vec<(String, String)>>()
        };
        let main = |s: &str| vec![(s.to_string(), String::new())];
        let input = r#"{"session_id":"abc-1","cwd":"/x","tool_input":{"session_id":"no","agent_id":"no"},"n":[1,2]} and more"#;
        assert_eq!(read(input), main("abc-1"));
        assert_eq!(read(r#"{"cwd":"/x","session_id":"abc-1"}"#), main("abc-1"));
        // Cut off after it.
        assert_eq!(read(r#"{"session_id":"abc-1","tool_response":"half of a lo"#), main("abc-1"));
        // A sub-agent's: both, once, as soon as they are there.
        let sub = vec![("abc-1".to_string(), "sub-7".to_string())];
        assert_eq!(read(r#"{"agent_id":"sub-7","session_id":"abc-1","tool_response":"half of a lo"#), sub);
        assert_eq!(read(r#"{"session_id":"abc-1","agent_type":"Explore","agent_id":"sub-7"}"#), sub);
        for none in ["", "hello", r#"{"hook_event_name":"Stop"}"#, r#"{"session_id":"a"#, r#"{"session_id":5}"#, "[]", r#"{"agent_id":"sub-7"}"#] {
            assert!(read(none).is_empty(), "{none}");
        }
    }

    /// The report a service gets; one that never answers holds nothing up.
    #[test]
    fn the_report_is_sent_and_a_silent_service_is_left_alone() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let started = std::time::Instant::now();
        let sender = std::thread::spawn(move || send(addr, "Authorization: Bearer t\r\n", r#"{"state":"done"}"#));
        let (mut stream, _) = listener.accept().unwrap();
        let mut got = vec![0; 4096];
        let n = stream.read(&mut got).unwrap();
        let got = String::from_utf8_lossy(&got[..n]).into_owned();
        assert!(got.starts_with("POST /api/agents HTTP/1.0\r\n"), "{got}");
        assert!(got.contains("Authorization: Bearer t\r\n") && got.contains("Content-Length: 16\r\n"), "{got}");
        assert!(got.ends_with("\r\n\r\n{\"state\":\"done\"}"), "{got}");
        assert!(sender.join().unwrap().is_err(), "no answer");
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
