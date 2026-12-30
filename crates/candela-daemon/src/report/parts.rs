//! The sections of a problem report that are picked value by value: versions,
//! modules, devices and threads.

use super::log::without_quoted;
use super::mask::{Kind, Masks};
use crate::config::Config;
use crate::devices::{DeviceSnapshot, DeviceSource};
use crate::lcd::{LcdSnapshot, LcdSource};
use crate::state::{AppState, lock};
use crate::threads::{self, Usage};
use std::fmt::Write as _;
use std::time::{Duration, Instant};

/// Candela's version and how it runs, and the system's.
pub fn versions(st: Option<&AppState>) -> String {
    use sysinfo::System;
    let mut out = String::new();
    let _ = writeln!(out, "Candela {}", env!("CARGO_PKG_VERSION"));
    let known = |v: Option<String>| v.unwrap_or_else(|| "unknown".into());
    let _ = writeln!(
        out,
        "System: {} (kernel {}), {}",
        known(System::long_os_version().ok()),
        known(System::kernel_version().ok()),
        std::env::consts::ARCH
    );
    if let Some(admin) = crate::winctl::is_admin() {
        let _ = writeln!(out, "Administrator rights: {}", yes(admin));
    }
    let Some(st) = st else {
        out.push_str("The service isn't running: what it knows of the devices and threads is missing.\n");
        return out;
    };
    let config = lock(&st.config).clone();
    let _ = writeln!(out, "Running for: {} min", (st.now_s() / 60.0).round());
    let ov = &st.overrides;
    let flags: Vec<&str> = [
        ("--bind", ov.bind.is_some()),
        ("--fps", ov.fps.is_some()),
        ("--demo", ov.demo),
        ("--no-hid", ov.no_hid),
        ("--experimental", ov.experimental),
        ("--openrgb", !ov.openrgb.is_empty()),
        ("--web-dir", ov.web_dir.is_some()),
        ("--no-gpu-apply", ov.no_gpu_apply),
        ("--open-local-api", ov.open_local_api),
    ]
    .into_iter()
    .filter_map(|(flag, on)| on.then_some(flag))
    .collect();
    if !flags.is_empty() {
        let _ = writeln!(out, "Started with: {}", flags.join(" "));
    }
    let stats = lock(&st.stats).clone();
    let _ = writeln!(
        out,
        "Lighting: {:.0} fps of {:.0} (set: {:.0}), {:.2} ms a picture{}",
        stats.fps,
        if stats.limit > 0.0 { stats.limit } else { st.fps() },
        st.fps(),
        stats.render_ms,
        if stats.idle { ", resting" } else { "" }
    );
    let file = st.config_store.status(config.unreadable.len());
    let _ = writeln!(
        out,
        "Settings file: format {}, recovered at start: {}, parts unreadable: {}, last save failed: {}",
        config.version,
        yes(!file["recovered"].is_null()),
        config.unreadable.len(),
        yes(!file["save_error"].is_null()),
    );
    out
}

/// The modules installed, and hardware whose module isn't.
pub fn modules(config: &Config, st: Option<&AppState>) -> String {
    let mut out = String::new();
    match &config.modules {
        // Ids from the file: only those there are.
        Some(ids) => {
            let ids: Vec<&str> = ids.iter().filter_map(|id| crate::modules::find(id)).map(|m| m.id).collect();
            let _ = writeln!(out, "Installed: {}", list(&ids));
        }
        None => out.push_str("Installed: not decided yet\n"),
    }
    let Some(st) = st else { return out };
    let missing: Vec<String> = crate::modules::missing(&lock(&st.found_hw), config)
        .iter()
        .map(|f| format!("{} ({}:{}, {})", f.name, f.vid, f.pid, f.module))
        .collect();
    let _ = writeln!(out, "Manufacturers' packages: {}", list(&st.makers.said()));
    let _ = writeln!(out, "Found without its module: {}", list(&missing));
    let _ = writeln!(out, "Found, but experimental drivers are off: {}", list(&st.devices.experimental_found()));
    let running = crate::vendors::running(&st.game_ctx.processes);
    let others: Vec<&str> = crate::vendors::conflicts(&running).into_iter().map(|c| c.app).collect();
    let _ = writeln!(out, "Other lighting programs running: {}", list(&others));
    out
}

/// What the devices are called by somebody and their serial numbers, to hide them in
/// every section.
pub fn know_devices(st: &AppState, masks: &mut Masks) {
    let mut serial = |s: &Option<String>| {
        if let Some(s) = s.as_deref().filter(|s| s.trim().len() >= 4) {
            masks.know(Kind::Serial, s);
            masks.know(Kind::Serial, &candela_drivers::hid_util::sanitize_id(s.trim()));
        }
    };
    let (devices, screens) = (st.devices.snapshot(), st.lcds.snapshot());
    devices.iter().for_each(|d| serial(&d.info.serial));
    screens.iter().for_each(|d| serial(&d.info.serial));
    for d in devices.iter().filter(|d| named_by_somebody(d)) {
        masks.know(Kind::Name, &d.info.name);
    }
    for d in screens.iter().filter(|d| d.source == LcdSource::Window) {
        masks.know(Kind::Name, &d.info.name);
    }
    // What the files with rules for more devices call theirs, connected or not.
    for r in crate::device_rules::load(&crate::device_rules::dir(st)).0 {
        masks.know(Kind::Name, &r.name);
        masks.know(Kind::Name, &r.id);
    }
}

