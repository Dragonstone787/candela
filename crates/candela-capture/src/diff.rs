//! The change list: for each step, which bytes of which command changed, with
//! decimal and percent hints, e.g. `feature report E0, byte 3: 1E → 32 (30 → 50, as
//! in the label)`.
//!
//! - Commands are what went to the device: OUT data and SET_REPORT (feature and
//!   output reports, Candela's recorded writes too). Bytes count from the report
//!   id, as in hidapi's buffers (devices without numbered reports get hidapi's
//!   leading 0), so a byte offset here is the index a driver writes to.
//! - Commands are grouped by shape: device, endpoint or report id (or control
//!   request), and length. Within a group each command is compared with the most
//!   similar one sent before it (the most equal bytes, then the most recent): a
//!   command for the same fan or channel shares the bytes that say which, so it
//!   finds its own predecessor without knowing the protocol.
//! - Bytes that change in nearly every command of a group (counters, checksums,
//!   streamed colours) are set aside, so they don't drown out what the user did;
//!   the step says they did change.
//! - A step's change of a command is from what was last sent before the step to
//!   what was last sent in it, with how many values went by in between (a slider
//!   being dragged). Without steps (an imported file), the whole capture is one.

use crate::format::{Capture, Dir, Kind, Packet};
use crate::{hex, usb};
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};

/// Earlier distinct commands each one is compared with.
const WINDOW: usize = 32;
/// A byte is volatile when it changes in at least this share of comparisons...
const VOLATILE_SHARE: f64 = 0.9;
/// ...of at least this many.
const VOLATILE_MIN: usize = 8;
/// Changed runs named in a change's text.
const TEXT_RUNS: usize = 6;
/// Bytes of a new command shown in its text.
const TEXT_BYTES: usize = 16;

/// What one step changed.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StepChanges {
    /// Index of the step; `None` for the whole capture of one without steps.
    pub step: Option<u32>,
    pub label: String,
    /// Commands sent in the step.
    pub commands: usize,
    /// Commands that repeated what was sent before.
    pub unchanged: usize,
    pub changes: Vec<Change>,
    /// Bytes that change in nearly every command of a group active in this step.
    pub volatile: Vec<String>,
}

/// One command whose bytes changed (or that was sent for the first time).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Change {
    pub dev: u16,
    /// `"feature report E0"`, `"endpoint 1 OUT"`, `"vendor request B1"`.
    pub channel: String,
    pub len: usize,
    /// The bytes all its versions share from the start (the command's shape).
    pub prefix: String,
    /// Not sent before this step.
    pub new: bool,
    /// How many times it was sent in the step.
    pub count: usize,
    /// The last version before the step, and the last in it (hex).
    pub before: Option<String>,
    pub after: String,
    pub bytes: Vec<ByteChange>,
    pub text: String,
}

/// A run of changed bytes.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ByteChange {
    /// First and last byte (from the report id, as in hidapi's buffers).
    pub from: usize,
    pub to: usize,
    pub before: String,
    pub after: String,
    /// Different values these bytes had in the step (with the one before it).
    pub values: usize,
    /// `"30 → 50"`, `"1500 → 2000 (16-bit little-endian)"`.
    pub hint: Option<String>,
    /// The step label's number this value matches.
    pub label_match: Option<i64>,
}

/// What a command's bytes go through.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Channel {
    /// A HID report (type 2 output, 3 feature) with its id.
    Report(u8, u8),
    /// A write through Candela's recorder (an output report, id in byte 0).
    Output,
    /// Another control request: request type and request (the setup's value and
    /// index are the first four bytes).
    Control(u8, u8),
    /// Interrupt or bulk OUT data.
    Endpoint(u8),
}

impl Channel {
    fn name(self) -> String {
        match self {
            Channel::Report(2, id) => format!("output report {id:02X}"),
            Channel::Report(_, id) => format!("feature report {id:02X}"),
            Channel::Output => "output report".into(),
            Channel::Control(rt, req) => {
                let kind = ["standard", "class", "vendor", "reserved"][usize::from((rt >> 5) & 3)];
                format!("{kind} request {req:02X}")
            }
            Channel::Endpoint(ep) => format!("endpoint {} OUT", ep & 0x0F),
        }
    }

