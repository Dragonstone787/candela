//! The kinds of datagram a `udp_binary` adapter reads. One `layout` (with
//! `length` and `magic`) describes one kind; `packets` describes several on the
//! same port, such as the F1 games' telemetry: a dozen kinds told apart by bytes
//! of a common header (the packet id), most holding the values of every car in
//! an array, the player's car at an index the header gives (`array`).
//!
//! A datagram is decoded by the first kind it matches. With `packets` the
//! document also says which kind it was (`"packet": "<name>"`), and each datagram
//! is a record of its own for the rules, as the lines of a log file are: a kind's
//! datagram leaves the values of other kinds alone. A value of the common header
//! (the player's car number) may be in several kinds, under one name, when it is
//! read the same way in each.

use crate::def::{self, Field, FieldType, Magic, SignalRule, check_keys, check_name, full_name, opt_int, opt_str};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

pub(crate) const PACKET_KEYS: &[&str] = &["name", "description", "magic", "length", "array", "layout"];
pub(crate) const MAP_KEYS: &[&str] = &["map", "magic", "array", "layout"];
pub(crate) const ARRAY_KEYS: &[&str] = &["start", "size", "count", "index"];
pub(crate) const INDEX_KEYS: &[&str] = &["offset", "type"];
/// Most kinds of datagram in `packets`.
const MAX_PACKETS: usize = 64;
/// Most pieces of shared memory in `maps`.
const MAX_MAPS: usize = 8;
/// Most bytes read of one of them, every time it is looked at.
const MAX_SPAN: usize = 1 << 20;
/// Most values in all `packets` (or `maps`) together, as in one `layout`.
const MAX_VALUES: usize = 512;
/// The key that names the kind of datagram in documents.
pub(crate) const PACKET_KEY: &str = "packet";

/// One kind of datagram.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Packet {
    /// `name`: documents get `"packet": name` (none for one `layout`).
    pub name: Option<String>,
    pub layout: Vec<Field>,
    /// Accepted lengths (empty: any).
    pub lengths: Vec<usize>,
    /// Bytes the datagram must hold, all of them.
    pub magic: Vec<Magic>,
    /// The layout's offsets count from the start of one element of an array.
    pub array: Option<Array>,
}

/// `array`: `count` elements of `size` bytes from `start`; the one read is the
/// element whose number is stored at `index`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Array {
    pub start: usize,
    pub size: usize,
    pub count: Option<u64>,
    pub index: usize,
    pub index_type: FieldType,
}

impl Packet {
    /// How many bytes hold every value of this kind, its magic bytes, and all of its
    /// array when that has a `count`.
    pub(crate) fn span(&self) -> usize {
        let fields = |base: usize| self.layout.iter().map(|f| base + f.offset + f.ty.size()).max().unwrap_or(0);
        let values = match &self.array {
            None => fields(0),
            Some(a) => (a.index + a.index_type.size()).max(a.start.saturating_add(a.size.saturating_mul(a.count.unwrap_or(1) as usize))),
        };
        self.magic.iter().map(|m| m.offset + m.bytes.len()).fold(values, usize::max)
    }

    /// Whether `data` is a datagram of this kind: its length and magic bytes.
    pub(crate) fn matches(&self, data: &[u8]) -> bool {
        (self.lengths.is_empty() || self.lengths.contains(&data.len())) && self.magic.iter().all(|m| m.matches(data))
    }

    /// The document of a datagram of this kind: each value that fits in it, times
    /// its scale (values beyond its end, and ones that aren't finite numbers, are
    /// left out). `None` when the array index points at no element (F1 sends 255
    /// while you only watch).
    pub(crate) fn decode(&self, data: &[u8]) -> Option<Map<String, Value>> {
        let base = match &self.array {
            None => 0,
            Some(a) => {
                let i = a.index_type.read(data, a.index)?;
                if i < 0.0 || i.fract() != 0.0 || a.count.is_some_and(|n| i >= n as f64) {
                    return None;
                }
                a.start.checked_add((i as usize).checked_mul(a.size)?)?
            }
        };
        let mut doc = Map::new();
        if let Some(name) = &self.name {
            doc.insert(PACKET_KEY.to_string(), Value::from(name.as_str()));
        }
        for f in &self.layout {
            if let Some(v) = f.read(data, base) {
                doc.insert(f.name.clone(), Value::from(v));
            }
        }
        Some(doc)
    }
}

