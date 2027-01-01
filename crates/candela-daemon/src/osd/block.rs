//! What a layer shows: the built-in metrics and where their values come from,
//! the text block of a metrics layer with each text's ink (the text style, the
//! item's own, the first of its rules that holds), and the blocks of the
//! now-playing and volume layers. The lows and the frame-time graph have rows of
//! their own.

use super::config::{ItemSpec, ItemStyle, MetricSpec, Rule, TextStyle, parse_hex};
use super::words;
use crate::language::Lang;
use candela_core::{SensorKind, SensorReading};
use candela_osd::format;
use candela_osd::{Block, Cell, Content, Cover, FrameGraph, FrameStats, Ink, Lows, Row};
use std::collections::HashMap;

/* ───────────────────────── Built-in metrics ───────────────────────── */

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Metric {
    Fps,
    FrameTime,
    FpsLow1,
    FpsLow01,
    FrameGraph,
    GpuTemp,
    GpuHotspot,
    GpuLoad,
    GpuClock,
    GpuMemoryClock,
    GpuPower,
    GpuVram,
    GpuFan,
    CpuTemp,
    CpuLoad,
    CpuClock,
    CpuPower,
    RamUsed,
}

/// Where a built-in metric's value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    /// The frame-rate thread.
    Frames,
    /// A hardware monitor signal.
    Signal(&'static str),
    /// The sensor table (see [`rank`]); in percent from the signal when the
    /// sensors have nothing.
    Sensors { fallback: &'static str },
}

#[derive(Debug)]
pub(crate) struct Def {
    pub metric: Metric,
    pub id: &'static str,
    /// The row it shares with its neighbours.
    pub group: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub unit: &'static str,
    pub decimals: u8,
    /// The widest number expected, whose width is kept free.
    pub widest: &'static str,
    pub(crate) origin: Origin,
}

#[allow(clippy::too_many_arguments)]
const fn def(
    metric: Metric,
    id: &'static str,
    group: &'static str,
    name: &'static str,
    description: &'static str,
    unit: &'static str,
    decimals: u8,
    widest: &'static str,
    origin: Origin,
) -> Def {
    Def {
        metric,
        id,
        group,
        name,
        description,
        unit,
        decimals,
        widest,
        origin,
    }
}

/// The built-in metrics, in the website's order.
pub(crate) const DEFS: &[Def] = &[
    def(
        Metric::Fps,
        "fps",
        "FPS",
        "Frame rate",
        "Frames per second of the app in front (from RivaTuner Statistics Server, or Windows' graphics events with administrator rights)",
        "",
        0,
        "888",
        Origin::Frames,
    ),
    def(
        Metric::FrameTime,
        "frame_time",
        "FPS",
        "Frame time",
        "Time per frame of the app in front",
        "ms",
        1,
        "88.8",
        Origin::Frames,
    ),
    def(
        Metric::FpsLow1,
        "fps_low_1",
        "FPS",
        "1% low",
        "Frame rate of the slowest 1 % of frames in the last 10 seconds: the usual measure of stutter (counted from Windows' graphics events, with administrator rights)",
        "",
        0,
        "888",
        Origin::Frames,
    ),
    def(
        Metric::FpsLow01,
        "fps_low_01",
        "FPS",
        "0.1% low",
        "Frame rate of the slowest 0.1 % of frames in the last 10 seconds (counted from Windows' graphics events, with administrator rights)",
        "",
        0,
        "888",
        Origin::Frames,
    ),
    def(
        Metric::FrameGraph,
        "frame_graph",
        "FPS",
        "Frame-time graph",
        "The last 4 seconds of frame times as a small graph: steady frames sit halfway up, a spike is a stutter (from Windows' graphics events, with administrator rights)",
        "ms",
        0,
        "",
        Origin::Frames,
    ),
    def(
        Metric::GpuTemp,
        "gpu_temp",
        "GPU",
        "GPU temperature",
        "Graphics card temperature",
        "°C",
        0,
        "88",
        Origin::Signal("gpu.temp"),
    ),
    def(
        Metric::GpuHotspot,
        "gpu_hotspot",
        "GPU",
        "GPU hot spot",
        "Graphics card hot spot temperature",
        "°C",
        0,
        "88",
        Origin::Signal("gpu.hotspot"),
    ),
    def(
        Metric::GpuLoad,
        "gpu_load",
        "GPU",
        "GPU load",
        "Graphics card load",
        "%",
        0,
        "100",
        Origin::Signal("gpu.load"),
    ),
    def(
        Metric::GpuClock,
        "gpu_clock",
        "GPU",
        "GPU clock",
        "Graphics core clock",
        "MHz",
        0,
        "8888",
        Origin::Signal("gpu.clock"),
    ),
    def(
        Metric::GpuMemoryClock,
        "gpu_memory_clock",
        "GPU",
        "GPU memory clock",
        "Graphics memory clock (NVIDIA, AMD on Linux, or HWiNFO and LibreHardwareMonitor)",
        "MHz",
        0,
        "8888",
        Origin::Sensors { fallback: "" },
    ),
    def(
        Metric::GpuPower,
        "gpu_power",
        "GPU",
        "GPU power",
        "Graphics card power draw",
        "W",
        0,
        "888",
        Origin::Signal("gpu.power"),
    ),
    def(
        Metric::GpuVram,
        "gpu_vram",
        "GPU",
        "VRAM used",
        "Graphics memory in use (in percent where the size isn't known)",
        "GB",
        1,
        "88.8",
        Origin::Sensors {
            fallback: "gpu.vram_load",
        },
    ),
    def(
        Metric::GpuFan,
        "gpu_fan",
        "GPU",
        "GPU fan",
        "Graphics card fan speed",
        "%",
        0,
        "100",
        Origin::Signal("gpu.fan"),
    ),
    def(
        Metric::CpuTemp,
        "cpu_temp",
        "CPU",
        "CPU temperature",
        "Processor temperature",
        "°C",
        0,
        "88",
        Origin::Signal("cpu.temp"),
    ),
    def(
        Metric::CpuLoad,
        "cpu_load",
        "CPU",
        "CPU load",
        "Processor load, all cores",
        "%",
        0,
        "100",
        Origin::Signal("cpu.load"),
    ),
    def(
        Metric::CpuClock,
        "cpu_clock",
        "CPU",
        "CPU clock",
        "Average core clock",
        "MHz",
        0,
        "8888",
        Origin::Signal("cpu.clock"),
    ),
    def(
        Metric::CpuPower,
        "cpu_power",
        "CPU",
        "CPU power",
        "Processor package power",
        "W",
        0,
        "888",
        Origin::Signal("cpu.power"),
    ),
    def(
        Metric::RamUsed,
        "ram_used",
        "RAM",
        "RAM used",
        "System memory in use (in percent where the amount isn't known)",
        "GB",
        1,
        "88.8",
        Origin::Sensors {
            fallback: "mem.load",
        },
    ),
];

pub(crate) fn find_def(id: &str) -> Option<&'static Def> {
    DEFS.iter().find(|d| d.id == id)
}

