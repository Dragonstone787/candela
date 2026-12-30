//! What is on a motherboard's headers, on the layout: an item of its own for each
//! header with LEDs, the board keeping its box and its place, and nothing for a
//! header without any (`state::place_headers`).

use super::{OK, TestApp};
use crate::config::{Config, DeviceSettings};
use crate::state::lock;
use candela_core::layout::sockets::{self, Board};
use candela_core::layout::{CANVAS_H, CANVAS_W, Part};
use candela_core::virtual_device::VirtualDevice;
use candela_core::{DeviceKind, Placement, ZoneInfo, ZoneLayout};
use serde_json::{Value, json};

const BOARD: &str = "virtual:motherboard";
const OTHER: &str = "virtual:otherboard";
const SETUP: &str = "/api/devices/virtual:motherboard/setup";
/// The demo's board: 277 × 305 mm, and what its four headers' strips added below it
/// up to 0.2.0-beta.1.
const MM: [f32; 2] = [277.0, 305.0];
const OLD_MM: [f32; 2] = [277.0, 381.0];

fn saved(app: &TestApp, id: &str) -> DeviceSettings {
    lock(&app.state.config).device(id)
}

fn snap(app: &TestApp, id: &str) -> crate::devices::DeviceSnapshot {
    app.state.devices.snapshot().into_iter().find(|d| d.info.id == id).unwrap()
}

/// Device `id` as `/api/layout` has it.
async fn on_layout(app: &TestApp, id: &str) -> Value {
    let v = app.get("/api/layout").await;
    v["devices"].as_array().unwrap().iter().find(|d| d["id"] == id).unwrap().clone()
}

/// The parts of `id` on the layout, as `(header, label)`.
async fn items(app: &TestApp, id: &str) -> Vec<(String, String)> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    on_layout(app, id).await["parts"].as_array().unwrap().iter().map(|p| (text(&p["header"]), text(&p["label"]))).collect()
}

/// Where the LEDs of `id` are on the canvas.
async fn leds(app: &TestApp, id: &str) -> Vec<[f64; 2]> {
    let v = app.get("/api/layout").await;
    let i = v["devices"].as_array().unwrap().iter().position(|d| d["id"] == id).unwrap() as u64;
    let of = v["leds"].as_array().unwrap().iter().filter(|l| l[2] == i);
    of.map(|l| [l[0].as_f64().unwrap(), l[1].as_f64().unwrap()]).collect()
}

async fn set_leds(app: &TestApp, id: &str, zone: usize, n: usize) {
    let (status, v) = app.send("POST", &format!("/api/devices/{id}/zones/{zone}"), json!({ "led_count": n })).await;
    assert_eq!(status, OK, "{v}");
    app.state.rebuild_engine();
}

async fn put_setup(app: &TestApp, channels: Value) {
    let (status, v) = app.send("PUT", SETUP, json!({ "channels": channels })).await;
    assert_eq!(status, OK, "{v}");
    app.state.rebuild_engine();
}

async fn patch(app: &TestApp, id: &str, body: Value) -> Value {
    let (status, v) = app.send("PATCH", &format!("/api/devices/{id}"), body).await;
    assert_eq!(status, OK, "{v}");
    app.state.rebuild_engine();
    v
}

fn overlap(a: &Placement, b: &Placement) -> bool {
    a.x < b.x + b.w - 1e-3 && b.x < a.x + a.w - 1e-3 && a.y < b.y + b.h - 1e-3 && b.y < a.y + a.h - 1e-3
}

/// The centres of every slot and socket of the board on the canvas, drawn `mm` big.
fn spots(p: Placement, app: &TestApp, id: &str, mm: [f32; 2]) -> Vec<[f32; 2]> {
    let mut drawing = (*snap(app, id).drawing.unwrap()).clone();
    drawing.size_mm = mm;
    let b = Board { placement: p, drawing: &drawing };
    drawing.slots.iter().map(|s| b.to_canvas([s.rect_mm[0] + s.rect_mm[2] / 2.0, s.rect_mm[1] + s.rect_mm[3] / 2.0])).collect()
}

