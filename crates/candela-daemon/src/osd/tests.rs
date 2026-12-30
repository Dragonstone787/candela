//! The OSD's settings, what it shows for given values, when it shows, and its
//! routes, all without a window: the window and the frame-rate sources are
//! Windows code (tested where they can be in `candela-osd`).

use super::config::{FromWindows, ItemSpec, ItemStyle, MetricSpec, Op, Rule, TextStyle};
use super::*;
use crate::config::{Config, Overrides};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use candela_core::{SensorKind, SensorReading};
use candela_osd::{Anchor, FrameGraph};
use std::collections::HashMap;
use std::path::PathBuf;
use tower::ServiceExt;

/* ───────────────────────── Settings ───────────────────────── */

fn main_layer(c: &OsdConfig) -> &LayerConfig {
    &c.layers[0]
}

fn ids(list: &[MetricSpec]) -> Vec<&str> {
    items(list)
        .iter()
        .map(|i| match i {
            Item::Builtin { def, .. } => def.id,
            Item::Signal(_) => "signal",
        })
        .collect()
}

#[test]
fn off_by_default_with_four_layers() {
    let c: Config =
        serde_json::from_str(r#"{ "demo": true, "screen": { "max_fps": 20 } }"#).unwrap();
    let osd = &c.osd;
    assert_eq!(*osd, OsdConfig::default());
    assert!(!osd.enabled && !osd.fps_signals);
    assert_eq!(osd.show_on, ShowOn::All);
    assert!(osd.allow.is_empty() && osd.block.is_empty());
    assert_eq!(osd.hotkey, "Ctrl+Shift+O");
    assert_eq!(osd.style, TextStyle::default());
    assert_eq!(osd.style.value_color, "#ececee");
    let kinds: Vec<LayerKind> = osd.layers.iter().map(|l| l.kind).collect();
    assert_eq!(
        kinds,
        [LayerKind::Metrics, LayerKind::NowPlaying, LayerKind::Volume, LayerKind::Notifications]
    );
    let main = main_layer(osd);
    assert!(main.enabled && main.background.plate);
    assert_eq!((main.id.as_str(), main.anchor), ("main", Anchor::TopLeft));
    assert_eq!((main.offset, main.scale, main.opacity), ([16, 16], 1.0, 1.0));
    assert_eq!(main.monitor, "foreground");
    assert!(!osd.layers[1].enabled && !osd.layers[2].enabled, "the extra layers start off");
    assert!(osd.layers[3].enabled && osd.layers[3].alerts, "alerts show; Windows' notifications don't");
    assert_eq!(osd.layers[3].windows, FromWindows::None);
    assert_eq!(osd.layers[1].show, LayerShow::OnChange);
    assert_eq!(
        ids(&main.metrics),
        ["fps", "frame_time", "gpu_temp", "gpu_load", "cpu_temp", "cpu_load", "ram_used"]
    );
    // Round trip.
    let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
    assert_eq!(back.osd, c.osd);
}

#[test]
fn frames_are_counted_from_the_start_when_the_settings_want_them() {
    let mut c = Config::default();
    // Off, the display wants none; the games' records don't measure at first.
    assert!(!frames_wanted(&c));
    // On, its first layer has the frame rate: counted from now on, before any game.
    c.osd.enabled = true;
    assert!(frames_wanted(&c));
    // Not when the only layer with a frame-rate item is off, or its group is.
    c.osd.layers[0].enabled = false;
    assert!(!frames_wanted(&c));
    c.osd.layers[0].enabled = true;
    c.osd.groups = vec![GroupConfig { id: "g".into(), enabled: false, ..GroupConfig::default() }];
    c.osd.layers[0].group = "g".into();
    assert!(!frames_wanted(&c));
    c.osd.groups[0].enabled = true;
    assert!(frames_wanted(&c));
    // Nor when it shows no frame-rate item.
    c.osd.layers[0].metrics.retain(|m| !matches!(m, MetricSpec::Builtin(id) if id == "fps" || id == "frame_time"));
    assert!(!frames_wanted(&c));
    // The games' records, while the history runs, and the switch for lighting.
    c.history.game_frames = true;
    assert!(frames_wanted(&c));
    c.history.enabled = false;
    assert!(!frames_wanted(&c));
    c.osd.fps_signals = true;
    assert!(frames_wanted(&c));
}

#[test]
fn the_single_osd_of_earlier_versions_becomes_a_layer() {
    let c: Config = serde_json::from_str(
        r#"{ "osd": {
            "enabled": true, "hotkey": "Alt+F10", "position": "bottom_right", "offset": [20, 30],
            "scale": 1.5, "opacity": 0.8, "monitor": "primary", "plate": false,
            "metrics": ["fps", { "signal": "wt.speed", "label": "Speed" }],
            "only_in_games": true, "games": ["cs2.exe"], "fps_signals": true
        } }"#,
    )
    .unwrap();
    let osd = &c.osd;
    assert!(osd.enabled && osd.fps_signals && osd.hotkey == "Alt+F10");
    let main = main_layer(osd);
    assert_eq!((main.anchor, main.offset), (Anchor::BottomRight, [20, 30]));
    assert_eq!((main.scale, main.opacity, main.background.plate), (1.5, 0.8, false));
    assert_eq!(main.monitor, "primary");
    assert_eq!(ids(&main.metrics), ["fps", "signal"]);
    assert_eq!(osd.layers.len(), 4);
    // "Only in games" with its extra games: fullscreen windows, and those programs.
    assert_eq!(osd.show_on, ShowOn::Fullscreen);
    assert_eq!(osd.allow, ["cs2.exe"]);
    // Written back today's way only.
    let text = serde_json::to_string(osd).unwrap();
    assert!(!text.contains("only_in_games") && !text.contains("\"position\""), "{text}");
    let again: OsdConfig = serde_json::from_str(&text).unwrap();
    assert_eq!(again, *osd);
    // Without "only in games" it shows everywhere; its list is dropped.
    let c: Config =
        serde_json::from_str(r#"{ "osd": { "games": ["x.exe"], "position": "top_right" } }"#)
            .unwrap();
    assert_eq!((c.osd.show_on, c.osd.allow.len()), (ShowOn::All, 0));
    assert_eq!(main_layer(&c.osd).anchor, Anchor::TopRight);
    assert_eq!(c.osd.layers[3].anchor, Anchor::TopLeft, "the notifications aren't over it");
}

