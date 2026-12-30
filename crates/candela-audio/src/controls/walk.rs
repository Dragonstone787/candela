//! What the Windows walk (`topology.rs`) works out without COM, here so it is
//! tested everywhere: which path a part is on and what feeds it, whether a device
//! is on USB and its ids, the headset's name, and control ids.

use super::{Control, Feed, Flow, words};
use std::collections::{HashMap, HashSet};

/// What a connector is to its adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum End {
    /// The stream from the PC comes in (a software connector, sound flowing in).
    Stream,
    /// The recording goes to the PC (a software connector, sound flowing out).
    ToPc,
    /// A jack that sound comes in by: the mic.
    Input,
    /// A jack that sound goes out by: the headphones.
    Output,
    /// Anything else: a link to another filter of the driver, or unknown.
    Other,
}

/// What a connector is, from its type (`ConnectorType`: 1 and 2 physical, 3 a
/// software stream, 4 a fixed link inside the adapter, 0 unknown), which way sound
/// flows through it, and whether it is linked to another kernel-streaming filter.
pub(super) fn end_of(kind: i32, inflow: bool, bridged: bool) -> End {
    match (kind, inflow) {
        _ if bridged => End::Other,
        (1 | 2, true) => End::Input,
        (1 | 2, false) => End::Output,
        (3, true) => End::Stream,
        (3, false) => End::ToPc,
        _ => End::Other,
    }
}

/// An adapter's parts and links as the walk found them, by the parts' local ids.
#[derive(Debug, Default)]
pub(super) struct Graph {
    /// Each part's neighbours one link downstream.
    down: HashMap<u32, Vec<u32>>,
    /// And one link upstream.
    up: HashMap<u32, Vec<u32>>,
    /// The connectors.
    ends: HashMap<u32, End>,
}

impl Graph {
    /// Sound flows from part `from` to part `to`.
    pub(super) fn link(&mut self, from: u32, to: u32) {
        for (map, a, b) in [(&mut self.down, from, to), (&mut self.up, to, from)] {
            let next = map.entry(a).or_default();
            if !next.contains(&b) {
                next.push(b);
            }
        }
    }

    /// Part `part` is a connector.
    pub(super) fn end(&mut self, part: u32, end: End) {
        self.ends.insert(part, end);
    }

    /// The connectors reached from `part` along `toward`.
    fn reach(&self, part: u32, toward: &HashMap<u32, Vec<u32>>) -> HashSet<End> {
        let mut seen = HashSet::from([part]);
        let mut todo = vec![part];
        let mut found = HashSet::new();
        while let Some(p) = todo.pop() {
            if let Some(end) = self.ends.get(&p) {
                found.insert(*end);
            }
            for &n in toward.get(&p).map_or(&[][..], Vec::as_slice) {
                if seen.insert(n) {
                    todo.push(n);
                }
            }
        }
        found
    }

    /// Which path a part's controls act on, and what feeds it. On the way to the
    /// PC it is the mic's (also when the sidetone branches off after it), unless
    /// only the PC's own stream feeds it (sound recorded back); else, on the way
    /// to the headphones, it is on the playback path. `None` when it is on neither.
    pub(super) fn place(&self, part: u32) -> Option<(Flow, Feed)> {
        let from = self.reach(part, &self.up);
        let to = self.reach(part, &self.down);
        let input = from.contains(&End::Input);
        // Behind a link to another filter may be anything: such a part never
        // counts as fed by the mic alone.
        let stream = from.contains(&End::Stream);
        let other = from.contains(&End::Other);
        let feed = match (input, stream || other) {
            (true, true) => Feed::Both,
            (true, false) => Feed::Input,
            (false, _) if stream => Feed::Stream,
            (false, _) => Feed::Unknown,
        };
        if to.contains(&End::ToPc) {
            return (feed != Feed::Stream).then_some((Flow::Capture, feed));
        }
        to.contains(&End::Output).then_some((Flow::Playback, feed))
    }
}