/// The label of the row a built-in metric starts, which its neighbours with the
/// same one join: its group's, but the lows and the graph have rows of their own.
pub(crate) fn row_of(def: &Def, lang: Lang) -> &'static str {
    match def.metric {
        Metric::FpsLow1 => lang.of_text(&words::LOW_1),
        Metric::FpsLow01 => lang.of_text(&words::LOW_01),
        Metric::FrameGraph => lang.of_text(&words::FRAME_TIMES),
        _ => def.group,
    }
}

/// Whether a built-in metric needs each frame's time (the lows, the graph).
fn needs_frame_times(def: &Def) -> bool {
    matches!(def.metric, Metric::FpsLow1 | Metric::FpsLow01 | Metric::FrameGraph)
}

/// How well a sensor reading stands for a metric that no friendly signal
/// carries; lower is better, `None` not at all. The order follows the hardware
/// monitor's aliases: Candela's own sources, then Linux hwmon, then HWiNFO, then
/// LibreHardwareMonitor. Sizes are in GB in every source. `gpus` says which card's
/// readings count in each source, as for the GPU signals.
fn rank(metric: Metric, r: &SensorReading, gpus: &Gpus<'_>) -> Option<u8> {
    let id = r.id.as_str();
    let nvml_reading = candela_sensors::nvml_card_of(id)
        .filter(|(card, _)| Some(*card) == gpus.nvml)
        .map(|(_, reading)| reading);
    // Windows' GPU counters and AMD's ADL, of the card the GPU signals come from
    // (only without an NVIDIA card, as for the signals).
    let windows_reading = |prefix: &str| {
        let (key, reading) = id.strip_prefix(prefix)?.split_once('/')?;
        (gpus.nvml.is_none() && Some(key) == gpus.windows).then_some(reading)
    };
    let (d3dkmt, adl) = (windows_reading("d3dkmt/"), windows_reading("adl/"));
    let hwinfo = id.starts_with("hwinfo/");
    let hwinfo_gpu = hwinfo
        && gpus.hwinfo.is_some_and(|n| r.hardware.starts_with(&format!("GPU [#{n}]")));
    let lhm_gpu = id.starts_with("lhm/gpu-");
    let label = r.label.as_str();
    let (clock, data) = (r.kind == SensorKind::Clock, r.kind == SensorKind::Data);
    // The candidates in order; the first that matches gives the rank.
    let first = |checks: &[bool]| checks.iter().position(|&c| c).map(|p| p as u8);
    match metric {
        Metric::GpuMemoryClock => first(&[
            nvml_reading == Some("clock_memory"),
            id.starts_with("hwmon/amdgpu") && id.ends_with("/freq2"),
            d3dkmt == Some("clock_memory"),
            hwinfo_gpu && clock && label == "GPU Memory Clock",
            lhm_gpu && clock && label == "GPU Memory",
        ]),
        Metric::GpuVram => first(&[
            nvml_reading == Some("vram_used"),
            id.starts_with("hwmon/amdgpu") && id.ends_with("/vram_used"),
            adl == Some("vram_used"),
            hwinfo_gpu && data && label == "GPU Memory Allocated",
            hwinfo_gpu && data && label == "GPU D3D Memory Dedicated",
            lhm_gpu && data && label == "GPU Memory Used",
        ]),
        Metric::RamUsed => first(&[
            id == "system/mem/used",
            hwinfo && data && label == "Physical Memory Used",
            id.starts_with("lhm/ram/") && data && label == "Memory Used",
        ]),
        _ => None,
    }
}