#[test]
fn metric_lists_mix_ids_items_and_keep_what_a_newer_version_wrote() {
    let c: Config = serde_json::from_str(
        r##"{ "osd": { "layers": [ { "id": "main", "metrics": [
            "fps",
            { "signal": "wt.speed", "label": "Speed", "unit": "km/h", "decimals": 0,
              "style": { "label_color": "#ff0000" },
              "rules": [ { "op": ">", "value": 1000, "style": { "value_color": "#ff0000" } } ] },
            { "metric": "gpu_temp", "label": "RTX 5090" },
            { "metric": "from_the_future" },
            { "metric": "fps", "sparkline": true },
            "gpu_teleport",
            7
        ] }, { "id": "x", "kind": "hologram" } ] } }"##,
    )
    .unwrap();
    let m = &main_layer(&c.osd).metrics;
    assert_eq!(m.len(), 7, "nothing is dropped when loading");
    let MetricSpec::Item(speed) = &m[1] else {
        panic!("{:?}", m[1])
    };
    assert_eq!(speed.signal.as_deref(), Some("wt.speed"));
    assert_eq!(speed.rules[0].op, Op::Above);
    assert_eq!(speed.style.label_color.as_deref(), Some("#ff0000"));
    assert!(matches!(&m[4], MetricSpec::Other(_)), "unknown fields: kept as it is");
    // Only what this version knows is shown.
    assert_eq!(ids(m), ["fps", "signal", "gpu_temp"]);
    assert_eq!(c.osd.layers[1].kind, LayerKind::Unknown);
    let text = serde_json::to_string(&c.osd).unwrap();
    assert!(
        text.contains(r#"{"metric":"from_the_future"}"#) && text.contains(r#""gpu_teleport""#),
        "{text}"
    );
    assert!(text.contains(r#""sparkline":true"#), "{text}");
}

fn patch(current: &OsdConfig, body: Value) -> Result<OsdConfig, String> {
    patched(current, body.as_object().unwrap().clone())
}

/// A body with the main layer changed by `change`.
fn with_main(base: &OsdConfig, change: impl FnOnce(&mut Value)) -> Value {
    let mut layers = serde_json::to_value(&base.layers).unwrap();
    change(&mut layers[0]);
    json!({ "layers": layers })
}

#[test]
fn changes_are_merged_checked_and_tidied() {
    let base = OsdConfig::default();
    let c = patch(
        &base,
        json!({ "enabled": true, "hotkey": " shift + ctrl + p " }),
    )
    .unwrap();
    assert!(c.enabled);
    assert_eq!(c.hotkey, "Ctrl+Shift+P", "written the canonical way");
    assert_eq!(c.layers, base.layers, "fields left out keep their values");
    // No key at all is allowed; a key that would take typing isn't.
    assert_eq!(patch(&c, json!({ "hotkey": "" })).unwrap().hotkey, "");
    let e = patch(&c, json!({ "hotkey": "Shift+O" })).unwrap_err();
    assert!(e.starts_with("hotkey:"), "{e}");
    // `null` restores a default.
    assert_eq!(
        patch(&c, json!({ "hotkey": null })).unwrap().hotkey,
        "Ctrl+Shift+O"
    );
    // A layer's numbers are kept in range.
    let body = with_main(&base, |l| {
        l["scale"] = json!(10);
        l["opacity"] = json!(0);
        l["offset"] = json!([-99999, 99999]);
        l["seconds"] = json!(500);
        l["monitor"] = json!("  ");
    });
    let c = patch(&base, body).unwrap();
    let l = main_layer(&c);
    assert_eq!((l.scale, l.opacity, l.offset), (3.0, 0.2, [-MAX_OFFSET, MAX_OFFSET]));
    assert_eq!((l.seconds, l.monitor.as_str()), (30, "foreground"));
    // Typos and wrong types are refused, and the old single-OSD fields too.
    for bad in [
        json!({ "enable": true }),
        json!({ "position": "top_left" }),
        json!({ "show_on": "games" }),
        json!({ "layers": "many" }),
        with_main(&base, |l| l["anchor"] = json!("middle")),
        with_main(&base, |l| l["id"] = json!("has space")),
        with_main(&base, |l| l["id"] = json!("volume")),
        with_main(&base, |l| l["kind"] = json!("hologram")),
    ] {
        assert!(patch(&base, bad.clone()).is_err(), "{bad}");
    }
    let e = patch(&base, json!({ "enable": true })).unwrap_err();
    assert!(e.contains("unknown setting"), "{e}");
    let e = patch(&base, with_main(&base, |l| l["id"] = json!("volume"))).unwrap_err();
    assert!(e.contains("used twice"), "{e}");
    let many: Vec<Value> = (0..=MAX_LAYERS)
        .map(|i| json!({ "id": format!("l{i}") }))
        .collect();
    assert!(patch(&base, json!({ "layers": many })).is_err());
}

#[test]
fn the_text_style_is_checked() {
    let base = OsdConfig::default();
    let c = patch(
        &base,
        json!({ "style": { "label_color": " #F00 ", "value_color": "#00ff7f", "unit_color": "#888888", "label_size": 13.3, "value_size": 24, "bold": true } }),
    )
    .unwrap();
    assert_eq!(c.style.label_color, "#ff0000", "written as #rrggbb");
    assert_eq!((c.style.label_size, c.style.value_size, c.style.bold), (13.5, 24.0, true));
    // Fields left out of the style take its defaults.
    let c = patch(&base, json!({ "style": { "bold": true } })).unwrap();
    assert_eq!(c.style.value_color, TextStyle::default().value_color);
    for bad in [
        json!({ "style": { "value_color": "red" } }),
        json!({ "style": { "value_color": "#12345" } }),
        json!({ "style": { "value_size": 2 } }),
        json!({ "style": { "label_size": 400 } }),
    ] {
        let e = patch(&base, bad.clone()).unwrap_err();
        assert!(e.starts_with("style:"), "{bad}: {e}");
    }
}

#[test]
fn metric_entries_are_checked() {
    let base = OsdConfig::default();
    let set = |metrics: Value| with_main(&base, |l| l["metrics"] = metrics);
    let c = patch(
        &base,
        set(json!([" gpu_power ", { "signal": " wt.speed ", "label": "  ", "unit": " km/h " }, { "metric": "cpu_load" }])),
    )
    .unwrap();
    let m = &main_layer(&c).metrics;
    assert_eq!(m[0], MetricSpec::Builtin("gpu_power".into()));
    assert_eq!(
        m[1],
        MetricSpec::Item(ItemSpec {
            signal: Some("wt.speed".into()),
            unit: Some("km/h".into()),
            ..ItemSpec::default()
        })
    );
    assert_eq!(m[2], MetricSpec::Builtin("cpu_load".into()), "nothing of its own: the plain id");
    // Styles and rules are tidied.
    let c = patch(
        &base,
        set(json!([{ "metric": "gpu_temp", "style": { "value_color": "#FFF", "value_size": 20 },
            "rules": [ { "op": ">=", "value": 80, "style": { "value_color": "#f00", "bold": true } } ] }])),
    )
    .unwrap();
    let MetricSpec::Item(t) = &main_layer(&c).metrics[0] else {
        panic!()
    };
    assert_eq!(t.style.value_color.as_deref(), Some("#ffffff"));
    assert_eq!(t.rules[0].style.value_color.as_deref(), Some("#ff0000"));
    let e = patch(&base, set(json!(["fps", "gpu_teleport"]))).unwrap_err();
    assert!(
        e.contains("metrics[1]") && e.contains("gpu_temp"),
        "lists what exists: {e}"
    );
    for bad in [
        json!({ "signal": "  " }),
        json!({ "signal": "x", "decimals": 4 }),
        json!({ "signal": "x", "label": "a label far longer than thirty-two characters" }),
        json!({ "signal": "x".repeat(200) }),
        json!({ "signal": "x", "metric": "fps" }),
        json!({ "label": "neither" }),
        json!({ "signal": "x", "style": { "value_color": "blue" } }),
        json!({ "signal": "x", "rules": [ { "op": ">", "value": 1, "style": { "value_size": 30 } } ] }),
        json!({ "signal": "x", "rules": [ { "op": "~", "value": 1 } ] }),
        json!({ "metric": "fps", "rules": vec![json!({ "op": ">", "value": 1 }); config::MAX_RULES + 1] }),
        json!(3),
    ] {
        let e = patch(&base, set(json!([bad.clone()]))).unwrap_err();
        assert!(e.contains("metrics[0]"), "{bad}: {e}");
    }
    let many: Vec<&str> = vec!["fps"; MAX_METRICS + 1];
    assert!(patch(&base, set(json!(many))).is_err());
}

#[test]
fn program_lists_are_tidied() {
    let base = OsdConfig::default();
    let c = patch(
        &base,
        json!({ "allow": [" cs2.exe ", "", "CS2", "eldenring"], "block": ["Discord.exe"], "show_on": "listed" }),
    )
    .unwrap();
    assert_eq!(c.allow, ["cs2.exe", "eldenring"], "cs2 and CS2.EXE are one program");
    assert_eq!((c.block.as_slice(), c.show_on), (&["Discord.exe".to_string()][..], ShowOn::Listed));
    assert!(patch(&base, json!({ "allow": ["x".repeat(65)] })).is_err());
    assert!(patch(&base, json!({ "block": [r"C:\Games\x.exe"] })).is_err());
    let many: Vec<String> = (0..=config::MAX_PROGRAMS).map(|i| format!("game{i}")).collect();
    assert!(patch(&base, json!({ "allow": many })).is_err());
}

#[test]
fn where_it_shows() {
    let fg = |process: &str, fullscreen: bool| Foreground {
        process: process.into(),
        fullscreen,
    };
    let mut c = OsdConfig::default();
    assert!(shows_over(&c, Some(&fg("explorer.exe", false))));
    assert!(shows_over(&c, None), "everywhere, also with nothing in front");
    c.show_on = ShowOn::Fullscreen;
    assert!(shows_over(&c, Some(&fg("cs2.exe", true))));
    assert!(!shows_over(&c, Some(&fg("chrome.exe", false))));
    assert!(!shows_over(&c, None));
    // The allow list counts whatever the window; the block list wins over both.
    c.allow = vec!["Chrome".into()];
    assert!(shows_over(&c, Some(&fg("chrome.exe", false))));
    c.block = vec!["CS2.exe".into(), "chrome.exe".into()];
    assert!(!shows_over(&c, Some(&fg("cs2.exe", true))));
    assert!(!shows_over(&c, Some(&fg("chrome.exe", false))));
    c.show_on = ShowOn::Listed;
    c.block.clear();
    assert!(shows_over(&c, Some(&fg("chrome.exe", false))));
    assert!(!shows_over(&c, Some(&fg("game.exe", true))), "only the listed ones");
    // A program Windows won't name matches no list.
    c.allow.push(String::new());
    assert!(!shows_over(&c, Some(&fg("", true))));
}

/// Which program is in front is looked up only while a list names one.
#[test]
fn the_program_in_front_is_named_only_for_the_lists() {
    let mut c = OsdConfig::default();
    assert!(!asks_which_program(&c));
    c.show_on = ShowOn::Fullscreen;
    assert!(!asks_which_program(&c), "the window's size is enough");
    c.block = vec!["cs2.exe".into()];
    assert!(asks_which_program(&c));
    c.block.clear();
    c.allow = vec!["chrome.exe".into()];
    assert!(asks_which_program(&c));
}

/* ───────────────────────── What it shows ───────────────────────── */

fn spec(list: Value) -> Vec<Item> {
    let specs: Vec<MetricSpec> = serde_json::from_value(list).unwrap();
    items(&specs)
}

fn cells(row: &Row) -> Vec<(String, String)> {
    match &row.content {
        Content::Cells(c) => c
            .iter()
            .map(|c| (c.value.clone(), c.unit.clone()))
            .collect(),
        Content::Note(n) => vec![(n.clone(), "note".into())],
        Content::Text { text, .. } | Content::Paragraph { text, .. } => vec![(text.clone(), "text".into())],
        Content::Bar { fraction, .. } => vec![(fraction.to_string(), "bar".into())],
        Content::Graph { heights, .. } => vec![(heights.len().to_string(), "graph".into())],
    }
}

fn style() -> TextStyle {
    TextStyle::default()
}

fn no_units(_: &str) -> Option<String> {
    None
}

fn pair(value: &str, unit: &str) -> (String, String) {
    (value.to_string(), unit.to_string())
}

#[test]
fn values_are_formatted_and_neighbours_share_a_row() {
    let items = spec(json!([
        "fps",
        "frame_time",
        "gpu_temp",
        "gpu_load",
        "gpu_vram",
        "cpu_temp",
        "ram_used"
    ]));
    let mut s = Sample {
        frames: Some(FrameStats {
            fps: 143.6,
            frame_time_ms: 6.96,
        }),
        ..Sample::default()
    };
    s.signals.insert("gpu.temp".into(), 61.5);
    s.signals.insert("gpu.load".into(), 97.94);
    s.signals.insert("cpu.temp".into(), 70.2);
    s.sensors.insert(Metric::GpuVram, 8.123);
    s.sensors.insert(Metric::RamUsed, 12.34);
    let block = build_block(&items, &s, &style(), Lang::En, no_units);
    let labels: Vec<&str> = block.rows.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["FPS", "GPU", "CPU", "RAM"]);
    assert_eq!(cells(&block.rows[0]), [pair("144", ""), pair("7.0", "ms")]);
    assert_eq!(
        cells(&block.rows[1]),
        [pair("62", "°C"), pair("98", "%"), pair("8.1", "GB")]
    );
    assert_eq!(cells(&block.rows[2]), [pair("70", "°C")]);
    assert_eq!(cells(&block.rows[3]), [pair("12.3", "GB")]);
    // Each number keeps room for its widest value.
    let Content::Cells(fps) = &block.rows[0].content else {
        panic!()
    };
    assert_eq!(
        (fps[0].widest.as_str(), fps[1].widest.as_str()),
        ("888", "88.8")
    );
}

#[test]
fn missing_values_show_dashes_and_sizes_fall_back_to_percent() {
    let items = spec(json!([
        "gpu_temp",
        "gpu_vram",
        "ram_used",
        "gpu_memory_clock"
    ]));
    let mut s = Sample::default();
    s.signals.insert("gpu.vram_load".into(), 41.6);
    s.signals.insert("mem.load".into(), 55.0);
    let block = build_block(&items, &s, &style(), Lang::En, no_units);
    assert_eq!(
        block.rows.len(),
        3,
        "GPU, RAM, then GPU again (the user's order)"
    );
    let gpu = cells(&block.rows[0]);
    assert_eq!(gpu[0], pair("--", "°C"));
    assert_eq!(gpu[1], pair("42", "%"), "VRAM in percent without its size");
    assert_eq!(cells(&block.rows[1]), [pair("55", "%")]);
    assert_eq!(cells(&block.rows[2]), [pair("--", "MHz")]);
}

#[test]
fn the_frame_rate_row_says_why_it_is_empty() {
    let items = spec(json!(["fps", "frame_time", "cpu_load"]));
    let s = Sample {
        frame_note: Some("needs RTSS or admin rights"),
        ..Sample::default()
    };
    let block = build_block(&items, &s, &style(), Lang::En, no_units);
    assert_eq!(block.rows.len(), 2);
    assert_eq!(
        block.rows[0].content,
        Content::Note("needs RTSS or admin rights".into())
    );
    assert_eq!(cells(&block.rows[1]), [pair("--", "%")]);
    // Measurable but nothing presenting (the desktop in front): dashes.
    let block = build_block(&items, &Sample::default(), &style(), Lang::En, no_units);
    assert_eq!(cells(&block.rows[0]), [pair("--", ""), pair("--", "ms")]);
}

#[test]
fn signals_by_name_get_their_own_rows() {
    let items = spec(json!([
        { "signal": "wt.speed", "label": "Speed", "unit": "km/h", "decimals": 0 },
        { "signal": "wt.throttle" },
        { "signal": "wt.altitude", "decimals": 9 },
        { "signal": "gone" }
    ]));
    let mut s = Sample::default();
    s.signals.insert("wt.speed".into(), 412.4);
    s.signals.insert("wt.throttle".into(), 0.756);
    s.signals.insert("wt.altitude".into(), 1234.56789);
    let unit_of = |name: &str| (name == "wt.throttle").then(|| "%".to_string());
    let block = build_block(&items, &s, &style(), Lang::En, unit_of);
    let rows: Vec<(String, Vec<(String, String)>)> = block
        .rows
        .iter()
        .map(|r| (r.label.clone(), cells(r)))
        .collect();
    assert_eq!(rows[0], ("Speed".to_string(), vec![pair("412", "km/h")]));
    assert_eq!(
        rows[1],
        ("wt.throttle".to_string(), vec![pair("0.76", "%")]),
        "unit from the catalog"
    );
    assert_eq!(rows[2].1, [pair("1234.568", "")], "at most three decimals");
    assert_eq!(rows[3].1, [pair("--", "")]);
}

#[test]
fn inks_come_from_the_style_the_item_and_its_first_rule() {
    let items = spec(json!([
        { "signal": "wt.speed", "label": "Speed",
          "style": { "value_color": "#ffffff", "label_color": "#ff0000" },
          "rules": [
            { "op": ">", "value": 1000, "style": { "value_color": "#ff0000", "bold": true } },
            { "op": ">", "value": 500, "style": { "value_color": "#ffff00" } }
          ] },
        { "metric": "gpu_temp", "label": "RTX 5090", "style": { "value_size": 22 } },
        "gpu_load",
        "cpu_temp"
    ]));
    let mut st = style();
    st.unit_color = "#123456".into();
    st.label_size = 14.0;
    let block_at = |speed: f64| {
        let mut s = Sample::default();
        s.signals.insert("wt.speed".into(), speed);
        s.signals.insert("gpu.temp".into(), 60.0);
        build_block(&items, &s, &st, Lang::En, no_units)
    };
    let value_ink = |b: &Block, row: usize, i: usize| match &b.rows[row].content {
        Content::Cells(c) => c[i].value_ink,
        other => panic!("{other:?}"),
    };
    let fast = block_at(1200.0);
    assert_eq!(value_ink(&fast, 0, 0).color, [255, 0, 0], "the first rule that holds");
    assert!(value_ink(&fast, 0, 0).bold);
    assert_eq!(fast.rows[0].label_ink.color, [255, 0, 0], "the item's own label colour");
    assert_eq!(fast.rows[0].label_ink.size, 14.0, "the style's size, linked");
    assert_eq!(value_ink(&block_at(700.0), 0, 0).color, [255, 255, 0], "the second rule");
    let slow = block_at(200.0);
    assert_eq!(value_ink(&slow, 0, 0).color, [255, 255, 255], "no rule: the item's colour");
    assert!(!value_ink(&slow, 0, 0).bold);
    // A built-in metric with a label starts a row the next of its group joins.
    let labels: Vec<&str> = slow.rows.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["Speed", "RTX 5090", "CPU"]);
    assert_eq!(cells(&slow.rows[1]).len(), 2);
    assert_eq!(value_ink(&slow, 1, 0).size, 22.0);
    assert_eq!(value_ink(&slow, 1, 1).size, 17.0, "its neighbour keeps the linked size");
    match &slow.rows[2].content {
        Content::Cells(c) => assert_eq!(c[0].unit_ink.color, [0x12, 0x34, 0x56]),
        other => panic!("{other:?}"),
    }
    // Without a value no rule holds.
    let none = build_block(&items, &Sample::default(), &st, Lang::En, no_units);
    assert_eq!(value_ink(&none, 0, 0).color, [255, 255, 255]);
}

