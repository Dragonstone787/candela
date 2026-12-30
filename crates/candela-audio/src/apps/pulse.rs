//! Linux: programs' sound through PulseAudio, or PipeWire's PulseAudio server,
//! with `pactl` (`-f json`, PulseAudio 16 or newer, which PipeWire systems
//! ship). Each call runs `pactl` once, waits for it at most [`TIMEOUT`] and
//! reads its answer; nothing keeps running.
//!
//! - Outputs are the sinks, inputs the sources that aren't another sink's
//!   monitor, both by their names (stable across restarts). Their hardware comes
//!   from their properties, or their card's (`device.vendor.id`,
//!   `device.product.id`, `sysfs.path`).
//! - Programs are the playback streams (sink inputs), by
//!   `application.process.binary` (`firefox`), else `application.name`.
//! - A program plays on another output when its streams are moved there
//!   (`move-sink-input`); the server keeps that choice for the program's next
//!   streams itself as long as its stream-restore does, and Candela moves new
//!   streams again either way.

use super::{AppAudio, AppSound, AppsSnapshot, combined};
use crate::devices::AudioDevice;
use crate::hardware::{Hardware, UsbId, hex_id, usb_device_path};
use crate::mixes::Volume;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The longest a `pactl` call may take.
pub const TIMEOUT: Duration = Duration::from_secs(3);
/// PulseAudio's full volume (100 %).
const NORM: f64 = 65536.0;

/// Runs `pactl` with `args`, returning what it printed.
fn pactl(args: &[&str]) -> Result<String, String> {
    let mut child = Command::new("pactl")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "pactl isn't installed (PulseAudio's or PipeWire's pulseaudio-utils)".to_string(),
            _ => format!("running pactl: {e}"),
        })?;
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < TIMEOUT => std::thread::sleep(Duration::from_millis(5)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("pactl {} didn't answer in {} s", args.join(" "), TIMEOUT.as_secs()));
            }
            Err(e) => return Err(format!("waiting for pactl: {e}")),
        }
    };
    let mut out = String::new();
    if let Some(mut o) = child.stdout.take() {
        let _ = o.read_to_string(&mut out);
    }
    if !status.success() {
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        let err = err.trim();
        return Err(format!("pactl {}: {}", args.join(" "), if err.is_empty() { "failed" } else { err }));
    }
    Ok(out)
}

/// `pactl -f json <args>`, read as JSON.
fn pactl_json(args: &[&str]) -> Result<Value, String> {
    let mut all = vec!["-f", "json"];
    all.extend_from_slice(args);
    let text = pactl(&all)?;
    serde_json::from_str(&text).map_err(|e| format!("pactl {}: unexpected answer ({e})", args.join(" ")))
}

/// A number that `pactl` writes as a number or as text.
fn number(v: Option<&Value>) -> Option<u64> {
    match v? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn text<'a>(props: &'a Value, key: &str) -> Option<&'a str> {
    props.get(key)?.as_str().map(str::trim).filter(|s| !s.is_empty())
}

/// The average of a `volume` object's channels, 0..1 and above (up to 1.5 in
/// PulseAudio's terms).
fn volume_of(v: &Value) -> f32 {
    let Some(map) = v.get("volume").and_then(Value::as_object) else {
        return 1.0;
    };
    let values: Vec<f64> = map.values().filter_map(|c| number(c.get("value"))).map(|n| n as f64).collect();
    if values.is_empty() {
        return 1.0;
    }
    (values.iter().sum::<f64>() / values.len() as f64 / NORM) as f32
}

/// The hardware in a sink's, source's or card's properties.
fn hardware_of(props: &Value) -> Hardware {
    let usb = match (text(props, "device.vendor.id").and_then(hex_id), text(props, "device.product.id").and_then(hex_id)) {
        (Some(vid), Some(pid)) if text(props, "device.bus").is_none_or(|b| b == "usb") => Some(UsbId { vid, pid }),
        _ => None,
    };
    Hardware {
        usb,
        usb_path: text(props, "sysfs.path").and_then(usb_device_path),
        bluetooth: text(props, "device.bus").is_some_and(|b| b == "bluetooth"),
    }
}