/// Which card's readings count in each source.
struct Gpus<'a> {
    /// The NVIDIA card NVML counts first ([`candela_sensors::first_nvml_card`]).
    nvml: Option<&'a str>,
    /// The key of the Windows GPU counters' and ADL's card
    /// ([`candela_sensors::primary_windows_gpu`]): the graphics card, not the
    /// processor's integrated GPU.
    windows: Option<&'a str>,
    /// HWiNFO's `GPU [#n]` ([`candela_sensors::primary_hwinfo_gpu`]).
    hwinfo: Option<u32>,
}

/// A metric's value from the sensor table: the best-ranked reading (by id among
/// equals, so the choice doesn't wander).
pub(crate) fn from_sensors<'a>(
    metric: Metric,
    readings: impl Iterator<Item = &'a SensorReading>,
) -> Option<f64> {
    let readings: Vec<&SensorReading> = readings.collect();
    let gpus = Gpus {
        nvml: candela_sensors::first_nvml_card(readings.iter().map(|r| r.id.as_str())),
        windows: candela_sensors::primary_windows_gpu(readings.iter().copied()),
        hwinfo: candela_sensors::primary_hwinfo_gpu(readings.iter().copied()),
    };
    readings
        .into_iter()
        .filter(|r| r.value.is_finite())
        .filter_map(|r| rank(metric, r, &gpus).map(|p| (p, r)))
        .min_by(|(pa, a), (pb, b)| pa.cmp(pb).then_with(|| a.id.cmp(&b.id)))
        .map(|(_, r)| r.value)
}