#[test]
fn rules_compare_as_they_say() {
    let r = |op: Op, value: f64| Rule {
        op,
        value,
        style: ItemStyle::default(),
    };
    let first = |rules: &[Rule], v: f64| matching(rules, Some(v)).map(|r| r.op);
    assert_eq!(first(&[r(Op::Above, 10.0)], 10.0), None);
    assert_eq!(first(&[r(Op::AtLeast, 10.0)], 10.0), Some(Op::AtLeast));
    assert_eq!(first(&[r(Op::Below, 0.0)], -1.0), Some(Op::Below));
    assert_eq!(first(&[r(Op::AtMost, 5.0)], 5.0), Some(Op::AtMost));
    assert_eq!(first(&[r(Op::Equal, 1.0)], f64::from(1.0f32)), Some(Op::Equal));
    assert_eq!(first(&[r(Op::NotEqual, 1.0)], 2.0), Some(Op::NotEqual));
    assert_eq!(matching(&[r(Op::Above, 0.0)], Some(f64::NAN)).map(|r| r.op), None);
    assert!(matching(&[r(Op::Above, 0.0)], None).is_none());
}

#[test]
fn now_playing_and_volume_blocks() {
    let b = now_playing_block("A Song", "The Artist", &style(), None);
    assert_eq!(cells(&b.rows[0]), [pair("A Song", "text")]);
    assert_eq!(cells(&b.rows[1]), [pair("The Artist", "note")]);
    assert_eq!(b.cover, None);
    let b = now_playing_block("A Song", "The Artist", &style(), Some(candela_osd::Cover::Sample));
    assert_eq!(b.cover, Some(candela_osd::Cover::Sample));
    let b = now_playing_block(&"long ".repeat(30), "", &style(), None);
    assert_eq!(b.rows.len(), 1, "no artist row without one");
    let Content::Text { text, .. } = &b.rows[0].content else {
        panic!()
    };
    assert!(text.ends_with('…') && text.chars().count() <= 60, "{text}");
    let v = volume_block(0.456, false, &style(), Lang::En);
    assert_eq!(v.rows[0].label, "Volume");
    assert_eq!(cells(&v.rows[0]), [pair("46", "%")]);
    assert_eq!(cells(&v.rows[1]), [pair("0.46", "bar")]);
    let muted = volume_block(0.3, true, &style(), Lang::En);
    assert_eq!(muted.rows[0].label, "Muted");
    assert_eq!(clip("  short  ", 10), "short");
}

#[test]
fn candelas_own_labels_are_in_the_websites_language() {
    let items = spec(json!([ "fps", "fps_low_1", { "metric": "fps_low_01", "label": "Mine" }, "gpu_temp" ]));
    let labels = |lang| {
        let block = build_block(&items, &frame_times_sample(), &style(), lang, no_units);
        block.rows.into_iter().map(|r| r.label).collect::<Vec<_>>()
    };
    assert_eq!(labels(Lang::De), ["FPS", "1 % Low", "Mine", "GPU"]);
    assert_eq!(labels(Lang::Fr), ["FPS", "1 % bas", "Mine", "GPU"]);

    // The service's answer names the rows as the display draws them, and a sample is
    // in the language too.
    let app = App::new("words");
    lock(&app.state.config).appearance.language = "de".into();
    let row = view(&app.state, Vec::new(), true)["metrics"][2]["row"].clone();
    assert_eq!(row, "1 % Low");
    let cfg = lock(&app.state.config).osd.clone();
    let song = layer_block(&app.state, &cfg, &cfg.layers[1], Want::Picture { local: false }).unwrap();
    assert_eq!(cells(&song.rows[0]), [pair("Songtitel", "text")]);
}

#[test]
fn numbers_have_the_decimal_mark_of_the_websites_language() {
    let items = spec(json!(["ram_used", { "signal": "water.temp", "decimals": 1 }, { "signal": "flow" }, "gpu_temp"]));
    let sample = Sample { sensors: HashMap::from([(Metric::RamUsed, 4.24)]), signals: HashMap::from([("water.temp".into(), 31.5), ("flow".into(), 1.25)]), ..Sample::default() };
    let values = |lang| {
        let block = build_block(&items, &sample, &style(), lang, no_units);
        block.rows.iter().map(|r| cells(r)[0].0.clone()).collect::<Vec<_>>()
    };
    assert_eq!(values(Lang::En), ["4.2", "31.5", "1.25", "--"]);
    assert_eq!(values(Lang::De), ["4,2", "31,5", "1,25", "--"]);
}

#[test]
fn muting_moves_nothing_in_any_language() {
    let font = candela_lcd::render::text::Font::embedded();
    for lang in Lang::ALL {
        for line in [false, true] {
            let laid = |muted| {
                let block = Block { line, ..volume_block(0.45, muted, &style(), lang) };
                let laid = candela_osd::layout::lay_out(&block, &font, 1.0, true);
                let value = laid.texts.iter().find(|t| t.text == "45").unwrap().x;
                (laid.width, laid.height, value)
            };
            assert_eq!(laid(false), laid(true), "{lang:?}, one line: {line}");
        }
    }
}

fn reading(id: &str, hardware: &str, kind: SensorKind, label: &str, value: f64) -> SensorReading {
    SensorReading::new(id, hardware, kind, label, value)
}

#[test]
fn values_only_the_sensor_table_has_come_from_the_best_source() {
    use SensorKind as K;
    let readings = [
        reading(
            "hwinfo/f000-0/1000",
            "GPU [#0]: NVIDIA GeForce RTX 5090",
            K::Clock,
            "GPU Memory Clock",
            1750.0,
        ),
        reading(
            "hwinfo/f000-1/1000",
            "GPU [#1]: AMD Radeon(TM) Graphics",
            K::Clock,
            "GPU Memory Clock",
            2400.0,
        ),
        // Two NVIDIA cards: the one NVML counts first is on bus 9, not 10.
        reading(
            "nvml/pci-10-0-0/clock_memory",
            "NVIDIA GeForce RTX 3090",
            K::Clock,
            "Memory",
            9751.0,
        ),
        reading(
            "nvml/pci-9-0-0/clock_memory",
            "NVIDIA GeForce RTX 5090",
            K::Clock,
            "Memory",
            14001.0,
        ),
        reading(
            "lhm/gpu-nvidia/0/smalldata/2",
            "NVIDIA GeForce RTX 5090",
            K::Data,
            "GPU Memory Used",
            9.5,
        ),
        reading(
            "hwinfo/f000-0/2000",
            "GPU [#0]: NVIDIA GeForce RTX 5090",
            K::Data,
            "GPU Memory Allocated",
            f64::NAN,
        ),
        reading(
            "system/mem/used",
            "System memory",
            K::Data,
            "Physical memory used",
            21.7,
        ),
        reading(
            "hwinfo/f100-0/1",
            "System: ASUS",
            K::Data,
            "Physical Memory Used",
            22.0,
        ),
    ];
    assert_eq!(
        from_sensors(Metric::GpuMemoryClock, readings.iter()),
        Some(14001.0),
        "NVML first, its first card"
    );
    assert_eq!(
        from_sensors(
            Metric::GpuMemoryClock,
            readings.iter().filter(|r| !r.id.starts_with("nvml"))
        ),
        Some(1750.0),
        "then HWiNFO's first GPU, never the second"
    );
    assert_eq!(
        from_sensors(Metric::GpuVram, readings.iter()),
        Some(9.5),
        "a missing value is skipped"
    );
    assert_eq!(from_sensors(Metric::RamUsed, readings.iter()), Some(21.7));
    let amd = [reading(
        "hwmon/amdgpu-pci-0300/freq2",
        "AMD Radeon RX 7900 XTX",
        K::Clock,
        "Memory clock",
        1250.0,
    )];
    assert_eq!(
        from_sensors(Metric::GpuMemoryClock, amd.iter()),
        Some(1250.0)
    );
    assert_eq!(
        from_sensors(Metric::GpuTemp, readings.iter()),
        None,
        "signals carry the others"
    );
}

/// Windows with a Ryzen's integrated Radeon and an RX 7900 XTX, no NVIDIA card:
/// the memory clock from the GPU counters and the VRAM from ADL, of the card,
/// and HWiNFO's graphics card even where it lists the integrated GPU first.
#[test]
fn amd_on_windows_takes_the_graphics_card() {
    use SensorKind as K;
    let (igpu, card) = ("AMD Radeon(TM) Graphics (integrated)", "AMD Radeon RX 7900 XTX");
    let readings = [
        reading("d3dkmt/pci-21-0-0/clock_memory", igpu, K::Clock, "Memory", 3000.0),
        reading("d3dkmt/pci-21-0-0/vram_total", igpu, K::Data, "VRAM", 0.5),
        reading("adl/pci-21-0-0/vram_used", igpu, K::Data, "VRAM used", 0.3),
        reading("d3dkmt/pci-3-0-0/clock_memory", card, K::Clock, "Memory", 1249.0),
        reading("d3dkmt/pci-3-0-0/vram_total", card, K::Data, "VRAM", 24.0),
        reading("adl/pci-3-0-0/vram_used", card, K::Data, "VRAM used", 6.0),
        reading("hwinfo/e0-0/1", "GPU [#0]: AMD Radeon(TM) Graphics", K::Clock, "GPU Memory Clock", 3000.0),
        reading("hwinfo/e1-0/1", "GPU [#1]: AMD Radeon RX 7900 XTX", K::Clock, "GPU Memory Clock", 1250.0),
    ];
    assert_eq!(from_sensors(Metric::GpuMemoryClock, readings.iter()), Some(1249.0));
    assert_eq!(from_sensors(Metric::GpuVram, readings.iter()), Some(6.0));
    assert_eq!(
        from_sensors(Metric::GpuMemoryClock, readings.iter().filter(|r| r.id.starts_with("hwinfo/"))),
        Some(1250.0)
    );
}

#[test]
fn every_built_in_metric_is_complete() {
    for d in DEFS {
        assert!(
            !d.id.is_empty()
                && !d.group.is_empty()
                && !d.name.is_empty()
                && !d.description.is_empty()
        );
        assert!(
            d.widest
                .chars()
                .all(|c| c == '8' || c == '.' || c == '1' || c == '0'),
            "{}",
            d.id
        );
        assert_eq!(find_def(d.id).map(|f| f.metric), Some(d.metric));
    }
    let mut ids: Vec<&str> = DEFS.iter().map(|d| d.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), DEFS.len(), "ids are unique");
}

/* ───────────────────────── When it shows ───────────────────────── */

/// A service with its configuration in a folder of its own (no devices).
pub(super) struct App {
    pub(super) state: Arc<AppState>,
    dir: PathBuf,
}

impl App {
    pub(super) fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("candela-osd-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut cfg = Config::default();
        cfg.ensure_profiles();
        cfg.appearance.language = "en".into();
        let overrides = Overrides {
            no_hid: true,
            ..Default::default()
        };
        let state = AppState::new(cfg, dir.join("config.json"), overrides);
        Self { state, dir }
    }

    pub(super) fn set(&self, change: impl FnOnce(&mut OsdConfig)) {
        change(&mut lock(&self.state.config).osd);
    }