fn same_spots(a: &[[f32; 2]], b: &[[f32; 2]]) {
    assert!(!a.is_empty() && a.len() == b.len());
    for (a, b) in a.iter().zip(b) {
        assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 1e-3, "{a:?} → {b:?}");
    }
}

/// A new layout: the board is itself alone, an item appears when a header gets LEDs,
/// beside everything else, goes with them, and is back in its place when they are.
#[tokio::test]
async fn an_item_for_each_header_with_leds_and_nothing_for_the_others() {
    let app = TestApp::new("headers-new");
    app.state.rebuild_engine();
    let dr = app.get("/api/devices/virtual:motherboard/drawing").await;
    assert_eq!(dr["size_mm"], json!([277.0, 305.0]));
    assert!(dr.get("full_mm").is_none() && dr.get("headers").is_none(), "{dr}");
    assert!(items(&app, BOARD).await.is_empty());
    let board = saved(&app, BOARD).placement.unwrap();
    assert!((board.w - 277.0 / 16.0).abs() < 1e-3 && (board.h - 305.0 / 16.0).abs() < 1e-3, "{board:?}");

    set_leds(&app, BOARD, 2, 30).await;
    assert_eq!(items(&app, BOARD).await, [("ADD_GEN2_3".to_string(), "ADD_GEN2_3".to_string())]);
    let dr = app.get("/api/devices/virtual:motherboard/drawing").await;
    assert_eq!(dr["size_mm"], json!([277.0, 305.0]), "the outline is the board");
    assert!(dr["full_mm"][1].as_f64().unwrap() > 305.0, "{dr}");
    assert_eq!(saved(&app, BOARD).placement, Some(board), "the board stays");
    // On top of nothing.
    let at = saved(&app, BOARD).parts[0].placement;
    assert!(at.x >= 0.0 && at.y >= 0.0 && at.x + at.w <= CANVAS_W && at.y + at.h <= CANVAS_H, "{at:?}");
    let layout = app.get("/api/layout").await;
    for d in layout["devices"].as_array().unwrap() {
        let rows = d["parts"].as_array().unwrap();
        let hub = rows.iter().any(|p| p["group"].is_string());
        let own = (!hub).then(|| d["placement"].clone());
        for r in own.into_iter().chain(rows.iter().filter(|p| p["header"].is_null()).cloned()) {
            let r: Placement = serde_json::from_value(r).unwrap();
            assert!(!overlap(&at, &r), "{at:?} on {} {r:?}", d["name"]);
        }
    }

    // Moved, it stays there; the board moves without it.
    let mut part = saved(&app, BOARD).parts[0].clone();
    part.placement = Placement { x: 70.0, y: 90.0, rotation: 90.0, ..at };
    patch(&app, BOARD, json!({ "parts": [part] })).await;
    patch(&app, BOARD, json!({ "placement": Placement { x: board.x + 3.0, ..board } })).await;
    assert_eq!(saved(&app, BOARD).parts[0].placement, part.placement);

    // Without LEDs it is gone, but not forgotten: neither by the rest being saved meanwhile.
    set_leds(&app, BOARD, 2, 0).await;
    assert!(items(&app, BOARD).await.is_empty());
    assert_eq!(app.device(BOARD).await["parts"], json!([]));
    patch(&app, BOARD, json!({ "parts": [] })).await;
    set_leds(&app, BOARD, 2, 12).await;
    assert_eq!(items(&app, BOARD).await.len(), 1);
    assert_eq!(saved(&app, BOARD).parts[0].placement, part.placement, "back in its place");
    assert!(saved(&app, BOARD).headers_with_board.is_empty());
}