/// Lights on the network and OpenRGB's devices go by names given in other programs,
/// one of a file with a rule for it by what is in the file; every other device by the
/// name its driver has for it.
fn named_by_somebody(d: &DeviceSnapshot) -> bool {
    d.by_rule || matches!(d.source, DeviceSource::Network | DeviceSource::Openrgb)
}

/// Every device and screen with its state and its errors, and the sensor sources.
pub fn devices(st: &AppState, masks: &mut Masks) -> String {
    let mut out = String::new();
    for d in st.devices.snapshot() {
        device(&d, masks, &mut out);
    }
    if out.is_empty() {
        out.push_str("No devices\n");
    }
    for s in st.lcds.snapshot() {
        screen(&s, masks, &mut out);
    }
    out.push_str("\nSensor sources:\n");
    for s in &lock(&st.sensors).sources {
        let _ = writeln!(out, "  {}: {} readings{}", s.name, s.readings, if s.ok { "" } else { ", failing" });
        error(&mut out, "  error", s.error.as_deref());
    }
    out
}

fn device(d: &DeviceSnapshot, masks: &mut Masks, out: &mut String) {
    let i = &d.info;
    let name = if named_by_somebody(d) { format!("{} {}", i.vendor, masks.hide(Kind::Name, &i.name)) } else { i.name.clone() };
    let _ = writeln!(out, "{name}\n  id: {}", i.id);
    let _ = writeln!(
        out,
        "  driver {}, {}, {}, firmware {}, LEDs: {}, zones: {}, fan channels: {}",
        i.driver,
        word(&d.source),
        word(&i.kind),
        i.firmware.as_deref().unwrap_or("unknown"),
        d.zones.iter().map(|z| z.led_count as u64).sum::<u64>(),
        d.zones.len(),
        d.fan_channels.len()
    );
    let s = &d.status;
    let mut state = vec![word(&s.state), word(&s.health), format!("{:.0} fps", s.fps)];
    if let Some(ms) = s.write_ms {
        state.push(format!("{ms:.1} ms a frame"));
    }
    if let Some(ms) = s.write_ms_max {
        state.push(format!("{ms:.0} ms the longest"));
    }
    state.push(format!("{} frames", s.frames));
    for (n, what) in [(s.reconnects, "times opened again"), (s.panics, "crashes of its driver")] {
        if n > 0 {
            state.push(format!("{n} {what}"));
        }
    }
    for (on, what) in [(d.paused, "paused"), (d.held, "held still for a game"), (d.handed_back, "handed back")] {
        if on {
            state.push(what.to_string());
        }
    }
    let _ = writeln!(out, "  {}", state.join(", "));
    error(out, "error", s.error.as_deref());
    error(out, "last error", s.last_error.as_deref().filter(|e| s.error.as_deref() != Some(e)));
    error(out, "warning", s.warning.as_deref());
}

fn screen(d: &LcdSnapshot, masks: &mut Masks, out: &mut String) {
    let i = &d.info;
    let name = if d.source == LcdSource::Window { masks.hide(Kind::Name, &i.name) } else { i.name.clone() };
    let _ = writeln!(out, "Screen: {name}\n  id: {}", d.id);
    let _ = writeln!(
        out,
        "  driver {}, {}, firmware {}, {} × {}{}",
        i.driver,
        word(&d.source),
        i.firmware.as_deref().unwrap_or("unknown"),
        i.width,
        i.height,
        if d.experimental { ", experimental" } else { "" }
    );
    let s = &d.status;
    let mut state = vec![word(&s.state), format!("{:.0} fps", s.fps), format!("{} frames", s.frames)];
    if let Some(mode) = &s.mode {
        state.push(format!("mode {}", word(mode)));
    }
    for (on, what) in [(s.flashing, "writing its flash"), (s.gave_up, "given up"), (s.live_stopped, "live pictures stopped")] {
        if on {
            state.push(what.to_string());
        }
    }
    let _ = writeln!(out, "  {}", state.join(", "));
    error(out, "error", s.error.as_deref());
    for note in &s.notes {
        error(out, "note", Some(note));
    }
}

fn error(out: &mut String, what: &str, text: Option<&str>) {
    if let Some(text) = text.filter(|t| !t.trim().is_empty()) {
        // As in the log: what is in quotes is a name mostly.
        let text: String = without_quoted(&text.replace(['\n', '\r'], " ")).chars().take(500).collect();
        let _ = writeln!(out, "  {what}: {text}");
    }
}