/* ───────────────────────── What the OSD shows ───────────────────────── */

/* ───────────────────────── Inks ───────────────────────── */

/// The inks of an item's label, value and unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Inks {
    pub label: Ink,
    pub value: Ink,
    pub unit: Ink,
}

/// The text style's inks.
pub(crate) fn base_inks(style: &TextStyle) -> Inks {
    use candela_osd::render::{LABEL, UNIT, VALUE};
    let col = |c: &str, d: [u8; 3]| parse_hex(c).unwrap_or(d);
    let label = Ink {
        color: col(&style.label_color, LABEL),
        size: style.label_size,
        bold: style.bold,
    };
    Inks {
        label,
        value: Ink {
            color: col(&style.value_color, VALUE),
            size: style.value_size,
            bold: style.bold,
        },
        unit: Ink {
            color: col(&style.unit_color, UNIT),
            ..label
        },
    }
}

/// `inks` with what `s` changes.
fn apply(mut inks: Inks, s: &ItemStyle) -> Inks {
    let col = |c: &Option<String>| c.as_deref().and_then(parse_hex);
    if let Some(c) = col(&s.label_color) {
        inks.label.color = c;
    }
    if let Some(c) = col(&s.value_color) {
        inks.value.color = c;
    }
    if let Some(c) = col(&s.unit_color) {
        inks.unit.color = c;
    }
    if let Some(v) = s.label_size {
        inks.label.size = v;
        inks.unit.size = v;
    }
    if let Some(v) = s.value_size {
        inks.value.size = v;
    }
    if let Some(b) = s.bold {
        inks.label.bold = b;
        inks.value.bold = b;
        inks.unit.bold = b;
    }
    inks
}

/// The first rule that holds for `value` (none without a value).
pub(crate) fn matching(rules: &[Rule], value: Option<f64>) -> Option<&Rule> {
    let v = value.filter(|v| v.is_finite())?;
    rules.iter().find(|r| r.op.holds(v, r.value))
}

/// An item's inks for `value`: the text style, then the item's own, then the
/// first rule that holds.
pub(crate) fn item_inks(base: Inks, style: &ItemStyle, rules: &[Rule], value: Option<f64>) -> Inks {
    let inks = apply(base, style);
    match matching(rules, value) {
        Some(r) => apply(inks, &r.style),
        None => inks,
    }
}

/* ───────────────────────── Metrics layers ───────────────────────── */

/// A list entry this version shows, with its look.
#[derive(Clone, Debug)]
pub(crate) enum Item {
    Builtin {
        def: &'static Def,
        label: Option<String>,
        style: ItemStyle,
        rules: Vec<Rule>,
    },
    Signal(ItemSpec),
}

impl Item {
    pub(crate) fn is_frames(&self) -> bool {
        matches!(self, Item::Builtin { def, .. } if def.origin == Origin::Frames)
    }
}

/// The entries this version can show, in order (others are skipped).
pub(crate) fn items(specs: &[MetricSpec]) -> Vec<Item> {
    specs
        .iter()
        .filter_map(|s| match s {
            MetricSpec::Builtin(id) => find_def(id).map(|def| Item::Builtin {
                def,
                label: None,
                style: ItemStyle::default(),
                rules: Vec::new(),
            }),
            MetricSpec::Item(i) => match (&i.metric, &i.signal) {
                (Some(id), None) => find_def(id).map(|def| Item::Builtin {
                    def,
                    label: i.label.clone(),
                    style: i.style.clone(),
                    rules: i.rules.clone(),
                }),
                (None, Some(_)) => Some(Item::Signal(i.clone())),
                _ => None,
            },
            MetricSpec::Other(_) => None,
        })
        .collect()
}

