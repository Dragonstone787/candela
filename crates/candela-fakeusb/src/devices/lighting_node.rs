//! The lighting side shared by the Corsair Lighting Node family, as Candela's
//! description `docs/protocols/corsair-lighting-node.md` and its driver
//! (`candela-drivers/src/corsair_lighting_node/protocol.rs`) describe it.
//!
//! Every output report is one command (byte 0); the controller answers each with
//! exactly one 16-byte input report whose byte 0 is a status (sections 3 to 5).

use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// Bytes in every reply.
pub const REPLY_LEN: usize = 16;
/// Most LEDs on one channel (8.3).
pub const MAX_LEDS: usize = 204;
/// Most LEDs in one direct packet (section 4).
const CHUNK: usize = 50;
/// The controller goes back to its stored lighting after about 20 s without a
/// commit (7.4).
pub const QUIET_SPELL: Duration = Duration::from_secs(20);

/// Status bytes (section 5).
pub const OK: u8 = 0x00;
pub const UNKNOWN: u8 = 0x01;
pub const BAD_ARGUMENT: u8 = 0x10;

/// Commands the description lists as forbidden for Candela (section 11), with what
/// they are. The fake answers them like the command it knows, but records them, so a
/// test can check that Candela never sends any.
pub const FORBIDDEN: &[(u8, &str)] = &[
    (0x04, "write device id"),
    (0x05, "start firmware update"),
    (0x07, "test flag"),
    (0x08, "information command 08"),
    (0x09, "information command 09"),
    (0x30, "read LED strip mask"),
    (0x35, "hardware effect"),
    (0x36, "LED external temperature"),
    (0x37, "reset effect groups"),
    (0x39, "channel brightness"),
    (0x3A, "LED count"),
    (0x3B, "port type"),
    (0x3C, "start LED detection"),
    (0x3D, "read LED detection"),
];

/// A reply: `status`, then `data`, zero-padded to 16 bytes.
pub fn reply(status: u8, data: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; REPLY_LEN];
    r[0] = status;
    r[1..=data.len()].copy_from_slice(data);
    r
}

/// Who drives a channel (command 38).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortState {
    /// The controller's own stored effect (01), also the state at power-up.
    Hardware,
    /// Colours the host streams (02).
    Software,
}

#[derive(Clone, Debug)]
pub struct Channel {
    pub state: PortState,
    /// Colours received since power-up (command 32), not yet necessarily shown.
    pub pending: Vec<[u8; 3]>,
    /// Colours on the LEDs since the last commit.
    pub shown: Vec<[u8; 3]>,
    /// Begin (34) received since the channel was last taken.
    pub begun: bool,
    pub begins: u64,
    /// The highest LED written plus one: how long the host thinks the chain is.
    pub leds_written: usize,
}

impl Channel {
    fn new() -> Self {
        Self {
            state: PortState::Hardware,
            pending: vec![[0; 3]; MAX_LEDS],
            shown: vec![[0; 3]; MAX_LEDS],
            begun: false,
            begins: 0,
            leds_written: 0,
        }
    }
}

/// Fixed answers of one model.
#[derive(Clone, Copy, Debug)]
pub struct Identity {
    /// Reply to `02`.
    pub firmware: [u8; 3],
    /// Reply to `06`.
    pub bootloader: [u8; 2],
    /// Reply to `03`.
    pub device_id: [u8; 4],
    pub channels: usize,
}

/// A forbidden or unknown command the fake saw.
#[derive(Clone, Debug)]
pub struct Odd {
    pub at: Instant,
    pub what: String,
    pub bytes: Vec<u8>,
}

/// The lighting state and the commands every member answers.
pub struct Lighting {
    pub id: Identity,
    pub channels: Vec<Channel>,
    pub commits: u64,
    pub commands: u64,
    pub last_commit: Option<Instant>,
    /// Forbidden commands received (section 11), most recent last.
    pub forbidden: Vec<Odd>,
    /// Unknown commands received (answered with status 01).
    pub unknown: Vec<Odd>,
    /// Commands by command byte.
    pub counts: [u64; 256],
}

/// Keeps at most this many forbidden or unknown commands.
const ODD_KEEP: usize = 32;

fn push_odd(list: &mut Vec<Odd>, odd: Odd) {
    if list.len() == ODD_KEEP {
        list.remove(0);
    }
    list.push(odd);
}