    /// The name of byte `i` of this channel's commands.
    fn byte_name(self, from: usize, to: usize) -> String {
        if let Channel::Control(..) = self {
            let field = |i: usize| match i {
                0 | 1 => "wValue",
                2 | 3 => "wIndex",
                _ => "data",
            };
            if to < 4 {
                return if from / 2 == to / 2 {
                    field(from).to_string()
                } else {
                    "wValue and wIndex".into()
                };
            }
            if from >= 4 {
                return span("data byte", "data bytes", from - 4, to - 4);
            }
            return format!("{} to data byte {}", field(from), to - 4);
        }
        span("byte", "bytes", from, to)
    }
}

fn span(one: &str, many: &str, from: usize, to: usize) -> String {
    if from == to {
        format!("{one} {from}")
    } else {
        format!("{many} {from}-{to}")
    }
}

/// A command: a packet of a group, as bytes to compare.
struct Cmd<'a> {
    packet: &'a Packet,
    bytes: Vec<u8>,
}

/// The channel and comparable bytes of a packet, if it is a command.
fn command(p: &Packet) -> Option<(Channel, Vec<u8>)> {
    if p.dir != Dir::Out || p.kind == Kind::Isochronous {
        return None;
    }
    let with_id = |id: u8, data: &[u8]| {
        let mut b = Vec::with_capacity(data.len() + 1);
        if id == 0 {
            b.push(0);
        }
        b.extend_from_slice(data);
        b
    };
    match (p.kind, p.setup) {
        (Kind::Control, Some(s)) => {
            let setup = usb::Setup::parse(&s);
            match setup.hid_report() {
                Some((kind, id)) => Some((Channel::Report(kind, id), with_id(id, &p.data))),
                None => {
                    let mut b = s[2..6].to_vec();
                    b.extend_from_slice(&p.data);
                    Some((Channel::Control(setup.request_type, setup.request), b))
                }
            }
        }
        (Kind::Control, None) => None,
        (Kind::Hid, Some(s)) => {
            // Recorded feature reports: hidapi buffers already.
            let (kind, id) = usb::Setup::parse(&s).hid_report()?;
            Some((Channel::Report(kind, id), p.data.clone()))
        }
        (Kind::Hid, None) => Some((Channel::Output, p.data.clone())),
        (_, _) => {
            let ep = p.ep.unwrap_or(0);
            let data = if p.report.is_some() && p.report_id.is_none_or(|id| id == 0) {
                with_id(0, &p.data)
            } else {
                p.data.clone()
            };
            Some((Channel::Endpoint(ep), data))
        }
    }
}

/// Equal bytes of two commands, outside the volatile ones.
fn score(a: &[u8], b: &[u8], volatile: &[bool]) -> usize {
    a.iter()
        .zip(b)
        .zip(volatile)
        .filter(|((x, y), v)| x == y && !**v)
        .count()
}

/// For each command of a group (in time order), the index of its reference: the
/// most similar earlier command among the last [`WINDOW`] distinct ones.
fn references(cmds: &[Cmd<'_>], volatile: &[bool]) -> Vec<Option<usize>> {
    let mut window: VecDeque<usize> = VecDeque::new();
    let mut out = Vec::with_capacity(cmds.len());
    for (i, c) in cmds.iter().enumerate() {
        let best = window
            .iter()
            .rev()
            .map(|&j| (score(&c.bytes, &cmds[j].bytes, volatile), j))
            // The highest score; among equals the most recent (iteration starts there).
            .fold(None, |best: Option<(usize, usize)>, (s, j)| match best {
                Some((bs, _)) if bs >= s => best,
                _ => Some((s, j)),
            })
            .map(|(_, j)| j);
        out.push(best);
        if let Some(pos) = window.iter().position(|&j| cmds[j].bytes == c.bytes) {
            window.remove(pos);
        }
        window.push_back(i);
        if window.len() > WINDOW {
            window.pop_front();
        }
    }
    out
}

/// Positions that change in nearly every comparison of a group, and whether each
/// of them counts up by one.
fn volatile_positions(
    cmds: &[Cmd<'_>],
    refs: &[Option<usize>],
    len: usize,
) -> (Vec<bool>, Vec<bool>) {
    let mut changed = vec![0usize; len];
    let mut up = vec![0usize; len];
    let mut pairs = 0;
    for (i, r) in refs.iter().enumerate() {
        let Some(r) = *r else { continue };
        pairs += 1;
        for k in 0..len {
            let (a, b) = (cmds[i].bytes[k], cmds[r].bytes[k]);
            if a != b {
                changed[k] += 1;
                if a == b.wrapping_add(1) {
                    up[k] += 1;
                }
            }
        }
    }
    if pairs < VOLATILE_MIN {
        return (vec![false; len], vec![false; len]);
    }
    let volatile: Vec<bool> = changed
        .iter()
        .map(|&c| c as f64 >= VOLATILE_SHARE * pairs as f64)
        .collect();
    let counts: Vec<bool> = (0..len)
        .map(|k| volatile[k] && up[k] as f64 >= 0.8 * changed[k] as f64)
        .collect();
    (volatile, counts)
}

/// The numbers in a step label (`"fan 1 → 50 %"` → `[1, 50]`).
fn label_numbers(label: &str) -> Vec<i64> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in label.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() {
            cur.push(c);
        } else if !cur.is_empty() {
            if let Ok(n) = cur.parse() {
                out.push(n);
            }
            cur.clear();
        }
    }
    out
}

