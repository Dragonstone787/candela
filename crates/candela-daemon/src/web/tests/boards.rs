//! Motherboards on the layout: the shape of a board Candela doesn't know by name
//! (`PATCH {"board": ...}`), and graphics cards locked in their PCIe slots
//! (`/api/devices/{id}/gpu_in_slot`), following the board.

use super::{BAD, OK, TestApp};
use crate::config::DeviceSettings;
use crate::state::lock;
use candela_core::layout::sockets::{self, Board};
use candela_core::products::asus::board::AuraBoard;
use candela_core::virtual_device::VirtualDevice;
use candela_core::{DeviceKind, Placement};
use serde_json::{Value, json};

const GPU: &str = "virtual:gpu";
const BOARD: &str = "virtual:motherboard";
const PLAIN: &str = "virtual:plainboard";

fn saved(app: &TestApp, id: &str) -> DeviceSettings {
    lock(&app.state.config).device(id)
}

fn snap(app: &TestApp, id: &str) -> crate::devices::DeviceSnapshot {
    app.state.devices.snapshot().into_iter().find(|d| d.info.id == id).unwrap()
}

/// Where card `GPU` lies in `slot` of `board` as the board is now.
fn in_slot(app: &TestApp, board: &str, slot: &str) -> Placement {
    let (b, dr) = (saved(app, board), snap(app, board).drawing.unwrap());
    let size = snap(app, GPU).drawing.unwrap().size_mm;
    sockets::in_slot(&Board { placement: b.placement.unwrap(), drawing: &dr }, slot, size).unwrap()
}

fn near(a: Placement, b: Placement) -> bool {
    let c = |x: f32, y: f32| (x - y).abs() < 1e-3;
    c(a.x, b.x) && c(a.y, b.y) && c(a.w, b.w) && c(a.h, b.h) && c(a.rotation, b.rotation) && a.mirror == b.mirror
}