/// Parses `packets`. Each entry's `layout`, `length` and `magic` are read as the
/// adapter's own would be (by `parse_one`), with their place in messages.
pub(crate) fn parse_packets(
    list: &Value,
    parse_one: impl Fn(&Map<String, Value>) -> Result<Packet, String>,
) -> Result<Vec<Packet>, String> {
    let items = match list {
        Value::Array(items) if !items.is_empty() && items.len() <= MAX_PACKETS => items,
        _ => return Err(format!("`packets` must list 1 to {MAX_PACKETS} kinds of datagram")),
    };
    let mut out: Vec<Packet> = Vec::with_capacity(items.len());
    // Each value's name, and how and where outside of arrays it is read.
    let mut names: HashMap<String, (Field, bool)> = HashMap::new();
    for (i, item) in items.iter().enumerate() {
        let ctx = format!("packets[{i}].");
        let o = item.as_object().ok_or_else(|| format!("`packets[{i}]` must be an object with `name`, `magic` and `layout`"))?;
        check_keys(o, PACKET_KEYS, &ctx)?;
        let name = opt_str(o, "name", &ctx)?.ok_or_else(|| format!("`{ctx}name` is missing: a name for this kind of datagram, such as \"car_telemetry\""))?;
        check_name(name).map_err(|e| format!("`{ctx}name`: {e}"))?;
        if out.iter().any(|p| p.name.as_deref() == Some(name)) {
            return Err(format!("`{ctx}name`: `{name}` is already the name of another packet"));
        }
        let mut packet = parse_one(o).map_err(|e| {
            ["layout", "length", "magic"]
                .iter()
                .fold(e, |e, key| e.replace(&format!("`{key}"), &format!("`{ctx}{key}")))
        })?;
        packet.name = Some(name.to_string());
        packet.array = parse_opt_array(o, &ctx)?;
        if packet.magic.is_empty() && packet.lengths.is_empty() {
            return Err(format!("`{ctx}`: give `magic` or `length`, so its datagrams can be told apart from the others"));
        }
        for (j, f) in packet.layout.iter().enumerate() {
            if f.name == PACKET_KEY {
                return Err(format!("`{ctx}layout[{j}].name`: `{PACKET_KEY}` names the kind of datagram; give the value another name"));
            }
            let read = (f.clone(), packet.array.is_some());
            match names.get(&f.name) {
                // The same header value in another kind.
                Some((g, false)) if (g, read.1) == (f, false) => {}
                Some(_) => {
                    return Err(format!(
                        "`{ctx}layout[{j}].name`: `{}` is already a value of another packet (a value may be in several only \
                         outside an `array`, at the same offset, with the same type, bit and scale)",
                        f.name
                    ));
                }
                None => {
                    names.insert(f.name.clone(), read);
                }
            }
            check_in_element(&packet, j, &ctx)?;
        }
        if names.len() > MAX_VALUES {
            return Err(format!("`packets`: at most {MAX_VALUES} values in all"));
        }
        out.push(packet);
    }
    Ok(out)
}

/// The `j`th value of a layout lies in the array's element, if there is an array.
fn check_in_element(packet: &Packet, j: usize, ctx: &str) -> Result<(), String> {
    let f = &packet.layout[j];
    match &packet.array {
        Some(a) if f.offset + f.ty.size() > a.size => Err(format!(
            "`{ctx}layout[{j}].offset`: the value ends after byte {} of the {}-byte array element (offsets count from the element's start)",
            f.offset + f.ty.size(),
            a.size
        )),
        _ => Ok(()),
    }
}