/// The values of one tick.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sample {
    /// Signals by name.
    pub signals: HashMap<String, f64>,
    /// Values only the sensor table has.
    pub sensors: HashMap<Metric, f64>,
    pub frames: Option<FrameStats>,
    /// A few words in place of the frame rate when it can't be measured at all.
    pub frame_note: Option<&'static str>,
    /// The 1 % and 0.1 % lows, and the frame-time graph.
    pub lows: Option<Lows>,
    pub graph: Option<FrameGraph>,
    /// A few words in place of the lows and the graph when the frame rate comes
    /// from somewhere without each frame's time (RTSS).
    pub lows_note: Option<&'static str>,
}

/// The text block for `items` with the values in `sample`, in `style`, Candela's own
/// labels in `lang`; `unit_of` gives a signal's unit from the catalog.
pub(crate) fn build_block(
    items: &[Item],
    sample: &Sample,
    style: &TextStyle,
    lang: Lang,
    unit_of: impl Fn(&str) -> Option<String>,
) -> Block {
    let base = base_inks(style);
    let mut rows: Vec<Row> = Vec::new();
    // The group of the last row, while it is a built-in one.
    let mut group: Option<&str> = None;
    // A frame-rate note shows once; the frame-rate items after it that it is
    // about are left out.
    let mut noted = false;
    for item in items {
        match item {
            Item::Builtin {
                def,
                label,
                style,
                rules,
            } => {
                let note = match def.origin {
                    Origin::Frames => sample
                        .frame_note
                        .or(sample.lows_note.filter(|_| needs_frame_times(def))),
                    _ => None,
                };
                if note.is_some() && noted {
                    continue;
                }
                let (value, cell) = builtin_cell(def, sample, lang);
                let inks = item_inks(base, style, rules, value);
                if def.metric == Metric::FrameGraph && note.is_none() {
                    let heights = sample.graph.as_ref().map(FrameGraph::heights).unwrap_or_default();
                    rows.push(Row::new("", Content::Graph { heights, ink: inks.value }));
                    group = None;
                    continue;
                }
                let row = row_of(def, lang);
                if group != Some(row) || label.is_some() {
                    let content = match note {
                        Some(n) => {
                            noted = true;
                            Content::Note(n.to_string())
                        }
                        None => Content::Cells(Vec::new()),
                    };
                    let mut started = Row::new(label.as_deref().unwrap_or(row), content);
                    started.label_ink = inks.label;
                    rows.push(started);
                    group = Some(row);
                }
                if let Some(Row {
                    content: Content::Cells(cells),
                    ..
                }) = rows.last_mut()
                {
                    cells.push(cell.inked(inks.value, inks.unit));
                }
            }
            Item::Signal(m) => {
                let name = m.signal.as_deref().unwrap_or_default();
                let value = sample.signals.get(name).copied();
                let text = match m.decimals {
                    Some(d) => format::number(value, d.min(3)),
                    None => format::auto(value),
                };
                let unit = m
                    .unit
                    .clone()
                    .or_else(|| unit_of(name))
                    .unwrap_or_default();
                let inks = item_inks(base, &m.style, &m.rules, value);
                let cell = Cell::new(lang.marked(text), unit, "8888").inked(inks.value, inks.unit);
                let mut row = Row::cells(m.label.as_deref().unwrap_or(name), vec![cell]);
                row.label_ink = inks.label;
                rows.push(row);
                group = None;
            }
        }
    }
    Block { rows, ..Block::default() }
}