/// Items are named after what the setup puts on the header; a row of the same fans is
/// one item, and other fans on the header take over its place.
#[tokio::test]
async fn items_are_named_after_what_is_on_the_header() {
    let app = TestApp::new("headers-names");
    put_setup(&app, json!([{ "devices": [{ "component": "corsair.rgb.ql120", "count": 3 }] }, {}, { "devices": [{ "leds": 30 }] }])).await;
    let labels: Vec<String> = items(&app, BOARD).await.into_iter().map(|(_, l)| l).collect();
    assert_eq!(labels, ["QL120 RGB", "ADD_GEN2_3"]);
    let fans = saved(&app, BOARD).parts[0].clone();
    assert_eq!((fans.zone, fans.zones), (0, Some(3)), "what a version that doesn't know headers reads");
    // The setup still has every header.
    let setup = app.get(SETUP).await;
    assert_eq!(setup["value"]["channels"].as_array().unwrap().len(), 4, "{setup}");
    // Effects cross each thing where it is: the LEDs are in their items.
    let layout = app.get("/api/layout").await;
    let i = layout["devices"].as_array().unwrap().iter().position(|d| d["id"] == BOARD).unwrap() as u64;
    assert!(layout["leds"].as_array().unwrap().iter().filter(|l| l[2] == i).all(|l| l[3].as_i64().unwrap() >= 0));

    let mut parts = saved(&app, BOARD).parts;
    parts[0].placement = Placement { x: 5.0, y: 80.0, ..parts[0].placement };
    parts[0].name = "Front".into();
    patch(&app, BOARD, json!({ "parts": parts })).await;
    put_setup(&app, json!([{ "devices": [{ "component": "generic.argb.fan120_8", "count": 2 }] }, {}, { "devices": [{ "leds": 30 }] }])).await;
    let now = saved(&app, BOARD);
    assert_eq!(now.parts.len(), 2, "{:?}", now.parts);
    let p = &now.parts[0];
    let centre = |p: &Placement| [p.x + p.w / 2.0, p.y + p.h / 2.0];
    let (a, b) = (centre(&p.placement), centre(&parts[0].placement));
    assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 1e-2, "{a:?} {b:?}");
    assert_eq!(p.name, "Front");
}

/// Put back with the board, a header stays there, over a restart too; taken out
/// again (undo), it is an item as before.
#[tokio::test]
async fn an_item_put_back_with_the_board_stays_there() {
    let app = TestApp::new("headers-rejoin");
    set_leds(&app, BOARD, 2, 30).await;
    let before = saved(&app, BOARD).parts;
    let board = saved(&app, BOARD).placement;
    patch(&app, BOARD, json!({ "parts": [] })).await;
    let now = saved(&app, BOARD);
    assert!(now.parts.is_empty());
    assert_eq!(now.headers_with_board, ["ADD_GEN2_3"]);
    assert_eq!(now.placement, board);
    // It hangs below the board.
    let b = board.unwrap();
    let below = f64::from((b.y + b.h) / CANVAS_H);
    let at = leds(&app, BOARD).await;
    assert!(at.len() == 30 && at.iter().all(|p| p[1] >= below - 1e-3), "{at:?} {below}");

    // Another header gets its own item; this one keeps to the board, also after
    // the file was written and read, and after its LEDs were gone.
    let file = serde_json::to_value(lock(&app.state.config).clone()).unwrap();
    let read: Config = serde_json::from_value(file).unwrap();
    assert_eq!(read.device(BOARD).headers_with_board, ["ADD_GEN2_3"]);
    set_leds(&app, BOARD, 3, 10).await;
    set_leds(&app, BOARD, 2, 0).await;
    set_leds(&app, BOARD, 2, 30).await;
    assert_eq!(items(&app, BOARD).await.len(), 1);

    let mut parts = before.clone();
    parts.extend(saved(&app, BOARD).parts);
    patch(&app, BOARD, json!({ "parts": parts })).await;
    let now = saved(&app, BOARD);
    assert!(now.headers_with_board.is_empty());
    assert_eq!(now.parts.iter().find(|p| p.header.as_deref() == Some("ADD_GEN2_3")), before.first());
}