    /// Changes the main layer.
    fn main(&self, change: impl FnOnce(&mut LayerConfig)) {
        change(&mut lock(&self.state.config).osd.layers[0]);
    }

    pub(super) fn front(&self, front: Option<Foreground>) {
        *lock(&self.state.osd.fake_front) = Some(front);
    }

    pub(super) fn tick(&self, hidden: bool) -> Tick {
        tick(&Arc::downgrade(&self.state), &Context { hidden })
    }

    /// A request from this PC, or with `lan` from another computer.
    async fn call(
        &self,
        method: &str,
        uri: &str,
        body: Option<Value>,
        lan: bool,
    ) -> (StatusCode, Value) {
        let host = if lan {
            "192.168.1.20:7733"
        } else {
            "127.0.0.1:7733"
        };
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header("host", host);
        if body.is_some() {
            req = req.header("content-type", "application/json");
        }
        let mut req = req
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        let from: [u8; 4] = if lan { [192, 168, 1, 50] } else { [127, 0, 0, 1] };
        req.extensions_mut()
            .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((from, 50_000))));
        crate::web::pairing::pair_for_test(&self.state, &mut req);
        let resp = crate::web::router(Arc::clone(&self.state))
            .oneshot(req)
            .await
            .unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.state.shutdown.store(true, Ordering::SeqCst);
        self.state.osd.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn off_it_stops_and_on_it_shows_the_layers() {
    let app = App::new("tick-basic");
    assert!(
        app.tick(false).stop,
        "off: the windows close and the thread ends"
    );
    app.set(|c| c.enabled = true);
    app.main(|l| {
        l.metrics = serde_json::from_value(
            json!(["cpu_load", { "signal": "test.value", "label": "Test" }]),
        )
        .unwrap();
        l.anchor = Anchor::Center;
    });
    lock(&app.state.signals).set("test.value", 42.0);
    let t = app.tick(false);
    assert!(!t.stop);
    assert_eq!(t.views.len(), 1, "the other layers are off");
    let view = &t.views[0];
    assert_eq!(view.key, "main");
    let labels: Vec<&str> = view.scene.members[0].block.rows.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["CPU", "Test"]);
    assert_eq!(cells(&view.scene.members[0].block.rows[1]), [pair("42.0", "")]);
    assert_eq!(view.look.monitor, MonitorChoice::Foreground);
    assert_eq!(view.look.anchor, Anchor::Center);
    // Hidden with the key: no picture, but the thread stays.
    let t = app.tick(true);
    assert!(!t.stop && t.views.is_empty());
    // A layer switched off goes; nothing to show: nothing shows.
    app.main(|l| l.enabled = false);
    assert!(app.tick(false).views.is_empty());
    app.main(|l| {
        l.enabled = true;
        l.metrics.clear();
    });
    assert!(app.tick(false).views.is_empty());
}

#[test]
fn it_waits_for_a_window_it_shows_over() {
    let app = App::new("tick-front");
    app.set(|c| {
        c.enabled = true;
        c.show_on = ShowOn::Fullscreen;
    });
    app.front(Some(Foreground {
        process: "notepad.exe".into(),
        fullscreen: false,
    }));
    let t = app.tick(false);
    assert!(t.views.is_empty() && !t.stop);
    assert!(app.state.osd.waiting.load(Ordering::Relaxed));
    app.front(Some(Foreground {
        process: "cs2.exe".into(),
        fullscreen: true,
    }));
    assert_eq!(app.tick(false).views.len(), 1);
    assert!(!app.state.osd.waiting.load(Ordering::Relaxed));
    app.set(|c| c.block.push("cs2".into()));
    assert!(app.tick(false).views.is_empty(), "blocked");
    app.front(None);
    assert!(app.tick(false).views.is_empty(), "nothing in front");
}

#[test]
fn the_now_playing_layer_shows_on_a_new_song() {
    let app = App::new("tick-media");
    app.set(|c| {
        c.enabled = true;
        c.layers[0].enabled = false;
        c.layers[1].enabled = true;
    });
    let song = |title: &str, playing: bool| {
        let texts = app.state.audio.texts();
        texts.set(MEDIA_TITLE, title);
        texts.set(MEDIA_ARTIST, "Artist");
        lock(&app.state.signals).set(MEDIA_PLAYING, if playing { 1.0 } else { 0.0 });
    };
    song("First", true);
    assert!(app.tick(false).views.is_empty(), "what plays at the start isn't news");
    song("Second", true);
    let t = app.tick(false);
    assert_eq!(t.views.len(), 1);
    assert_eq!(t.views[0].key, "now_playing");
    assert_eq!(cells(&t.views[0].scene.members[0].block.rows[0]), [pair("Second", "text")]);
    // Paused: it goes; resumed: news again.
    song("Second", false);
    assert!(app.tick(false).views.is_empty());
    // Shown all the time while something plays.
    app.set(|c| c.layers[1].show = LayerShow::Always);
    song("Second", true);
    assert_eq!(app.tick(false).views.len(), 1);
    // Reading it counts as a use of the media session.
    assert!(app.state.audio.texts().demand(Duration::from_secs(5)).media);
    // Nothing playing at all: nothing.
    song("", false);
    assert!(app.tick(false).views.is_empty());
}

#[test]
fn a_preview_shows_every_layer_that_is_on() {
    let app = App::new("tick-preview");
    *lock(&app.state.osd.preview_until) = Some(Instant::now() + Duration::from_secs(5));
    app.set(|c| c.layers[2].enabled = true);
    let t = app.tick(false);
    assert!(!t.stop, "shown while off");
    let keys: Vec<&str> = t.views.iter().map(|v| v.key.as_str()).collect();
    // The volume layer shows where there is a volume (Windows with a sound device).
    if candela_audio::master_volume().is_some() {
        assert_eq!(keys, ["main", "volume", "notifications"]);
    } else {
        assert_eq!(keys, ["main", "notifications"]);
    }
    app.set(|c| {
        c.enabled = true;
        c.show_on = ShowOn::Listed;
    });
    assert!(
        !app.tick(true).views.is_empty(),
        "shown while hidden and over any window"
    );
    // Over: back to what the settings say.
    *lock(&app.state.osd.preview_until) = Some(Instant::now() - Duration::from_secs(1));
    assert!(app.tick(false).views.is_empty());
    app.set(|c| c.enabled = false);
    assert!(app.tick(false).stop);
}

#[test]
fn without_a_frame_rate_source_the_row_says_so() {
    let app = App::new("tick-frames");
    app.set(|c| c.enabled = true);
    app.main(|l| l.metrics = vec![MetricSpec::Builtin("fps".into())]);
    let view = app.tick(false).views.remove(0);
    if !candela_osd::SUPPORTED {
        assert_eq!(
            view.scene.members[0].block.rows[0].content,
            Content::Note("not on this system".into())
        );
        assert!(!app.state.osd.frame_helper.is_running(), "no frame-rate thread here");
    }
}

/// Lows and a graph as Windows' graphics events give them.
fn frame_times_sample() -> Sample {
    Sample {
        frames: Some(FrameStats {
            fps: 143.6,
            frame_time_ms: 6.96,
        }),
        lows: Some(Lows {
            low_1: 97.6,
            low_01: 71.2,
            frames: 1436,
        }),
        graph: Some(FrameGraph {
            points: vec![f32::NAN, 7.0, 7.0, 35.0],
            top_ms: 14.0,
        }),
        ..Sample::default()
    }
}

#[test]
fn the_lows_and_the_graph_have_rows_of_their_own() {
    let items = spec(json!([
        "fps",
        "frame_time",
        "fps_low_1",
        "fps_low_01",
        { "metric": "frame_graph", "label": "not shown",
          "rules": [ { "op": ">", "value": 33, "style": { "value_color": "#ff0000" } } ] },
        "gpu_temp"
    ]));
    let mut s = frame_times_sample();
    s.signals.insert("gpu.temp".into(), 61.5);
    let block = build_block(&items, &s, &style(), Lang::En, no_units);
    let labels: Vec<&str> = block.rows.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["FPS", "1% low", "0.1% low", "", "GPU"]);
    assert_eq!(cells(&block.rows[0]), [pair("144", ""), pair("7.0", "ms")]);
    assert_eq!(cells(&block.rows[1]), [pair("98", "")]);
    assert_eq!(cells(&block.rows[2]), [pair("71", "")]);
    let Content::Graph { heights, ink } = &block.rows[3].content else {
        panic!("{:?}", block.rows[3])
    };
    assert!(heights[0].is_nan());
    assert_eq!(&heights[1..], &[0.5, 0.5, 1.0]);
    // Its rules hold for the slowest frame shown: a 35 ms one turns it red.
    assert_eq!(ink.color, [255, 0, 0]);
    s.graph = Some(FrameGraph {
        points: vec![7.0; 4],
        top_ms: 14.0,
    });
    let calm = build_block(&items, &s, &style(), Lang::En, no_units);
    let Content::Graph { ink, .. } = &calm.rows[3].content else {
        panic!()
    };
    assert_eq!(ink.color, candela_osd::render::VALUE);
    // Neighbours of one row still share it; the lows' rows are their own.
    let items = spec(json!(["fps_low_1", "fps", "fps_low_01", "fps_low_01"]));
    let block = build_block(&items, &frame_times_sample(), &style(), Lang::En, no_units);
    let labels: Vec<&str> = block.rows.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["1% low", "FPS", "0.1% low"]);
    assert_eq!(cells(&block.rows[2]), [pair("71", ""), pair("71", "")]);
}

#[test]
fn notes_about_the_frame_rate_show_once() {
    let items = spec(json!(["fps", "fps_low_1", "fps_low_01", "frame_graph", "cpu_load"]));
    // Nothing measures the frame rate: one note, the rest of the frame rate left out.
    let s = Sample {
        frame_note: Some("needs RTSS or admin rights"),
        ..Sample::default()
    };
    let block = build_block(&items, &s, &style(), Lang::En, no_units);
    assert_eq!(block.rows.len(), 2);
    assert_eq!(block.rows[0].label, "FPS");
    assert_eq!(cells(&block.rows[0]), [pair("needs RTSS or admin rights", "note")]);
    assert_eq!(block.rows[1].label, "CPU");
    // RTSS gives the frame rate but not each frame's time.
    let rtss = Sample {
        frames: Some(FrameStats {
            fps: 120.0,
            frame_time_ms: 8.3,
        }),
        lows_note: Some("not with RTSS"),
        ..Sample::default()
    };
    let block = build_block(&items, &rtss, &style(), Lang::En, no_units);
    let labels: Vec<&str> = block.rows.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["FPS", "1% low", "CPU"]);
    assert_eq!(cells(&block.rows[0]), [pair("120", "")]);
    assert_eq!(cells(&block.rows[1]), [pair("not with RTSS", "note")]);
    // The graph alone says it under a label of its own.
    let block = build_block(&spec(json!(["frame_graph"])), &rtss, &style(), Lang::En, no_units);
    assert_eq!(block.rows[0].label, "Frame times");
    assert_eq!(cells(&block.rows[0]), [pair("not with RTSS", "note")]);
    // Measured, the lows not there yet (the first second): dashes, an empty graph.
    let first = Sample {
        frames: rtss.frames,
        ..Sample::default()
    };
    let block = build_block(&items, &first, &style(), Lang::En, no_units);
    assert_eq!(cells(&block.rows[1]), [pair("--", "")]);
    assert_eq!(cells(&block.rows[2]), [pair("--", "")]);
    assert_eq!(cells(&block.rows[3]), [pair("0", "graph")]);
}