/// A built-in metric's value and its cell (in the standard inks).
fn builtin_cell(def: &Def, s: &Sample, lang: Lang) -> (Option<f64>, Cell) {
    let (value, unit, decimals) = match def.origin {
        Origin::Frames => {
            let v = match def.metric {
                Metric::FpsLow1 => s.lows.map(|l| f64::from(l.low_1)),
                Metric::FpsLow01 => s.lows.map(|l| f64::from(l.low_01)),
                // The graph's rules hold for its slowest frame.
                Metric::FrameGraph => s.graph.as_ref().and_then(FrameGraph::slowest).map(f64::from),
                _ => s.frames.map(|f| match def.metric {
                    Metric::FrameTime => f64::from(f.frame_time_ms),
                    _ => f64::from(f.fps),
                }),
            };
            (v, def.unit, def.decimals)
        }
        Origin::Signal(name) => (s.signals.get(name).copied(), def.unit, def.decimals),
        Origin::Sensors { fallback } => match s.sensors.get(&def.metric) {
            Some(v) => (Some(*v), def.unit, def.decimals),
            None => match s.signals.get(fallback) {
                Some(v) => (Some(*v), "%", 0),
                None => (None, def.unit, def.decimals),
            },
        },
    };
    (
        value,
        Cell::new(lang.marked(format::number(value, decimals)), unit, lang.marked(def.widest.into())),
    )
}

/// The signals `items` read: the friendly ones (fresh only) and the user's.
pub(crate) fn signal_names(items: &[Item]) -> Vec<(&str, bool)> {
    let mut names = Vec::new();
    for item in items {
        match item {
            Item::Builtin { def, .. } => match def.origin {
                Origin::Signal(name) => names.push((name, true)),
                Origin::Sensors { fallback } if !fallback.is_empty() => {
                    names.push((fallback, true))
                }
                _ => {}
            },
            Item::Signal(m) => {
                if let Some(name) = m.signal.as_deref() {
                    names.push((name, false));
                }
            }
        }
    }
    names
}

/// The built-in metrics `items` read from the sensor table.
pub(crate) fn table_metrics(items: &[Item]) -> Vec<Metric> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Builtin { def, .. } if matches!(def.origin, Origin::Sensors { .. }) => {
                Some(def.metric)
            }
            _ => None,
        })
        .collect()
}

/* ───────────────────────── Now playing and volume ───────────────────────── */

/// The longest title or artist shown, in characters.
const MAX_MEDIA_TEXT: usize = 60;

/// `text` cut to `max` characters with an ellipsis.
pub(crate) fn clip(text: &str, max: usize) -> String {
    let t = text.trim();
    if t.chars().count() <= max {
        return t.to_string();
    }
    let mut out: String = t.chars().take(max.saturating_sub(1)).collect();
    out = out.trim_end().to_string();
    out.push('…');
    out
}

/// The now-playing block: the title in the value's colour, a little smaller than
/// numbers, and the artist under it like a label; the cover, if any, at their
/// left.
pub(crate) fn now_playing_block(title: &str, artist: &str, style: &TextStyle, cover: Option<Cover>) -> Block {
    let inks = base_inks(style);
    let title_ink = Ink {
        size: (inks.value.size * 0.85).max(inks.label.size),
        ..inks.value
    };
    let mut rows = vec![Row::new(
        "",
        Content::Text {
            text: clip(title, MAX_MEDIA_TEXT),
            ink: title_ink,
        },
    )];
    if !artist.trim().is_empty() {
        let mut row = Row::new("", Content::Note(clip(artist, MAX_MEDIA_TEXT)));
        row.label_ink = inks.label;
        rows.push(row);
    }
    Block { rows, cover, ..Block::default() }
}

