//! The games of the demo (`--demo`): three made up, with bindings written by hand, so
//! the Games tab can be looked at without a game. One file holds every action
//! (`complete`), one only what the player changed, and one can't be read.

use super::{FileInfo, GameState, Seen};
use candela_games::keys::{Action, Binding, GameKeys, Group, Holds, KeysError, Part};

/// When the demo's files changed: 2026-12-24 18:00 UTC.
const CHANGED: u64 = 1_798_128_000;

fn key(k: &'static str) -> Part {
    Part::Key(k)
}

fn mouse(m: &str) -> Part {
    Part::Mouse(m.into())
}

fn other(w: &str) -> Part {
    Part::Other(w.into())
}

fn action(id: &str, name: &str, group: &str, changed: bool, bindings: Vec<Vec<Part>>) -> Action {
    Action {
        id: id.into(),
        name: name.into(),
        group: Some(group.into()),
        changed,
        bindings: bindings.into_iter().map(|parts| Binding { parts }).collect(),
        short: None,
    }
}

fn group(id: &str, name: &str) -> Group {
    Group { id: id.into(), name: name.into() }
}

/// A rally game whose file holds every action.
fn rally() -> GameKeys {
    GameKeys {
        complete: true,
        preset: None,
        layout: None,
        groups: vec![group("driving", "Driving"), group("camera", "Camera"), group("menu", "Menu")],
        actions: vec![
            action("accelerate", "Accelerate", "driving", false, vec![vec![key("KeyW")], vec![key("ArrowUp")]]),
            action("brake", "Brake", "driving", false, vec![vec![key("KeyS")], vec![key("ArrowDown")]]),
            action("steer_left", "Steer left", "driving", false, vec![vec![key("KeyA")], vec![key("ArrowLeft")]]),
            action("steer_right", "Steer right", "driving", false, vec![vec![key("KeyD")], vec![key("ArrowRight")]]),
            action("handbrake", "Handbrake", "driving", false, vec![vec![key("Space")]]),
            action("boost", "Boost", "driving", true, vec![vec![key("ShiftLeft")], vec![mouse("back")]]),
            action("horn", "Horn", "driving", false, vec![vec![key("KeyH")]]),
            action("reset_car", "Reset car", "driving", false, vec![vec![key("KeyR")]]),
            action("shift_up", "Shift up", "driving", false, vec![vec![key("KeyE")], vec![other("Wheel, right paddle")]]),
            action("shift_down", "Shift down", "driving", false, vec![vec![key("KeyQ")], vec![other("Wheel, left paddle")]]),
            action("look_back", "Look back", "camera", true, vec![vec![key("KeyC")]]),
            action("change_camera", "Change camera", "camera", false, vec![vec![key("KeyV")]]),
            action("zoom_map", "Zoom map", "camera", false, vec![vec![key("KeyY")]]),
            action("replay", "Replay", "camera", false, vec![]),
            action("map", "Map", "menu", false, vec![vec![key("KeyM")]]),
            action("telemetry", "Telemetry", "menu", true, vec![vec![key("ControlLeft"), key("KeyI")]]),
            action("voice_chat", "Voice chat", "menu", false, vec![vec![key("KeyT")]]),
            action("photo_mode", "Photo mode", "menu", false, vec![vec![key("F2")]]),
            action("pause", "Pause", "menu", false, vec![vec![key("Escape")]]),
        ],
        unknown: 0,
        unknown_names: Vec::new(),
    }
}

/// A ship game whose file holds only what the player changed, on a named preset.
fn patrol() -> GameKeys {
    GameKeys {
        complete: false,
        preset: Some("standard_v2".into()),
        layout: Some("de-DE".into()),
        groups: vec![group("ship", "Ship"), group("crew", "Crew")],
        actions: vec![
            action("fire_guns", "Fire guns", "ship", true, vec![vec![mouse("left")], vec![other("Stick, button 1")]]),
            action("torpedo", "Torpedo", "ship", true, vec![vec![key("KeyQ"), key("KeyE")]]),
            action("searchlight", "Searchlight", "ship", true, vec![vec![key("KeyL")]]),
            action("full_ahead", "Full ahead", "ship", true, vec![vec![key("ShiftLeft"), key("KeyW")], vec![other("Stick, button 3")]]),
            action("anchor", "Anchor", "ship", true, vec![]),
            action("signal_flags", "Signal flags", "crew", true, vec![vec![other("Key 250")]]),
            action("repair", "Repair", "crew", true, vec![vec![key("KeyZ")]]),
            action("binoculars", "Binoculars", "crew", true, vec![vec![mouse("right")]]),
        ],
        unknown: 1,
        unknown_names: vec!["Key 250".into()],
    }
}

/// The demo's games.
pub(super) fn games() -> Vec<Seen> {
    vec![
        Seen {
            id: "demo_rally".into(),
            name: "Lumen Rally".into(),
            experimental: true,
            holds: Holds::All,
            state: GameState::Read,
            keys: Some(rally()),
            error: None,
            file: Some(FileInfo { name: "controls.cfg".into(), changed: CHANGED, from: None }),
        },
        Seen {
            id: "demo_patrol".into(),
            name: "Harbor Patrol".into(),
            experimental: true,
            holds: Holds::Changes,
            state: GameState::Read,
            keys: Some(patrol()),
            error: None,
            file: Some(FileInfo { name: "settings.blk".into(), changed: CHANGED - 3600, from: Some("TEST".into()) }),
        },
        Seen {
            id: "demo_quarry".into(),
            name: "Quarry Tycoon".into(),
            experimental: true,
            holds: Holds::All,
            state: GameState::CantRead,
            keys: None,
            error: Some(KeysError { text: "The file ends in the middle of a binding.".into(), line: Some(212) }),
            file: None,
        },
    ]
}
