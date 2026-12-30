//! The other programs' fans and sensors matched to Candela's (description 5.2
//! to 5.4). Every match is a suggestion the page shows: `sure` is false when
//! the description's rule is only a guess or more than one thing fits, and
//! then the user picks (a sensor must be picked before a curve is saved);
//! without a suggestion the user always picks. Pure: what Candela has on this
//! PC comes in as [`Here`].

use super::plan::Ref;
use serde::Serialize;

/// The other program a file is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    FanControl,
    CoolerControl,
    LmFancontrol,
    SpeedFan,
}

/// A Candela fan channel.
#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub device: String,
    pub device_name: String,
    pub channel: String,
    pub name: String,
}

/// A Candela signal a curve can follow.
#[derive(Clone, Debug, PartialEq)]
pub struct Signal {
    pub id: String,
    pub name: String,
}

/// An hwmon as `/sys/class/hwmon` has it now (Linux): `hwmon3`, its device's
/// path without `/sys/` (`devices/platform/nct6775.656`), its `name`.
#[derive(Clone, Debug, PartialEq)]
pub struct Hwmon {
    pub dir: String,
    pub devpath: String,
    pub name: String,
}

/// What Candela has on this PC.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Here {
    pub channels: Vec<Channel>,
    pub signals: Vec<Signal>,
    pub hwmons: Vec<Hwmon>,
}

impl Here {
    fn has(&self, id: &str) -> bool {
        self.signals.iter().any(|s| s.id == id)
    }

    fn signal_name(&self, id: &str) -> Option<String> {
        self.signals.iter().find(|s| s.id == id).map(|s| s.name.clone())
    }

    fn channel(&self, device: &str, channel: &str) -> Option<&Channel> {
        self.channels.iter().find(|c| c.device == device && c.channel == channel)
    }

    /// The devices (in Candela's order, each once) that `keep` keeps.
    fn devices(&self, keep: impl Fn(&Channel) -> bool) -> Vec<&Channel> {
        let mut out: Vec<&Channel> = Vec::new();
        for c in self.channels.iter().filter(|c| keep(c)) {
            if !out.iter().any(|o| o.device == c.device) {
                out.push(c);
            }
        }
        out
    }
}

/// A Candela channel suggested for an output.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ChannelMatch {
    pub device: Option<String>,
    pub channel: Option<String>,
    /// "Header 2 (Motherboard fans (NCT6799D))".
    pub name: Option<String>,
    pub sure: bool,
    pub why: Option<String>,
}

/// A Candela signal suggested for a sensor.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SignalMatch {
    pub signal: Option<String>,
    pub signal_name: Option<String>,
    pub sure: bool,
    pub why: Option<String>,
}