/// The volume block: "Volume 45 %" (or "Muted") and a bar.
pub(crate) fn volume_block(level: f32, muted: bool, style: &TextStyle, lang: Lang) -> Block {
    let inks = base_inks(style);
    let percent = (level.clamp(0.0, 1.0) * 100.0).round();
    let (volume, silent) = (lang.of_text(&words::VOLUME), lang.of_text(&words::MUTED));
    let (label, other) = if muted { (silent, volume) } else { (volume, silent) };
    let mut head = Row::cells(
        label,
        vec![Cell::new(format!("{percent:.0}"), "%", "100").inked(inks.value, inks.unit)],
    );
    head.other_label = other.into();
    head.label_ink = inks.label;
    let bar_ink = if muted { inks.label } else { inks.value };
    Block {
        rows: vec![
            head,
            Row::new(
                "",
                Content::Bar {
                    fraction: percent / 100.0,
                    ink: bar_ink,
                },
            ),
        ],
        ..Block::default()
    }
}

/* ───────────────────────── Room ───────────────────────── */

/// How many programs' widest numbers are remembered at once.
const ROOM_PROGRAMS: usize = 16;

/// The widest number each cell has had over each program since the service
/// started (in memory only, never saved): its room is kept, so a block that once
/// showed 100 °C or 1200 fps grows once and doesn't shrink back and forth.
#[derive(Debug, Default)]
pub(crate) struct Room {
    /// The program in front, as its name in lower case ("" for none).
    front: String,
    /// By program, then by layer, row label and column: a sample of the widest
    /// number (its digits as 8s).
    by_program: HashMap<String, HashMap<(String, String, usize), String>>,
}

impl Room {
    /// The program in front is `program` now.
    pub(crate) fn over(&mut self, program: &str) {
        self.front = program.to_lowercase();
        if self.by_program.len() >= ROOM_PROGRAMS && !self.by_program.contains_key(&self.front) {
            self.by_program.clear();
        }
    }

    /// Keeps room in `block` (of layer `layer`) for the widest number each cell has
    /// had over the program in front.
    pub(crate) fn keep(&mut self, layer: &str, block: &mut Block) {
        let table = self.by_program.entry(self.front.clone()).or_default();
        let len = |s: &str| s.chars().count();
        for row in &mut block.rows {
            let Content::Cells(cells) = &mut row.content else {
                continue;
            };
            for (j, c) in cells.iter_mut().enumerate() {
                let now: String = c.value.chars().map(|ch| if ch.is_ascii_digit() { '8' } else { ch }).collect();
                let widest = table.entry((layer.to_string(), row.label.clone(), j)).or_default();
                if len(&now) > len(widest) {
                    *widest = now;
                }
                if len(widest) > len(&c.widest) {
                    c.widest.clone_from(widest);
                }
            }
        }
    }
}

#[cfg(test)]
mod room_tests {
    use super::*;

    fn temp(v: &str) -> Block {
        Block { rows: vec![Row::cells("GPU", vec![Cell::new(v, "°C", "88")])], ..Block::default() }
    }

    fn widest(b: &Block) -> &str {
        match &b.rows[0].content {
            Content::Cells(c) => &c[0].widest,
            _ => unreachable!(),
        }
    }

    #[test]
    fn a_cell_keeps_the_room_of_its_widest_number_over_each_program() {
        let mut room = Room::default();
        room.over("Game.exe");
        let shown = |room: &mut Room, v: &str| {
            let mut b = temp(v);
            room.keep("stats", &mut b);
            widest(&b).to_string()
        };
        assert_eq!(shown(&mut room, "62"), "88", "no empty room under 100 °C");
        assert_eq!(shown(&mut room, "100"), "888");
        assert_eq!(shown(&mut room, "99"), "888", "it doesn't shrink back");
        // Another program has its own; the first one's is still there.
        room.over("other.exe");
        assert_eq!(shown(&mut room, "70"), "88");
        room.over("game.exe");
        assert_eq!(shown(&mut room, "71"), "888");
        // Another layer or row has its own.
        let mut b = temp("50");
        room.keep("other layer", &mut b);
        assert_eq!(widest(&b), "88");
    }
}