/// Decimal readings of a run's bytes.
struct Hint {
    text: String,
    /// The value after, in every reading given.
    values: Vec<i64>,
    /// A single byte's value after as a percentage of 255.
    percent: Option<i64>,
}

fn hint(before: &[u8], after: &[u8]) -> Option<Hint> {
    match after.len() {
        1 => {
            let (a, b) = (i64::from(before[0]), i64::from(after[0]));
            let pct = |v: i64| (v * 100 + 127) / 255;
            let text = if a.max(b) > 100 {
                format!("{a} → {b}; {} % → {} % of 255", pct(a), pct(b))
            } else {
                format!("{a} → {b}")
            };
            Some(Hint {
                text,
                values: vec![b],
                percent: Some(pct(b)),
            })
        }
        2..=4 => {
            let le = |x: &[u8]| {
                x.iter()
                    .rev()
                    .fold(0i64, |v, &byte| (v << 8) | i64::from(byte))
            };
            let be = |x: &[u8]| x.iter().fold(0i64, |v, &byte| (v << 8) | i64::from(byte));
            let bits = after.len() * 8;
            let (la, lb, ba, bb) = (le(before), le(after), be(before), be(after));
            // The reading with the smaller numbers is the likelier one.
            let text = if la.max(lb) <= ba.max(bb) {
                format!("{la} → {lb} ({bits}-bit little-endian)")
            } else {
                format!("{ba} → {bb} ({bits}-bit big-endian)")
            };
            Some(Hint {
                text,
                values: vec![lb, bb],
                percent: None,
            })
        }
        _ => None,
    }
}

/// Runs of consecutive positions.
fn runs(positions: &[usize]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for &p in positions {
        match out.last_mut() {
            Some((_, to)) if *to + 1 == p => *to = p,
            _ => out.push((p, p)),
        }
    }
    out
}

fn short_hex(b: &[u8]) -> String {
    if b.len() > TEXT_BYTES {
        format!("{} …", hex::spaced(&b[..TEXT_BYTES]))
    } else {
        hex::spaced(b)
    }
}

/// A chain of versions of one command within a step.
struct Chain {
    /// The last version before the step.
    baseline: Option<usize>,
    members: Vec<usize>,
}