/// Whether a device path or instance id is a USB device's (`\\?\USB#VID_…`,
/// `USB\VID_…`): not onboard sound (`HDAUDIO`), HDMI, Bluetooth (`BTHENUM`,
/// `BTHHFENUM`) or a virtual device (`ROOT`, `SWD`).
pub(super) fn on_usb(path: &str) -> bool {
    let p = path.strip_prefix(r"\\?\").unwrap_or(path);
    p.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("USB#") || s.eq_ignore_ascii_case("USB\\"))
}

/// A device path without the index Windows puts before an endpoint's
/// (`{1}.USB\VID_…` → `USB\VID_…`) and before its adapter's (`{2}.\\?\usb#vid_…`).
pub(super) fn without_index(path: &str) -> &str {
    let p = path.trim();
    match p.strip_prefix('{').and_then(|rest| rest.split_once("}.")) {
        Some((n, rest)) if n.bytes().all(|b| b.is_ascii_digit()) => rest,
        _ => p,
    }
}

/// The vendor and product ids in a USB device path (`VID_1B1C&PID_0A14`).
pub(super) fn usb_ids(path: &str) -> Option<(u16, u16)> {
    let upper = path.to_ascii_uppercase();
    let hex = |tag: &str| {
        let at = upper.find(tag)? + tag.len();
        u16::from_str_radix(upper.get(at..at + 4)?, 16).ok()
    };
    Some((hex("VID_")?, hex("PID_")?))
}

/// The serial number in a USB device's instance id (`USB\VID_1209&PID_0002\HS0001`):
/// its last part, unless that is an id Windows made up for a device without one
/// (`5&2b3c4d&0&2`, with `&` in it).
pub(super) fn serial_in(instance: &str) -> Option<String> {
    let (_, last) = instance.rsplit_once('\\')?;
    (!last.is_empty() && !last.contains('&')).then(|| last.to_string())
}

/// The device's part of an endpoint's name: "Corsair VOID Wireless Gaming Headset"
/// of "Headset Earphone (Corsair VOID Wireless Gaming Headset)"; the whole name
/// when it has no such part.
pub(super) fn device_part(name: &str) -> &str {
    let name = name.trim();
    let inner = name
        .strip_suffix(')')
        .and_then(|n| n.find('(').map(|at| n[at + 1..].trim()))
        .filter(|n| !n.is_empty());
    inner.unwrap_or(name)
}

/// Controls named for the sidetone go first (a stable sort by this), so they win
/// over a level that only mixes the mic in.
pub(super) fn unnamed(c: &Control) -> bool {
    let words = words(&c.name);
    let has = |w: &str| words.iter().any(|x| x == w);
    !(has("sidetone") || (has("side") && has("tone")))
}

/// Which control interface of a part a control is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Which {
    Volume,
    Mute,
    Agc,
}

/// A control's id: its endpoint's id, the part's local id, the interface.
pub(super) fn control_id(endpoint: &str, local: u32, which: Which) -> String {
    let letter = match which {
        Which::Volume => 'v',
        Which::Mute => 'm',
        Which::Agc => 'a',
    };
    format!("{endpoint}|{local}|{letter}")
}