/// A sink or source as listed.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub index: u64,
    pub name: String,
    pub description: String,
    pub hardware: Hardware,
}

/// Cards' hardware by their ALSA card number.
pub fn parse_cards(json: &Value) -> BTreeMap<String, Hardware> {
    let mut out = BTreeMap::new();
    for c in json.as_array().into_iter().flatten() {
        let Some(props) = c.get("properties") else { continue };
        if let Some(card) = text(props, "alsa.card") {
            out.insert(card.to_string(), hardware_of(props));
        }
    }
    out
}

/// Sinks or sources; monitors of sinks left out. A node without hardware of its
/// own takes its card's.
pub fn parse_nodes(json: &Value, cards: &BTreeMap<String, Hardware>) -> Vec<Node> {
    let mut out = Vec::new();
    for n in json.as_array().into_iter().flatten() {
        let (Some(index), Some(name)) = (number(n.get("index")), n.get("name").and_then(Value::as_str)) else {
            continue;
        };
        let props = n.get("properties").cloned().unwrap_or(Value::Null);
        if text(&props, "device.class") == Some("monitor") || n.get("monitor_of_sink").is_some_and(|m| !m.is_null() && m != "n/a") {
            continue;
        }
        let mut hardware = hardware_of(&props);
        if hardware.is_empty()
            && let Some(card) = text(&props, "alsa.card").and_then(|c| cards.get(c))
        {
            hardware = card.clone();
        }
        let description = n.get("description").and_then(Value::as_str).filter(|d| !d.is_empty()).unwrap_or(name);
        out.push(Node {
            index,
            name: name.to_string(),
            description: description.to_string(),
            hardware,
        });
    }
    out
}

/// One playback stream.
#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    pub index: u64,
    /// The sink it plays on, by index.
    pub sink: u64,
    pub exe: String,
    pub name: String,
    pub playing: bool,
    pub volume: Volume,
}

/// The playback streams; those that name no program left out.
pub fn parse_streams(json: &Value) -> Vec<Stream> {
    let mut out = Vec::new();
    for s in json.as_array().into_iter().flatten() {
        let (Some(index), Some(sink)) = (number(s.get("index")), number(s.get("sink"))) else {
            continue;
        };
        let props = s.get("properties").cloned().unwrap_or(Value::Null);
        let name = text(&props, "application.name");
        let Some(exe) = text(&props, "application.process.binary").or(name) else {
            continue;
        };
        let exe = exe.to_lowercase();
        out.push(Stream {
            index,
            sink,
            name: name.map_or_else(|| super::app_name(&exe), str::to_string),
            exe,
            playing: !s.get("corked").and_then(Value::as_bool).unwrap_or(false),
            volume: Volume {
                level: volume_of(s),
                muted: s.get("mute").and_then(Value::as_bool).unwrap_or(false),
            },
        });
    }
    out
}

/// The programs from their streams, each output by its sink's name.
pub fn programs(streams: &[Stream], sinks: &[Node]) -> Vec<AppSound> {
    let mut by_exe: BTreeMap<&str, Vec<&Stream>> = BTreeMap::new();
    for s in streams {
        by_exe.entry(&s.exe).or_default().push(s);
    }
    by_exe
        .into_iter()
        .map(|(exe, list)| {
            let mut plays_on: Vec<String> = list
                .iter()
                .filter_map(|s| sinks.iter().find(|n| n.index == s.sink).map(|n| n.name.clone()))
                .collect();
            plays_on.sort();
            plays_on.dedup();
            let volumes: Vec<Volume> = list.iter().map(|s| s.volume).collect();
            let v = combined(&volumes);
            AppSound {
                exe: exe.to_string(),
                name: list[0].name.clone(),
                playing: list.iter().any(|s| s.playing),
                volume: v.level.min(1.0),
                muted: v.muted,
                chosen: (plays_on.len() == 1).then(|| plays_on[0].clone()),
                plays_on,
                handles: list.iter().map(|s| s.index as u32).collect(),
            }
        })
        .collect()
}