/// Letters and digits in lower case: chip names compare without their
/// spelling (`nct6687dr`, "NCT6687D-R").
fn norm(s: &str) -> String {
    s.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

fn pick(why: impl Into<String>) -> ChannelMatch {
    ChannelMatch { why: Some(why.into()), ..ChannelMatch::default() }
}

fn found(here: &Here, device: &str, channel: &str, sure: bool, why: Option<String>) -> ChannelMatch {
    match here.channel(device, channel) {
        Some(c) => ChannelMatch {
            device: Some(c.device.clone()),
            channel: Some(c.channel.clone()),
            name: Some(format!("{} ({})", c.name, c.device_name)),
            sure,
            why,
        },
        None => pick(format!("Candela has no channel {channel} on that device: pick one")),
    }
}

/// The NVIDIA cards Candela drives fans of, in its order.
fn nvidia(here: &Here) -> Vec<&Channel> {
    here.devices(|c| c.device.starts_with("nvml:") || (c.device.starts_with("demo:gpu") && c.device_name.contains("NVIDIA")))
}

fn index(s: &str) -> Option<usize> {
    s.parse().ok()
}

/// A fan output of the other program.
pub fn channel(program: Program, r: &Ref, here: &Here) -> ChannelMatch {
    match program {
        Program::FanControl => fan_control_channel(&r.id, here),
        Program::CoolerControl => cooler_control_channel(r, here),
        Program::LmFancontrol => fancontrol_channel(r, here),
        Program::SpeedFan => pick("SpeedFan names fans by chip and port address: pick the channel"),
    }
}

/// A sensor of the other program.
pub fn signal(program: Program, r: &Ref, here: &Here) -> SignalMatch {
    let mut m = match program {
        _ if r.note.is_some() => SignalMatch { why: r.note.clone(), ..SignalMatch::default() },
        Program::FanControl => fan_control_signal(r, here),
        Program::CoolerControl => cooler_control_signal(r, here),
        Program::LmFancontrol => fancontrol_signal(r, here),
        Program::SpeedFan => SignalMatch { why: Some("pick the sensor".into()), ..SignalMatch::default() },
    };
    if let Some(s) = &m.signal {
        m.signal_name = here.signal_name(s).or_else(|| Some(s.clone()));
    }
    m
}

/// 5.2.
fn fan_control_channel(id: &str, here: &Here) -> ChannelMatch {
    let parts: Vec<&str> = id.split('/').collect();
    match parts.as_slice() {
        ["", "lpc", chip, "control", n] => {
            let Some(n) = index(n) else {
                return pick("pick the channel");
            };
            let boards = here.devices(|c| c.device.starts_with("superio:") && norm(&c.device_name).contains(&norm(chip)));
            match boards.as_slice() {
                [one] => found(here, &one.device, &format!("header{}", n + 1), true, Some(format!("FanControl’s control {n} taken as header {} (Candela counts from 1; not yet confirmed on a real board)", n + 1))),
                [] => pick(format!("Candela drives no motherboard fans of the chip {chip}: pick the channel")),
                _ => pick(format!("several boards with the chip {chip}: pick the channel")),
            }
        }
        [wrapper, card, "control", k] if *wrapper == "NVApiWrapper" => {
            let cards = nvidia(here);
            let Some(k) = index(k) else {
                return pick("pick the channel");
            };
            let i = card.split('-').next().and_then(index);
            let named = card.contains('-');
            let target = match (i, named, cards.len()) {
                (_, _, 0) => return pick("Candela drives no NVIDIA card’s fans here"),
                (Some(i), true, _) => cards.get(i).copied(),
                // The other form names the card by a number of unknown meaning.
                (_, false, 1) => cards.first().copied(),
                _ => None,
            };
            match target {
                Some(c) => found(here, &c.device, &format!("fan{}", k + 1), cards.len() == 1, (cards.len() > 1).then(|| "several NVIDIA cards: check it is this one".into())),
                None => pick("several NVIDIA cards and the file doesn’t say which: pick the channel"),
            }
        }
        ["", "gpu-nvidia", i, "control", k] => {
            let cards = nvidia(here);
            match (index(i).and_then(|i| cards.get(i)), index(k)) {
                (Some(c), Some(k)) if k >= 1 => found(here, &c.device, &format!("fan{k}"), false, Some("LHM numbers a card’s fans from 1: check it".into())),
                _ => pick("pick the channel"),
            }
        }
        [adlx, name, _, "control"] if *adlx == "ADLX" => {
            let cards = here.devices(|c| norm(&c.device_name) == norm(name) && (c.device.starts_with("adlx:") || c.device.starts_with("demo:gpu")));
            match cards.as_slice() {
                [one] => {
                    let chans: Vec<&Channel> = here.channels.iter().filter(|c| c.device == one.device).collect();
                    found(here, &one.device, &chans[0].channel, chans.len() == 1, (chans.len() > 1).then(|| "the card has several fan channels: check it".into()))
                }
                [] => pick(format!("Candela doesn’t drive the fans of {name} here")),
                _ => pick(format!("several cards called {name}: pick the channel")),
            }
        }
        _ => pick("a fan Candela can’t match by itself (a plugin or another driver): pick the channel"),
    }
}

/// 5.3.
fn fan_control_signal(r: &Ref, here: &Here) -> SignalMatch {
    let id = r.id.as_str();
    let sure = |s: &str| SignalMatch { signal: Some(s.into()), sure: true, ..SignalMatch::default() };
    let check = |s: &str, why: &str| SignalMatch { signal: Some(s.into()), sure: false, why: Some(why.into()), ..SignalMatch::default() };
    let none = |why: &str| SignalMatch { why: Some(why.into()), ..SignalMatch::default() };
    let lhm = format!("sensor:lhm{id}");
    let cpu = |why_missing: &str| if here.has("cpu.temp") { sure("cpu.temp") } else { check("cpu.temp", why_missing) };
    if id == "/amdcpu/0/temperature/2" {
        return cpu("Candela reads no CPU temperature now: check");
    }
    if id.starts_with("/intelcpu/0/temperature/") {
        return match r.name.as_deref() {
            Some("CPU Package") => cpu("Candela reads no CPU temperature now: check"),
            Some(name @ ("Core Max" | "Core Average")) => {
                let hit = here.signals.iter().find(|s| s.id.starts_with("sensor:lhm/intelcpu/") && s.name.ends_with(name));
                match hit {
                    Some(s) => check(&s.id.clone(), "LHM numbers Intel’s sensors differently between versions: check it"),
                    None => check("cpu.temp", &format!("FanControl follows the CPU’s {name}; Candela suggests its CPU temperature: check")),
                }
            }
            _ => check("cpu.temp", "FanControl’s number for this Intel sensor depends on the CPU: check it is the CPU temperature"),
        };
    }
    let gpu_core = (id.starts_with("NVApiWrapper/") && id.ends_with("/sensor/0"))
        || (id.starts_with("/gpu-nvidia/") && id.ends_with("/temperature/0"))
        || (id.starts_with("ADLX/") && id.ends_with("/temp/GPU"));
    if gpu_core {
        return if here.has("gpu.temp") { sure("gpu.temp") } else { check("gpu.temp", "Candela reads no GPU temperature now: check") };
    }
    if id.starts_with("ADLX/") && id.ends_with("/temp/Hotspot") {
        return if here.has("gpu.hotspot") { sure("gpu.hotspot") } else { check("gpu.hotspot", "Candela reads no GPU hot spot now: check") };
    }
    let parts: Vec<&str> = id.split('/').collect();
    if let ["", "lpc", chip, "temperature", n] = parts.as_slice() {
        let s = format!("sensor:lhm/lpc/{chip}/0/temperature/{n}");
        return if here.has(&s) { sure(&s) } else { none("pick the board’s temperature (Candela’s own Super I/O reading)") };
    }
    if id.starts_with('/') {
        return if here.has(&lhm) { sure(&lhm) } else { none("Candela has no such reading now: pick the sensor") };
    }
    none("a plugin’s sensor: pick Candela’s")
}

/// `fan2` → 2.
fn number_after(s: &str, prefix: &str) -> Option<u32> {
    s.strip_prefix(prefix).and_then(|n| n.parse().ok())
}

/// 5.4, CoolerControl: by the device's name and the channel's.
fn cooler_control_channel(r: &Ref, here: &Here) -> ChannelMatch {
    let dev = r.device.clone().unwrap_or_default();
    let ch = r.name.clone().unwrap_or_default();
    let devices = here.devices(|c| {
        let (a, b) = (norm(&c.device_name), norm(&dev));
        !b.is_empty() && (a == b || (c.device.starts_with("superio:") && a.contains(&b)))
    });
    let Some(first) = devices.first() else {
        return pick(format!("no Candela device called {dev}: pick the channel"));
    };
    let several = devices.len() > 1;
    let channel = match number_after(&ch, "fan") {
        Some(n) if first.device.starts_with("superio:") => format!("header{n}"),
        _ => here
            .channels
            .iter()
            .find(|c| c.device == first.device && (c.channel.eq_ignore_ascii_case(&ch) || c.name.eq_ignore_ascii_case(&ch)))
            .map_or(ch.clone(), |c| c.channel.clone()),
    };
    found(here, &first.device, &channel, !several, several.then(|| format!("several devices called {dev}: check it is this one")))
}

fn cooler_control_signal(r: &Ref, here: &Here) -> SignalMatch {
    let dev = r.device.clone().unwrap_or_default();
    let temp = r.name.clone().unwrap_or_default();
    let sure = |s: &str| SignalMatch { signal: Some(s.into()), sure: here.has(s), why: (!here.has(s)).then(|| "Candela doesn’t read it now: check".into()), ..SignalMatch::default() };
    match temp.as_str() {
        "GPU Temp" => return sure("gpu.temp"),
        "GPU Temp Hotspot" => return sure("gpu.hotspot"),
        _ => {}
    }
    if dev == "Custom Sensors" {
        return SignalMatch { why: Some("one of CoolerControl’s own custom sensors, which Candela doesn’t read: pick a sensor".into()), ..SignalMatch::default() };
    }
    if let Some(m) = number_after(&temp, "temp") {
        let hits: Vec<&Signal> = here
            .signals
            .iter()
            .filter(|s| s.id.starts_with(&format!("sensor:hwmon/{dev}-")) && s.id.ends_with(&format!("/temp{m}")))
            .collect();
        return match hits.as_slice() {
            [one] => SignalMatch { signal: Some(one.id.clone()), sure: true, ..SignalMatch::default() },
            [first, ..] => SignalMatch { signal: Some(first.id.clone()), why: Some(format!("several chips called {dev}: check it is this one")), ..SignalMatch::default() },
            [] => SignalMatch { why: Some(format!("Candela has no {temp} of {dev} now: pick the sensor")), ..SignalMatch::default() },
        };
    }
    if temp == "liquid" {
        let hit = here.signals.iter().find(|s| norm(&s.name).contains(&norm(&dev)) && s.name.to_lowercase().contains("coolant"));
        if let Some(s) = hit {
            return SignalMatch { signal: Some(s.id.clone()), why: Some("the cooler’s liquid temperature: check".into()), ..SignalMatch::default() };
        }
        if here.has("aio.coolant_temp") {
            return SignalMatch { signal: Some("aio.coolant_temp".into()), why: Some("the cooler’s liquid temperature: check it is this cooler".into()), ..SignalMatch::default() };
        }
    }
    SignalMatch { why: Some("pick the sensor".into()), ..SignalMatch::default() }
}

/// hwmon's bus key for a device path, as Candela's hwmon readings name it
/// (`isa-0290` for `…/nct6775.656`, `pci-00c3` for `…/0000:00:18.3`).
fn bus_key(devpath: &str) -> Option<String> {
    let last = devpath.rsplit('/').next()?;
    if devpath.starts_with("devices/platform/") {
        let n: u32 = last.rsplit_once('.')?.1.parse().ok()?;
        return Some(format!("isa-{n:04x}"));
    }
    let mut parts = last.split(':');
    let domain = u32::from_str_radix(parts.next()?, 16).ok()?;
    let bus = u32::from_str_radix(parts.next()?, 16).ok()?;
    let (dev, func) = parts.next()?.split_once('.')?;
    if last.len() != 12 {
        return None;
    }
    let (dev, func) = (u32::from_str_radix(dev, 16).ok()?, u32::from_str_radix(func, 16).ok()?);
    Some(format!("pci-{:04x}", (domain << 16) | (bus << 8) | (dev << 3) | func))
}

/// Whether the file's hwmon still is that device (5.4).
fn hwmon_matches(r: &Ref, here: &Here) -> bool {
    let (Some(path), Some(name)) = (&r.path, &r.device) else {
        return false;
    };
    here.hwmons.iter().any(|h| h.devpath == *path && h.name == *name)
}

/// 5.4, fancontrol: the hwmon at `DEVPATH` named `DEVNAME`; `pwm<m>` is
/// header `m` of Candela's motherboard fans on that chip.
fn fancontrol_channel(r: &Ref, here: &Here) -> ChannelMatch {
    let Some(path) = &r.path else {
        return pick(r.note.clone().unwrap_or_else(|| "the file names no device path for it: pick the channel".into()));
    };
    if !hwmon_matches(r, here) {
        return pick("no hwmon has this device path and name now: the file is outdated (fancontrol itself would refuse it)");
    }
    let Some(m) = r.id.rsplit('/').next().and_then(|p| number_after(p, "pwm")) else {
        return pick("pick the channel");
    };
    let device = format!("superio:{}", path.rsplit('/').next().unwrap_or(path));
    match here.channel(&device, &format!("header{m}")) {
        Some(_) => found(here, &device, &format!("header{m}"), true, None),
        None => pick("Candela doesn’t drive this chip’s headers (yet): pick the channel"),
    }
}

fn fancontrol_signal(r: &Ref, here: &Here) -> SignalMatch {
    let none = |why: &str| SignalMatch { why: Some(why.into()), ..SignalMatch::default() };
    let (Some(path), Some(name)) = (&r.path, &r.device) else {
        return none("pick the sensor");
    };
    let Some(m) = r.id.rsplit('/').next().and_then(|p| number_after(p.trim_end_matches("_input"), "temp")) else {
        return none("pick the sensor");
    };
    if !hwmon_matches(r, here) {
        return none("no hwmon has this device path and name now: the file is outdated; pick the sensor");
    }
    let exact = bus_key(path).map(|b| format!("sensor:hwmon/{name}-{b}/temp{m}"));
    if let Some(s) = exact.filter(|s| here.has(s)) {
        return SignalMatch { signal: Some(s), sure: true, ..SignalMatch::default() };
    }
    let hits: Vec<&Signal> = here.signals.iter().filter(|s| s.id.starts_with(&format!("sensor:hwmon/{name}-")) && s.id.ends_with(&format!("/temp{m}"))).collect();
    match hits.as_slice() {
        [one] => SignalMatch { signal: Some(one.id.clone()), sure: true, ..SignalMatch::default() },
        [first, ..] => SignalMatch { signal: Some(first.id.clone()), why: Some(format!("several chips called {name}: check it is this one")), ..SignalMatch::default() },
        [] => none("Candela has no such reading now: pick the sensor"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here() -> Here {
        let ch = |device: &str, device_name: &str, channel: &str| Channel { device: device.into(), device_name: device_name.into(), channel: channel.into(), name: channel.into() };
        let sig = |id: &str, name: &str| Signal { id: id.into(), name: name.into() };
        Here {
            channels: vec![
                ch("superio:0290", "Motherboard fans (NCT6799D)", "header1"),
                ch("superio:0290", "Motherboard fans (NCT6799D)", "header2"),
                ch("nvml:GPU-1", "NVIDIA GeForce RTX 5090", "fan1"),
                ch("nvml:GPU-1", "NVIDIA GeForce RTX 5090", "fan2"),
                ch("superio:nct6775.656", "Motherboard fans (NCT6798D)", "header2"),
            ],
            signals: vec![
                sig("cpu.temp", "CPU"),
                sig("gpu.temp", "GPU"),
                sig("gpu.hotspot", "GPU hot spot"),
                sig("sensor:lhm/memory/dimm/1/temperature/0", "DIMM #1"),
                sig("sensor:hwmon/nct6798-isa-0290/temp1", "nct6798 · SYSTIN"),
            ],
            hwmons: vec![Hwmon { dir: "hwmon4".into(), devpath: "devices/platform/nct6775.656".into(), name: "nct6798".into() }],
        }
    }

    #[test]
    fn fan_control_outputs_and_sensors_are_suggested_by_5_2_and_5_3() {
        let h = here();
        let m = channel(Program::FanControl, &Ref::id("/lpc/nct6799d/control/1"), &h);
        assert_eq!((m.device.as_deref(), m.channel.as_deref(), m.sure), (Some("superio:0290"), Some("header2"), true), "{m:?}");
        let m = channel(Program::FanControl, &Ref::id("NVApiWrapper/0-GB202-A/control/1"), &h);
        assert_eq!((m.device.as_deref(), m.channel.as_deref()), (Some("nvml:GPU-1"), Some("fan2")));
        assert!(channel(Program::FanControl, &Ref::id("Lian Li/Controller_0 _Channel_0"), &h).device.is_none());
        let s = signal(Program::FanControl, &Ref::id("/amdcpu/0/temperature/2"), &h);
        assert_eq!((s.signal.as_deref(), s.sure), (Some("cpu.temp"), true));
        let s = signal(Program::FanControl, &Ref::id("/intelcpu/0/temperature/1"), &h);
        assert_eq!((s.signal.as_deref(), s.sure), (Some("cpu.temp"), false), "an Intel number without a name: check");
        let s = signal(Program::FanControl, &Ref { name: Some("CPU Package".into()), ..Ref::id("/intelcpu/0/temperature/16") }, &h);
        assert_eq!((s.signal.as_deref(), s.sure), (Some("cpu.temp"), true));
        let s = signal(Program::FanControl, &Ref::id("ADLX/AMD Radeon RX 7900 XTX/2560/temp/Hotspot"), &h);
        assert_eq!(s.signal.as_deref(), Some("gpu.hotspot"));
        let s = signal(Program::FanControl, &Ref::id("/memory/dimm/1/temperature/0"), &h);
        assert_eq!((s.signal.as_deref(), s.sure), (Some("sensor:lhm/memory/dimm/1/temperature/0"), true));
        let s = signal(Program::FanControl, &Ref::id("/memory/dimm/3/temperature/0"), &h);
        assert_eq!(s.signal, None, "no such reading: the user picks");
        let s = signal(Program::FanControl, &Ref { note: Some("reads a file".into()), ..Ref::id("File/x") }, &h);
        assert_eq!(s.signal, None);
    }

    #[test]
    fn fancontrol_outputs_need_the_hwmon_still_there() {
        let h = here();
        let r = Ref { id: "hwmon2/pwm2".into(), device: Some("nct6798".into()), path: Some("devices/platform/nct6775.656".into()), ..Ref::default() };
        let m = channel(Program::LmFancontrol, &r, &h);
        assert_eq!((m.device.as_deref(), m.channel.as_deref(), m.sure), (Some("superio:nct6775.656"), Some("header2"), true));
        let t = Ref { id: "hwmon2/temp1_input".into(), ..r.clone() };
        assert_eq!(signal(Program::LmFancontrol, &t, &h).signal.as_deref(), Some("sensor:hwmon/nct6798-isa-0290/temp1"));
        let old = Ref { path: Some("devices/platform/nct6775.552".into()), ..r };
        let m = channel(Program::LmFancontrol, &old, &h);
        assert!(m.device.is_none() && m.why.unwrap().contains("outdated"));
        assert_eq!(bus_key("devices/pci0000:00/0000:00:18.3").as_deref(), Some("pci-00c3"));
    }

    #[test]
    fn cooler_control_matches_by_device_and_channel_names() {
        let h = here();
        let r = Ref { id: "uid/fan2".into(), name: Some("fan2".into()), device: Some("nct6798".into()), ..Ref::default() };
        let m = channel(Program::CoolerControl, &r, &h);
        assert_eq!((m.device.as_deref(), m.channel.as_deref()), (Some("superio:nct6775.656"), Some("header2")));
        let t = Ref { id: "uid/temp1".into(), name: Some("temp1".into()), device: Some("nct6798".into()), ..Ref::default() };
        assert_eq!(signal(Program::CoolerControl, &t, &h).signal.as_deref(), Some("sensor:hwmon/nct6798-isa-0290/temp1"));
        let g = Ref { id: "uid/GPU Temp".into(), name: Some("GPU Temp".into()), device: Some("NVIDIA".into()), ..Ref::default() };
        assert_eq!(signal(Program::CoolerControl, &g, &h).signal.as_deref(), Some("gpu.temp"));
    }
}