/// The change list of a capture.
pub fn summarize(c: &Capture) -> Vec<StepChanges> {
    // Group the commands by device, channel and length, in time order.
    let mut order: Vec<&Packet> = c.packets.iter().collect();
    order.sort_by_key(|p| p.t_us);
    let mut groups: BTreeMap<(u16, Channel, usize), Vec<Cmd<'_>>> = BTreeMap::new();
    for p in order {
        if let Some((channel, bytes)) = command(p) {
            groups
                .entry((p.dev, channel, bytes.len()))
                .or_default()
                .push(Cmd { packet: p, bytes });
        }
    }
    let whole = c.steps.is_empty();
    let mut steps: Vec<StepChanges> = if whole {
        vec![StepChanges {
            step: None,
            label: "Whole capture".into(),
            commands: 0,
            unchanged: 0,
            changes: Vec::new(),
            volatile: Vec::new(),
        }]
    } else {
        c.steps
            .iter()
            .enumerate()
            .map(|(i, s)| StepChanges {
                step: Some(i as u32),
                label: s.label.clone(),
                commands: 0,
                unchanged: 0,
                changes: Vec::new(),
                volatile: Vec::new(),
            })
            .collect()
    };
    let mut ordered: Vec<Vec<(i64, Change)>> = vec![Vec::new(); steps.len()];
    for ((dev, channel, len), cmds) in &groups {
        let (dev, channel, len) = (*dev, *channel, *len);
        let first = references(cmds, &vec![false; len]);
        let (volatile, counts) = volatile_positions(cmds, &first, len);
        let refs = if volatile.iter().any(|v| *v) {
            references(cmds, &volatile)
        } else {
            first
        };
        let step_of = |i: usize| {
            if whole {
                Some(0usize)
            } else {
                cmds[i].packet.step.map(|s| s as usize)
            }
        };
        // Chains of versions within each step.
        let mut chains: BTreeMap<usize, Vec<Chain>> = BTreeMap::new();
        let mut chain_of: Vec<Option<(usize, usize)>> = vec![None; cmds.len()];
        for i in 0..cmds.len() {
            let Some(s) = step_of(i).filter(|&s| s < steps.len()) else {
                continue;
            };
            let list = chains.entry(s).or_default();
            let joined = refs[i].and_then(|r| chain_of[r]).filter(|(rs, _)| *rs == s);
            match joined {
                Some((_, k)) => {
                    list[k].members.push(i);
                    chain_of[i] = Some((s, k));
                }
                None => {
                    list.push(Chain {
                        baseline: refs[i],
                        members: vec![i],
                    });
                    chain_of[i] = Some((s, list.len() - 1));
                }
            }
        }
        for (s, list) in chains {
            let label = steps[s].label.clone();
            let label_number = label_numbers(&label).last().copied();
            let percent = label.contains('%');
            let mut active = false;
            for chain in list {
                active = true;
                steps[s].commands += chain.members.len();
                let last = &cmds[*chain.members.last().unwrap_or(&0)].bytes;
                let base = chain.baseline.map(|b| &cmds[b].bytes);
                // Positions that differ from before the step, or moved within it.
                let mut moved = vec![false; len];
                if let Some(b) = base {
                    for (m, (x, y)) in moved.iter_mut().zip(b.iter().zip(last)) {
                        *m |= x != y;
                    }
                }
                for w in chain.members.windows(2) {
                    for (m, (x, y)) in moved
                        .iter_mut()
                        .zip(cmds[w[0]].bytes.iter().zip(&cmds[w[1]].bytes))
                    {
                        *m |= x != y;
                    }
                }
                let positions: Vec<usize> =
                    (0..len).filter(|&k| moved[k] && !volatile[k]).collect();
                if base.is_some() && positions.is_empty() {
                    steps[s].unchanged += chain.members.len();
                    continue;
                }
                // The shape: what every version shares from the start.
                let mut prefix = len;
                for &m in chain.members.iter().chain(chain.baseline.iter()) {
                    prefix = prefix.min(
                        cmds[m]
                            .bytes
                            .iter()
                            .zip(last)
                            .take_while(|(a, b)| a == b)
                            .count(),
                    );
                }
                // What the bytes are compared with: the version before the step, or
                // for a new command its first version.
                let shown = base.unwrap_or(&cmds[chain.members[0]].bytes);
                let mut bytes = Vec::new();
                for (from, to) in runs(&positions) {
                    let after = &last[from..=to];
                    let mut seen: Vec<&[u8]> = chain
                        .members
                        .iter()
                        .chain(chain.baseline.iter())
                        .map(|&m| &cmds[m].bytes[from..=to])
                        .collect();
                    seen.sort_unstable();
                    seen.dedup();
                    let h = hint(&shown[from..=to], after);
                    let label_match = h.as_ref().and_then(|h| {
                        label_number
                            .filter(|n| h.values.contains(n) || (percent && h.percent == Some(*n)))
                    });
                    bytes.push(ByteChange {
                        from,
                        to,
                        before: hex::spaced(&shown[from..=to]),
                        after: hex::spaced(after),
                        values: seen.len(),
                        hint: h.map(|h| h.text),
                        label_match,
                    });
                }
                let name = channel.name();
                let text = match base {
                    // A capture whose transfers came without their data.
                    None if bytes.is_empty() && last.is_empty() => {
                        format!("{name}: first sent, without its data")
                    }
                    None if bytes.is_empty() => format!("{name}: first sent, {}", short_hex(last)),
                    None => format!(
                        "{name}: first sent as {}, then {}",
                        short_hex(shown),
                        describe(channel, &bytes)
                    ),
                    Some(_) => format!("{name}, {}", describe(channel, &bytes)),
                };
                let first_t = cmds[chain.members[0]].packet.t_us;
                ordered[s].push((
                    first_t,
                    Change {
                        dev,
                        channel: name,
                        len,
                        prefix: hex::encode(&last[..prefix.min(8)]),
                        new: base.is_none(),
                        count: chain.members.len(),
                        before: base.map(|b| hex::encode(b)),
                        after: hex::encode(last),
                        bytes,
                        text,
                    },
                ));
            }
            if active && volatile.iter().any(|v| *v) {
                let pos: Vec<usize> = (0..len).filter(|&k| volatile[k]).collect();
                let parts: Vec<String> = runs(&pos)
                    .into_iter()
                    .map(|(f, t)| {
                        let counting = (f..=t).all(|k| counts[k]);
                        format!(
                            "{}{}",
                            channel.byte_name(f, t),
                            if counting { " (counting up)" } else { "" }
                        )
                    })
                    .collect();
                let verb = if pos.len() == 1 { "changes" } else { "change" };
                steps[s].volatile.push(format!(
                    "{}: {} {verb} in nearly every command",
                    channel.name(),
                    parts.join(", ")
                ));
            }
        }
    }
    for (s, mut list) in ordered.into_iter().enumerate() {
        list.sort_by_key(|(t, _)| *t);
        steps[s].changes = list.into_iter().map(|(_, c)| c).collect();
    }
    steps
}