/// The devices from nodes, with the default marked.
fn devices(nodes: &[Node], default: Option<&str>) -> Vec<AudioDevice> {
    nodes
        .iter()
        .map(|n| AudioDevice {
            id: n.name.clone(),
            name: n.description.clone(),
            default: default == Some(n.name.as_str()),
            hardware: n.hardware.clone(),
        })
        .collect()
}

/// PulseAudio or PipeWire through `pactl`.
pub struct PulseApps;

impl PulseApps {
    pub fn new() -> PulseApps {
        PulseApps
    }

    fn streams_of(&self, exe: &str) -> Result<Vec<Stream>, String> {
        let streams: Vec<Stream> = parse_streams(&pactl_json(&["list", "sink-inputs"])?)
            .into_iter()
            .filter(|s| s.exe == exe)
            .collect();
        if streams.is_empty() {
            return Err(format!("{exe:?} plays nothing now"));
        }
        Ok(streams)
    }
}

impl Default for PulseApps {
    fn default() -> Self {
        Self::new()
    }
}

impl AppAudio for PulseApps {
    fn backend(&self) -> &'static str {
        "pulse"
    }

    fn snapshot(&mut self) -> Result<AppsSnapshot, String> {
        let info = pactl_json(&["info"])?;
        let cards = pactl_json(&["list", "cards"]).map(|c| parse_cards(&c)).unwrap_or_default();
        let sinks = parse_nodes(&pactl_json(&["list", "sinks"])?, &cards);
        let sources = parse_nodes(&pactl_json(&["list", "sources"])?, &cards);
        let streams = parse_streams(&pactl_json(&["list", "sink-inputs"])?);
        Ok(AppsSnapshot {
            outputs: devices(&sinks, info.get("default_sink_name").and_then(Value::as_str)),
            inputs: devices(&sources, info.get("default_source_name").and_then(Value::as_str)),
            apps: programs(&streams, &sinks),
        })
    }

    fn set_volume(&mut self, exe: &str, volume: Volume) -> Result<(), String> {
        let raw = ((f64::from(volume.level.clamp(0.0, 1.0)) * NORM).round() as u64).to_string();
        for s in self.streams_of(exe)? {
            let index = s.index.to_string();
            pactl(&["set-sink-input-volume", &index, &raw])?;
            pactl(&["set-sink-input-mute", &index, if volume.muted { "1" } else { "0" }])?;
        }
        Ok(())
    }

    fn set_output(&mut self, exe: &str, output: Option<&str>) -> Result<(), String> {
        let target = match output {
            Some(id) => id.to_string(),
            None => pactl_json(&["info"])?
                .get("default_sink_name")
                .and_then(Value::as_str)
                .ok_or("there is no default output")?
                .to_string(),
        };
        for s in self.streams_of(exe)? {
            pactl(&["move-sink-input", &s.index.to_string(), &target])?;
        }
        Ok(())
    }

    fn set_default_output(&mut self, id: &str) -> Result<(), String> {
        pactl(&["set-default-sink", id]).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sinks() -> Value {
        json!([
            { "index": 47, "state": "RUNNING", "name": "alsa_output.usb-SteelSeries_Arctis_Nova_7-00.analog-stereo",
              "description": "Arctis Nova 7 Analog Stereo", "mute": false,
              "properties": { "alsa.card": "2", "device.bus": "usb", "device.vendor.id": "0x1038", "device.product.id": "0x2202",
                              "sysfs.path": "/devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4:1.0/sound/card2" } },
            { "index": 48, "name": "alsa_output.pci-0000_00_1f.3.analog-stereo", "description": "Built-in Audio Analog Stereo",
              "properties": { "alsa.card": "0" } },
            { "index": "52", "name": "alsa_output.usb-Other-00.analog-stereo", "description": "",
              "properties": { "alsa.card": "3" } }
        ])
    }

    fn cards() -> Value {
        json!([
            { "index": 1, "name": "alsa_card.pci", "properties": { "alsa.card": "0", "device.bus": "pci",
              "device.vendor.id": "0x8086", "device.product.id": "0x7a50", "sysfs.path": "/devices/pci0000:00/0000:00:1f.3/sound/card0" } },
            { "index": 2, "name": "alsa_card.usb-Other", "properties": { "alsa.card": "3", "device.vendor.id": "0x046d",
              "device.product.id": "0x0aaf", "sysfs.path": "/devices/pci0000:00/0000:00:14.0/usb1/1-2/1-2:1.0/sound/card3" } }
        ])
    }

    #[test]
    fn outputs_and_their_hardware() {
        let cards = parse_cards(&cards());
        let nodes = parse_nodes(&sinks(), &cards);
        assert_eq!(nodes.len(), 3);
        let arctis = &nodes[0];
        assert_eq!(arctis.description, "Arctis Nova 7 Analog Stereo");
        assert_eq!(arctis.hardware.usb, Some(UsbId { vid: 0x1038, pid: 0x2202 }));
        assert_eq!(arctis.hardware.usb_path.as_deref(), Some("/devices/pci0000:00/0000:00:14.0/usb1/1-4"));
        assert_eq!(nodes[1].hardware.usb, None, "a PCI card's ids aren't USB ids");
        assert_eq!(nodes[1].hardware.usb_path, None);
        let other = &nodes[2];
        assert_eq!((other.index, other.description.as_str()), (52, "alsa_output.usb-Other-00.analog-stereo"), "text index, no description");
        assert_eq!(other.hardware.usb, Some(UsbId { vid: 0x046d, pid: 0x0aaf }), "from its card");
        let devs = devices(&nodes, Some("alsa_output.pci-0000_00_1f.3.analog-stereo"));
        assert_eq!(devs.iter().filter(|d| d.default).count(), 1);
        assert!(devs[1].default);
    }

    #[test]
    fn monitors_are_no_inputs() {
        let sources = json!([
            { "index": 60, "name": "alsa_output.pci.analog-stereo.monitor", "monitor_of_sink": "48", "properties": { "device.class": "monitor" } },
            { "index": 61, "name": "alsa_input.usb-Mic", "description": "USB Mic", "monitor_of_sink": "n/a", "properties": {} }
        ]);
        let nodes = parse_nodes(&sources, &BTreeMap::new());
        assert_eq!(nodes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["alsa_input.usb-Mic"]);
    }

    #[test]
    fn programs_from_their_streams() {
        let streams = json!([
            { "index": 90, "sink": 47, "corked": false, "mute": false,
              "volume": { "front-left": { "value": 32768 }, "front-right": { "value": 32768 } },
              "properties": { "application.name": "Firefox", "application.process.binary": "firefox" } },
            { "index": 91, "sink": 48, "corked": true, "mute": true, "volume": { "mono": { "value": "65536" } },
              "properties": { "application.name": "Firefox", "application.process.binary": "firefox" } },
            { "index": 92, "sink": 47, "corked": true, "mute": true, "volume": { "mono": { "value": 16384 } },
              "properties": { "application.name": "Discord", "application.process.binary": "Discord" } },
            { "index": 93, "sink": 47, "properties": {} }
        ]);
        let streams = parse_streams(&streams);
        assert_eq!(streams.len(), 3, "a stream naming no program is left out");
        assert!((streams[0].volume.level - 0.5).abs() < 1e-6);
        let apps = programs(&streams, &parse_nodes(&sinks(), &BTreeMap::new()));
        let discord = &apps[0];
        assert_eq!((discord.exe.as_str(), discord.name.as_str()), ("discord", "Discord"));
        assert!(!discord.playing && discord.muted);
        assert!((discord.volume - 0.25).abs() < 1e-6);
        assert_eq!(discord.chosen.as_deref(), Some("alsa_output.usb-SteelSeries_Arctis_Nova_7-00.analog-stereo"));
        let firefox = &apps[1];
        assert!(firefox.playing && !firefox.muted, "one stream plays, one isn't muted");
        assert_eq!(firefox.volume, 1.0);
        assert_eq!(firefox.plays_on.len(), 2);
        assert_eq!(firefox.chosen, None, "its streams are on two outputs");
        assert_eq!(firefox.handles, [90, 91]);
    }
}