/// Parses `maps` of a `shared_memory` adapter: each with its name, and with `layout`,
/// `magic` and `array` as `packets` have them. The values of all of them go into one
/// document, so each has a name of its own.
pub(crate) fn parse_maps(
    list: &Value,
    parse_one: impl Fn(&Map<String, Value>) -> Result<Packet, String>,
) -> Result<Vec<(String, Packet)>, String> {
    let items = match list {
        Value::Array(items) if !items.is_empty() && items.len() <= MAX_MAPS => items,
        _ => return Err(format!("`maps` must list 1 to {MAX_MAPS} pieces of shared memory, each with `map` and `layout`")),
    };
    let mut out: Vec<(String, Packet)> = Vec::with_capacity(items.len());
    let mut names: HashSet<String> = HashSet::new();
    for (i, item) in items.iter().enumerate() {
        let ctx = format!("maps[{i}].");
        let o = item.as_object().ok_or_else(|| format!("`maps[{i}]` must be an object with `map` and `layout`"))?;
        check_keys(o, MAP_KEYS, &ctx)?;
        let name = opt_str(o, "map", &ctx)?.ok_or_else(|| format!("`{ctx}map` is missing: the name of the game's shared memory, such as \"$R3E\""))?;
        let name = def::check_map_name(name, &format!("{ctx}map"))?;
        let mut packet = parse_one(o).map_err(|e| ["layout", "magic"].iter().fold(e, |e, key| e.replace(&format!("`{key}"), &format!("`{ctx}{key}"))))?;
        packet.array = parse_opt_array(o, &ctx)?;
        if packet.array.as_ref().is_some_and(|a| a.count.is_none()) {
            return Err(format!("`{ctx}array.count` is missing: how many elements the game keeps"));
        }
        if packet.span() > MAX_SPAN {
            return Err(format!("`{ctx}array`: it ends after more than {MAX_SPAN} bytes, which are the most Candela reads"));
        }
        for (j, f) in packet.layout.iter().enumerate() {
            if !names.insert(f.name.clone()) {
                return Err(format!("`{ctx}layout[{j}].name`: `{}` is already a value of another of the `maps`", f.name));
            }
            check_in_element(&packet, j, &ctx)?;
        }
        if names.len() > MAX_VALUES {
            return Err(format!("`maps`: at most {MAX_VALUES} values in all"));
        }
        out.push((name, packet));
    }
    Ok(out)
}

fn parse_opt_array(o: &Map<String, Value>, ctx: &str) -> Result<Option<Array>, String> {
    match o.get("array") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(a)) => Ok(Some(parse_array(a, &format!("{ctx}array."))?)),
        Some(_) => Err(format!(
            "`{ctx}array` must be an object such as {{\"start\": 29, \"size\": 60, \"count\": 22, \"index\": {{\"offset\": 27, \"type\": \"u8\"}}}}"
        )),
    }
}

fn parse_array(a: &Map<String, Value>, ctx: &str) -> Result<Array, String> {
    check_keys(a, ARRAY_KEYS, ctx)?;
    let max = def::MAX_DATAGRAM as u64;
    let start = opt_int(a, "start", ctx, 0, max, "bytes")?.ok_or_else(|| format!("`{ctx}start` is missing: where the first element starts, in bytes"))?;
    let size = opt_int(a, "size", ctx, 1, max, "bytes")?.ok_or_else(|| format!("`{ctx}size` is missing: the size of one element, in bytes"))?;
    let count = opt_int(a, "count", ctx, 1, max, "elements")?;
    let index = match a.get("index") {
        Some(Value::Object(i)) => i,
        _ => return Err(format!("`{ctx}index` is missing: where the element's number is, such as {{\"offset\": 27, \"type\": \"u8\"}}")),
    };
    let ictx = format!("{ctx}index.");
    check_keys(index, INDEX_KEYS, &ictx)?;
    let ty_name = opt_str(index, "type", &ictx)?.unwrap_or("u8");
    let index_type = def::field_type(ty_name)
        .filter(|t| !t.is_float())
        .ok_or_else(|| format!("`{ictx}type`: use a whole-number type, such as u8 or u16le"))?;
    let offset = opt_int(index, "offset", &ictx, 0, max - index_type.size() as u64, "bytes")?
        .ok_or_else(|| format!("`{ictx}offset` is missing: where the element's number is, in bytes"))?;
    Ok(Array {
        start: start as usize,
        size: size as usize,
        count,
        index: offset as usize,
        index_type,
    })
}