/// The parts of a [`control_id`].
pub(super) fn parse_id(id: &str) -> Option<(&str, u32, Which)> {
    let mut parts = id.rsplitn(3, '|');
    let which = match parts.next()? {
        "v" => Which::Volume,
        "m" => Which::Mute,
        "a" => Which::Agc,
        _ => return None,
    };
    let local = parts.next()?.parse().ok()?;
    Some((parts.next()?, local, which))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::Reading;
    use crate::controls::testing::{control, db};

    /// A UAC 1 headset as one filter: the stream (1) through a volume (2) into a
    /// mix (3), a master volume (4) and mute (5) to the headphones (6); the mic
    /// (10) through its volume (11), then on to the PC (12, through a mute 13) and
    /// to the mix through the sidetone's volume (14) and mute (15).
    fn headset() -> Graph {
        let mut g = Graph::default();
        for (a, b) in [(1, 2), (2, 3), (3, 4), (4, 5), (5, 6), (10, 11), (11, 13), (13, 12), (11, 14), (14, 15), (15, 3)] {
            g.link(a, b);
        }
        g.end(1, End::Stream);
        g.end(6, End::Output);
        g.end(10, End::Input);
        g.end(12, End::ToPc);
        g
    }

    #[test]
    fn each_part_is_placed_by_what_feeds_it_and_where_it_goes() {
        let g = headset();
        assert_eq!(g.place(2), Some((Flow::Playback, Feed::Stream)));
        assert_eq!(g.place(4), Some((Flow::Playback, Feed::Both)));
        assert_eq!(g.place(5), Some((Flow::Playback, Feed::Both)));
        // The sidetone: only the mic feeds it, and it goes only to the headphones.
        assert_eq!(g.place(14), Some((Flow::Playback, Feed::Input)));
        assert_eq!(g.place(15), Some((Flow::Playback, Feed::Input)));
        // The mic's volume before the sidetone branches off is the mic's.
        assert_eq!(g.place(11), Some((Flow::Capture, Feed::Input)));
        assert_eq!(g.place(13), Some((Flow::Capture, Feed::Input)));
        // A part that leads nowhere known is on neither path.
        let mut lone = headset();
        lone.link(10, 20);
        assert_eq!(lone.place(20), None);
    }

    #[test]
    fn the_pc_recorded_back_and_other_filters_are_kept_apart() {
        let mut g = headset();
        // The stream recorded back (a mix to the PC fed only by the stream).
        g.link(2, 30);
        g.link(30, 12);
        assert_eq!(g.place(30), None);
        // Behind a link to another filter (40) may be the stream: never the mic alone.
        g.link(40, 15);
        g.end(40, End::Other);
        assert_eq!(g.place(15), Some((Flow::Playback, Feed::Both)));
        // A loop ends.
        g.link(5, 4);
        assert_eq!(g.place(4), Some((Flow::Playback, Feed::Both)));
    }

    #[test]
    fn connectors_are_told_apart_by_type_and_flow() {
        assert_eq!(end_of(2, true, false), End::Input);
        assert_eq!(end_of(1, true, false), End::Input);
        assert_eq!(end_of(2, false, false), End::Output);
        assert_eq!(end_of(3, true, false), End::Stream);
        assert_eq!(end_of(3, false, false), End::ToPc);
        assert_eq!(end_of(4, true, false), End::Other);
        assert_eq!(end_of(0, false, false), End::Other);
        assert_eq!(end_of(2, true, true), End::Other);
    }

    #[test]
    fn only_usb_devices_count() {
        assert!(on_usb(r"\\?\USB#VID_1B1C&PID_0A14&MI_00#7&2f2e1234&0&0000#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\global"));
        assert!(on_usb(r"\\?\usb#vid_046d&pid_0a87&mi_00#7&1&0&0000#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\global"));
        assert!(on_usb(r"USB\VID_1B1C&PID_0A14&MI_00\7&2F2E1234&0&0000"));
        for other in [
            r"\\?\HDAUDIO#FUNC_01&VEN_10EC&DEV_0897&SUBSYS_10438797&REV_1003#5&1&0&0001#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\eheadphonetopo",
            r"\\?\HDAUDIO#FUNC_01&VEN_10DE&DEV_009A#5&2&0&0001#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\hdmiout",
            r"\\?\BTHHFENUM#{0000111e-0000-1000-8000-00805f9b34fb}_VID&0002046d#8&1&0&0#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\btvoice",
            r"\\?\ROOT#MEDIA#0000#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\wave",
            "",
        ] {
            assert!(!on_usb(other), "{other}");
        }
    }

    #[test]
    fn an_endpoints_device_path_loses_its_index() {
        let path = r"{1}.USB\VID_1209&PID_0002&MI_00\7&2f2e1234&0&0000";
        assert_eq!(without_index(path), r"USB\VID_1209&PID_0002&MI_00\7&2f2e1234&0&0000");
        assert!(on_usb(without_index(path)));
        // The adapter an endpoint is plugged into, as Windows 11 names it.
        let adapter = r"{2}.\\?\usb#vid_1209&pid_0002&mi_00#3&102040d0&0&0000#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\global";
        assert!(on_usb(without_index(adapter)));
        assert!(without_index(adapter).starts_with(r"\\?\usb#"));
        assert!(!on_usb(without_index(r"{1}.BTHHFENUM\BthHFPAudio\8&2f2a9b1&0&97")));
        assert!(!on_usb(without_index(r"{1}.HDAUDIO\FUNC_01&VEN_10EC&DEV_0897\4&1")));
        assert_eq!(without_index(r"{x}.USB\VID_1"), r"{x}.USB\VID_1");
        assert_eq!(without_index(" USB\\VID "), "USB\\VID");
    }

    #[test]
    fn a_usb_devices_instance_id_names_its_serial_number_only_when_it_has_one() {
        assert_eq!(serial_in(r"USB\VID_1209&PID_0002\HS0001").as_deref(), Some("HS0001"));
        assert_eq!(serial_in(r"USB\VID_1209&PID_0002\5&2b3c4d&0&2"), None);
        assert_eq!(serial_in(r"USB\VID_1209&PID_0002\"), None);
        assert_eq!(serial_in("HS0001"), None);
    }

    #[test]
    fn ids_and_names_come_from_paths_and_endpoints() {
        assert_eq!(usb_ids(r"\\?\USB#VID_1B1C&PID_0A14&MI_00#7&2f2e1234&0&0000#{x}\global"), Some((0x1b1c, 0x0a14)));
        assert_eq!(usb_ids(r"\\?\usb#vid_046d&pid_0a87#serial#{x}"), Some((0x046d, 0x0a87)));
        assert_eq!(usb_ids(r"\\?\USB#VID_1B1C#x"), None);
        assert_eq!(usb_ids(r"\\?\USB#VID_XYZW&PID_0A14#x"), None);
        assert_eq!(device_part("Headset Earphone (Corsair VOID Wireless Gaming Headset)"), "Corsair VOID Wireless Gaming Headset");
        assert_eq!(device_part("Speakers (2- Arctis 7 Game)"), "2- Arctis 7 Game");
        assert_eq!(device_part("USB Headset"), "USB Headset");
        assert_eq!(device_part("Odd ()"), "Odd ()");
    }

    #[test]
    fn controls_named_for_the_sidetone_go_first() {
        let level = db(-30.0, 0.0, 1.0);
        let at = Reading::Level(-10.0);
        let mut controls = [
            control("mix", Flow::Playback, "Volume", level, at),
            control("named", Flow::Playback, "Side Tone", level, at),
            control("mic", Flow::Capture, "Microphone", level, at),
            control("sidetone", Flow::Playback, "Sidetone Volume", level, at),
        ];
        controls.sort_by_key(unnamed);
        let ids: Vec<&str> = controls.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["named", "sidetone", "mix", "mic"]);
    }

    #[test]
    fn control_ids_come_apart_again() {
        let endpoint = "{0.0.0.00000000}.{b3f8fa53-0004-438e-9003-51a46e139bfc}";
        let id = control_id(endpoint, 0x0001_0003, Which::Mute);
        assert_eq!(parse_id(&id), Some((endpoint, 0x0001_0003, Which::Mute)));
        assert_eq!(parse_id(&control_id("a|b", 7, Which::Agc)), Some(("a|b", 7, Which::Agc)));
        assert_eq!(parse_id(&control_id("e", 2, Which::Volume)), Some(("e", 2, Which::Volume)));
        assert_eq!(parse_id("x|1|q"), None);
        assert_eq!(parse_id("x|one|v"), None);
        assert_eq!(parse_id("v"), None);
    }
}