/// What the service's threads used over a short time.
pub struct Load {
    span: Duration,
    used: Vec<Usage>,
    memory: Option<u64>,
    graphics_handles: Option<u32>,
    card_bus: Option<candela_smbus::card_bus::client::Status>,
}

#[cfg(test)]
impl Load {
    pub fn of(used: impl Iterator<Item = (String, f64)>) -> Self {
        let used = used.map(|(name, cpu_pct)| Usage { name, threads: 1, cpu_pct }).collect();
        Self { span: Duration::from_secs(1), used, memory: None, graphics_handles: None, card_bus: None }
    }

    /// With what only Windows has.
    pub fn with(self, graphics_handles: u32, card_bus: candela_smbus::card_bus::client::Status) -> Self {
        Self { graphics_handles: Some(graphics_handles), card_bus: Some(card_bus), ..self }
    }
}

/// Looks at the threads for a second. Blocks that long.
pub fn load() -> Load {
    let (before, start) = (threads::threads(), Instant::now());
    std::thread::sleep(Duration::from_secs(1));
    let (after, span) = (threads::threads(), start.elapsed());
    Load {
        span,
        used: threads::usage(&before, &after, span),
        memory: threads::memory(),
        graphics_handles: candela_sensors::graphics_handles(),
        card_bus: candela_smbus::card_bus::status(),
    }
}

/// The threads diagnostics. A device's thread goes by its name (`public`: those that
/// say nothing about the user).
pub fn threads(load: &Load, public: &[String]) -> String {
    let mut out = String::new();
    let total: f64 = load.used.iter().map(|u| u.cpu_pct).sum();
    let _ = writeln!(
        out,
        "{total:.1} % of a core over {:.1} s, {} MB of memory, {} cores",
        load.span.as_secs_f64(),
        load.memory.map_or("?".to_string(), |m| (m >> 20).to_string()),
        std::thread::available_parallelism().map_or(1, |n| n.get())
    );
    if let Some(n) = load.graphics_handles {
        let _ = writeln!(out, "{n} graphics handles of {}", candela_sensors::GRAPHICS_HANDLES_MAX);
    }
    if let Some(c) = load.card_bus {
        let _ = writeln!(
            out,
            "NVIDIA I2C process: {}, {} calls, number {}, {} failed",
            if c.process == 0 { "none now".into() } else { format!("process {}", c.process) },
            c.calls,
            c.processes,
            c.failed
        );
    }
    // Threads named after a light, a window, a game or an adapter file go by what they
    // are only. Linux cuts the names, so the second pass wouldn't know them.
    let mut names: std::collections::BTreeMap<&str, (usize, f64)> = std::collections::BTreeMap::new();
    for u in &load.used {
        let named_after = ["net-", "game-", "adapter-", "lcd-", "dev-", "aio-fans-"].into_iter().find(|p| u.name.starts_with(p));
        let name = match named_after {
            Some(p) if !public.iter().any(|n| n.starts_with(u.name[p.len()..].trim())) => p.trim_end_matches('-'),
            _ => &u.name,
        };
        let entry = names.entry(name).or_default();
        entry.0 += u.threads;
        entry.1 += u.cpu_pct;
    }
    let mut names: Vec<_> = names.into_iter().collect();
    names.sort_by(|a, b| b.1.1.total_cmp(&a.1.1).then(a.0.cmp(b.0)));
    let idle = names.iter().filter(|(_, (_, pct))| *pct < 0.05).count();
    for (name, (n, pct)) in &names[..names.len() - idle] {
        let _ = writeln!(out, "  {pct:5.1} %  {name}{}", if *n > 1 { format!(" ×{n}") } else { String::new() });
    }
    let _ = writeln!(out, "  under 0.1 %: {idle} others");
    out
}

/// The names of the devices and screens that aren't somebody's own.
pub fn public_names(st: &AppState) -> Vec<String> {
    let devices = st.devices.snapshot().into_iter().filter(|d| !named_by_somebody(d)).map(|d| d.info.name);
    let screens = st.lcds.snapshot().into_iter().filter(|d| d.source != LcdSource::Window).map(|d| d.info.name);
    devices.chain(screens).collect()
}

/// One of an enum's names as the API has it (`not_answering`).
fn word(v: &impl serde::Serialize) -> String {
    match serde_json::to_value(v) {
        Ok(serde_json::Value::String(s)) => s.replace('_', " "),
        _ => "?".to_string(),
    }
}

fn yes(on: bool) -> &'static str {
    if on { "yes" } else { "no" }
}

fn list<T: AsRef<str>>(items: &[T]) -> String {
    if items.is_empty() { "none".into() } else { items.iter().map(AsRef::as_ref).collect::<Vec<_>>().join(", ") }
}