/// A layout saved by 0.2.0-beta.1, however the board lies: its slots, and all that is
/// on them, stay exactly where they were, and so do the strips' LEDs.
#[tokio::test]
async fn a_layout_of_beta_1_keeps_every_place() {
    for (n, (rotation, mirror)) in [(0.0, false), (90.0, false), (180.0, true), (33.0, true)].into_iter().enumerate() {
        let app = TestApp::new(&format!("headers-old{n}"));
        let old = Placement { x: 40.0, y: 35.0, w: OLD_MM[0] / 16.0, h: OLD_MM[1] / 16.0, rotation, mirror };
        set_leds(&app, BOARD, 2, 30).await;
        let was = spots(old, &app, BOARD, OLD_MM);
        // The pump head on the socket and the card in its slot, linked with it.
        let mut dr = (*snap(&app, BOARD).drawing.unwrap()).clone();
        dr.size_mm = OLD_MM;
        let there = Board { placement: old, drawing: &dr };
        let gpu_mm = snap(&app, "virtual:gpu").drawing.unwrap().size_mm;
        let card = sockets::in_slot(&there, "PCIEX16_1", gpu_mm).unwrap();
        let socket = sockets::sockets(&[there]).remove(0);
        let pump = Placement { x: socket.centre[0] - 2.0, y: socket.centre[1] - 2.0, w: 4.0, h: 4.0, rotation, mirror: false };
        {
            let mut cfg = lock(&app.state.config);
            let b = cfg.devices.entry(BOARD.into()).or_default();
            b.placement = Some(old);
            b.drawing_mm = Some(OLD_MM);
            b.link = Some("l".into());
            b.parts.clear();
            let g = cfg.devices.entry("virtual:gpu".into()).or_default();
            g.placement = Some(card);
            g.drawing_mm = Some(gpu_mm);
            g.link = Some("l".into());
            g.mount = Some(crate::config::SlotMount { board: BOARD.into(), slot: "PCIEX16_1".into() });
            let a = cfg.devices.entry("virtual:aio".into()).or_default();
            let mut p = Part::of_zones(0..1, "", pump);
            p.link = Some("l".into());
            a.parts = vec![p];
            a.pump_placed = true;
        }
        app.state.rebuild_engine();
        let now = saved(&app, BOARD);
        let p = now.placement.unwrap();
        assert_eq!(now.drawing_mm, Some(MM));
        assert!((p.w - MM[0] / 16.0).abs() < 1e-3 && (p.h - MM[1] / 16.0).abs() < 1e-3, "{p:?}");
        same_spots(&was, &spots(p, &app, BOARD, MM));
        let g = saved(&app, "virtual:gpu").placement.unwrap();
        assert!((g.x - card.x).abs() < 1e-3 && (g.y - card.y).abs() < 1e-3, "{card:?} → {g:?}");
        assert_eq!(saved(&app, "virtual:aio").parts[0].placement, pump);
        // The strip is where it hung, whatever lies there.
        let strip = candela_core::layout::zones_placement(&snap(&app, BOARD).zones, 2..3, &p);
        let item = now.parts[0].placement;
        assert_eq!(now.parts.len(), 1);
        assert!((item.x - strip.x).abs() < 1e-3 && (item.y - strip.y).abs() < 1e-3 && item.rotation == rotation, "{strip:?} → {item:?}");
        // Once: nothing moves again.
        app.state.rebuild_engine();
        assert_eq!(saved(&app, BOARD).placement, Some(p));
    }
}

/// Parts the user made on a board's headers stay exactly as they are: a strip placed
/// on its own and named, one split into runs, a linked one.
#[tokio::test]
async fn parts_the_user_placed_stay_as_they_are() {
    let app = TestApp::new("headers-placed");
    // A whole strip has its drawing's proportions already.
    set_leds(&app, BOARD, 2, 30).await;
    let [_, _, w, h] = snap(&app, BOARD).drawing.unwrap().zones[2].rect_mm;
    let at = |x: f32| Placement { x, y: 85.0, w: 12.0, h: 12.0 * h / w, rotation: 12.0, mirror: true };
    let mut desk = Part::of_zones(2..3, "Desk strip", at(5.0));
    desk.link = Some("desk".into());
    let run = |start, count, x| Part { start, count: Some(count), ..Part::of_zones(3..4, "", at(x)) };
    let mine = vec![desk, run(0, 5, 25.0), run(5, 5, 45.0)];
    {
        let mut cfg = lock(&app.state.config);
        let b = cfg.devices.entry(BOARD.into()).or_default();
        b.zone_sizes = [(1, 8), (2, 30), (3, 20)].into();
        b.parts = mine.clone();
    }
    let st = std::sync::Arc::clone(&app.state);
    tokio::task::spawn_blocking(move || st.rescan()).await.unwrap();
    for (zone, n) in [(1, 8), (2, 30), (3, 20)] {
        set_leds(&app, BOARD, zone, n).await;
    }
    let now = saved(&app, BOARD).parts;
    assert_eq!(now.len(), 4, "one new item, of the header nothing was on: {now:?}");
    for (a, b) in mine.iter().zip(&now) {
        assert_eq!((a.placement, a.zone, a.start, a.count), (b.placement, b.zone, b.start, b.count));
        assert_eq!((&a.name, &a.link), (&b.name, &b.link));
    }
    assert_eq!(now[3].header.as_deref(), Some("ADD_GEN2_12 · plug 2"));
}