impl Lighting {
    pub fn new(id: Identity) -> Self {
        Self {
            id,
            channels: (0..id.channels).map(|_| Channel::new()).collect(),
            commits: 0,
            commands: 0,
            last_commit: None,
            forbidden: Vec::new(),
            unknown: Vec::new(),
            counts: [0; 256],
        }
    }

    /// Channels in software state go back to hardware after the quiet spell.
    fn time_out(&mut self, now: Instant) {
        let quiet = self
            .last_commit
            .is_none_or(|t| now.duration_since(t) >= QUIET_SPELL);
        if quiet {
            for c in &mut self.channels {
                if c.state == PortState::Software && self.last_commit.is_some() {
                    c.state = PortState::Hardware;
                    c.begun = false;
                }
            }
        }
    }

    /// The channel `byte` names, if it exists.
    fn channel(&mut self, byte: u8) -> Option<&mut Channel> {
        self.channels.get_mut(usize::from(byte))
    }

    /// Counts the command and handles it if it is one of the family's; `None` for
    /// a command the model must answer itself (fans, sensors) or refuse.
    pub fn handle(&mut self, cmd: &[u8], now: Instant) -> Option<Vec<u8>> {
        let byte = |i: usize| cmd.get(i).copied().unwrap_or(0);
        let op = byte(0);
        self.commands += 1;
        self.counts[usize::from(op)] += 1;
        self.time_out(now);
        Some(match op {
            0x01 => reply(OK, &[0x00]),
            0x02 => reply(OK, &self.id.firmware),
            0x03 => reply(OK, &self.id.device_id),
            0x06 => reply(OK, &self.id.bootloader),
            0x38 => {
                let state = match byte(2) {
                    0x01 => PortState::Hardware,
                    0x02 => PortState::Software,
                    _ => return Some(reply(UNKNOWN, &[])),
                };
                let Some(c) = self.channel(byte(1)) else {
                    return Some(reply(UNKNOWN, &[]));
                };
                if state != c.state {
                    c.begun = false;
                }
                c.state = state;
                reply(OK, &[])
            }
            0x34 => {
                let Some(c) = self.channel(byte(1)) else {
                    return Some(reply(UNKNOWN, &[]));
                };
                c.begun = true;
                c.begins += 1;
                reply(OK, &[])
            }
            0x32 => {
                let (start, count, plane) = (usize::from(byte(2)), usize::from(byte(3)), byte(4));
                let Some(c) = self.channel(byte(1)) else {
                    return Some(reply(UNKNOWN, &[]));
                };
                if plane > 2 || count == 0 || count > CHUNK || start + count > MAX_LEDS {
                    return Some(reply(UNKNOWN, &[]));
                }
                for i in 0..count {
                    c.pending[start + i][usize::from(plane)] = byte(5 + i);
                }
                c.leds_written = c.leds_written.max(start + count);
                reply(OK, &[])
            }
            0x33 => {
                for c in &mut self.channels {
                    if c.state == PortState::Software {
                        c.shown.clone_from(&c.pending);
                    }
                }
                self.commits += 1;
                self.last_commit = Some(now);
                reply(OK, &[])
            }
            _ => {
                if let Some((_, what)) = FORBIDDEN.iter().find(|(b, _)| *b == op) {
                    push_odd(
                        &mut self.forbidden,
                        Odd {
                            at: now,
                            what: what.to_string(),
                            bytes: trim(cmd),
                        },
                    );
                    return Some(reply(OK, &[]));
                }
                return None;
            }
        })
    }

    /// Records a command no part of the model knows and answers status 01.
    pub fn refuse(&mut self, cmd: &[u8], now: Instant) -> Vec<u8> {
        push_odd(
            &mut self.unknown,
            Odd {
                at: now,
                what: format!("command {:02x}", cmd.first().copied().unwrap_or(0)),
                bytes: trim(cmd),
            },
        );
        reply(UNKNOWN, &[])
    }

    /// Records a command the model answers but Candela must never send.
    pub fn forbid(&mut self, cmd: &[u8], what: &str, now: Instant) {
        push_odd(
            &mut self.forbidden,
            Odd {
                at: now,
                what: what.to_string(),
                bytes: trim(cmd),
            },
        );
    }