#[test]
fn the_lows_come_and_go_as_signals() {
    let app = App::new("publish-lows");
    let lows = Lows {
        low_1: 97.5,
        low_01: 71.25,
        frames: 1440,
    };
    assert!(publish_lows(&app.state, Some(lows), false));
    assert_eq!(lock(&app.state.signals).get(FPS_LOW_1_SIGNAL), Some(97.5));
    assert_eq!(lock(&app.state.signals).get(FPS_LOW_01_SIGNAL), Some(71.25));
    // RTSS took over: the lows go, the frame rate stays.
    assert!(publish(&app.state, Some(FrameStats { fps: 120.0, frame_time_ms: 8.3 }), true));
    assert!(!publish_lows(&app.state, None, true));
    assert_eq!(lock(&app.state.signals).get(FPS_LOW_1_SIGNAL), None);
    assert_eq!(lock(&app.state.signals).get(FPS_LOW_01_SIGNAL), None);
    assert_eq!(lock(&app.state.signals).get(FPS_SIGNAL), Some(120.0));
    // The thread ending takes them all.
    assert!(publish_lows(&app.state, Some(lows), false));
    assert!(!publish(&app.state, None, true));
    assert_eq!(lock(&app.state.signals).get(FPS_LOW_1_SIGNAL), None);
    // The catalog has them where the frame rate can be measured.
    let names: Vec<String> = signal_catalog().into_iter().map(|d| d.name).collect();
    if candela_osd::SUPPORTED {
        assert!(names.contains(&FPS_LOW_1_SIGNAL.to_string()) && names.contains(&FPS_LOW_01_SIGNAL.to_string()));
    } else {
        assert!(names.is_empty());
    }
}

#[test]
fn frame_rate_signals_come_and_go_with_measurements() {
    let app = App::new("publish");
    let stats = FrameStats {
        fps: 144.0,
        frame_time_ms: 6.94,
    };
    assert!(publish(&app.state, Some(stats), false));
    assert_eq!(lock(&app.state.signals).get(FPS_SIGNAL), Some(144.0));
    assert_eq!(lock(&app.state.signals).get(FRAME_TIME_SIGNAL), Some(6.94));
    assert!(!publish(&app.state, None, true));
    assert_eq!(lock(&app.state.signals).get(FPS_SIGNAL), None);
    assert_eq!(lock(&app.state.signals).get(FRAME_TIME_SIGNAL), None);
}

/* ───────────────────────── Routes ───────────────────────── */

#[tokio::test]
async fn the_page_gets_settings_status_and_choices() {
    let app = App::new("route-get");
    let (status, v) = app.call("GET", "/api/osd", None, false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["supported"], candela_osd::SUPPORTED);
    assert_eq!(v["settings"]["enabled"], false);
    assert_eq!(v["settings"]["hotkey"], "Ctrl+Shift+O");
    assert_eq!(v["settings"]["layers"][0]["metrics"][0], "fps");
    assert_eq!(v["settings"]["show_on"], "all");
    assert_eq!(v["status"]["running"], false);
    assert!(v["status"]["preview_s"].is_null());
    assert_eq!(v["frame_rate"]["measuring"], false);
    let metrics = v["metrics"].as_array().unwrap();
    assert_eq!(metrics.len(), DEFS.len());
    for m in metrics {
        for key in ["id", "group", "name", "description", "unit"] {
            assert!(m[key].is_string(), "{key} in {m}");
        }
    }
    let row = |id: &str| metrics.iter().find(|m| m["id"] == id).unwrap()["row"].clone();
    assert_eq!((row("fps"), row("fps_low_1"), row("frame_graph")), (json!("FPS"), json!("1% low"), Value::Null));
    assert!(v["monitors"].is_array());
    assert!(v["known_programs"].is_array());
    assert_eq!(v["limits"]["layers"], MAX_LAYERS);
    // Another computer doesn't learn what runs in front here or the rules' programs.
    lock(&app.state.config)
        .games
        .auto_profiles
        .push(serde_json::from_value(json!({ "process": "cs2.exe", "profile": "Gaming" })).unwrap());
    *lock(&app.state.osd.fake_front) = Some(Some(Foreground {
        process: "cs2.exe".into(),
        fullscreen: true,
    }));
    let (_, here) = app.call("GET", "/api/osd", None, false).await;
    assert_eq!(here["known_programs"], json!(["cs2.exe"]));
    assert_eq!(here["foreground"]["process"], "cs2.exe");
    *lock(&app.state.osd.frames) = Some(candela_osd::Reading {
        pid: Some(4242),
        process: Some("cs2.exe".into()),
        ..Default::default()
    });
    let (_, here) = app.call("GET", "/api/osd", None, false).await;
    assert_eq!(here["frame_rate"]["process"], "cs2.exe");
    let (status, there) = app.call("GET", "/api/osd", None, true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(there["known_programs"], json!([]));
    assert!(there["foreground"].is_null());
    assert!(there["frame_rate"]["process"].is_null());
    assert!(there["frame_rate"]["pid"].is_null());
    *lock(&app.state.osd.fake_front) = None;
    if !candela_osd::SUPPORTED {
        assert_eq!(v["note"], candela_osd::NOT_SUPPORTED);
        assert_eq!(v["frame_rate"]["problem"], candela_osd::NOT_SUPPORTED);
        assert!(v["signals"].as_array().unwrap().is_empty());
        assert!(v["monitors"].as_array().unwrap().is_empty());
    }
}

#[tokio::test]
async fn settings_are_changed_and_saved_from_this_pc_only() {
    let app = App::new("route-put");
    let mut layers = serde_json::to_value(&OsdConfig::default().layers).unwrap();
    layers[0]["anchor"] = json!("top_right");
    layers[0]["metrics"] = json!(["fps", "gpu_power"]);
    layers[0]["line"] = json!(true);
    let body = json!({ "enabled": true, "hotkey": "alt+f10", "show_on": "fullscreen", "layers": layers });
    let (status, _) = app.call("PUT", "/api/osd", Some(body.clone()), true).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "not from another computer");
    assert!(!lock(&app.state.config).osd.enabled);
    let (status, v) = app.call("PUT", "/api/osd", Some(body), false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["settings"]["hotkey"], "Alt+F10");
    assert_eq!(v["settings"]["layers"][0]["anchor"], "top_right");
    assert_eq!(v["settings"]["layers"][0]["metrics"], json!(["fps", "gpu_power"]));
    assert_eq!(v["settings"]["show_on"], "fullscreen");
    let saved = Config::load(&app.state.config_path).unwrap();
    assert!(saved.osd.enabled && saved.osd.hotkey == "Alt+F10" && saved.osd.layers[0].line);
    // Refused changes change nothing.
    for bad in [
        json!({ "hotkey": "Q" }),
        json!({ "layers": [{ "id": "main", "metrics": ["nope"] }] }),
        json!({ "colour": "red" }),
    ] {
        let (status, v) = app.call("PUT", "/api/osd", Some(bad.clone()), false).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {v}");
        assert!(v["error"].is_string());
    }
    assert_eq!(lock(&app.state.config).osd.hotkey, "Alt+F10");
    if !candela_osd::SUPPORTED {
        assert!(!v_running(&app).await, "nothing runs where there is no OSD");
    }
}

async fn v_running(app: &App) -> bool {
    let (_, v) = app.call("GET", "/api/osd", None, false).await;
    v["status"]["running"].as_bool().unwrap()
}

#[tokio::test]
async fn the_preview_is_for_this_pc() {
    let app = App::new("route-preview");
    let (status, _) = app.call("POST", "/api/osd/preview", None, true).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, v) = app
        .call(
            "POST",
            "/api/osd/preview",
            Some(json!({ "seconds": "soon" })),
            false,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    let (status, v) = app.call("POST", "/api/osd/preview", None, false).await;
    if candela_osd::SUPPORTED {
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["seconds"], PREVIEW_S);
    } else {
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(v["error"], candela_osd::NOT_SUPPORTED);
    }
}

#[tokio::test]
async fn the_frame_rate_signals_are_in_the_catalog_where_they_exist() {
    let app = App::new("route-signals");
    let (status, v) = app.call("GET", "/api/signals", None, false).await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<&str> = v["catalog"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["name"].as_str())
        .collect();
    assert_eq!(names.contains(&FPS_SIGNAL), candela_osd::SUPPORTED);
    assert_eq!(names.contains(&FRAME_TIME_SIGNAL), candela_osd::SUPPORTED);
}

#[tokio::test]
async fn the_page_gets_each_layer_as_a_picture() {
    let app = App::new("route-picture");
    // Without the frame rate, whose text changes when Windows doesn't let it be measured.
    lock(&app.state.config).osd.layers[0].metrics = serde_json::from_value(json!(["cpu_load", "gpu_load"])).unwrap();
    lock(&app.state.signals).set("cpu.load", 37.0);
    lock(&app.state.signals).set("gpu.load", 52.0);
    let get = |uri: &'static str| {
        let state = Arc::clone(&app.state);
        async move {
            let mut req = Request::builder()
                .uri(uri)
                .header("host", "127.0.0.1:7733")
                .body(Body::empty())
                .unwrap();
            req.extensions_mut()
                .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 50_000))));
            crate::web::pairing::pair_for_test(&state, &mut req);
            crate::web::router(state).oneshot(req).await.unwrap()
        }
    };
    let resp = get("/api/osd/layers/main/picture").await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()["content-type"], "image/png");
    let size = resp.headers()["x-candela-size"].to_str().unwrap().to_string();
    let (w, h) = size.split_once('x').unwrap();
    let (w, h): (u32, u32) = (w.parse().unwrap(), h.parse().unwrap());
    assert!(w > 40 && h > 40, "{size}");
    let png = axum::body::to_bytes(resp.into_body(), 1 << 22).await.unwrap();
    assert_eq!(&png[1..4], b"PNG");
    let png_w = u32::from_be_bytes(png[16..20].try_into().unwrap());
    assert_eq!(png_w, w, "at scale 1 the picture has the size at 100 %");
    // Twice the scale: twice the pixels, the same size at 100 %.
    let resp = get("/api/osd/layers/main/picture?scale=2").await;
    assert_eq!(resp.headers()["x-candela-size"].to_str().unwrap(), size);
    let png = axum::body::to_bytes(resp.into_body(), 1 << 22).await.unwrap();
    let png_w2 = u32::from_be_bytes(png[16..20].try_into().unwrap());
    assert!((png_w2 as i64 - 2 * w as i64).abs() <= 4, "{png_w2} vs {w}");
    // In one line it is as tall as one of its two rows, and wider.
    lock(&app.state.config).osd.layers[0].line = true;
    let resp = get("/api/osd/layers/main/picture").await;
    let (lw, lh) = resp.headers()["x-candela-size"].to_str().unwrap().split_once('x').unwrap();
    let (lw, lh): (u32, u32) = (lw.parse().unwrap(), lh.parse().unwrap());
    assert!(lw > w && lh < h, "{lw}x{lh} vs {size}");
    // Layers that show on change draw a sample when nothing plays, also when off.
    assert_eq!(get("/api/osd/layers/now_playing/picture").await.status(), StatusCode::OK);
    assert_eq!(get("/api/osd/layers/volume/picture").await.status(), StatusCode::OK);
    assert_eq!(get("/api/osd/layers/notifications/picture").await.status(), StatusCode::OK);
    assert_eq!(get("/api/osd/layers/nope/picture").await.status(), StatusCode::NOT_FOUND);
}

#[test]
fn another_computer_sees_a_sample_song_and_volume() {
    let app = App::new("picture-remote");
    let texts = app.state.audio.texts();
    texts.set(MEDIA_TITLE, "Private song");
    texts.set(MEDIA_ARTIST, "Someone");
    lock(&app.state.signals).set(MEDIA_PLAYING, 1.0);
    let cfg = lock(&app.state.config).osd.clone();
    let song = |local| layer_block(&app.state, &cfg, &cfg.layers[1], Want::Picture { local }).unwrap();
    assert_eq!(cells(&song(true).rows[0]), [pair("Private song", "text")]);
    assert_eq!(cells(&song(false).rows[0]), [pair("Song title", "text")]);
    let there = layer_block(&app.state, &cfg, &cfg.layers[2], Want::Picture { local: false }).unwrap();
    let sample = volume_block(0.5, false, &cfg.style, Lang::En);
    assert_eq!(format!("{:?}", there.rows), format!("{:?}", sample.rows));
}

/// A cover of `side` pixels in one colour, as dashboards get it.
fn cover_picture(w: u32, h: u32, rgb: [u8; 3]) -> Arc<candela_lcd::picture::Picture> {
    let px = [rgb[0], rgb[1], rgb[2], 255].repeat((w * h) as usize);
    Arc::new(candela_lcd::picture::Picture::still(w, h, px).unwrap())
}