/// Up to 0.2.0-beta.1 fans on a header split the board into rows, the board's own
/// among them: the headers' become their items where they are, the rest the board.
#[tokio::test]
async fn the_rows_of_beta_1_become_items() {
    let app = TestApp::new("headers-rows");
    put_setup(&app, json!([{ "devices": [{ "component": "corsair.rgb.ql120", "count": 2 }] }, {}, { "devices": [{ "leds": 30 }] }])).await;
    let name = saved(&app, BOARD).parts[0].header.clone().unwrap();
    let at = Placement { x: 60.0, y: 70.0, w: 16.0, h: 8.0, rotation: 0.0, mirror: false };
    {
        let mut cfg = lock(&app.state.config);
        let b = cfg.devices.get_mut(BOARD).unwrap();
        let row = Part { group: Some(name.clone()), ..Part::of_zones(0..2, &name, at) };
        b.parts = vec![row];
    }
    app.state.rebuild_engine();
    let parts = saved(&app, BOARD).parts;
    assert_eq!(parts.len(), 2, "{parts:?}");
    assert_eq!((parts[0].header.as_deref(), &parts[0].group, parts[0].placement), (Some(name.as_str()), &None, at));
    assert!(parts[0].name.is_empty(), "the row's name wasn't the user's");

    // The board's own row, moved by the user: the strip in it stays where it was moved to.
    let rest = Placement { x: 10.0, y: 60.0, w: 2.875, h: 15.8125, rotation: 0.0, mirror: false };
    {
        let mut cfg = lock(&app.state.config);
        let b = cfg.devices.get_mut(BOARD).unwrap();
        let row = Part { group: Some("The board".into()), ..Part::of_zones(2..5, "The board", rest) };
        b.parts = vec![row];
    }
    app.state.rebuild_engine();
    let parts = saved(&app, BOARD).parts;
    let strip = parts.iter().find(|p| p.header.as_deref() == Some("ADD_GEN2_3")).unwrap();
    assert!(parts.len() == 2 && parts.iter().all(|p| p.header.is_some()), "{parts:?}");
    let (a, b) = (strip.placement, rest);
    assert!(a.x >= b.x - 1e-3 && a.y >= b.y - 1e-3 && a.x + a.w <= b.x + b.w + 1e-3 && a.y + a.h <= b.y + b.h + 1e-3, "{a:?} in {b:?}");
}