/// The signals of the layouts: one per value, as `def::layout_signals` makes them
/// for one layout, then `signals` (which may not reuse their names).
/// `key` is where the list of them is (`packets`, `maps`).
pub(crate) fn signals(
    obj: &Map<String, Value>,
    key: &str,
    packets: &[&Packet],
    id: &str,
    signals: Vec<SignalRule>,
) -> Result<Vec<SignalRule>, String> {
    let Some(Value::Array(items)) = obj.get(key) else {
        return match packets {
            [one] => def::layout_signals(obj, &one.layout, id, signals),
            _ => Ok(signals),
        };
    };
    for (i, p) in packets.iter().enumerate() {
        for f in &p.layout {
            let full = full_name(id, &f.name);
            if let Some(j) = signals.iter().position(|s| s.name == full) {
                return Err(format!(
                    "`signals[{j}].name`: `{}` is already a value of `{key}[{i}]`; give the signal another name",
                    f.name
                ));
            }
        }
    }
    // Each packet's values in order (a header value once), then the adapter's
    // own signals.
    let mut out: Vec<SignalRule> = Vec::new();
    for (i, (p, item)) in packets.iter().zip(items).enumerate() {
        let o = item.as_object().ok_or_else(|| format!("`{key}` must list objects"))?;
        let ctx = format!("{key}[{i}].");
        let rules = def::layout_signals(o, &p.layout, id, Vec::new()).map_err(|e| e.replace("`layout", &format!("`{ctx}layout")))?;
        for rule in rules {
            if !out.iter().any(|r| r.name == rule.name) {
                out.push(rule);
            }
        }
    }
    out.extend(signals);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::def::{Transport, parse};
    use serde_json::json;

    /// An F1-like adapter: a header with a packet id at 6 and the player's car
    /// number at 27, cars of 60 bytes from 29.
    fn f1_like() -> Value {
        json!({ "id": "f", "type": "udp_binary", "bind": 20777, "packets": [
            { "name": "telemetry", "magic": [{ "offset": 0, "hex": "e907" }, { "offset": 6, "hex": "06" }],
              "array": { "start": 29, "size": 60, "count": 22, "index": { "offset": 27, "type": "u8" } },
              "layout": [ { "name": "speed", "offset": 0, "type": "u16le", "unit": "km/h", "range": [0, 360] },
                          { "name": "gear", "offset": 15, "type": "i8" } ] },
            { "name": "lights_out", "magic": [{ "offset": 0, "hex": "e907" }, { "offset": 6, "hex": "03" }, { "offset": 29, "hex": "4c474f54" }],
              "layout": [ { "name": "player_car", "offset": 27, "type": "u8" } ] }
        ] })
    }

    fn packets(def: &Value) -> Vec<Packet> {
        match parse(def, None).unwrap().transport {
            Transport::UdpBinary { packets, .. } => packets,
            _ => panic!("not udp_binary"),
        }
    }

    fn err(def: Value) -> String {
        parse(&def, None).unwrap_err()
    }

    /// A datagram of `len` bytes with the F1 25 header (format 2025, packet `id`,
    /// player car `car`).
    fn datagram(len: usize, id: u8, car: u8) -> Vec<u8> {
        let mut d = vec![0u8; len];
        d[0..2].copy_from_slice(&2025u16.to_le_bytes());
        d[6] = id;
        d[27] = car;
        d
    }

    #[test]
    fn the_players_element_is_read() {
        let p = packets(&f1_like());
        let mut d = datagram(1352, 6, 3);
        let at = 29 + 3 * 60;
        d[at..at + 2].copy_from_slice(&287u16.to_le_bytes());
        d[at + 15] = (-1i8) as u8;
        // Another car's values are elsewhere.
        d[29..31].copy_from_slice(&100u16.to_le_bytes());
        assert!(p[0].matches(&d) && !p[1].matches(&d));
        let doc = p[0].decode(&d).unwrap();
        assert_eq!(Value::Object(doc), json!({ "packet": "telemetry", "speed": 287.0, "gear": -1.0 }));
        // No player car (255), or one beyond `count`: nothing.
        assert!(p[0].decode(&datagram(1352, 6, 255)).is_none());
        assert!(p[0].decode(&datagram(1352, 6, 22)).is_none());
        // An element beyond the datagram's end has no values.
        let short = datagram(40, 6, 3);
        assert_eq!(Value::Object(p[0].decode(&short).unwrap()), json!({ "packet": "telemetry" }));
    }

    #[test]
    fn every_magic_must_match() {
        let p = packets(&f1_like());
        let mut d = datagram(45, 3, 0);
        assert!(!p[1].matches(&d), "no event code");
        d[29..33].copy_from_slice(b"LGOT");
        assert!(p[1].matches(&d));
        assert_eq!(Value::Object(p[1].decode(&d).unwrap()), json!({ "packet": "lights_out", "player_car": 0.0 }));
        d[0..2].copy_from_slice(&2024u16.to_le_bytes());
        assert!(!p[1].matches(&d), "another format");
    }

    #[test]
    fn each_value_is_a_signal_and_documents_are_records() {
        let mut def = f1_like();
        def["signals"] = json!([{ "name": "speed_ms", "path": "/speed", "scale": 0.2777 }]);
        let d = parse(&def, None).unwrap();
        let names: Vec<&str> = d.rules.signals.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["f.speed", "f.gear", "f.player_car", "f.speed_ms"]);
        assert_eq!(d.rules.signals[0].unit, "km/h");
        assert!(d.rules.records);
        // One layout: no names, and states rather than records, as before.
        let one = json!({ "id": "f", "type": "udp_binary", "bind": 5300, "length": [311, 331], "magic": [{ "offset": 0, "hex": "01" }],
                          "layout": [{ "name": "rpm", "offset": 16, "type": "f32le" }] });
        let d = parse(&one, None).unwrap();
        assert!(!d.rules.records);
        let Transport::UdpBinary { packets, .. } = d.transport else { panic!() };
        assert_eq!(packets.len(), 1);
        assert_eq!((packets[0].name.as_deref(), packets[0].lengths.clone(), packets[0].magic.len()), (None, vec![311, 331], 1));
    }

    #[test]
    fn a_header_value_may_be_in_several_packets() {
        let mut def = f1_like();
        def["packets"].as_array_mut().unwrap().push(json!({ "name": "fastest_lap", "magic": [{ "offset": 0, "hex": "e907" }, { "offset": 29, "hex": "4654" }],
            "layout": [{ "name": "player_car", "offset": 27, "type": "u8", "description": "Your car" }, { "name": "car", "offset": 33, "type": "u8" }] }));
        let d = parse(&def, None).unwrap();
        let names: Vec<&str> = d.rules.signals.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["f.speed", "f.gear", "f.player_car", "f.car"], "one signal per value");
    }

    #[test]
    fn packets_are_checked() {
        let with = |f: &dyn Fn(&mut Value)| {
            let mut d = f1_like();
            f(&mut d);
            err(d)
        };
        assert!(with(&|d| d["packets"] = json!([])).contains("`packets` must list 1 to 64"));
        assert!(with(&|d| d["layout"] = json!([{ "name": "x", "offset": 0, "type": "u8" }])).contains("not both"));
        assert!(with(&|d| d["packets"][1]["name"] = json!("telemetry")).contains("already the name of another packet"));
        assert!(with(&|d| { d["packets"][0].as_object_mut().unwrap().remove("name"); }).contains("`packets[0].name` is missing"));
        assert!(with(&|d| d["packets"][1]["layout"][0]["name"] = json!("speed")).contains("already a value of another packet"));
        // A header value read differently elsewhere.
        let other_header = json!({ "name": "fastest_lap", "magic": "e907", "layout": [{ "name": "player_car", "offset": 28, "type": "u8" }] });
        assert!(with(&|d| d["packets"].as_array_mut().unwrap().push(other_header.clone())).contains("same offset, with the same type"));
        assert!(with(&|d| d["packets"][1]["layout"][0]["name"] = json!("packet")).contains("names the kind of datagram"));
        assert!(with(&|d| d["packets"][0]["layout"][0]["offset"] = json!(59)).contains("of the 60-byte array element"));
        assert!(with(&|d| { d["packets"][0]["layout"][0].as_object_mut().unwrap().remove("type"); }).contains("`packets[0].layout[0].type` is missing"));
        assert!(with(&|d| d["packets"][0]["magic"] = json!([{ "offset": 0, "hex": "zz" }])).contains("`packets[0].magic[0].hex`"));
        assert!(with(&|d| { d["packets"][0].as_object_mut().unwrap().remove("magic"); }).contains("give `magic` or `length`"));
        assert!(with(&|d| d["packets"][0]["array"]["index"]["type"] = json!("f32le")).contains("whole-number type"));
        assert!(with(&|d| { d["packets"][0]["array"].as_object_mut().unwrap().remove("index"); }).contains("`packets[0].array.index` is missing"));
        assert!(with(&|d| d["packets"][0]["arrray"] = json!({})).contains("did you mean `packets[0].array`"));
        assert!(with(&|d| d["signals"] = json!([{ "name": "gear", "path": "/gear" }])).contains("already a value of `packets[0]`"));
    }
}