/// The graphics card goes in a slot, moves with the board, changes slot, and comes
/// out by `mount: null` or DELETE, staying where it is.
#[tokio::test]
async fn a_graphics_card_locks_in_a_pcie_slot_and_follows_the_board() {
    let app = TestApp::new("gpu-slot");
    app.state.rebuild_engine();
    // The board names its slots.
    let slots: Vec<String> = snap(&app, BOARD).drawing.unwrap().slots.iter().filter(|s| s.kind == sockets::GPU).map(|s| s.name.clone()).collect();
    assert_eq!(slots, ["PCIEX16_1", "PCIEX16_2", "PCIEX16_3"]);

    // The nearest free slot.
    let (status, v) = app.send("POST", &format!("/api/devices/{GPU}/gpu_in_slot"), json!({})).await;
    assert_eq!(status, OK, "{v}");
    let mount = &v["mount"];
    assert_eq!(mount["board"], BOARD, "{v}");
    let slot = mount["slot"].as_str().unwrap().to_string();
    let card = saved(&app, GPU);
    assert!(near(card.placement.unwrap(), in_slot(&app, BOARD, &slot)), "{:?}", card.placement);
    assert!(card.link.is_some() && card.link == saved(&app, BOARD).link, "linked with the board");
    // The layout says so too.
    let layout = app.get("/api/layout").await;
    let entry = layout["devices"].as_array().unwrap().iter().find(|d| d["id"] == GPU).unwrap().clone();
    assert_eq!(entry["mount"]["slot"], slot.as_str());

    // The board moves (and turns): the card stays in its slot.
    let mut b = saved(&app, BOARD).placement.unwrap();
    b.x += 30.0;
    b.y += 10.0;
    b.rotation = 90.0;
    let (status, v) = app.send("PATCH", &format!("/api/devices/{BOARD}"), json!({ "placement": b })).await;
    assert_eq!(status, OK, "{v}");
    let p = saved(&app, GPU).placement.unwrap();
    assert!(near(p, in_slot(&app, BOARD, &slot)), "{p:?}");
    assert_eq!(p.rotation, 90.0);

    // Moved by hand while locked: back in its slot.
    let (status, _) = app.send("PATCH", &format!("/api/devices/{GPU}"), json!({ "placement": Placement { x: 5.0, ..p } })).await;
    assert_eq!(status, OK);
    assert!(near(saved(&app, GPU).placement.unwrap(), in_slot(&app, BOARD, &slot)));

    // A slot by name; one the board lacks, half a choice, or a device that isn't a card, refused.
    let (status, v) = app.send("POST", &format!("/api/devices/{GPU}/gpu_in_slot"), json!({ "board": BOARD, "slot": "PCIEX16_3" })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["mount"]["slot"], "PCIEX16_3");
    assert!(near(saved(&app, GPU).placement.unwrap(), in_slot(&app, BOARD, "PCIEX16_3")));
    let (status, v) = app.send("POST", &format!("/api/devices/{GPU}/gpu_in_slot"), json!({ "board": BOARD, "slot": "PCIEX16_9" })).await;
    assert_eq!(status, BAD, "{v}");
    let (status, _) = app.send("POST", &format!("/api/devices/{GPU}/gpu_in_slot"), json!({ "board": BOARD })).await;
    assert_eq!(status, BAD);
    let (status, v) = app.send("POST", "/api/devices/virtual:keyboard/gpu_in_slot", json!({})).await;
    assert_eq!(status, BAD, "{v}");
    assert!(v["error"].as_str().unwrap_or_default().contains("only a graphics card"), "{v}");
    // A mount is only ever taken away by PATCH.
    let (status, _) = app.send("PATCH", &format!("/api/devices/{GPU}"), json!({ "mount": { "board": BOARD, "slot": "PCIEX16_1" } })).await;
    assert_eq!(status, BAD);

    // Out by `mount: null`, dragged away: where it was dropped, on its own.
    let away = Placement { x: 10.0, y: 10.0, ..saved(&app, GPU).placement.unwrap() };
    let (status, v) = app.send("PATCH", &format!("/api/devices/{GPU}"), json!({ "placement": away, "mount": null, "link": "" })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["mount"], Value::Null);
    let card = saved(&app, GPU);
    assert_eq!((card.mount, card.link, card.placement), (None, None, Some(away)));
    // The board moves on without it.
    b.x -= 20.0;
    let (status, _) = app.send("PATCH", &format!("/api/devices/{BOARD}"), json!({ "placement": b })).await;
    assert_eq!(status, OK);
    assert_eq!(saved(&app, GPU).placement, Some(away));

    // Back in, then out by DELETE: it stays where it is.
    let (status, _) = app.send("POST", &format!("/api/devices/{GPU}/gpu_in_slot"), json!({})).await;
    assert_eq!(status, OK);
    let locked = saved(&app, GPU).placement;
    let (status, v) = app.send("DELETE", &format!("/api/devices/{GPU}/gpu_in_slot"), Value::Null).await;
    assert_eq!(status, OK, "{v}");
    let card = saved(&app, GPU);
    assert_eq!((card.mount, card.link, card.placement), (None, None, locked));
}