#[test]
fn the_song_shows_its_cover_and_the_picture_a_sample_without_one() {
    use candela_osd::Cover;
    let app = App::new("cover");
    let texts = app.state.audio.texts();
    texts.set(MEDIA_TITLE, "A song");
    texts.set(MEDIA_ARTIST, "Someone");
    lock(&app.state.signals).set(MEDIA_PLAYING, 1.0);
    let mut cfg = lock(&app.state.config).osd.clone();
    assert!(cfg.layers[1].cover, "on by default");
    let block = |cfg: &OsdConfig, want| layer_block(&app.state, cfg, &cfg.layers[1], want).unwrap();
    // No cover: the overlay looks as without the option, the page's picture has a sample square.
    assert_eq!(block(&cfg, Want::Overlay { force: true }).cover, None);
    assert_eq!(block(&cfg, Want::Picture { local: true }).cover, Some(Cover::Sample));
    // A wide cover: cut to its middle square, at most 128 px, the same one each time.
    texts.set_art(Some(cover_picture(640, 360, [200, 40, 40])));
    let art = texts.media_art().unwrap();
    assert_eq!((art.picture.width, art.picture.height), (128, 128));
    let Some(Cover::Picture(p)) = block(&cfg, Want::Overlay { force: true }).cover else {
        panic!("no cover")
    };
    assert!(Arc::ptr_eq(&p, &art.picture));
    assert_eq!(block(&cfg, Want::Picture { local: true }).cover, Some(Cover::Picture(Arc::clone(&art.picture))));
    // Another computer gets the sample; the option off, none.
    assert_eq!(block(&cfg, Want::Picture { local: false }).cover, Some(Cover::Sample));
    cfg.layers[1].cover = false;
    assert_eq!(block(&cfg, Want::Picture { local: true }).cover, None);
    assert_eq!(block(&cfg, Want::Picture { local: false }).cover, None);
    // The cover is drawn left of the text: the picture is wider than without it.
    let mut font = candela_lcd::render::text::Font::embedded();
    let with = candela_osd::layout::lay_out(&now_playing_block("A song", "Someone", &cfg.style, Some(Cover::Sample)), &font, 1.0, true);
    let without = candela_osd::layout::lay_out(&now_playing_block("A song", "Someone", &cfg.style, None), &font, 1.0, true);
    assert!(with.width > without.width && with.height == without.height);
    assert!(candela_osd::render::render(&with, &mut font, true).is_some());
}

#[test]
fn small_covers_have_a_key_of_their_pixels() {
    use crate::audio::{ART_SIDE, MediaArt};
    let a = MediaArt::of(&cover_picture(300, 300, [1, 2, 3])).unwrap();
    let b = MediaArt::of(&cover_picture(300, 300, [1, 2, 3])).unwrap();
    let c = MediaArt::of(&cover_picture(300, 300, [9, 2, 3])).unwrap();
    assert_eq!(a.key, b.key, "the same picture, the same key");
    assert_ne!(a.key, c.key);
    assert_eq!(a.picture.width, ART_SIDE);
    // Small ones aren't made larger; tall ones lose top and bottom.
    let small = MediaArt::of(&cover_picture(40, 90, [5, 5, 5])).unwrap();
    assert_eq!((small.picture.width, small.picture.height), (40, 40));
    let png = a.png();
    assert_eq!(&png[1..4], b"PNG");
    assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), ART_SIDE);
}

#[tokio::test]
async fn the_website_gets_the_cover_by_its_key() {
    let app = App::new("route-art");
    let get = |uri: String| {
        let state = Arc::clone(&app.state);
        async move {
            let mut req = Request::builder()
                .uri(uri)
                .header("host", "127.0.0.1:7733")
                .body(Body::empty())
                .unwrap();
            req.extensions_mut()
                .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 50_000))));
            crate::web::pairing::pair_for_test(&state, &mut req);
            crate::web::router(state).oneshot(req).await.unwrap()
        }
    };
    let json = |resp: axum::response::Response| async move {
        let b = axum::body::to_bytes(resp.into_body(), 1 << 22).await.unwrap();
        serde_json::from_slice::<Value>(&b).unwrap()
    };
    // Nothing plays: no key, no picture.
    assert_eq!(json(get("/api/audio".into()).await).await["media"]["art"], Value::Null);
    assert_eq!(get("/api/media/art".into()).await.status(), StatusCode::NOT_FOUND);
    app.state.audio.texts().set_art(Some(cover_picture(200, 200, [10, 120, 200])));
    let key = json(get("/api/audio".into()).await).await["media"]["art"].as_str().unwrap().to_string();
    let resp = get(format!("/api/media/art?v={key}")).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()["content-type"], "image/png");
    assert_eq!(resp.headers()["cache-control"], "private, max-age=31536000, immutable");
    assert_eq!(resp.headers()["etag"].to_str().unwrap(), format!("\"{key}\""));
    let png = axum::body::to_bytes(resp.into_body(), 1 << 22).await.unwrap();
    assert_eq!(&png[1..4], b"PNG");
    // Asked without the key, or an old one: the cover now, not kept.
    let resp = get("/api/media/art?v=old".into()).await;
    assert_eq!(resp.headers()["cache-control"], "no-store");
    app.state.audio.texts().set_art(None);
    assert_eq!(get(format!("/api/media/art?v={key}")).await.status(), StatusCode::NOT_FOUND);
}

/* ───────────────────────── Groups, backgrounds and programs ───────────────────────── */

fn front_of(process: &str) -> Option<Foreground> {
    Some(Foreground { process: process.into(), fullscreen: true })
}

#[test]
fn a_layer_of_earlier_versions_keeps_its_plate_or_bare_text() {
    let c: OsdConfig = serde_json::from_value(json!({ "layers": [
        { "id": "a", "plate": false },
        { "id": "b", "plate": true },
        { "id": "c" },
        { "id": "d", "plate": false, "background": { "plate": true, "radius": 2 } },
    ] }))
    .unwrap();
    let bg: Vec<&super::config::Background> = c.layers.iter().map(|l| &l.background).collect();
    assert!(!bg[0].plate && bg[0].edge == super::config::EdgeKind::Outline && bg[0].padding == 2.0);
    assert!(bg[1].plate && bg[1].padding == 8.0 && bg[1].edge == super::config::EdgeKind::None);
    assert_eq!(bg[1], bg[2]);
    assert!(bg[3].plate && bg[3].radius == 2.0, "today's background wins");
    // Written back as a background only.
    let v = serde_json::to_value(&c).unwrap();
    assert!(v["layers"][0].get("plate").is_none());
    assert_eq!(v["layers"][0]["background"]["plate"], false);
    assert!(c.groups.is_empty());
    assert_eq!(c.refresh_ms, 250);
    // The standard plate is the overlay's.
    assert_eq!(c.layers[2].background.backdrop(), candela_osd::Backdrop::plate());
}

#[test]
fn groups_and_backgrounds_are_checked() {
    let base = OsdConfig::default();
    let ok = patch(&base, json!({
        "groups": [{ "id": "g1", "name": " Racing ", "gap": 300, "scale": 9, "opacity": 0,
                     "when": "group", "programs": ["acc.exe", "ACC", " "],
                     "background": { "plate": true, "color": "#abc", "opacity": 2, "radius": 99,
                                     "padding": -4, "border_width": 3.3, "edge": "shadow" } }],
        "layers": [{ "id": "main", "group": "g1", "when": "except", "programs": ["x.exe"] }],
        "refresh_ms": 640,
    }))
    .unwrap();
    let g = &ok.groups[0];
    assert_eq!(g.name, "Racing");
    assert_eq!((g.gap, g.scale, g.opacity), (MAX_GAP, 3.0, 0.2));
    assert_eq!(g.when, When::Always, "a group has no group to follow");
    assert_eq!(g.programs, ["acc.exe"]);
    let b = &g.background;
    assert_eq!((b.color.as_str(), b.opacity, b.radius, b.padding, b.border_width), ("#aabbcc", 1.0, 24.0, 0.0, 3.5));
    assert_eq!(ok.layers[0].group, "g1");
    assert_eq!(ok.layers[0].when, When::Except);
    assert_eq!(ok.refresh_ms, 750);
    assert_eq!(patch(&base, json!({ "refresh_ms": 1 })).unwrap().refresh_ms, 250);
    // A layer naming no group there is, ids twice, too many, a bad colour.
    let e = patch(&base, json!({ "layers": [{ "id": "main", "group": "nope" }] })).unwrap_err();
    assert!(e.contains("no group \"nope\""), "{e}");
    let e = patch(&base, json!({ "groups": [{ "id": "a" }, { "id": "a" }] })).unwrap_err();
    assert!(e.contains("used twice"), "{e}");
    let many: Vec<Value> = (0..=MAX_GROUPS).map(|i| json!({ "id": format!("g{i}") })).collect();
    assert!(patch(&base, json!({ "groups": many })).unwrap_err().contains("at most"));
    let e = patch(&base, json!({ "groups": [{ "id": "a", "background": { "color": "red" } }] })).unwrap_err();
    assert!(e.contains("colour"), "{e}");
    assert!(patch(&base, json!({ "groups": [{ "id": "a b" }] })).is_err());
}

#[test]
fn layers_and_groups_show_over_the_programs_they_name() {
    let mut c = OsdConfig {
        groups: vec![GroupConfig { id: "race".into(), when: When::Only, programs: vec!["acc.exe".into()], ..GroupConfig::default() }],
        ..OsdConfig::default()
    };
    let layer = |id: &str, group: &str, when: When, programs: &[&str]| LayerConfig {
        id: id.into(),
        group: group.into(),
        when,
        programs: programs.iter().map(|p| p.to_string()).collect(),
        ..LayerConfig::metrics(id, id)
    };
    c.layers = vec![
        layer("in_group", "race", When::Group, &[]),
        layer("always_in_group", "race", When::Always, &[]),
        layer("alone", "", When::Group, &[]),
        layer("not_in_cs", "", When::Except, &["cs2"]),
        layer("only_cs", "", When::Only, &["cs2.exe"]),
    ];
    let over = |p: Option<Foreground>| -> Vec<&str> {
        c.layers.iter().filter(|l| layer_shows_over(&c, l, p.as_ref(), false)).map(|l| l.id.as_str()).collect()
    };
    assert_eq!(over(front_of("ACC.exe")), ["in_group", "always_in_group", "alone", "not_in_cs"]);
    assert_eq!(over(front_of("cs2.exe")), ["always_in_group", "alone", "only_cs"]);
    assert_eq!(over(None), ["always_in_group", "alone", "not_in_cs"]);
    // A program a group or layer shows only over is let through like `allow`.
    c.show_on = ShowOn::Listed;
    assert!(shows_over(&c, front_of("acc").as_ref()));
    assert!(shows_over(&c, front_of("cs2.exe").as_ref()));
    assert!(!shows_over(&c, front_of("notepad.exe").as_ref()));
    c.block.push("cs2.exe".into());
    assert!(!shows_over(&c, front_of("cs2.exe").as_ref()), "block wins");
    // Naming programs makes the program in front worth asking for.
    let plain = OsdConfig::default();
    assert!(!asks_which_program(&plain));
    assert!(asks_which_program(&OsdConfig { block: Vec::new(), ..c.clone() }));
}