/// Every other make: a board without a drawing of its own, with LEDs on the board and
/// headers of any size. The board's LEDs stay on it and keep their places.
#[tokio::test]
async fn a_board_of_another_make_does_the_same() {
    let app = TestApp::new("headers-other");
    let zones = vec![
        ZoneInfo::new("Board", 8, ZoneLayout::Linear),
        ZoneInfo::new("JARGB1", 0, ZoneLayout::Linear).resizable(0, 120),
        ZoneInfo::new("JARGB2", 0, ZoneLayout::Linear).resizable(0, 120),
    ];
    app.state.devices.adopt(Box::new(VirtualDevice::new("otherboard", "MSI board", DeviceKind::Motherboard, zones)), &DeviceSettings::default());
    app.state.rebuild_engine();
    assert!(items(&app, OTHER).await.is_empty());
    let p = saved(&app, OTHER).placement.or_else(|| Some(serde_json::from_value(engine_place(&app)).unwrap())).unwrap();
    let onboard = leds(&app, OTHER).await;
    let inside = |q: &[f64; 2]| q[1] <= f64::from((p.y + p.h) / CANVAS_H) + 1e-3 && q[1] >= f64::from(p.y / CANVAS_H) - 1e-3;
    assert!(onboard.len() == 8 && onboard.iter().all(inside), "{onboard:?} in {p:?}");
    set_leds(&app, OTHER, 1, 40).await;
    set_leds(&app, OTHER, 2, 10).await;
    let names: Vec<String> = items(&app, OTHER).await.into_iter().map(|(h, _)| h).collect();
    assert_eq!(names, ["JARGB1", "JARGB2"]);
    assert_eq!(leds(&app, OTHER).await[..8], onboard[..], "the board's own LEDs stay");
    let layout = app.get("/api/layout").await;
    let i = layout["devices"].as_array().unwrap().iter().position(|d| d["id"] == OTHER).unwrap() as u64;
    let held: Vec<i64> = layout["leds"].as_array().unwrap().iter().filter(|l| l[2] == i).map(|l| l[3].as_i64().unwrap()).collect();
    assert!(held[..8].iter().all(|k| *k == -1) && held[8..48].iter().all(|k| *k == 0) && held[48..].iter().all(|k| *k == 1), "{held:?}");
}

/// Where the engine has the other board (its first place, before anything saved it).
fn engine_place(app: &TestApp) -> Value {
    let engine = lock(&app.state.engine);
    json!(engine.devices().iter().find(|d| d.id == OTHER).unwrap().placement)
}

/// Saving made-up parts again and again doesn't fill the settings, never past the
/// limit, and never costs a header without LEDs its item.
#[tokio::test]
async fn saved_parts_don_t_pile_up() {
    let app = TestApp::new("headers-limit");
    set_leds(&app, BOARD, 2, 30).await;
    let mut item = saved(&app, BOARD).parts[0].clone();
    item.placement = Placement { x: 70.0, y: 90.0, ..item.placement };
    patch(&app, BOARD, json!({ "parts": [item] })).await;
    set_leds(&app, BOARD, 2, 0).await;
    let has_item = || saved(&app, BOARD).parts.iter().any(|p| p.header.as_deref() == Some("ADD_GEN2_3") && p.placement == item.placement);

    let made_up = |zone: usize, start: usize, header: Option<String>| {
        let mut v = json!({ "zone": zone, "start": start, "count": 1, "x": 1.0, "y": 1.0, "w": 2.0, "h": 2.0 });
        if let Some(h) = header {
            v["header"] = json!(h);
        }
        v
    };
    for n in 0..100 {
        // An empty zone, one the board doesn't have, and headers it doesn't have.
        let parts = [made_up(3, n, None), made_up(500 + n, 0, None), made_up(3, n, Some(format!("NOPE_{n}"))), made_up(0, 0, Some(format!("ADD_GEN2_3 · {n}")))];
        patch(&app, BOARD, json!({ "parts": parts })).await;
        assert!(saved(&app, BOARD).parts.len() <= 5, "{n}: {:?}", saved(&app, BOARD).parts);
        assert!(has_item(), "{n}");
    }
    assert!(saved(&app, BOARD).parts.iter().filter_map(|p| p.header.as_ref()).all(|h| h == "ADD_GEN2_3"));

    // As many as a request may hold, one of them less, and one more.
    let many = |n: usize| (0..n).map(|k| made_up(1, k, None)).collect::<Vec<_>>();
    patch(&app, BOARD, json!({ "parts": many(63) })).await;
    assert_eq!(saved(&app, BOARD).parts.len(), 64);
    assert!(has_item(), "room for one kept");
    patch(&app, BOARD, json!({ "parts": many(64) })).await;
    let full = saved(&app, BOARD).parts;
    assert_eq!(full.len(), 64);
    assert!(full.iter().all(|p| p.zone == 1), "those sent come first");
    let (status, _) = app.send("PATCH", &format!("/api/devices/{BOARD}"), json!({ "parts": many(65) })).await;
    assert_eq!(status, super::BAD);
    // Full: a header that gets LEDs stays with the board.
    set_leds(&app, BOARD, 2, 30).await;
    assert_eq!(saved(&app, BOARD).parts.len(), 64);
}