/// A board with no drawing of its own is drawn in the shape picked for it; a known
/// board keeps its own and refuses one.
#[tokio::test]
async fn an_unknown_board_takes_the_shape_picked_for_it() {
    let app = TestApp::new("board-shape");
    let model = AuraBoard::new(None, 0, 0, 3);
    app.state.devices.adopt(Box::new(VirtualDevice::with_model("plainboard", "Some motherboard", DeviceKind::Motherboard, Box::new(model))), &DeviceSettings::default());
    app.state.rebuild_engine();
    let uri = format!("/api/devices/{PLAIN}");

    // Unset: an ATX board without extras.
    let v = app.device(PLAIN).await;
    assert_eq!(v["board"]["custom"], false, "{v}");
    assert_eq!(v["board"]["shape"]["form"], "atx");
    assert_eq!(v["board"]["shape"]["dimms"], 4);
    let dr = snap(&app, PLAIN).drawing.unwrap();
    // The board at ATX size, its ARGB headers' strips below it.
    let base = dr.size_mm;
    assert!(base[0] == 244.0 && base[1] >= 305.0, "{base:?}");
    assert!(dr.screen.is_none());
    let sized = |w: f32, h: f32| [base[0] * w / 244.0, base[1] * h / 305.0];
    // The known board has no shape to pick.
    assert_eq!(app.device(BOARD).await["board"], Value::Null);
    let (status, v) = app.send("PATCH", &format!("/api/devices/{BOARD}"), json!({ "board": { "form": "mini_itx" } })).await;
    assert_eq!(status, BAD, "{v}");

    // Placed by hand, at true size (16 mm a unit).
    let before = Placement { x: 20.0, y: 4.0, w: base[0] / 16.0, h: base[1] / 16.0, rotation: 0.0, mirror: false };
    let (status, v) = app.send("PATCH", &uri, json!({ "placement": before })).await;
    assert_eq!(status, OK, "{v}");
    let leds = dr.leds.len();
    // Mini-ITX with a screen on the chipset: two memory slots, one x16 slot, a screen.
    let (status, v) = app.send("PATCH", &uri, json!({ "board": { "form": "mini_itx", "screen": "chipset", "chipset_rgb": true } })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["board"]["custom"], true);
    assert_eq!(v["board"]["shape"]["form"], "mini_itx");
    assert_eq!(v["board"]["shape"]["dimms"], 2, "Mini-ITX boards have two");
    assert!(v["board"]["words"].as_str().unwrap().starts_with("Mini-ITX"), "{v}");
    let dr = snap(&app, PLAIN).drawing.unwrap();
    assert_eq!(dr.size_mm, sized(170.0, 170.0));
    assert!(dr.screen.is_some());
    assert_eq!(dr.leds.len(), leds, "the same LEDs");
    let kinds: Vec<&str> = dr.slots.iter().map(|s| s.kind.as_str()).collect();
    assert_eq!(kinds, ["cpu", "memory", "memory", "gpu"]);
    // The placement keeps its scale: smaller, from the same corner.
    let after = saved(&app, PLAIN).placement.unwrap();
    assert_eq!((after.x, after.y), (before.x, before.y));
    assert!((after.w - before.w * 170.0 / 244.0).abs() < 1e-3 && (after.h - before.h * 170.0 / 305.0).abs() < 1e-3, "{before:?} → {after:?}");
    assert_eq!(saved(&app, PLAIN).board.unwrap().dimms, 2);

    // A card in its slot follows the board's new shape.
    let (status, v) = app.send("POST", &format!("/api/devices/{GPU}/gpu_in_slot"), json!({ "board": PLAIN, "slot": "PCIEX16_1" })).await;
    assert_eq!(status, OK, "{v}");
    let (status, _) = app.send("PATCH", &uri, json!({ "board": { "form": "eatx" } })).await;
    assert_eq!(status, OK);
    assert_eq!(snap(&app, PLAIN).drawing.unwrap().size_mm, sized(277.0, 305.0));
    assert!(near(saved(&app, GPU).placement.unwrap(), in_slot(&app, PLAIN, "PCIEX16_1")));

    // null: back to the plain ATX board, nothing kept.
    let (status, v) = app.send("PATCH", &uri, json!({ "board": null })).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["board"]["custom"], false);
    assert_eq!(saved(&app, PLAIN).board, None);
    assert_eq!(snap(&app, PLAIN).drawing.unwrap().size_mm, base);
}