    pub fn state(&self, now: Instant) -> Value {
        let channels: Vec<Value> = self
            .channels
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let n = c.leds_written;
                json!({
                    "channel": i,
                    "mode": match c.state { PortState::Hardware => "hardware", PortState::Software => "software" },
                    "begun": c.begun,
                    "begins": c.begins,
                    "leds_written": n,
                    "shown": c.shown[..n].iter().map(|rgb| colour(*rgb)).collect::<Vec<_>>(),
                    "pending": c.pending[..n].iter().map(|rgb| colour(*rgb)).collect::<Vec<_>>(),
                })
            })
            .collect();
        let odd = |list: &[Odd]| -> Vec<Value> {
            list.iter()
                .map(|o| json!({"what": o.what, "hex": super::hex(&o.bytes), "seconds_ago": now.duration_since(o.at).as_secs_f64()}))
                .collect()
        };
        let counts: serde_json::Map<String, Value> = self
            .counts
            .iter()
            .enumerate()
            .filter(|(_, n)| **n > 0)
            .map(|(b, n)| (format!("{b:02x}"), json!(n)))
            .collect();
        json!({
            "channels": channels,
            "commits": self.commits,
            "commands": self.commands,
            "seconds_since_commit": self.last_commit.map(|t| now.duration_since(t).as_secs_f64()),
            "command_counts": counts,
            "forbidden": odd(&self.forbidden),
            "unknown": odd(&self.unknown),
        })
    }

    pub fn summary(&self, now: Instant) -> String {
        let mut s = String::new();
        for (i, c) in self.channels.iter().enumerate() {
            let n = c.leds_written;
            let first: Vec<String> = c.shown[..n.min(8)].iter().map(|rgb| colour(*rgb)).collect();
            s += &format!(
                "  channel {i}: {:?}, {n} LEDs written, shown: {}{}\n",
                c.state,
                first.join(" "),
                if n > 8 { " …" } else { "" }
            );
        }
        s += &format!(
            "  {} commands, {} commits, last commit {}\n",
            self.commands,
            self.commits,
            self.last_commit.map_or("never".into(), |t| format!(
                "{:.1} s ago",
                now.duration_since(t).as_secs_f64()
            ))
        );
        if !self.forbidden.is_empty() {
            let f: Vec<&str> = self.forbidden.iter().map(|o| o.what.as_str()).collect();
            s += &format!("  FORBIDDEN commands seen: {}\n", f.join(", "));
        }
        if !self.unknown.is_empty() {
            s += &format!("  unknown commands seen: {}\n", self.unknown.len());
        }
        s
    }
}