/// "Fullscreen and games": a window that fills its monitor, a known game in a
/// window; it narrows what `show_on` and the block list allow, never widens it.
#[test]
fn a_layer_or_group_can_show_only_in_fullscreen_and_games() {
    let app = App::new("tick-games");
    app.set(|c| {
        c.enabled = true;
        c.groups = vec![
            GroupConfig { id: "hud".into(), when: When::Games, ..GroupConfig::default() },
            GroupConfig { id: "sub".into(), parent: "hud".into(), when: When::Group, ..GroupConfig::default() },
            GroupConfig { id: "all".into(), ..GroupConfig::default() },
            GroupConfig { id: "all_sub".into(), parent: "all".into(), when: When::Games, ..GroupConfig::default() },
        ];
        let layer = |id: &str, group: &str, when: When| {
            let mut l = LayerConfig::metrics(id, id);
            l.metrics = serde_json::from_value(json!(["cpu_load"])).unwrap();
            l.group = group.into();
            l.when = when;
            l
        };
        c.layers = vec![
            layer("free", "", When::Always),
            layer("games", "", When::Games),
            layer("in_hud", "hud", When::Group),
            layer("in_sub", "sub", When::Group),
            layer("in_all", "all", When::Always),
            layer("in_all_sub", "all_sub", When::Group),
        ];
    });
    lock(&app.state.signals).set("cpu.load", 37.0);
    let shown = || -> Vec<String> {
        app.tick(false).views.iter().flat_map(members).collect()
    };
    fn members(v: &View) -> Vec<String> {
        v.scene
            .members
            .iter()
            .flat_map(|m| match &m.group {
                Some(g) => g.members.iter().map(|x| x.key.clone()).collect(),
                None => vec![m.key.clone()],
            })
            .collect()
    }
    let windowed = |p: &str| Some(Foreground { process: p.into(), fullscreen: false });
    let everything = ["free", "games", "in_hud", "in_sub", "in_all", "in_all_sub"];
    app.front(front_of("anything.exe"));
    assert_eq!(shown(), everything, "fullscreen");
    app.front(windowed(&candela_games::WAR_THUNDER_PROCESS.to_uppercase()));
    assert_eq!(shown(), everything, "a known game in a window");
    app.front(windowed("notepad.exe"));
    assert_eq!(shown(), ["free", "in_all"], "another program in a window");
    app.front(windowed(""));
    assert_eq!(shown(), ["free", "in_all"], "a program that can't be named");
    app.front(None);
    assert_eq!(shown(), ["free", "in_all"], "nothing in front");
    // A game of an automatic profile rule counts too.
    lock(&app.state.config).games.auto_profiles =
        serde_json::from_value(json!([{ "process": "mygame.exe", "profile": "Default" }])).unwrap();
    app.front(windowed("mygame.exe"));
    assert_eq!(shown(), everything);
    // The block list wins, and `show_on` stays as it is.
    app.set(|c| c.block = vec!["mygame.exe".into()]);
    assert!(shown().is_empty(), "blocked");
    app.set(|c| {
        c.block.clear();
        c.show_on = ShowOn::Listed;
    });
    assert!(shown().is_empty(), "not a program named");
    app.front(front_of("mygame.exe"));
    assert!(shown().is_empty(), "nor in fullscreen");
    app.set(|c| c.show_on = ShowOn::Fullscreen);
    app.front(windowed("mygame.exe"));
    assert!(shown().is_empty(), "fullscreen windows only");
}

#[test]
fn games_need_the_program_in_front_only_while_something_that_is_on_asks() {
    let mut c = OsdConfig::default();
    c.layers[0].when = When::Games;
    assert!(asks_which_program(&c));
    c.layers[0].enabled = false;
    assert!(!asks_which_program(&c), "the layer is off");
    c.groups = vec![GroupConfig { id: "g".into(), when: When::Games, ..GroupConfig::default() }];
    assert!(asks_which_program(&c));
    c.groups[0].enabled = false;
    assert!(!asks_which_program(&c), "the group is off");
}

#[test]
fn a_preview_as_a_program_counts_as_a_game_and_as_any_other_does_not() {
    let app = App::new("tick-preview-games");
    app.set(|c| {
        c.groups = vec![GroupConfig { id: "hud".into(), when: When::Games, ..GroupConfig::default() }];
        c.layers.truncate(1);
        c.layers[0].group = "hud".into();
    });
    let shown = |program: Option<&str>| {
        preview(&app.state, 5, program.map(str::to_string));
        app.tick(false).views.len()
    };
    assert_eq!((shown(None), shown(Some("acc.exe")), shown(Some("-"))), (1, 1, 0));
    *lock(&app.state.osd.preview_until) = None;
    let parts = |program| group_picture(&app.state, "hud", 1.0, true, program).unwrap().parts;
    let drawn = |program| parts(program).iter().any(|p| p.key == "main");
    assert!(drawn(None) && drawn(Some("acc.exe")) && !drawn(Some("-")));
}

#[test]
fn a_group_is_one_window_of_its_layers_in_order() {
    let app = App::new("tick-groups");
    lock(&app.state.signals).set("cpu.load", 37.0);
    app.set(|c| {
        c.enabled = true;
        c.refresh_ms = 500;
        c.groups = vec![GroupConfig {
            id: "hud".into(),
            anchor: Anchor::TopRight,
            offset: [20, 30],
            when: When::Only,
            programs: vec!["acc.exe".into()],
            ..GroupConfig::default()
        }];
        let mut second = LayerConfig::metrics("second", "Second");
        second.metrics = serde_json::from_value(json!(["cpu_load"])).unwrap();
        second.group = "hud".into();
        second.opacity = 0.5;
        c.layers[0].group = "hud".into();
        c.layers.insert(1, LayerConfig::metrics("free", "Free"));
        c.layers.push(second);
    });
    app.front(front_of("acc.exe"));
    let t = app.tick(false);
    assert_eq!(t.period, Some(Duration::from_millis(500)));
    let keys: Vec<&str> = t.views.iter().map(|v| v.key.as_str()).collect();
    assert_eq!(keys, ["group:hud", "free"], "the group where its first layer is");
    let g = &t.views[0];
    let members: Vec<&str> = g.scene.members.iter().map(|m| m.key.as_str()).collect();
    assert_eq!(members, ["main", "second"]);
    assert_eq!(g.scene.members[1].opacity, 0.5);
    assert_eq!((g.look.anchor, g.look.offset), (Anchor::TopRight, [20, 30]));
    // Another game: the group's layers stay away, the free one shows.
    app.front(front_of("cs2.exe"));
    let keys: Vec<String> = app.tick(false).views.into_iter().map(|v| v.key).collect();
    assert_eq!(keys, ["free"]);
    // A layer of it that shows always comes back alone in the group's place.
    app.set(|c| c.layers.last_mut().unwrap().when = When::Always);
    let t = app.tick(false);
    let g = t.views.iter().find(|v| v.key == "group:hud").unwrap();
    assert_eq!(g.scene.members.len(), 1);
    // The group off: none of its layers.
    app.set(|c| c.groups[0].enabled = false);
    assert!(app.tick(false).views.iter().all(|v| v.key != "group:hud"));
}

#[test]
fn a_preview_can_show_it_as_over_one_program() {
    let app = App::new("tick-preview-program");
    app.set(|c| {
        c.layers.truncate(1);
        c.layers[0].when = When::Only;
        c.layers[0].programs = vec!["acc.exe".into()];
    });
    preview(&app.state, 5, None);
    assert_eq!(app.tick(false).views.len(), 1, "every layer that is on");
    preview(&app.state, 5, Some("cs2.exe".into()));
    assert!(app.tick(false).views.is_empty(), "the main layer isn't for cs2");
    preview(&app.state, 5, Some("acc.exe".into()));
    assert_eq!(app.tick(false).views.len(), 1);
    *lock(&app.state.osd.preview_until) = None;
}

#[tokio::test]
async fn the_page_gets_a_group_as_one_picture_with_its_parts() {
    let app = App::new("route-group-picture");
    lock(&app.state.signals).set("cpu.load", 37.0);
    app.set(|c| {
        c.groups = vec![GroupConfig { id: "hud".into(), gap: 10.0, ..GroupConfig::default() }];
        c.layers[0].group = "hud".into();
        let mut b = LayerConfig::metrics("b", "B");
        b.metrics = serde_json::from_value(json!(["cpu_load"])).unwrap();
        b.group = "hud".into();
        b.when = When::Only;
        b.programs = vec!["acc.exe".into()];
        c.layers.push(b);
    });
    let get = |uri: &'static str| {
        let state = Arc::clone(&app.state);
        async move {
            let mut req = Request::builder().uri(uri).header("host", "127.0.0.1:7733").body(Body::empty()).unwrap();
            req.extensions_mut()
                .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 50_000))));
            crate::web::pairing::pair_for_test(&state, &mut req);
            crate::web::router(state).oneshot(req).await.unwrap()
        }
    };
    let parts = |resp: &axum::response::Response| -> Vec<Vec<String>> {
        resp.headers()["x-candela-parts"]
            .to_str()
            .unwrap()
            .split(';')
            .filter(|p| !p.is_empty())
            .map(|p| p.split(' ').map(str::to_string).collect())
            .collect()
    };
    let resp = get("/api/osd/groups/hud/picture").await;
    assert_eq!(resp.status(), StatusCode::OK);
    let p = parts(&resp);
    assert_eq!(p.iter().map(|x| x[0].as_str()).collect::<Vec<_>>(), ["main", "b"]);
    let n = |x: &str| x.parse::<u32>().unwrap();
    assert_eq!(n(&p[1][2]), n(&p[0][2]) + n(&p[0][4]) + 10, "b right under main, 10 px apart");
    let size = resp.headers()["x-candela-size"].to_str().unwrap().to_string();
    let h: u32 = size.split_once('x').unwrap().1.parse().unwrap();
    assert_eq!(h, n(&p[1][2]) + n(&p[1][4]));
    // As over another game: only main.
    let resp = get("/api/osd/groups/hud/picture?program=cs2.exe").await;
    assert_eq!(parts(&resp).len(), 1);
    // Nothing of it there: a note, no parts.
    app.set(|c| c.layers[0].enabled = false);
    let resp = get("/api/osd/groups/hud/picture?program=cs2.exe").await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(parts(&resp).is_empty());
    assert_eq!(get("/api/osd/groups/nope/picture").await.status(), StatusCode::NOT_FOUND);
}

/* ───────────────────────── Sub-groups ───────────────────────── */

/// The user's example: a main group "Left" holding a performance sub-group,
/// one for each of two games, and a free layer of its own after them.
fn left_column() -> OsdConfig {
    use super::config::{Background, Follow, Plates};
    let sub = |id: &str, when: When, programs: &[&str]| GroupConfig {
        id: id.into(),
        name: id.into(),
        parent: "left".into(),
        when,
        programs: programs.iter().map(|p| p.to_string()).collect(),
        // Set apart, to show they aren't used while it follows.
        gap: 40.0,
        background: Background::bare(),
        ..GroupConfig::default()
    };
    let layer = |id: &str, group: &str| LayerConfig {
        group: group.into(),
        when: When::Group,
        background_from: Follow::Group,
        metrics: serde_json::from_value(json!(["cpu_load"])).unwrap(),
        ..LayerConfig::metrics(id, id)
    };
    OsdConfig {
        groups: vec![
            GroupConfig {
                id: "left".into(),
                name: "Left".into(),
                gap: 8.0,
                align: super::config::StackAlign::Start,
                background: Background { padding: 6.0, ..Background::default() },
                plates: Plates::Each,
                ..GroupConfig::default()
            },
            sub("perf", When::Group, &[]),
            sub("g1", When::Only, &["acc.exe"]),
            sub("g2", When::Only, &["cs2.exe"]),
        ],
        layers: vec![
            layer("fps", "perf"),
            layer("temps", "perf"),
            layer("laps", "g1"),
            layer("kills", "g2"),
            layer("clock", "left"),
            LayerConfig::metrics("free", "Free"),
        ],
        ..OsdConfig::default()
    }
}

#[test]
fn files_from_before_sub_groups_load_and_look_as_before() {
    // A group with one plate behind all, one without, and their layers, as 0.1.19 wrote them.
    let old = json!({
        "groups": [
            { "id": "a", "name": "A", "enabled": true, "anchor": "top_right", "offset": [10, 10], "monitor": "foreground",
              "scale": 1.0, "opacity": 1.0, "direction": "down", "gap": 6.0, "align": "end",
              "background": { "plate": true, "color": "#111214", "opacity": 0.784, "radius": 6.0, "padding": 8.0,
                              "border_color": "#ffffff", "border_width": 0.0, "edge": "none" },
              "when": "always", "programs": [] },
            { "id": "b", "direction": "right", "gap": 4.0, "background": { "plate": false, "padding": 3.0 } },
        ],
        "layers": [
            { "id": "x", "group": "a", "background": { "plate": true, "radius": 2.0 } },
            { "id": "y", "group": "b", "plate": false },
            { "id": "z", "group": "b" },
        ],
    });
    let c: OsdConfig = serde_json::from_value(old).unwrap();
    for l in &c.layers {
        assert_eq!(l.background_from, super::config::Follow::Own, "{}: keeps its own background", l.id);
        assert_eq!(c.backdrop_of(l), l.background.backdrop(), "{}", l.id);
    }
    for g in &c.groups {
        assert!(g.parent.is_empty() && c.parent_of(g).is_none());
        assert_eq!(g.plates, super::config::Plates::Shared);
        assert!(!g.fill && !c.look_of(g).stack().fill, "{}: each item as wide as it is", g.id);
    }
    // The stacks the overlay gets are the ones it got before.
    let (a, b) = (c.look_of(&c.groups[0]).stack(), c.look_of(&c.groups[1]).stack());
    assert_eq!(a.backdrop, Some(c.groups[0].background.backdrop()), "one plate behind all");
    assert_eq!((a.gap, a.align), (6.0, candela_osd::Align::End));
    assert_eq!(b.backdrop, None, "each layer its own");
    assert_eq!((b.gap, b.direction), (4.0, candela_osd::Direction::Right));
    // Saved, imported (a setup file goes through the same checks) and read again: the same.
    let back: OsdConfig = serde_json::from_value(serde_json::to_value(&c).unwrap()).unwrap();
    assert_eq!(back, c);
    let Value::Object(body) = serde_json::to_value(&c).unwrap() else { unreachable!() };
    assert_eq!(patched(&OsdConfig::default(), body).unwrap(), c);
}