/// `byte 3: 1E → 32 (30 → 50); bytes 7-8: …` for a change's runs.
fn describe(channel: Channel, bytes: &[ByteChange]) -> String {
    let mut parts: Vec<String> = bytes
        .iter()
        .take(TEXT_RUNS)
        .map(|b| {
            let what = channel.byte_name(b.from, b.to);
            let values = if b.values > 2 {
                format!(", {} values", b.values)
            } else {
                String::new()
            };
            let hint = match (&b.hint, b.label_match) {
                (Some(h), Some(_)) => format!(" ({h}, as in the label{values})"),
                (Some(h), None) => format!(" ({h}{values})"),
                (None, _) if b.values > 1 => format!(" ({} values)", b.values),
                (None, _) => String::new(),
            };
            if b.before == b.after {
                format!("{what}: {}{hint}", b.after)
            } else {
                format!("{what}: {} → {}{hint}", b.before, b.after)
            }
        })
        .collect();
    let more: usize = bytes
        .iter()
        .skip(TEXT_RUNS)
        .map(|b| b.to - b.from + 1)
        .sum();
    if more > 0 {
        parts.push(format!("and {more} more changed bytes"));
    }
    parts.join("; ")
}

/// The change list as text, one step per paragraph (for issue reports).
pub fn text(steps: &[StepChanges]) -> String {
    let mut out = String::new();
    for s in steps {
        let n = s.step.map_or_else(String::new, |i| format!("{}. ", i + 1));
        out.push_str(&format!("{n}{}\n", s.label));
        if s.changes.is_empty() {
            out.push_str(if s.commands == 0 {
                "   nothing was sent\n"
            } else {
                "   nothing changed\n"
            });
        }
        for c in &s.changes {
            out.push_str(&format!("   {}\n", c.text));
        }
        for v in &s.volatile {
            out.push_str(&format!("   ({v})\n"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{self, CaptureDevice, Report, Step};

    fn capture(steps: &[(&str, i64, i64)], packets: Vec<Packet>) -> Capture {
        let mut c = Capture::new("20261210-153012-0005".into(), 0, format::source::USBPCAP);
        c.devices.push(CaptureDevice {
            vid: 0x0cf2,
            pid: 0xa102,
            name: "UNI HUB".into(),
            ..Default::default()
        });
        c.steps = steps
            .iter()
            .map(|(l, s, e)| Step {
                label: (*l).into(),
                start_us: *s,
                end_us: *e,
            })
            .collect();
        c.packets = packets;
        crate::session::assign_steps(&mut c.packets, &c.steps);
        c
    }

    /// A SET_REPORT feature packet as a USB capture holds it.
    fn feature(t: i64, data: &[u8]) -> Packet {
        let len = (data.len() as u16).to_le_bytes();
        Packet {
            t_us: t,
            dev: 0,
            kind: Kind::Control,
            ep: Some(0),
            dir: Dir::Out,
            setup: Some([0x21, 0x09, data[0], 0x03, 0x01, 0x00, len[0], len[1]]),
            report: Some(Report::Feature),
            report_id: Some(data[0]),
            data: data.to_vec(),
            step: None,
            status: None,
            dry: false,
        }
    }

    fn interrupt(t: i64, data: &[u8]) -> Packet {
        Packet {
            kind: Kind::Interrupt,
            ep: Some(2),
            setup: None,
            report: None,
            report_id: None,
            ..feature(t, data)
        }
    }

    /// A fake fan-speed sequence: four fans (byte 1 says which), duty in byte 3.
    fn fans(t: i64, duties: [u8; 4]) -> Vec<Packet> {
        (0..4u8)
            .map(|g| {
                feature(
                    t + i64::from(g),
                    &[0xE0, 0x20 + g, 0x00, duties[usize::from(g)]],
                )
            })
            .collect()
    }

    #[test]
    fn a_fan_speed_step_names_its_byte() {
        let mut packets = fans(100, [30, 30, 30, 30]);
        packets.extend(fans(1_100, [50, 30, 30, 30]));
        packets.extend(fans(2_100, [50, 30, 30, 100]));
        let c = capture(
            &[
                ("fan 1 → 50 %", 1_000, 2_000),
                ("fan 4 → 100 %", 2_000, 3_000),
            ],
            packets,
        );
        let s = summarize(&c);
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].commands, s[0].unchanged), (4, 3));
        assert_eq!(s[0].changes.len(), 1);
        let ch = &s[0].changes[0];
        assert_eq!(ch.channel, "feature report E0");
        assert_eq!(ch.prefix, "e02000");
        assert!(!ch.new);
        assert_eq!(ch.bytes[0].from, 3);
        assert_eq!(
            (ch.bytes[0].before.as_str(), ch.bytes[0].after.as_str()),
            ("1E", "32")
        );
        assert_eq!(ch.bytes[0].hint.as_deref(), Some("30 → 50"));
        assert_eq!(ch.bytes[0].label_match, Some(50));
        assert_eq!(
            ch.text,
            "feature report E0, byte 3: 1E → 32 (30 → 50, as in the label)"
        );
        // The second step: fan 4 (E0 23), not fan 1.
        assert_eq!(s[1].changes.len(), 1);
        assert_eq!(s[1].changes[0].prefix, "e02300");
        assert_eq!(
            s[1].changes[0].text,
            "feature report E0, byte 3: 1E → 64 (30 → 100, as in the label)"
        );
        let t = text(&s);
        assert!(
            t.contains("1. fan 1 → 50 %\n   feature report E0, byte 3: 1E → 32"),
            "{t}"
        );
    }

    #[test]
    fn a_dragged_slider_counts_its_values() {
        let mut packets = vec![feature(100, &[0xE0, 0x20, 0x00, 30])];
        for (i, v) in [35u8, 40, 45, 50].into_iter().enumerate() {
            packets.push(feature(1_100 + i as i64 * 10, &[0xE0, 0x20, 0x00, v]));
        }
        let s = summarize(&capture(&[("fan 1 → 50 %", 1_000, 2_000)], packets));
        let ch = &s[0].changes[0];
        assert_eq!((ch.count, ch.bytes[0].values), (4, 5));
        assert!(
            ch.text.ends_with("(30 → 50, as in the label, 5 values)"),
            "{}",
            ch.text
        );
    }

    #[test]
    fn counters_are_set_aside() {
        // Byte 1 counts up in every packet; byte 4 is the setting.
        let mut packets = Vec::new();
        for i in 0..12u8 {
            let value = if i < 8 { 0x10 } else { 0x20 };
            let step_t = if i < 8 { 100 } else { 1_100 };
            packets.push(interrupt(
                step_t + i64::from(i),
                &[0xAA, i, 0x01, 0x00, value],
            ));
        }
        let s = summarize(&capture(&[("mode → 2", 1_000, 2_000)], packets));
        assert_eq!(s[0].changes.len(), 1);
        let ch = &s[0].changes[0];
        assert_eq!(ch.bytes.len(), 1, "{:?}", ch.bytes);
        assert_eq!(ch.bytes[0].from, 4);
        assert_eq!(ch.channel, "endpoint 2 OUT");
        assert_eq!(
            s[0].volatile,
            ["endpoint 2 OUT: byte 1 (counting up) changes in nearly every command"]
        );
    }

    #[test]
    fn new_commands_and_whole_captures() {
        let packets = vec![
            feature(10, &[0xE0, 0x10, 0x62]),
            feature(20, &[0xE0, 0x20, 0x00, 0x32]),
            feature(30, &[0xE0, 0x20, 0x00, 0x40]),
        ];
        let s = summarize(&capture(&[], packets));
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].step, s[0].label.as_str()), (None, "Whole capture"));
        let texts: Vec<&str> = s[0].changes.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "feature report E0: first sent, E0 10 62",
                "feature report E0: first sent as E0 20 00 32, then byte 3: 32 → 40 (50 → 64)"
            ]
        );
        assert!(s[0].changes.iter().all(|c| c.new));
        // Without its data (Windows' USB tracing logged the transfer only).
        let mut empty = feature(10, &[0xE0]);
        empty.data.clear();
        let s = summarize(&capture(&[], vec![empty]));
        assert_eq!(s[0].changes[0].text, "feature report E0: first sent, without its data");
    }

    #[test]
    fn hints_for_wider_values_and_unnumbered_reports() {
        // An unnumbered output report on an interrupt endpoint: hidapi's 0 comes first.
        let mut a = interrupt(100, &[0x24, 0x00, 0x05, 0xDC]);
        a.report = Some(Report::Output);
        a.report_id = Some(0);
        let mut b = interrupt(1_100, &[0x24, 0x00, 0x07, 0xD0]);
        b.report = Some(Report::Output);
        b.report_id = Some(0);
        let s = summarize(&capture(&[("pump → 2000 rpm", 1_000, 2_000)], vec![a, b]));
        let ch = &s[0].changes[0];
        assert_eq!(
            (ch.bytes[0].from, ch.bytes[0].to),
            (3, 4),
            "counted from hidapi's report id byte"
        );
        assert_eq!(
            ch.bytes[0].hint.as_deref(),
            Some("1500 → 2000 (16-bit big-endian)")
        );
        assert_eq!(ch.bytes[0].label_match, Some(2000));
        assert_eq!(
            hint(&[0x80], &[0xFF]).unwrap().text,
            "128 → 255; 50 % → 100 % of 255"
        );
        assert_eq!(
            hint(&[0xDC, 0x05], &[0xD0, 0x07]).unwrap().text,
            "1500 → 2000 (16-bit little-endian)"
        );
        assert!(hint(&[0; 5], &[1; 5]).is_none());
        assert_eq!(label_numbers("fan 1 → 50 %"), [1, 50]);
        assert!(label_numbers("colour → red").is_empty());
    }

    #[test]
    fn vendor_control_requests_name_their_fields() {
        let req = |t: i64, value: u16| Packet {
            setup: Some([0x40, 0xB1, value as u8, (value >> 8) as u8, 0, 0, 0, 0]),
            report: None,
            report_id: None,
            data: vec![],
            ..feature(t, &[0])
        };
        let s = summarize(&capture(
            &[("brightness → 80", 1_000, 2_000)],
            vec![req(100, 0x0040), req(1_100, 0x0050)],
        ));
        assert_eq!(
            s[0].changes[0].text,
            "vendor request B1, wValue: 40 → 50 (64 → 80, as in the label)"
        );
    }

    #[test]
    fn nothing_sent_and_nothing_changed() {
        let mut packets = fans(100, [30, 30, 30, 30]);
        packets.extend(fans(1_100, [30, 30, 30, 30]));
        let s = summarize(&capture(
            &[("same again", 1_000, 2_000), ("idle", 2_000, 3_000)],
            packets,
        ));
        assert!(s[0].changes.is_empty() && s[0].unchanged == 4);
        assert_eq!(s[1].commands, 0);
        let t = text(&s);
        assert!(
            t.contains("1. same again\n   nothing changed")
                && t.contains("2. idle\n   nothing was sent"),
            "{t}"
        );
    }
}