/// Settings saved before board shapes and slots read as before, and the new ones
/// round-trip.
#[test]
fn board_and_mount_settings_read_and_round_trip() {
    let old: DeviceSettings = serde_json::from_value(json!({ "enabled": true })).unwrap();
    assert_eq!((old.board, old.mount.clone()), (None, None));
    let v = serde_json::to_value(&old).unwrap();
    assert!(v.get("board").is_none() && v.get("mount").is_none(), "{v}");
    let new: DeviceSettings = serde_json::from_value(json!({
        "board": { "form": "micro_atx", "screen": "io_cover", "io_rgb": true },
        "mount": { "board": BOARD, "slot": "PCIEX16_2" },
    }))
    .unwrap();
    let again: DeviceSettings = serde_json::from_value(serde_json::to_value(&new).unwrap()).unwrap();
    assert_eq!((again.board, again.mount.clone()), (new.board, new.mount));
    assert_eq!(again.board.unwrap().dimms, 4);
}

/// A layout saved when boards were drawn lying on their side: the memory on the
/// board's slots and the pump head on its socket stay on them once it is upright.
#[tokio::test]
async fn memory_and_pump_head_stay_on_a_board_drawn_upright_now() {
    use candela_core::layout::Part;
    let app = TestApp::new("board-turned");
    app.state.rebuild_engine();
    let now = snap(&app, BOARD).drawing.unwrap().size_mm;
    let was = [305.0, 277.0 + (now[1] - 305.0)];
    // Then: the board 16 mm a unit, its memory kit on its four slots (from x 214 mm,
    // 9.5 mm apart, 134 mm long from y 18) and the pump head on its socket at (128, 52).
    let board = Placement { x: 30.0, y: 20.0, w: was[0] / 16.0, h: was[1] / 16.0, rotation: 0.0, mirror: false };
    let then = |[x, y]: [f32; 2]| [board.x + x / 16.0, board.y + y / 16.0];
    let kit_at = then([214.0 + 2.75 + 1.5 * 9.5, 18.0 + 67.0]);
    let pump_at = then([128.0 + 26.0, 52.0 + 29.0]);
    let ram_mm = snap(&app, "virtual:ram1").drawing.unwrap().size_mm;
    let centred = |c: [f32; 2], w: f32, h: f32| Placement { x: c[0] - w / 2.0, y: c[1] - h / 2.0, w, h, rotation: 0.0, mirror: false };
    {
        let mut cfg = lock(&app.state.config);
        let b = cfg.devices.entry(BOARD.into()).or_default();
        b.placement = Some(board);
        b.drawing_mm = Some(was);
        b.link = Some("old".into());
        let ram = cfg.devices.entry("virtual:ram1".into()).or_default();
        ram.placement = Some(centred(kit_at, ram_mm[0] / 16.0, ram_mm[1] / 16.0));
        ram.link = Some("old".into());
        let aio = cfg.devices.entry("virtual:aio".into()).or_default();
        let mut pump = Part::of_zones(0..1, "", centred(pump_at, 4.5, 4.5));
        pump.link = Some("old".into());
        aio.parts = vec![pump];
        aio.pump_placed = true;
    }
    app.state.rebuild_engine();
    let b = saved(&app, BOARD);
    let dr = snap(&app, BOARD).drawing.unwrap();
    let upright = Board { placement: b.placement.unwrap(), drawing: &dr };
    let centre = |p: Placement| [p.x + p.w / 2.0, p.y + p.h / 2.0];
    let close = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-3;
    // Now: the first memory slot at (184, 14), the socket at (100, 50).
    let kit_now = upright.to_canvas([184.0 + 2.75 + 1.5 * 9.5, 14.0 + 67.0]);
    assert!(close(centre(saved(&app, "virtual:ram1").placement.unwrap()), kit_now), "the memory on the slots");
    let socket = sockets::sockets(&[upright]).remove(0);
    assert!(close(centre(saved(&app, "virtual:aio").parts[0].placement), socket.centre), "the pump head on the socket");
    assert_eq!(b.drawing_mm, Some(now));
    // Once only: a rebuild moves nothing more.
    let ram = saved(&app, "virtual:ram1").placement;
    app.state.rebuild_engine();
    assert_eq!(saved(&app, "virtual:ram1").placement, ram);
}