#[test]
fn sub_groups_go_one_level_deep_into_groups_there_are() {
    let base = OsdConfig::default();
    let ok = patch(&base, json!({ "groups": [
        { "id": "left", "when": "group" },
        { "id": "perf", "parent": " left ", "when": "group" },
    ] }))
    .unwrap();
    assert_eq!(ok.groups[0].when, When::Always, "a main group has no group to follow");
    assert_eq!((ok.groups[1].parent.as_str(), ok.groups[1].when), ("left", When::Group), "a sub-group follows its main group");
    assert_eq!(ok.parent_of(&ok.groups[1]).map(|g| g.id.as_str()), Some("left"));
    // New sub-groups follow the main group's arrangement and background.
    assert_eq!(ok.groups[1].arrange_from, super::config::Follow::Group);
    assert_eq!(ok.groups[1].background_from, super::config::Follow::Group);
    let refused = [
        (json!([{ "id": "a", "parent": "nope" }]), "no group \"nope\""),
        (json!([{ "id": "a", "parent": "a" }]), "in itself"),
        (json!([{ "id": "a" }, { "id": "b", "parent": "a" }, { "id": "c", "parent": "b" }]), "one level"),
        (json!([{ "id": "a", "parent": "b" }, { "id": "b", "parent": "a" }]), "one level"),
    ];
    for (groups, why) in refused {
        let e = patch(&base, json!({ "groups": groups })).unwrap_err();
        assert!(e.contains(why), "{groups}: {e}");
    }
    // A file edited by hand into a loop or two levels still draws: those are main groups.
    let mut c = left_column();
    c.groups[0].parent = "g1".into();
    assert!(c.parent_of(&c.groups[1]).is_none(), "its main group is in a group itself");
    assert!(c.parent_of(&c.groups[0]).is_none(), "the same the other way");
    assert!(c.parent_of(&c.groups[3]).is_none());
}

#[test]
fn a_sub_group_takes_its_main_groups_arrangement_and_background_unless_it_has_its_own() {
    use super::config::{Background, Follow, Plates};
    let mut c = left_column();
    let main = c.groups[0].clone();
    let perf = c.groups[1].clone();
    let look = c.look_of(&perf);
    assert_eq!((look.gap, look.direction, look.align), (main.gap, main.direction, main.align));
    assert_eq!(look.background, main.background);
    // The main group's plates per item: one around the sub-group, in its style.
    assert!(c.look_of(&main).stack().backdrop.is_none());
    assert_eq!(look.stack().backdrop, Some(main.background.backdrop()));
    // Its layers following it take the main group's style too (inside the sub-group's plate the scene keeps only their edges).
    let fps = c.layers[0].clone();
    assert_eq!(c.backdrop_of(&fps), main.background.backdrop());
    // A layer of the main group itself takes it as its own plate.
    assert_eq!(c.backdrop_of(&c.layers[4]), main.background.backdrop());
    // Own: the sub-group's gap and background.
    c.groups[1].arrange_from = Follow::Own;
    c.groups[1].background_from = Follow::Own;
    c.groups[1].plates = Plates::Each;
    let look = c.look_of(&c.groups[1]);
    assert_eq!(look.gap, 40.0);
    assert_eq!(look.background, Background::bare());
    assert!(look.stack().backdrop.is_none());
    assert_eq!(c.backdrop_of(&fps), Background::bare().backdrop());
    // A layer with its own background keeps it.
    c.layers[0].background_from = Follow::Own;
    assert_eq!(c.backdrop_of(&c.layers[0]), c.layers[0].background.backdrop());
    // Same width: the main group's, for a sub-group on its layout; its own with Own.
    c.groups[0].fill = true;
    assert!(!c.look_of(&c.groups[1]).fill, "Own layout");
    c.groups[1].arrange_from = Follow::Group;
    assert!(c.look_of(&c.groups[1]).stack().fill);
    c.groups[1].arrange_from = Follow::Own;
    // One plate behind all of the main group: nothing else draws one (see `candela_osd::scene`).
    c.groups[0].plates = Plates::Shared;
    assert_eq!(c.look_of(&c.groups[0]).stack().backdrop, Some(main.background.backdrop()));
}

#[test]
fn a_main_group_is_one_window_with_its_sub_groups_where_they_show() {
    let app = App::new("tick-sub-groups");
    lock(&app.state.signals).set("cpu.load", 37.0);
    app.set(|c| {
        let base = left_column();
        c.enabled = true;
        c.groups = base.groups;
        c.layers = base.layers;
    });
    let members = |t: &Tick| -> Vec<(String, Vec<String>)> {
        let g = t.views.iter().find(|v| v.key == "group:left").expect("the main group");
        g.scene
            .members
            .iter()
            .map(|m| (m.key.clone(), m.group.as_ref().map(|s| s.members.iter().map(|x| x.key.clone()).collect()).unwrap_or_default()))
            .collect()
    };
    let own = |k: &str, inner: &[&str]| (k.to_string(), inner.iter().map(|x| x.to_string()).collect::<Vec<_>>());
    app.front(front_of("acc.exe"));
    let t = app.tick(false);
    let keys: Vec<&str> = t.views.iter().map(|v| v.key.as_str()).collect();
    assert_eq!(keys, ["group:left", "free"], "one window for the main group, where its first layer is");
    assert_eq!(members(&t), [own("group:perf", &["fps", "temps"]), own("group:g1", &["laps"]), own("clock", &[])]);
    // Its gap between all of them, and in the sub-groups.
    let g = &t.views[0].scene;
    assert_eq!(g.stack.gap, 8.0);
    assert_eq!(g.members[0].group.as_ref().unwrap().stack.gap, 8.0);
    // Another game: game 1's sub-group goes, game 2's comes, nothing in between.
    app.front(front_of("cs2.exe"));
    assert_eq!(members(&app.tick(false)), [own("group:perf", &["fps", "temps"]), own("group:g2", &["kills"]), own("clock", &[])]);
    // A sub-group off, or with all its layers off: no room.
    app.set(|c| c.groups[1].enabled = false);
    assert_eq!(members(&app.tick(false)), [own("group:g2", &["kills"]), own("clock", &[])]);
    app.set(|c| {
        c.groups[1].enabled = true;
        c.layers[3].enabled = false;
    });
    assert_eq!(members(&app.tick(false)), [own("group:perf", &["fps", "temps"]), own("clock", &[])]);
    // The main group off: nothing of it.
    app.set(|c| c.groups[0].enabled = false);
    assert!(app.tick(false).views.iter().all(|v| v.key != "group:left"));
    // A sub-group's program counts like a group's for showing at all.
    app.set(|c| {
        c.groups[0].enabled = true;
        c.show_on = ShowOn::Listed;
    });
    assert!(shows_over(&lock(&app.state.config).osd, front_of("acc.exe").as_ref()));
    assert!(asks_which_program(&lock(&app.state.config).osd));
}

#[tokio::test]
async fn the_page_gets_a_main_group_as_one_picture_with_its_sub_groups_parts() {
    let app = App::new("route-sub-group-picture");
    lock(&app.state.signals).set("cpu.load", 37.0);
    app.set(|c| {
        let base = left_column();
        c.groups = base.groups;
        c.layers = base.layers;
    });
    let get = |uri: &'static str| {
        let state = Arc::clone(&app.state);
        async move {
            let mut req = Request::builder().uri(uri).header("host", "127.0.0.1:7733").body(Body::empty()).unwrap();
            req.extensions_mut()
                .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 50_000))));
            crate::web::pairing::pair_for_test(&state, &mut req);
            crate::web::router(state).oneshot(req).await.unwrap()
        }
    };
    let parts = |resp: &axum::response::Response| -> Vec<(String, [u32; 4])> {
        resp.headers()["x-candela-parts"]
            .to_str()
            .unwrap()
            .split(';')
            .filter(|p| !p.is_empty())
            .map(|p| {
                let v: Vec<&str> = p.split(' ').collect();
                let n = |i: usize| v[i].parse::<u32>().unwrap();
                (v[0].to_string(), [n(1), n(2), n(3), n(4)])
            })
            .collect()
    };
    let resp = get("/api/osd/groups/left/picture").await;
    assert_eq!(resp.status(), StatusCode::OK);
    let p = parts(&resp);
    let keys: Vec<&str> = p.iter().map(|x| x.0.as_str()).collect();
    assert_eq!(keys, ["group:perf", "fps", "temps", "group:g1", "laps", "group:g2", "kills", "clock"]);
    let at = |k: &str| p.iter().find(|x| x.0 == k).unwrap().1;
    // 8 px between the sub-groups and the layer, and between the layers of one.
    assert_eq!(at("group:g1")[1], at("group:perf")[1] + at("group:perf")[3] + 8);
    assert_eq!(at("clock")[1], at("group:g2")[1] + at("group:g2")[3] + 8);
    // Inside a sub-group's plate (6 px of padding) its layers keep none of their own.
    assert_eq!(at("fps")[1], at("group:perf")[1] + 6);
    assert_eq!(at("temps")[1], at("fps")[1] + at("fps")[3] + 8);
    // As over cs2: game 1's sub-group isn't there.
    let resp = get("/api/osd/groups/left/picture?program=cs2.exe").await;
    let keys: Vec<String> = parts(&resp).into_iter().map(|x| x.0).collect();
    assert_eq!(keys, ["group:perf", "fps", "temps", "group:g2", "kills", "clock"]);
    // A sub-group alone, as it looks in its main group.
    let resp = get("/api/osd/groups/perf/picture").await;
    assert_eq!(resp.status(), StatusCode::OK);
    let keys: Vec<String> = parts(&resp).into_iter().map(|x| x.0).collect();
    assert_eq!(keys, ["fps", "temps"]);
    // Same width: every item of Left as wide as the widest; the layers inside a sub-group fill it.
    app.set(|c| c.groups[0].fill = true);
    let p = parts(&get("/api/osd/groups/left/picture").await);
    let at = |k: &str| p.iter().find(|x| x.0 == k).unwrap().1;
    let w = at("group:perf")[2];
    for k in ["group:g1", "group:g2", "clock"] {
        assert_eq!((at(k)[0], at(k)[2]), (at("group:perf")[0], w), "{k}");
    }
    assert_eq!(at("fps")[2], w - 2 * 6, "inside the sub-group's 6 px of padding");
    assert_eq!(at("temps")[2], at("fps")[2]);
}

/// A monitor stored by its number is kept by its lasting id once it is there.
#[test]
fn numbered_monitors_get_their_lasting_id() {
    let mut cfg = OsdConfig { layers: vec![LayerConfig::default(); 3], groups: vec![GroupConfig::default()], ..OsdConfig::default() };
    cfg.layers[0].monitor = r"\\.\DISPLAY2".into();
    cfg.layers[1].monitor = r"\\.\DISPLAY7".into();
    cfg.groups[0].monitor = r"\\.\DISPLAY1".into();
    assert!(cfg.has_numbered_monitor());
    let name = |n: u8| candela_displays::Name { device: format!(r"\\.\DISPLAY{n}"), path: format!(r"\\?\DISPLAY#MON{n}"), ..Default::default() };
    assert!(cfg.use_lasting_monitors(&[name(1), name(2)]));
    let now: Vec<&str> = cfg.layers.iter().map(|l| l.monitor.as_str()).collect();
    assert_eq!(now, [r"\\?\DISPLAY#MON2", r"\\.\DISPLAY7", "foreground"], "one that isn't connected waits");
    assert_eq!(cfg.groups[0].monitor, r"\\?\DISPLAY#MON1");
    assert!(!cfg.use_lasting_monitors(&[name(1), name(2)]), "done");
    // Without a device path the number stays.
    let unnamed = candela_displays::Name { device: r"\\.\DISPLAY7".into(), ..Default::default() };
    assert!(!cfg.use_lasting_monitors(&[unnamed]));
}