/// `#rrggbb`.
pub fn colour([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The command without its zero padding (at least the command byte).
fn trim(cmd: &[u8]) -> Vec<u8> {
    let end = cmd.iter().rposition(|&b| b != 0).map_or(1, |i| i + 1);
    cmd[..end.min(cmd.len())].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(bytes: &[u8]) -> Vec<u8> {
        let mut v = vec![0u8; 64];
        v[..bytes.len()].copy_from_slice(bytes);
        v
    }

    fn node() -> Lighting {
        Lighting::new(Identity {
            firmware: [0, 10, 4],
            bootloader: [3, 0],
            device_id: [1, 2, 3, 4],
            channels: 2,
        })
    }

    #[test]
    fn golden_g1_firmware() {
        let mut n = node();
        let r = n.handle(&cmd(&[0x02]), Instant::now()).unwrap();
        assert_eq!(r, reply(OK, &[0x00, 0x0A, 0x04]));
        assert_eq!(r.len(), 16);
    }

    /// G4 and G5: take channel 0, three red LEDs, commit; every answer is 16 zeros.
    #[test]
    fn golden_g4_g5_red_leds() {
        let mut n = node();
        let t = Instant::now();
        let zeros = vec![0u8; 16];
        assert_eq!(n.handle(&cmd(&[0x38, 0x00, 0x02]), t).unwrap(), zeros);
        assert_eq!(
            n.handle(&cmd(&[0x32, 0, 0, 3, 0, 0xFF, 0xFF, 0xFF]), t)
                .unwrap(),
            zeros
        );
        assert_eq!(n.handle(&cmd(&[0x32, 0, 0, 3, 1]), t).unwrap(), zeros);
        assert_eq!(n.handle(&cmd(&[0x32, 0, 0, 3, 2]), t).unwrap(), zeros);
        // Not shown before the commit.
        assert_eq!(n.channels[0].shown[0], [0, 0, 0]);
        assert_eq!(n.handle(&cmd(&[0x33, 0xFF]), t).unwrap(), zeros);
        assert_eq!(
            &n.channels[0].shown[..4],
            &[[255, 0, 0], [255, 0, 0], [255, 0, 0], [0, 0, 0]]
        );
        assert_eq!(n.channels[0].leds_written, 3);
        let s = n.state(t);
        assert_eq!(s["channels"][0]["shown"][2], "#ff0000");
        assert_eq!(s["channels"][0]["mode"], "software");
    }

    /// G6: the second block of a 96-LED channel lands at LEDs 50 to 95.
    #[test]
    fn golden_g6_second_block() {
        let mut n = node();
        let t = Instant::now();
        n.handle(&cmd(&[0x38, 0x01, 0x02]), t);
        let mut p = vec![0x32, 0x01, 0x32, 0x2E, 0x01];
        p.extend(std::iter::repeat_n(0x80, 46));
        n.handle(&cmd(&p), t);
        n.handle(&cmd(&[0x33, 0xFF]), t);
        assert_eq!(n.channels[1].shown[49], [0, 0, 0]);
        assert_eq!(n.channels[1].shown[50], [0, 0x80, 0]);
        assert_eq!(n.channels[1].shown[95], [0, 0x80, 0]);
        assert_eq!(n.channels[1].leds_written, 96);
    }

    /// A commit only shows channels in software state; G7 hands a channel back.
    #[test]
    fn hardware_channels_keep_their_effect() {
        let mut n = node();
        let t = Instant::now();
        n.handle(&cmd(&[0x32, 0, 0, 1, 0, 0x11]), t);
        n.handle(&cmd(&[0x33, 0xFF]), t);
        assert_eq!(
            n.channels[0].shown[0],
            [0, 0, 0],
            "channel 0 is in hardware state"
        );
        n.handle(&cmd(&[0x38, 0x01, 0x02]), t);
        n.handle(&cmd(&[0x34, 0x01]), t);
        assert!(n.channels[1].begun);
        n.handle(&cmd(&[0x38, 0x01, 0x01]), t);
        assert_eq!(n.channels[1].state, PortState::Hardware);
        assert!(!n.channels[1].begun);
    }

    #[test]
    fn bad_arguments_are_refused() {
        let mut n = node();
        let t = Instant::now();
        assert_eq!(
            n.handle(&cmd(&[0x38, 0x02, 0x02]), t).unwrap()[0],
            UNKNOWN,
            "no channel 2"
        );
        assert_eq!(n.handle(&cmd(&[0x38, 0x00, 0x05]), t).unwrap()[0], UNKNOWN);
        assert_eq!(
            n.handle(&cmd(&[0x32, 0, 200, 5, 0]), t).unwrap()[0],
            UNKNOWN,
            "past LED 204"
        );
        assert_eq!(
            n.handle(&cmd(&[0x32, 0, 0, 51, 0]), t).unwrap()[0],
            UNKNOWN,
            "more than 50"
        );
        assert_eq!(
            n.handle(&cmd(&[0x32, 0, 0, 1, 3]), t).unwrap()[0],
            UNKNOWN,
            "plane 3"
        );
        assert!(
            n.handle(&cmd(&[0x21, 0]), t).is_none(),
            "fans are the model's"
        );
    }

    #[test]
    fn forbidden_commands_are_recorded() {
        let mut n = node();
        let t = Instant::now();
        assert_eq!(n.handle(&cmd(&[0x35, 0x00, 0x00, 0x60]), t).unwrap()[0], OK);
        assert_eq!(n.handle(&cmd(&[0x37, 0x00]), t).unwrap()[0], OK);
        assert_eq!(n.forbidden.len(), 2);
        assert_eq!(n.forbidden[0].what, "hardware effect");
        assert_eq!(n.forbidden[0].bytes, [0x35, 0, 0, 0x60]);
        assert_eq!(n.state(t)["forbidden"][1]["hex"], "37");
        let r = n.refuse(&cmd(&[0x7E]), t);
        assert_eq!(r[0], UNKNOWN);
        assert_eq!(n.unknown.len(), 1);
    }

    #[test]
    fn quiet_spell_hands_channels_back() {
        let mut n = node();
        let t = Instant::now();
        n.handle(&cmd(&[0x38, 0x00, 0x02]), t);
        n.handle(&cmd(&[0x33, 0xFF]), t);
        n.handle(&cmd(&[0x02]), t + Duration::from_secs(19));
        assert_eq!(n.channels[0].state, PortState::Software);
        n.handle(&cmd(&[0x02]), t + Duration::from_secs(21));
        assert_eq!(n.channels[0].state, PortState::Hardware);
    }
}
