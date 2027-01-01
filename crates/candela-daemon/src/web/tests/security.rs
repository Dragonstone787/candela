//! Security over HTTP: what only this PC may do, pairing other computers, and the
//! headers every answer carries.

use super::{FORBIDDEN, LAN, LOOPBACK, OK, TestApp, peer};
use crate::config::Config;
use crate::state::lock;
use crate::web::router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tower::ServiceExt;

const UNAUTHORIZED: StatusCode = StatusCode::UNAUTHORIZED;

/// Every route that changes the system or reads private data, with a body that
/// does nothing lasting from this PC either (an unknown id, a missing confirmation).
const THIS_PC_ONLY: &[(&str, &str, Option<&str>)] = &[
    ("POST", "/api/devices/rescan", None),
    (
        "PATCH",
        "/api/devices/virtual:keyboard",
        Some(r#"{"options": {}}"#),
    ),
    (
        "PATCH",
        "/api/devices/virtual:keyboard",
        Some(r#"{"enabled": true}"#),
    ),
    ("POST", "/api/shutdown", None),
    ("POST", "/api/admin", None),
    (
        "POST",
        "/api/conflicts/stop",
        Some(r#"{"app": "nope", "processes": []}"#),
    ),
    ("GET", "/api/conflicts/autostart?app=iCUE", None),
    (
        "POST",
        "/api/conflicts/autostart",
        Some(r#"{"app": "nope", "start_with_windows": true}"#),
    ),
    (
        "POST",
        "/api/conflicts/keep-stopped",
        Some(r#"{"app": "nope", "keep_stopped": true}"#),
    ),
    (
        "PUT",
        "/api/modules/keychron_qmk",
        Some(r#"{"installed": true}"#),
    ),
    ("GET", "/api/system", None),
    ("POST", "/api/system/install", Some(r#"{"id": "nope"}"#)),
    ("PUT", "/api/system/autostart", Some("{}")),
    ("POST", "/api/update/check", None),
    ("POST", "/api/update/choice", Some(r#"{"version": "0.0.1", "choice": "skip"}"#)),
    ("POST", "/api/update/install", None),
    ("POST", "/api/update/install_admin", None),
    ("PATCH", "/api/lcds/virtual_lcd%3Aaio", Some("{}")),
    (
        "POST",
        "/api/lcds/virtual_lcd%3Amotherboard/flash/0",
        Some("{}"),
    ),
    (
        "POST",
        "/api/lcds/virtual_lcd%3Amotherboard/flash/0/erase",
        Some("{}"),
    ),
    ("PUT", "/api/lcd/themes", Some("{}")),
    ("PUT", "/api/lcd/layouts", Some("{}")),
    ("POST", "/api/lcd/firmware/check", Some("{}")),
    ("POST", "/api/lcd/firmware/flash", Some("{}")),
    ("POST", "/api/lcd/firmware/downloads", Some(r#"{"what": "nope"}"#)),
    // Nothing downloaded yet: no folder to open.
    ("POST", "/api/lcd/firmware/downloads/open", None),
    ("DELETE", "/api/profiles/nope", None),
    ("POST", "/api/profiles/nope/rename", Some(r#"{"to": "x"}"#)),
    ("GET", "/api/processes", None),
    ("GET", "/api/triggers", None),
    ("GET", "/api/programs", None),
    ("GET", "/api/programs/start-menu", None),
    ("GET", "/api/games/companions", None),
    ("GET", "/api/programs/icons/steam/1", None),
    ("PUT", "/api/components/user.x", Some("{}")),
    ("DELETE", "/api/components/user.x", None),
    ("POST", "/api/chroma/test", None),
    ("POST", "/api/chroma/library", Some(r#"{"action": "nope"}"#)),
    ("PUT", "/api/fans/virtual:hub/nope", Some("{}")),
    ("POST", "/api/fans/curves", Some("{}")),
    ("PUT", "/api/fans/curves/nope", Some("{}")),
    ("DELETE", "/api/fans/curves/nope", None),
    ("DELETE", "/api/fans/nope:device", None),
    ("POST", "/api/sensors/calculated", Some("{}")),
    ("PUT", "/api/sensors/calculated/nope", Some("{}")),
    ("DELETE", "/api/sensors/calculated/nope", None),
    ("PUT", "/api/sensors/parts", Some(r#"{"group":"wireview/X","part":"own"}"#)),
    ("PUT", "/api/sensors/cards", Some(r#"{"card":"nope"}"#)),
    ("POST", "/api/alerts", Some("{}")),
    ("PUT", "/api/alerts/nope", Some("{}")),
    ("DELETE", "/api/alerts/nope", None),
    ("PATCH", "/api/settings", Some("{}")),
    ("GET", "/api/log", None),
    ("GET", "/api/keyboard", None),
    ("GET", "/api/report", None),
    ("DELETE", "/api/device-rules/nope", None),
    (
        "POST",
        "/api/import",
        Some(r#"{"text": "{}", "save": true}"#),
    ),
    ("PUT", "/api/themes/nope", Some("{}")),
    ("DELETE", "/api/themes/nope", None),
    ("POST", "/api/themes/import?name=nope.json", Some("{}")),
    ("POST", "/api/themes/import/nope", Some(r#"{"pick": []}"#)),
    // An empty search and a name that isn't one: refused before anything goes to open-vsx.org.
    ("GET", "/api/themes/openvsx/search?q=", None),
    (
        "POST",
        "/api/themes/openvsx/install",
        Some(r#"{"namespace": "", "name": "", "version": ""}"#),
    ),
    ("PUT", "/api/appearance", Some("{}")),
    ("POST", "/api/appearance/reset", None),
    ("GET", "/api/pairing", None),
    // The whole setup: an export may hold secrets, an import or restore replaces
    // everything (refused here: no file, no such backup).
    ("GET", "/api/setup/export", None),
    ("GET", "/api/setup/backups", None),
    ("GET", "/api/setup/backups/nope", None),
    ("GET", "/api/setup/backups/nope/read", None),
    ("DELETE", "/api/setup/backups/nope", None),
    ("POST", "/api/setup/import/read", Some("{}")),
    ("POST", "/api/setup/import?parts=lighting", Some("{}")),
    ("POST", "/api/setup/backups/nope/restore", Some(r#"{"parts": []}"#)),
    // The local token: where it is, a ticket (nothing lasting), and a new one
    // (refused from this PC too while the local API is open, as in these tests).
    ("GET", "/api/local", None),
    ("POST", "/api/local/ticket", None),
    ("POST", "/api/local/rotate", None),
    ("POST", "/api/local/key", None),
    // Last: it changes the pairing code the requests above use.
    ("POST", "/api/pairing/rotate", None),
];

fn json_body(body: Option<&str>) -> Option<Value> {
    body.map(|b| serde_json::from_str(b).unwrap())
}

#[tokio::test]
async fn what_changes_the_system_is_for_this_pc_only() {
    let app = TestApp::new("guards");
    for (method, uri, body) in THIS_PC_ONLY {
        let (status, v) = app.lan_call(method, uri, json_body(*body)).await;
        assert_eq!(
            status, FORBIDDEN,
            "{method} {uri} from another computer: {v}"
        );
    }
    assert!(
        !app.state.shutdown.load(Ordering::SeqCst),
        "nothing was done"
    );
    for (method, uri, body) in THIS_PC_ONLY {
        let (status, v) = app.call(method, uri, json_body(*body), &[]).await;
        assert!(
            status != FORBIDDEN && status != UNAUTHORIZED,
            "{method} {uri} from this PC: {status} {v}"
        );
    }
    // A request without the address every connection has counts as another computer.
    let req = Request::builder()
        .method("GET")
        .uri("/api/processes")
        .header("host", "127.0.0.1:7733")
        .body(Body::empty())
        .unwrap();
    let resp = router(Arc::clone(&app.state)).oneshot(req).await.unwrap();
    assert_eq!(resp.status(), UNAUTHORIZED);
}

/// More routes for this PC only, asked from another computer alone (from this PC
/// they would do something): the route as the router names it, and a body its
/// handler can read.
const THIS_PC_ONLY_TOO: &[(&str, &str, Option<&str>)] = &[
    ("DELETE", "/api/adapters/nope", Some("{}")),
    ("DELETE", "/api/capture/sessions/nope", Some("{}")),
    ("DELETE", "/api/fans/virtual:hub/nope/measured", Some("{}")),
    ("DELETE", "/api/gpu-bench/results/nope", Some("{}")),
    ("DELETE", "/api/gpu-test/crashes/nope", Some("{}")),
    ("DELETE", "/api/gpu-test/runs/nope", Some("{}")),
    ("DELETE", "/api/gpu-tune/failed/nope", Some("{}")),
    ("DELETE", "/api/gpu-tune/results/nope", Some("{}")),
    ("DELETE", "/api/gpu/nope/presets/nope", Some("{}")),
    ("DELETE", "/api/lcd/pictures/nope", Some("{}")),
    ("DELETE", "/api/lcd/windows/nope", Some("{}")),
    ("POST", "/api/firmware/choice", Some(r#"{"maker":"nope","product":"hub","version":"1.0","choice":"skip"}"#)),
    ("POST", "/api/firmware/install", Some(r#"{"maker":"nope","product":"hub","version":"1.0"}"#)),
    ("POST", "/api/firmware/forget", Some(r#"{"maker":"nope","product":"hub"}"#)),
    ("DELETE", "/api/makers/nope", Some("{}")),
    ("GET", "/api/makers/nope/versions", None),
    ("POST", "/api/makers", Some(r#"{"sha256":""}"#)),
    ("POST", "/api/makers/look", Some(r#"{"repository":"example/candela"}"#)),
    ("POST", "/api/makers/look_at_file", Some("{}")),
    ("POST", "/api/makers/nope/check", Some("{}")),
    ("POST", "/api/makers/nope/choice", Some(r#"{"version":"1.0.0","choice":"skip"}"#)),
    ("POST", "/api/makers/nope/install", Some(r#"{"version":"1.0.0"}"#)),
    ("PUT", "/api/makers/nope", Some(r#"{"on":false}"#)),
    ("POST", "/api/log/page-error", Some(r#"{"message":"x","file":"y.js","line":1}"#)),
    ("DELETE", "/api/micfx/measure", Some("{}")),
    ("DELETE", "/api/micfx/test-recording", Some("{}")),
    ("DELETE", "/api/mixes/channels/nope", Some("{}")),
    ("DELETE", "/api/netlights/nope", Some("{}")),
    ("DELETE", "/api/sounds/nope", Some("{}")),
    ("PATCH", "/api/audio", Some("{}")),
    ("PATCH", "/api/audio/apps/nope", Some("{}")),
    ("PATCH", "/api/audio/chatmix", Some("{}")),
    ("PATCH", "/api/audio/game-profiles", Some("{}")),
    ("PATCH", "/api/idle", Some("{}")),
    ("PATCH", "/api/lcd/windows/nope", Some("{}")),
    ("PATCH", "/api/micfx", Some("{}")),
    ("PATCH", "/api/mixes", Some("{}")),
    ("PATCH", "/api/mixes/channels/nope", Some("{}")),
    ("PATCH", "/api/wavelink", Some("{}")),
    ("POST", "/api/adapters/reload", Some("{}")),
    ("POST", "/api/capture/import", Some("{}")),
    ("POST", "/api/capture/step", Some("{}")),
    ("POST", "/api/capture/stop", Some("{}")),
    ("POST", "/api/devices/nope/hand_back", Some("{}")),
    ("POST", "/api/devices/nope/page/areas/nope", Some(r#"{"what": "down", "x": 1, "y": 1}"#)),
    ("POST", "/api/devices/nope/page/press", Some(r#"{"button": "nope"}"#)),
    ("POST", "/api/devices/nope/reconnect", Some("{}")),
    ("POST", "/api/devices/nope/take_back", Some("{}")),
    ("POST", "/api/devices/nope/usb-power-saving", Some("{}")),
    ("POST", "/api/devices/nope/usb-reset", None),
    ("POST", "/api/gpu-bench/stop", Some("{}")),
    ("PUT", "/api/gpu-bench/results/nope", Some(r#"{"name": "nope"}"#)),
    ("POST", "/api/gpu-test/stop", Some("{}")),
    ("POST", "/api/gpu-tune/stop", Some("{}")),
    ("POST", "/api/gpu/stock", Some("{}")),
    ("POST", "/api/gpu/nope/accept-driver", Some("{}")),
    ("POST", "/api/gpu/nope/keep", Some("{}")),
    ("POST", "/api/gpu/nope/keep-stock", Some("{}")),
    ("POST", "/api/gpu/nope/presets/nope/apply", Some("{}")),
    ("POST", "/api/gpu/nope/reset", Some("{}")),
    ("POST", "/api/gpu/nope/revert", Some("{}")),
    ("POST", "/api/lcd/pictures", Some("{}")),
    ("POST", "/api/lcd/windows", Some("{}")),
    ("POST", "/api/lcds/nope/hand_back", Some("{}")),
    ("POST", "/api/lcds/nope/reconnect", Some("{}")),
    ("POST", "/api/lcds/nope/take_back", Some("{}")),
    ("POST", "/api/micfx/measure", Some("{}")),
    ("POST", "/api/micfx/plugin", Some("{}")),
    ("POST", "/api/micfx/test-recording", Some("{}")),
    ("POST", "/api/micfx/test-recording/play", Some("{}")),
    ("POST", "/api/mixes/channels", Some("{}")),
    // Signs with this PC's key.
    ("POST", "/api/packs/export", Some(r#"{"name": "nope"}"#)),
    ("POST", "/api/packs/read", Some("{}")),
    ("POST", "/api/packs/add", Some("{}")),
    ("POST", "/api/netlights/search", Some("{}")),
    ("POST", "/api/netlights/nope/hue/choices", Some("{}")),
    ("POST", "/api/netlights/nope/read", Some("{}")),
    ("POST", "/api/osd/preview", Some("{}")),
    ("POST", "/api/sensors/look-again", None),
    ("POST", "/api/sounds", Some("{}")),
    ("POST", "/api/sounds/play", Some(r#"{"sound": "io"}"#)),
    ("POST", "/api/sounds/stop", Some("{}")),
    ("POST", "/api/wavelink/rearm", Some("{}")),
    ("PUT", "/api/adapters/nope", Some("{}")),
    ("PUT", "/api/devices/nope/hand_to", Some("{}")),
    ("PUT", "/api/devices/nope/screen", Some("{}")),
    ("PUT", "/api/devices/nope/sleep", Some("{}")),
    ("PUT", "/api/displays/brightness", Some(r#"{"id": "nope", "level": 50}"#)),
    ("PUT", "/api/fans/safety", Some("{}")),
    ("PUT", "/api/gpu", Some("{}")),
    ("PUT", "/api/gpu/nope", Some("{}")),
    ("PUT", "/api/gpu/nope/presets/nope", Some("{}")),
    ("PUT", "/api/history/settings", Some("{}")),
    ("POST", "/api/sessions/start", Some("{}")),
    ("POST", "/api/sessions/stop", Some("{}")),
    ("DELETE", "/api/sessions/nope", None),
    ("DELETE", "/api/sessions", None),
    ("PATCH", "/api/hotkeys", Some("{}")),
    ("POST", "/api/hotkeys", Some("{}")),
    ("PATCH", "/api/hotkeys/k1", Some("{}")),
    ("DELETE", "/api/hotkeys/k1", None),
    ("POST", "/api/hotkeys/check", Some("{}")),
    ("POST", "/api/hotkeys/pause", Some("{}")),
    ("POST", "/api/hotkeys/heard", Some("{}")),
    ("POST", "/api/hotkeys/pressed", Some("{}")),
    ("POST", "/api/keyboard/preview", Some(r#"{"base": "00000409"}"#)),
    ("POST", "/api/keyboard/layouts", Some(r#"{"name": "nope", "base": "00000409"}"#)),
    ("PUT", "/api/keyboard/layouts/nope", Some(r#"{"name": "nope", "base": "00000409"}"#)),
    ("DELETE", "/api/keyboard/layouts/nope", Some("{}")),
    ("PATCH", "/api/keyboards/nope/keys", Some(r#"{"changes": []}"#)),
    ("POST", "/api/keyboards/nope/keys/restore", Some(r#"{"to": "first"}"#)),
    ("POST", "/api/keyboards/nope/keys/keep", Some("{}")),
    ("PUT", "/api/mqtt", Some("{}")),
    ("PUT", "/api/netlights/nope/hue", Some("{}")),
    ("PUT", "/api/osd", Some("{}")),
    ("PUT", "/api/profiles/nope/settings", Some("{}")),
    ("PUT", "/api/tray", Some("{}")),
    ("PUT", "/api/wavelink/effect", Some("{}")),
    ("POST", "/api/setup/backups", Some("{}")),
    ("POST", "/api/capture/start", Some(r#"{"devices": []}"#)),
    ("POST", "/api/capture/hand_back", Some(r#"{"devices": []}"#)),
    ("POST", "/api/capture/take_back", Some(r#"{"devices": []}"#)),
    ("POST", "/api/capture/take_back_after", Some(r#"{"take_back": true}"#)),
    ("POST", "/api/gpu-bench/start", Some(r#"{"card": "nope"}"#)),
    ("POST", "/api/gpu-test/start", Some(r#"{"card": "nope"}"#)),
    ("POST", "/api/gpu-tune/start", Some(r#"{"card": "nope", "goal": "nope"}"#)),
    ("POST", "/api/gpu-tune/start-note/dismiss", Some("{}")),
    ("POST", "/api/gpu-tune/results/nope/dismiss", Some(r#"{"crash": "nope"}"#)),
    ("POST", "/api/gpu/import", Some(r#"{"gpu": "nope", "path": "", "set": "", "name": ""}"#)),
    ("POST", "/api/fans/import", Some(r#"{"path": "", "offer": ""}"#)),
    ("POST", "/api/fans/test", Some("{}")),
    ("POST", "/api/fans/imported/keep", None),
    ("POST", "/api/fans/test/keep", Some("{}")),
    ("POST", "/api/fans/test/stop", Some("{}")),
    ("POST", "/api/lighting/import", Some(r#"{"items": []}"#)),
    ("POST", "/api/audio/import", Some(r#"{"items": []}"#)),
    ("DELETE", "/api/micfx/saved", Some(r#"{"name": "nope"}"#)),
    ("POST", "/api/gpu/nope/presets", Some(r#"{"name": "nope"}"#)),
    ("POST", "/api/netlights", Some(r#"{"kind": "wled", "host": "192.0.2.1"}"#)),
    ("POST", "/api/netlights/pair", Some(r#"{"kind": "wled", "host": "192.0.2.1"}"#)),
];

/// What a paired computer may change: the lighting and what goes with it. Every
/// other route that isn't a plain read is for this PC only. (`PATCH
/// /api/devices/{id}` is on the other list for its `options` and `enabled`; a
/// paired computer may still name and place the device.)
const PAIRED_COMPUTERS_MAY: &[(&str, &str)] = &[
    // A graphics card's place on the layout.
    ("DELETE", "/api/devices/{id}/gpu_in_slot"),
    ("POST", "/api/devices/{id}/gpu_in_slot"),
    // A device's own effects.
    ("DELETE", "/api/devices/{id}/scene"),
    ("PATCH", "/api/devices/{id}/scene"),
    ("PUT", "/api/devices/{id}/scene"),
    ("DELETE", "/api/groups/{id}/scene"),
    ("PATCH", "/api/groups/{id}/scene"),
    ("PUT", "/api/groups/{id}/scene"),
    ("PUT", "/api/scene"),
    ("PUT", "/api/scene/clock"),
    ("PUT", "/api/lighting/library"),
    ("PUT", "/api/lighting/animations"),
    ("POST", "/api/lighting/animations/try"),
    ("PUT", "/api/lighting/quick"),
    ("DELETE", "/api/lighting/quick"),
    // Profiles hold the lighting; deleting one drops its fan and GPU settings too, so that is for this PC.
    ("PUT", "/api/profiles/{name}"),
    // `POST /api/profiles/import`: from a paired computer only the file's lighting
    // comes in; its fans, GPU presets and rules are left out (see `profile_files.rs`).
    ("POST", "/api/profiles/{name}"),
    // A copy: from a paired computer its lighting only, as `POST /api/profiles/{name}` makes one.
    ("POST", "/api/profiles/{name}/duplicate"),
    // Switches the lighting; the profile's fan and GPU settings are applied only from this PC.
    ("POST", "/api/profiles/{name}/activate"),
    // The lighting's quick actions; the ones for fans and graphics cards refuse other computers.
    ("POST", "/api/quick"),
    ("POST", "/api/devices/{id}/highlight"),
    // How the lighting is laid out: zone lengths, a hub's rows, the pump head's place.
    ("POST", "/api/devices/{id}/zones/{zone}"),
    ("POST", "/api/devices/{id}/split_rows"),
    ("POST", "/api/devices/{id}/pump_on_socket"),
    // What hangs on a controller's lighting channels, and reading it from the device.
    ("PUT", "/api/devices/{id}/setup"),
    // Lights a port's first LEDs for up to two minutes; nothing is saved.
    ("POST", "/api/devices/{id}/ports/{port}/count"),
    ("DELETE", "/api/devices/{id}/ports/{port}/count"),
    ("POST", "/api/devices/{id}/detect"),
    ("POST", "/api/devices/{id}/refresh"),
    // Events and signals from the user's own tools, which lighting reacts to.
    ("POST", "/api/events"),
    ("POST", "/api/signals"),
    // What a coding agent on that computer does, and the lights for it.
    ("POST", "/api/agents"),
    ("PUT", "/api/agents/lights"),
    // Carries its adapter's own token.
    ("POST", "/api/adapters/{id}/push"),
    // Game lighting.
    ("POST", "/api/games/{id}/names/try"),
    ("PUT", "/api/games/wt/overg-warning"),
    ("PUT", "/api/games/wt/overspeed-warning"),
    // What the pages show: thresholds, dashboards, min and max, where a card's sensors are drawn.
    ("PUT", "/api/thresholds"),
    ("PUT", "/api/dashboards"),
    ("POST", "/api/sensors/reset"),
    ("PUT", "/api/gpu/board-sensors/{model}"),
    // Stops a shutdown that is counting down, from wherever the user is.
    ("POST", "/api/alerts/cancel"),
    // Checks that change nothing.
    ("POST", "/api/components/check"),
    ("POST", "/api/lcd/layout/check"),
    ("POST", "/api/lcd/layout/picture"),
    // Hides in a page's text what a problem report hides.
    ("POST", "/api/report/mask"),
    // Pairing itself.
    ("POST", "/api/pair"),
];

/// Every `(method, path)` the router's source names that isn't a GET: each
/// `.route("...", ...)` call under `src/`, with the methods it names.
fn routes_that_change() -> std::collections::BTreeSet<(String, String)> {
    routes(&["post", "put", "patch", "delete"])
}

/// Every `(method, path)` with one of `methods` that the router's source names.
fn routes(methods: &[&str]) -> std::collections::BTreeSet<(String, String)> {
    fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if name != "tests" {
                    files(&path, out);
                }
            } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
                out.push(path);
            }
        }
    }
    let mut sources = Vec::new();
    files(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut sources);
    let mut found = std::collections::BTreeSet::new();
    for file in sources {
        let text: Vec<char> = std::fs::read_to_string(&file).unwrap().chars().collect();
        let call: Vec<char> = ".route(".chars().collect();
        let mut at = 0;
        while at + call.len() < text.len() {
            if text[at..at + call.len()] != call[..] {
                at += 1;
                continue;
            }
            at += call.len();
            let mut i = at;
            while text[i].is_whitespace() {
                i += 1;
            }
            // A path made at run time (the website's files): those are reads.
            if text[i] != '"' {
                continue;
            }
            let end = i + 1 + text[i + 1..].iter().position(|c| *c == '"').unwrap();
            let path: String = text[i + 1..end].iter().collect();
            // The Razer Chroma listener's routes are another server's.
            if !path.starts_with("/api/") {
                at = end;
                continue;
            }
            // The rest of the call, without its strings and comments.
            let (mut depth, mut code, mut i) = (1, String::new(), end + 1);
            while depth > 0 {
                match text[i] {
                    '"' => i += 1 + text[i + 1..].iter().position(|c| *c == '"').unwrap(),
                    '/' if text[i + 1] == '/' => i += text[i..].iter().position(|c| *c == '\n').unwrap(),
                    c => {
                        depth += i32::from(c == '(') - i32::from(c == ')');
                        code.push(c);
                    }
                }
                i += 1;
            }
            for method in methods {
                let named = code.match_indices(&format!("{method}(")).any(|(at, _)| {
                    !code[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_')
                });
                if named {
                    found.insert((method.to_uppercase(), path.clone()));
                }
            }
        }
    }
    found
}

/// Whether the request path `uri` is one of the route `path` (`{name}` stands for
/// any one segment).
fn is_route(path: &str, uri: &str) -> bool {
    let uri = uri.split('?').next().unwrap();
    let (mut a, mut b) = (path.split('/'), uri.split('/'));
    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some(a), Some(b)) if a == b || (a.starts_with('{') && !b.is_empty()) => {}
            _ => return false,
        }
    }
}

/// A new route that changes something must be put on one side of the line: for
/// this PC only (and refused to other computers, which the lists' tests show), or
/// named as something a paired computer may do.
#[tokio::test]
async fn every_route_that_changes_something_is_on_one_side_of_the_line() {
    let app = TestApp::new("route-walk");
    for (method, uri, body) in THIS_PC_ONLY_TOO {
        let (status, v) = app.lan_call(method, uri, json_body(*body)).await;
        assert_eq!(status, FORBIDDEN, "{method} {uri} from another computer: {v}");
    }
    let routes = routes_that_change();
    assert!(routes.len() > 100, "the routes were read from the source: {}", routes.len());
    let this_pc_only = || THIS_PC_ONLY.iter().chain(THIS_PC_ONLY_TOO);
    let mut unsorted = Vec::new();
    for (method, path) in &routes {
        let this_pc = this_pc_only().any(|(m, uri, _)| m == method && is_route(path, uri));
        let paired = PAIRED_COMPUTERS_MAY.iter().any(|(m, p)| m == method && p == path);
        assert!(!(this_pc && paired), "{method} {path} is on both lists");
        if !this_pc && !paired {
            unsorted.push(format!("{method} {path}"));
        }
    }
    assert!(
        unsorted.is_empty(),
        "routes on neither list (THIS_PC_ONLY or THIS_PC_ONLY_TOO, PAIRED_COMPUTERS_MAY):\n{}",
        unsorted.join("\n")
    );
    // Nothing on the lists is left over from a route that is gone.
    for (method, path) in PAIRED_COMPUTERS_MAY {
        assert!(routes.contains(&(method.to_string(), path.to_string())), "{method} {path} is no route");
    }
    for (method, uri, _) in this_pc_only().filter(|(m, ..)| *m != "GET") {
        assert!(
            routes.iter().any(|(m, path)| m == method && is_route(path, uri)),
            "{method} {uri} is no route"
        );
    }
}

#[tokio::test]
async fn paired_computers_read_state_and_control_the_lighting() {
    let app = TestApp::new("lan-lighting");
    for uri in [
        "/api/status",
        "/api/devices",
        "/api/scene",
        "/api/profiles",
        "/api/layout",
        "/api/settings",
        "/api/fans",
    ] {
        let (status, v) = app.lan_call("GET", uri, None).await;
        assert_eq!(status, OK, "GET {uri}: {v}");
    }
    let lighting = [
        ("PUT", "/api/scene", json!({ "layers": [] })),
        ("PUT", "/api/profiles/Evening", json!({ "layers": [] })),
        ("POST", "/api/profiles/Evening/activate", json!({})),
        (
            "PATCH",
            "/api/devices/virtual:keyboard",
            json!({ "name": "Desk", "placement": { "x": 1, "y": 1, "w": 10, "h": 4 } }),
        ),
        (
            "PUT",
            "/api/devices/virtual:mouse/scene",
            json!({ "layers": [] }),
        ),
        (
            "POST",
            "/api/devices/virtual:mouse/highlight",
            json!({ "ms": 0 }),
        ),
        ("POST", "/api/events", json!({ "name": "test.event" })),
        ("POST", "/api/signals", json!({ "stream.viewers": 3 })),
    ];
    for (method, uri, body) in lighting {
        let (status, v) = app.lan_call(method, uri, Some(body)).await;
        assert_eq!(status, OK, "{method} {uri}: {v}");
    }
    assert_eq!(app.get("/api/profiles").await["active"], "Evening");
    assert_eq!(
        lock(&app.state.config)
            .device("virtual:keyboard")
            .name
            .as_deref(),
        Some("Desk")
    );
    // The status says which side of that line a page is on.
    assert_eq!(app.lan_call("GET", "/api/status", None).await.1["this_pc"], false);
    assert_eq!(app.get("/api/status").await["this_pc"], true);
}

/// A request and the whole answer: status, headers and body.
async fn send(
    app: &TestApp,
    from: [u8; 4],
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let host = if from == LOOPBACK {
        "127.0.0.1:7733"
    } else {
        "192.168.1.20:7733"
    };
    let mut req = Request::builder().method(method).uri(uri);
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
        req = req.header("host", host);
    }
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    if body.is_some() {
        req = req.header("content-type", "application/json");
    }
    let mut req = req
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    peer(&mut req, from);
    let resp = router(Arc::clone(&app.state)).oneshot(req).await.unwrap();
    let (status, headers) = (resp.status(), resp.headers().clone());
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 22)
        .await
        .unwrap();
    (status, headers, bytes.to_vec())
}

fn json_of(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap_or(Value::Null)
}

/// Text goes packed to another computer whose browser takes gzip (a phone over
/// Tailscale waits for every byte), and says that it depends on that; this PC's own
/// gets it as it is. Unpacked it is the same, and unchanged it still costs a 304.
#[tokio::test]
async fn answers_for_other_computers_are_packed() {
    use std::io::Read;
    let app = TestApp::new("packed");
    let browser = [("accept-encoding", "gzip, deflate, br")];
    for page in ["/", "/style.css", "/js/core.js"] {
        let (status, here, plain) = send(&app, LOOPBACK, "GET", page, &browser, None).await;
        assert_eq!(status, OK, "{page}");
        assert!(!here.contains_key(header::CONTENT_ENCODING), "{page}");
        let (status, there, packed) = send(&app, LAN, "GET", page, &browser, None).await;
        assert_eq!(status, OK, "{page}");
        assert_eq!(there[header::CONTENT_ENCODING], "gzip", "{page}");
        assert!(packed.len() * 2 < plain.len(), "{page}: {} of {}", packed.len(), plain.len());
        assert!(!there.contains_key(header::CONTENT_LENGTH) || there[header::CONTENT_LENGTH] == packed.len().to_string().as_str());
        let mut again = Vec::new();
        flate2::read::GzDecoder::new(&packed[..]).read_to_end(&mut again).unwrap();
        assert!(again == plain, "{page} is the same");
        // A browser there that doesn't take it.
        let (_, other, as_it_is) = send(&app, LAN, "GET", page, &[], None).await;
        assert!(!other.contains_key(header::CONTENT_ENCODING) && as_it_is == plain, "{page}");
        for headers in [&there, &other] {
            assert!(headers.get_all(header::VARY).iter().any(|v| v == "accept-encoding"), "{page}");
        }
        let tag = there[header::ETAG].to_str().unwrap();
        assert_eq!(tag, format!("W/{}", here[header::ETAG].to_str().unwrap()), "{page}");
        let kept = [browser[0], ("if-none-match", tag)];
        let (status, _, body) = send(&app, LAN, "GET", page, &kept, None).await;
        assert_eq!((status, body.len()), (StatusCode::NOT_MODIFIED, 0), "{page}");
    }
    // A short answer goes as it is.
    let (_, headers, _) = send(&app, LAN, "GET", "/api/status", &browser, None).await;
    assert!(!headers.contains_key(header::CONTENT_ENCODING));
}

#[tokio::test]
async fn other_computers_pair_with_the_code_shown_on_this_pc() {
    let app = TestApp::new("pairing");
    // Unpaired: the website loads (it asks for the code), the API doesn't.
    let (status, headers, body) = send(&app, LAN, "GET", "/api/status", &[], None).await;
    assert_eq!(status, UNAUTHORIZED);
    assert_eq!(json_of(&body)["pairing"], true);
    assert!(headers.contains_key(header::WWW_AUTHENTICATE));
    let (status, headers, _) = send(&app, LAN, "GET", "/", &[], None).await;
    assert_eq!(status, OK);
    assert!(
        headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    let upgrade = [
        ("connection", "upgrade"),
        ("upgrade", "websocket"),
        ("sec-websocket-version", "13"),
        ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
    ];
    assert_eq!(
        send(&app, LAN, "GET", "/api/live", &upgrade, None).await.0,
        UNAUTHORIZED,
        "live previews too"
    );
    // Adapter pushes carry their adapter's own token.
    assert_eq!(
        send(
            &app,
            LAN,
            "POST",
            "/api/adapters/nope/push",
            &[],
            Some(json!({}))
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    // Before Settings shows a code, there is none to pair with.
    let (status, _, _) = send(
        &app,
        LAN,
        "POST",
        "/api/pair",
        &[],
        Some(json!({ "code": "" })),
    )
    .await;
    assert_eq!(status, UNAUTHORIZED);

    // This PC shows the code (made now, and saved).
    let shown = app.get("/api/pairing").await;
    let code = shown["code"].as_str().unwrap().to_string();
    assert!(
        code.len() == 24 && code.split('-').all(|g| g.len() == 4),
        "{shown}"
    );
    assert_eq!(
        (&shown["lan"], &shown["bind"]),
        (&json!(false), &json!("127.0.0.1:7733"))
    );
    assert_eq!(shown["link"], format!("/pair?code={code}"));
    assert_eq!(
        app.get("/api/pairing").await["code"],
        code,
        "the same code until it is changed"
    );
    let saved = Config::load(&app.dir.join("config.json")).unwrap();
    assert_eq!(saved.pairing_code, Some(code.replace('-', "")));
    assert!(
        !app.get("/api/settings")
            .await
            .to_string()
            .contains(&code.replace('-', "")),
        "settings don't show it"
    );
    // Another computer, even paired, can't read or change it.
    let bearer = format!("Bearer {code}");
    let auth = [("authorization", bearer.as_str())];
    assert_eq!(
        send(&app, LAN, "GET", "/api/pairing", &auth, None).await.0,
        FORBIDDEN
    );

    // A wrong code pairs nothing; the right one, typed loosely, sets the cookie.
    let (status, headers, _) = send(
        &app,
        LAN,
        "POST",
        "/api/pair",
        &[],
        Some(json!({ "code": "ABCD-EFGH" })),
    )
    .await;
    assert_eq!(status, UNAUTHORIZED);
    assert!(!headers.contains_key(header::SET_COOKIE));
    let typed = code.to_lowercase().replace('-', " ");
    let (status, headers, _) = send(
        &app,
        LAN,
        "POST",
        "/api/pair",
        &[],
        Some(json!({ "code": typed })),
    )
    .await;
    assert_eq!(status, OK);
    let cookie = headers[header::SET_COOKIE].to_str().unwrap().to_string();
    let plain = code.replace('-', "");
    assert_eq!(
        cookie,
        format!(
            "candela_pairing_7733={plain}; Path=/; Max-Age=31536000; HttpOnly; SameSite=Strict"
        )
    );
    let jar = format!("theme=dark; candela_pairing_7733={plain}");
    assert_eq!(
        send(
            &app,
            LAN,
            "GET",
            "/api/status",
            &[("cookie", jar.as_str())],
            None
        )
        .await
        .0,
        OK
    );
    assert_eq!(
        send(&app, LAN, "GET", "/api/status", &auth, None).await.0,
        OK,
        "tools send it as a bearer token"
    );
    // The cookie of another service on this PC (another port) is no code here.
    let other = format!("candela_pairing_7734={plain}");
    assert_eq!(
        send(
            &app,
            LAN,
            "GET",
            "/api/status",
            &[("cookie", other.as_str())],
            None
        )
        .await
        .0,
        UNAUTHORIZED
    );
    // The link Settings shows pairs the browser that opens it.
    let (status, headers, _) =
        send(&app, LAN, "GET", &format!("/pair?code={code}"), &[], None).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers[header::LOCATION], "/");
    assert!(
        headers[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .starts_with("candela_pairing_7733=")
    );
    assert_eq!(
        send(&app, LAN, "GET", "/pair?code=nope", &[], None).await.0,
        UNAUTHORIZED
    );

    // A new code unpairs everything paired with the old one.
    let (status, renewed) = app.call("POST", "/api/pairing/rotate", None, &[]).await;
    assert_eq!(status, OK);
    assert_ne!(renewed["code"], code);
    assert_eq!(
        send(
            &app,
            LAN,
            "GET",
            "/api/status",
            &[("cookie", jar.as_str())],
            None
        )
        .await
        .0,
        UNAUTHORIZED
    );
    assert_eq!(
        send(&app, LAN, "GET", "/api/status", &auth, None).await.0,
        UNAUTHORIZED
    );
    // This PC never needs a code.
    assert_eq!(
        send(&app, LOOPBACK, "GET", "/api/status", &[], None)
            .await
            .0,
        OK
    );
}

/// The local token of the tests that sign in (see `local_token.rs`).
const TOKEN: &str = "5f0c1d2e3a4b59687786a5b4c3d2e1f05f0c1d2e3a4b59687786a5b4c3d2e1f0";

/// A browser session of `token`, as `/local` sets it in the cookie.
fn session(token: &str) -> String {
    use crate::local_token::{session_id, session_of, today};
    session_of(token, &session_id(today(), "445566778899aabbccddeeff"))
}

/// The page's key of `token` that goes with a session (see `local_auth.rs`).
fn page_key(token: &str) -> String {
    crate::local_token::page_key_of(token, "00112233445566778899aabb")
}

/// The key the page `/local` answered with keeps.
fn key_in(body: &[u8]) -> String {
    let page = String::from_utf8_lossy(body);
    let at = page.find("\"candela.pageKey\",\"").unwrap() + "\"candela.pageKey\",\"".len();
    page[at..].split('"').next().unwrap().to_string()
}

/// The WebSocket upgrade of the live connection.
const UPGRADE: [(&str, &str); 4] = [
    ("connection", "upgrade"),
    ("upgrade", "websocket"),
    ("sec-websocket-version", "13"),
    ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
];

/// The service as it runs (not `--open-local-api`): programs on this PC need the
/// token, kept in a file in the test's folder.
fn signing_in(name: &str) -> (TestApp, std::path::PathBuf) {
    let app = TestApp::new(name);
    let file = app.dir.join("local-token.txt");
    std::fs::create_dir_all(&app.dir).unwrap();
    std::fs::write(&file, TOKEN).unwrap();
    app.state.local_token.require(TOKEN.into(), Some(file.clone()));
    (app, file)
}

/// Whether an answer is the local sign-in refusal: 401 with the marker.
fn local_refusal((status, headers, body): &(StatusCode, HeaderMap, Vec<u8>)) -> bool {
    *status == UNAUTHORIZED && json_of(body)["local"] == true && headers.contains_key(header::WWW_AUTHENTICATE)
}

#[tokio::test]
async fn programs_on_this_pc_need_the_local_token() {
    let (app, _) = signing_in("local-token");
    let bearer = format!("Bearer {TOKEN}");
    let jar = format!("theme=dark; candela_local_7733={}", session(TOKEN));
    let key = page_key(TOKEN);
    let keyed = [("cookie", jar.as_str()), ("x-candela-key", key.as_str())];
    // Nothing: refused, with the marker the website shows its page for; the live
    // connection too.
    for uri in ["/api/devices", "/api/settings", "/api/pairing", "/api/local"] {
        assert!(local_refusal(&send(&app, LOOPBACK, "GET", uri, &[], None).await), "{uri}");
    }
    assert!(local_refusal(&send(&app, LOOPBACK, "POST", "/api/shutdown", &[], Some(json!({}))).await));
    assert!(local_refusal(&send(&app, LOOPBACK, "GET", "/api/live", &UPGRADE, None).await));
    assert!(!app.state.shutdown.load(Ordering::SeqCst));
    // A wrong token, the token of another length, another port's cookie, the
    // pairing code, the token itself in the cookie (a cookie holds a session, never
    // the token), a session as Bearer (it is no token), a session of another token:
    // refused.
    let wrong = format!("Bearer {}", "0".repeat(64));
    let other_port = format!("candela_local_7734={}", session(TOKEN));
    let token_cookie = format!("candela_local_7733={TOKEN}");
    let session_bearer = format!("Bearer {}", session(TOKEN));
    let other_token = format!("candela_local_7733={}", session(&"0".repeat(64)));
    for headers in [
        [("authorization", wrong.as_str())],
        [("authorization", "Bearer 5f0c1d2e3a4b5968")],
        [("cookie", other_port.as_str())],
        [("cookie", "candela_pairing_7733=5f0c1d2e3a4b59687786a5b4c3d2e1f05f0c1d2e3a4b59687786a5b4c3d2e1f0")],
        [("cookie", token_cookie.as_str())],
        [("authorization", session_bearer.as_str())],
        [("cookie", other_token.as_str())],
    ] {
        assert!(local_refusal(&send(&app, LOOPBACK, "GET", "/api/devices", &headers, None).await), "{headers:?}");
    }
    let code = app.pairing_code();
    let paired = format!("Bearer {code}");
    assert!(local_refusal(&send(&app, LOOPBACK, "GET", "/api/devices", &[("authorization", paired.as_str())], None).await));
    // The token as Bearer, or a session of it in the cookie with the page's key: in.
    // The cookie alone, which a server on another port could have taken: out.
    let (status, _, body) = send(&app, LOOPBACK, "GET", "/api/devices", &[("authorization", bearer.as_str())], None).await;
    assert_eq!(status, OK, "{}", json_of(&body));
    assert_eq!(send(&app, LOOPBACK, "GET", "/api/devices", &keyed, None).await.0, OK);
    assert!(local_refusal(&send(&app, LOOPBACK, "GET", "/api/devices", &[("cookie", jar.as_str())], None).await));
    let key_alone = [("x-candela-key", key.as_str())];
    assert!(local_refusal(&send(&app, LOOPBACK, "GET", "/api/devices", &key_alone, None).await));
    let lower = format!("bearer  {TOKEN} ");
    assert_eq!(send(&app, LOOPBACK, "GET", "/api/settings", &[("authorization", lower.as_str())], None).await.0, OK);
    // The live connection with the cookie: past the check (an in-process request
    // can't be upgraded, so the WebSocket layer answers it).
    let protocols = format!("candela, candela-key.{key}");
    let mut live = UPGRADE.to_vec();
    live.push(("cookie", jar.as_str()));
    assert!(local_refusal(&send(&app, LOOPBACK, "GET", "/api/live", &live, None).await), "the cookie alone");
    live.push(("sec-websocket-protocol", protocols.as_str()));
    let answer = send(&app, LOOPBACK, "GET", "/api/live", &live, None).await;
    assert!(!local_refusal(&answer) && answer.0 != FORBIDDEN, "{:?}", answer.0);

    // The open list: the website's files, the pairing link and `POST /api/pair`,
    // adapter pushes (their own token), and a status that only finds the instance.
    let (status, headers, _) = send(&app, LOOPBACK, "GET", "/", &[], None).await;
    assert_eq!(status, OK);
    assert!(headers[header::CONTENT_TYPE].to_str().unwrap().starts_with("text/html"));
    let push = send(&app, LOOPBACK, "POST", "/api/adapters/nope/push", &[], Some(json!({}))).await;
    assert_eq!(push.0, StatusCode::NOT_FOUND, "{}", json_of(&push.2));
    let pair = send(&app, LOOPBACK, "POST", "/api/pair", &[], Some(json!({ "code": "nope" }))).await;
    assert!(pair.0 == UNAUTHORIZED && json_of(&pair.2)["local"].is_null(), "{}", json_of(&pair.2));
    assert_eq!(send(&app, LOOPBACK, "GET", "/pair?code=nope", &[], None).await.0, UNAUTHORIZED);
    let nonce = crate::instance_file::nonce();
    let (status, _, body) = send(&app, LOOPBACK, "GET", &format!("/api/status?nonce={nonce}"), &[], None).await;
    assert_eq!(status, OK);
    let reduced = json_of(&body);
    let mut keys: Vec<&str> = reduced.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["instance", "proof", "signed_in", "uptime_s", "version"], "{reduced}");
    assert_eq!(reduced["signed_in"], false);
    assert_eq!(reduced["instance"], crate::instance::id());
    assert_eq!(reduced["proof"], json!(crate::instance::proof(&nonce)));
    let (_, _, body) = send(&app, LOOPBACK, "GET", "/api/status", &[("authorization", bearer.as_str())], None).await;
    let full = json_of(&body);
    assert!(full["signed_in"].is_null() && full["this_pc"] == true && full.get("devices").is_some(), "{full}");
}

/// `minecraft.json`, by which Candela's Minecraft mod finds the service: with it a
/// program can push the game's state and nothing else.
#[tokio::test]
async fn the_minecraft_mods_file_opens_its_push_and_nothing_else() {
    let (app, _) = signing_in("minecraft-file");
    let bearer = format!("Bearer {TOKEN}");
    let local = app.dir.join("local");
    app.state.minecraft_file.set_place(Some(&local), std::net::SocketAddr::from(([127, 0, 0, 1], 7733)));
    for id in ["minecraft", "cs2"] {
        let template = candela_games::adapter_templates().into_iter().find(|t| t["id"] == id).unwrap();
        let uri = format!("/api/adapters/{id}");
        // Adding it needs the sign-in.
        assert!(local_refusal(&send(&app, LOOPBACK, "PUT", &uri, &[], Some(template.clone())).await));
        let (status, _, body) = send(&app, LOOPBACK, "PUT", &uri, &[("authorization", bearer.as_str())], Some(template)).await;
        assert_eq!(status, OK, "{}", json_of(&body));
    }

    // An address and the adapter's own token: never the local token.
    let text = std::fs::read_to_string(local.join("candela").join(crate::minecraft_file::FILE)).unwrap();
    assert!(!text.contains(TOKEN));
    let file: Value = serde_json::from_str(&text).unwrap();
    let mut keys: Vec<&str> = file.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["format", "token", "url"]);
    let path = file["url"].as_str().unwrap().strip_prefix("http://127.0.0.1:7733").unwrap().to_string();
    let token = file["token"].as_str().unwrap().to_string();

    // As the mod does it: no sign-in, no header, the token in the address.
    let doc = json!({ "format": 1, "in_world": false });
    let push = |path: &str, token: &str| format!("{path}?token={token}");
    let (status, _, body) = send(&app, LOOPBACK, "POST", &push(&path, &token), &[], Some(doc.clone())).await;
    assert_eq!(status, OK, "{}", json_of(&body));
    for uri in [path.clone(), push(&path, &"0".repeat(32)), push("/api/adapters/cs2/push", &token)] {
        assert_eq!(send(&app, LOOPBACK, "POST", &uri, &[], Some(doc.clone())).await.0, FORBIDDEN, "{uri}");
    }

    // Nothing else opens with it, however it is sent.
    let as_bearer = format!("Bearer {token}");
    let as_cookie = format!("candela_local_7733={token}");
    for headers in [vec![], vec![("authorization", as_bearer.as_str())], vec![("cookie", as_cookie.as_str())]] {
        for (method, uri) in [
            ("GET", "/api/settings"),
            ("GET", "/api/games"),
            ("GET", "/api/adapters"),
            ("GET", "/api/adapters/minecraft"),
            ("PUT", "/api/adapters/minecraft"),
            ("DELETE", "/api/adapters/minecraft"),
            ("PUT", "/api/scene"),
            ("POST", "/api/events"),
            ("POST", "/api/local/ticket"),
        ] {
            let body = (method != "GET").then(|| json!({}));
            let answer = send(&app, LOOPBACK, method, &push(uri, &token), &headers, body).await;
            assert!(local_refusal(&answer), "{method} {uri} {headers:?}: {}", answer.0);
        }
    }
}

#[tokio::test]
async fn the_local_token_never_counts_from_another_computer() {
    let (app, _) = signing_in("local-token-lan");
    let bearer = format!("Bearer {TOKEN}");
    let jar = format!("candela_local_7733={}", session(TOKEN));
    // The token, as Bearer or cookie, from another computer: the pairing check's
    // refusal (not the local one).
    for headers in [[("authorization", bearer.as_str())], [("cookie", jar.as_str())]] {
        let (status, _, body) = send(&app, LAN, "GET", "/api/status", &headers, None).await;
        assert_eq!(status, UNAUTHORIZED);
        assert_eq!(json_of(&body)["pairing"], true);
    }
    // Pairing works as before, and the status is the whole one.
    let (status, v) = app.lan_call("GET", "/api/status", None).await;
    assert_eq!(status, OK);
    assert!(v["signed_in"].is_null() && v["this_pc"] == false, "{v}");
    assert_eq!(app.lan_call("GET", "/api/devices", None).await.0, OK);
    // A ticket can't be had, or used, from another computer.
    let code = app.pairing_code();
    let paired = format!("Bearer {code}");
    assert_eq!(send(&app, LAN, "POST", "/api/local/ticket", &[("authorization", paired.as_str())], None).await.0, FORBIDDEN);
    let ticket = app.state.local_token.ticket().unwrap();
    let (status, headers, _) = send(&app, LAN, "GET", &format!("/local?ticket={ticket}"), &[], None).await;
    assert_eq!(status, FORBIDDEN);
    assert!(!headers.contains_key(header::SET_COOKIE));
}

#[tokio::test]
async fn a_sign_in_ends_after_a_month_unused_and_lasts_while_used() {
    use crate::local_token::{session_id, session_of, today, SESSION_IDLE};
    let (app, file) = signing_in("local-idle");
    let made = |ago: u32| format!("candela_local_7733={}", session_of(TOKEN, &session_id(today() - ago, "445566778899aabbccddeeff")));
    let key = page_key(TOKEN);
    let with = |jar: String| {
        let (app, key) = (&app, key.clone());
        async move { send(app, LOOPBACK, "GET", "/api/devices", &[("cookie", jar.as_str()), ("x-candela-key", key.as_str())], None).await }
    };
    let (status, headers, _) = with(made(0)).await;
    assert_eq!(status, OK);
    assert!(!headers.contains_key(header::SET_COOKIE), "today's stays");
    // Used after some days: a new one of today.
    let (status, headers, _) = with(made(SESSION_IDLE - 1)).await;
    assert_eq!(status, OK);
    let fresh = headers[header::SET_COOKIE].to_str().unwrap();
    let value = fresh.strip_prefix("candela_local_7733=").unwrap().split(';').next().unwrap();
    assert_eq!(app.state.local_token.session_age(value, today()), Some(0));
    // Unused for a month: signed out.
    assert!(local_refusal(&with(made(SESSION_IDLE)).await));
    // A new token asked for with an older session: the one cookie set is of the new token.
    let rotate = [("cookie", made(3)), ("x-candela-key", key.clone())];
    let rotate: Vec<(&str, &str)> = rotate.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let (status, headers, _) = send(&app, LOOPBACK, "POST", "/api/local/rotate", &rotate, None).await;
    assert_eq!(status, OK);
    let set: Vec<_> = headers.get_all(header::SET_COOKIE).iter().collect();
    let value = set[0].to_str().unwrap().strip_prefix("candela_local_7733=").unwrap().split(';').next().unwrap();
    assert!(set.len() == 1 && app.state.local_token.accepts_session(value));
    let _ = std::fs::remove_file(file);
}

#[tokio::test]
async fn a_ticket_signs_a_browser_in_once() {
    let (app, file) = signing_in("local-ticket");
    let bearer = format!("Bearer {TOKEN}");
    let auth = [("authorization", bearer.as_str())];
    // Only with the token.
    assert!(local_refusal(&send(&app, LOOPBACK, "POST", "/api/local/ticket", &[], None).await));
    let (status, _, body) = send(&app, LOOPBACK, "POST", "/api/local/ticket", &auth, None).await;
    assert_eq!(status, OK);
    let answer = json_of(&body);
    let ticket = answer["ticket"].as_str().unwrap().to_string();
    assert_eq!(answer["link"], format!("/local?ticket={ticket}"));
    assert_eq!(answer["expires_s"], 10);
    assert!(!body.windows(TOKEN.len()).any(|w| w == TOKEN.as_bytes()), "the token stays out of it");
    // The link sets the cookie, a session (not the token), and a page that keeps the
    // page's key and goes on to the website.
    let (status, headers, body) = send(&app, LOOPBACK, "GET", &format!("/local?ticket={ticket}"), &[], None).await;
    assert_eq!(status, OK);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    let key = key_in(&body);
    assert!(app.state.local_token.accepts_page_key(&key) && !key.contains(TOKEN), "{key}");
    let cookie = headers[header::SET_COOKIE].to_str().unwrap().to_string();
    let value = cookie.strip_prefix("candela_local_7733=").unwrap().split(';').next().unwrap().to_string();
    assert!(cookie.ends_with("; Path=/; Max-Age=2592000; HttpOnly; SameSite=Strict"), "{cookie}");
    assert!(!cookie.contains(TOKEN) && value.contains('.'), "{cookie}");
    let jar = format!("candela_local_7733={value}");
    assert_eq!(send(&app, LOOPBACK, "GET", "/api/devices", &[("cookie", jar.as_str()), ("x-candela-key", key.as_str())], None).await.0, OK);
    // It is no token: as Bearer, refused.
    let as_bearer = format!("Bearer {value}");
    assert!(local_refusal(&send(&app, LOOPBACK, "GET", "/api/devices", &[("authorization", as_bearer.as_str())], None).await));
    // A browser with a session may ask for a ticket too (to open another window).
    assert_eq!(send(&app, LOOPBACK, "POST", "/api/local/ticket", &[("cookie", jar.as_str()), ("x-candela-key", key.as_str())], None).await.0, OK);
    // Once only: the second time goes on without the cookie.
    let (status, headers, _) = send(&app, LOOPBACK, "GET", &format!("/local?ticket={ticket}"), &[], None).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(!headers.contains_key(header::SET_COOKIE));
    for wrong in ["/local?ticket=", "/local?ticket=00112233445566778899aabbccddeeff"] {
        assert!(!send(&app, LOOPBACK, "GET", wrong, &[], None).await.1.contains_key(header::SET_COOKIE), "{wrong}");
    }
    // Where the token is, for Settings.
    let (status, _, body) = send(&app, LOOPBACK, "GET", "/api/local", &auth, None).await;
    assert_eq!(status, OK);
    assert_eq!(json_of(&body), json!({ "open": false, "file": file.display().to_string() }));
}

#[tokio::test]
async fn a_new_local_token_signs_everything_out() {
    let (app, file) = signing_in("local-rotate");
    let bearer = format!("Bearer {TOKEN}");
    let jar = format!("candela_local_7733={}", session(TOKEN));
    let key = page_key(TOKEN);
    let ticket = app.state.local_token.ticket().unwrap();
    // The browser that asks gets the new cookie, and its page a new key.
    let (status, headers, body) = send(&app, LOOPBACK, "POST", "/api/local/rotate", &[("cookie", jar.as_str()), ("x-candela-key", key.as_str())], None).await;
    assert_eq!(status, OK, "{}", json_of(&body));
    let new_key = json_of(&body)["key"].as_str().unwrap().to_string();
    let cookie = headers[header::SET_COOKIE].to_str().unwrap().to_string();
    let new = std::fs::read_to_string(&file).unwrap().trim().to_string();
    assert!(crate::local_token_file::valid(&new) && new != TOKEN, "{new}");
    assert!(cookie.starts_with("candela_local_7733=") && !cookie.contains(&new) && !cookie.contains(TOKEN), "{cookie}");
    let new_jar = cookie.split(';').next().unwrap().to_string();
    // The old token and cookie, and the ticket made before: out.
    assert!(local_refusal(&send(&app, LOOPBACK, "GET", "/api/devices", &[("authorization", bearer.as_str())], None).await));
    assert!(local_refusal(&send(&app, LOOPBACK, "GET", "/api/devices", &[("cookie", jar.as_str()), ("x-candela-key", key.as_str())], None).await));
    let (_, headers, _) = send(&app, LOOPBACK, "GET", &format!("/local?ticket={ticket}"), &[], None).await;
    assert!(!headers.contains_key(header::SET_COOKIE));
    // The new one: in.
    let renewed = format!("Bearer {new}");
    assert_eq!(send(&app, LOOPBACK, "GET", "/api/devices", &[("authorization", renewed.as_str())], None).await.0, OK);
    assert_eq!(send(&app, LOOPBACK, "GET", "/api/devices", &[("cookie", new_jar.as_str()), ("x-candela-key", new_key.as_str())], None).await.0, OK);
    let renewed_jar = format!("candela_local_7733={}", session(&new));
    assert_eq!(send(&app, LOOPBACK, "GET", "/api/devices", &[("cookie", renewed_jar.as_str()), ("x-candela-key", new_key.as_str())], None).await.0, OK);
    assert!(local_refusal(&send(&app, LOOPBACK, "GET", "/api/devices", &[("cookie", new_jar.as_str()), ("x-candela-key", key.as_str())], None).await), "the old key is out");
    // Not without it.
    assert!(local_refusal(&send(&app, LOOPBACK, "POST", "/api/local/rotate", &[], None).await));
}

/// A browser's session keeps no state in the service: after a restart with the same
/// token (the file's), it still signs the browser in.
#[tokio::test]
async fn a_browser_session_outlasts_a_restart() {
    let (first, _) = signing_in("local-session-1");
    let (_, headers, body) = send(&first, LOOPBACK, "GET", &format!("/local?ticket={}", first.state.local_token.ticket().unwrap()), &[], None).await;
    let jar = headers[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string();
    let key = key_in(&body);
    drop(first);
    // A page open meanwhile (an update) goes on with its cookie and key.
    let (restarted, _) = signing_in("local-session-2");
    assert_eq!(send(&restarted, LOOPBACK, "GET", "/api/devices", &[("cookie", jar.as_str()), ("x-candela-key", key.as_str())], None).await.0, OK);
}

/// `--open-local-api` (and these tests' default): this PC needs nothing, as before.
#[tokio::test]
async fn an_open_local_api_needs_no_token() {
    let app = TestApp::new("local-open");
    assert!(app.state.local_token.is_open());
    assert_eq!(send(&app, LOOPBACK, "GET", "/api/devices", &[], None).await.0, OK);
    let status = app.get("/api/status").await;
    assert!(status["signed_in"].is_null() && status.get("devices").is_some());
    assert_eq!(app.get("/api/local").await, json!({ "open": true, "file": null }));
    // A ticket still opens the website (no cookie to set), and there's no token to change.
    let (_, t) = app.call("POST", "/api/local/ticket", None, &[]).await;
    let ticket = t["ticket"].as_str().unwrap().to_string();
    let (status, headers, _) = send(&app, LOOPBACK, "GET", &format!("/local?ticket={ticket}"), &[], None).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(!headers.contains_key(header::SET_COOKIE));
    assert_eq!(app.call("POST", "/api/local/rotate", None, &[]).await.0, StatusCode::CONFLICT);
}

#[tokio::test]
async fn every_answer_carries_the_security_headers() {
    let app = TestApp::new("headers");
    let has_all = |headers: &HeaderMap, what: &str| {
        assert_eq!(headers[header::X_FRAME_OPTIONS], "DENY", "{what}");
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff", "{what}");
        assert_eq!(headers[header::REFERRER_POLICY], "no-referrer", "{what}");
        let csp = headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .to_string();
        for d in [
            "default-src 'self'",
            "frame-ancestors 'none'",
            "base-uri 'none'",
            "form-action 'self'",
        ] {
            assert!(csp.contains(d), "{what}: {d} in {csp}");
        }
        csp
    };
    // The website: its inline scripts run by their hashes, nothing else inline.
    let (status, headers, page) = send(&app, LOOPBACK, "GET", "/", &[], None).await;
    assert_eq!(status, OK);
    let csp = has_all(&headers, "the website");
    for hash in crate::request_checks::inline_script_hashes(&page) {
        assert!(csp.contains(&format!("'sha256-{hash}'")), "{csp}");
    }
    assert!(
        csp.contains("style-src 'self';") && !csp.contains("unsafe"),
        "{csp}"
    );
    assert!(
        csp.contains("connect-src 'self' ws://127.0.0.1:7733;"),
        "{csp}"
    );
    for uri in [
        "/js/main.js",
        "/app.css",
        "/style.css",
        "/kit.css",
        "/vendor/lit-all.min.js",
        "/icon.svg",
        "/api/status",
        "/api/nope",
    ] {
        has_all(&send(&app, LOOPBACK, "GET", uri, &[], None).await.1, uri);
    }
    // The same files at the address of their build, which the page names.
    let page = String::from_utf8_lossy(&page).into_owned();
    let build = page
        .split("src=\"/v/")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .expect("the page names its build");
    for path in ["js/main.js", "app.css", "vendor/lit-all.min.js", "icon.svg"] {
        let uri = format!("/v/{build}/{path}");
        has_all(&send(&app, LOOPBACK, "GET", &uri, &[], None).await.1, &uri);
    }
    // Refusals too: the Host check, the pairing check and a guard.
    let (status, headers, _) = send(
        &app,
        LOOPBACK,
        "GET",
        "/api/status",
        &[("host", "evil.example")],
        None,
    )
    .await;
    assert_eq!(status, FORBIDDEN);
    has_all(&headers, "a foreign host");
    let (status, headers, _) = send(&app, LAN, "GET", "/api/status", &[], None).await;
    assert_eq!(status, UNAUTHORIZED);
    has_all(&headers, "an unpaired computer");
    let (status, _) = app.lan_call("GET", "/api/log", None).await;
    assert_eq!(status, FORBIDDEN);
}

/// Browsers say where a request comes from (`Sec-Fetch-Site`, and `Origin` on
/// reads from another origin). A page on another site, which some browsers let
/// reach this PC, gets nothing from the API, not even the reads that act: opening
/// the microphones, asking GitHub for release notes.
/// The website, the tray app's window, `candela open`, paired computers and tools
/// work as before.
#[tokio::test]
async fn other_sites_get_nothing_from_the_api() {
    let app = TestApp::new("cross-site");
    let refused: [&[(&str, &str)]; 5] = [
        &[("sec-fetch-site", "cross-site")],
        // Another port of this PC (another local web server's page).
        &[("sec-fetch-site", "same-site"), ("origin", "http://127.0.0.1:8080")],
        &[("sec-fetch-site", "same-site")],
        &[("origin", "https://evil.example")],
        &[("origin", "null")],
    ];
    for uri in [
        "/api/audio/devices?inputs=true",
        "/api/update/notes?version=0.1.0",
        "/api/status",
    ] {
        for headers in refused {
            for method in ["GET", "HEAD", "OPTIONS"] {
                let (status, _) = app.call(method, uri, None, headers).await;
                assert_eq!(status, FORBIDDEN, "{method} {uri} with {headers:?}");
            }
        }
    }
    let upgrade = |site: &'static str| {
        [
            ("origin", "http://127.0.0.1:7733"),
            ("sec-fetch-site", site),
            ("connection", "upgrade"),
            ("upgrade", "websocket"),
            ("sec-websocket-version", "13"),
            ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
        ]
    };
    assert_eq!(app.call("GET", "/api/live", None, &upgrade("cross-site")).await.0, FORBIDDEN);

    // The website's own requests (and its live socket), an address typed in or
    // opened by `candela open`, and tools and the tray app, which send neither.
    for headers in [
        &[("sec-fetch-site", "same-origin")][..],
        &[("sec-fetch-site", "same-origin"), ("origin", "http://127.0.0.1:7733")],
        &[("sec-fetch-site", "none")],
        &[],
    ] {
        for uri in ["/api/status", "/api/devices"] {
            let (status, v) = app.call("GET", uri, None, headers).await;
            assert_eq!(status, OK, "GET {uri} with {headers:?}: {v}");
        }
    }
    let (status, _) = app.call("GET", "/api/live", None, &upgrade("same-origin")).await;
    assert_ne!(status, FORBIDDEN, "the website's live socket");
    // A paired computer's browser: its requests are same-origin too.
    let auth = format!("Bearer {}", app.pairing_code());
    let lan = [
        ("host", "192.168.1.20:7733"),
        ("authorization", auth.as_str()),
        ("sec-fetch-site", "same-origin"),
        ("origin", "http://192.168.1.20:7733"),
    ];
    let (status, v) = app.raw_from(LAN, "GET", "/api/status", String::new(), &lan).await;
    assert_eq!(status, OK, "{v}");
    // The website itself, and the pairing link, still open from a link elsewhere.
    let (status, headers, _) = send(&app, LOOPBACK, "GET", "/", &[("sec-fetch-site", "cross-site")], None).await;
    assert_eq!(status, OK);
    assert!(headers[header::CONTENT_TYPE].to_str().unwrap().starts_with("text/html"));
    let code = app.get("/api/pairing").await["code"].as_str().unwrap().to_string();
    let (status, _, _) = send(
        &app,
        LAN,
        "GET",
        &format!("/pair?code={code}"),
        &[("sec-fetch-site", "cross-site")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
}


/// Who may read what a `GET` route answers.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reads {
    /// This PC only: another computer gets 403.
    Here,
    /// Paired computers too, all of it.
    Paired,
    /// Paired computers too, without what stays on this PC (the comment says what).
    Less,
}
use Reads::{Here, Less, Paired};

/// Every `GET` route the router's source names, and who may read it. A new one has
/// to be put here, which is the moment to decide what of it leaves the PC.
const READS: &[(&str, Reads)] = &[
    ("/api/adapters", Less), // paths, push tokens
    ("/api/adapters/templates", Paired),
    ("/api/adapters/{id}", Less), // paths, a token in the file
    ("/api/agents", Paired),
    ("/api/alerts", Paired),
    ("/api/appearance", Paired),
    ("/api/audio", Less), // the song or video playing
    ("/api/audio/apps", Here),
    ("/api/audio/apps/{exe}/icon", Here),
    ("/api/audio/chatmix", Here),
    ("/api/audio/devices", Less), // programs with sound, levels
    ("/api/audio/game-profiles", Here),
    ("/api/audio/import", Here),
    ("/api/capture/devices", Here),
    ("/api/capture/sessions", Here),
    ("/api/capture/sessions/{id}", Here),
    ("/api/capture/sessions/{id}/export", Here),
    ("/api/capture/status", Here),
    ("/api/chroma", Paired),
    ("/api/components", Paired),
    ("/api/components/{id}", Paired),
    ("/api/conflicts/autostart", Here),
    ("/api/dashboards", Paired),
    ("/api/device-rules", Paired),
    ("/api/devices", Paired),
    ("/api/devices/unopened", Paired),
    ("/api/devices/{id}/drawing", Paired),
    ("/api/devices/{id}/edge_map", Paired),
    ("/api/devices/{id}/hand_back", Paired),
    ("/api/devices/{id}/page", Paired),
    ("/api/devices/{id}/page/areas/{area}", Paired),
    ("/api/devices/{id}/ports", Paired),
    ("/api/devices/{id}/scene", Paired),
    ("/api/devices/{id}/setup", Paired),
    ("/api/diagnostics/threads", Paired),
    ("/api/displays", Paired),
    ("/api/displays/brightness", Paired),
    ("/api/effects", Paired),
    ("/api/fans", Paired),
    ("/api/fans/import", Here),
    ("/api/fans/safety", Paired),
    ("/api/fans/test", Paired),
    ("/api/firmware", Paired),
    ("/api/games", Less), // paths
    ("/api/games/art/{id}/{kind}", Paired),
    ("/api/games/catalog", Paired),
    ("/api/games/companions", Here),
    ("/api/games/icons/{id}", Paired),
    ("/api/games/keys", Paired),
    ("/api/games/keys/{id}", Paired),
    ("/api/games/{id}/names", Paired),
    ("/api/games/wt/overg-warning", Paired),
    ("/api/games/wt/overspeed-warning", Paired),
    ("/api/gpu", Paired),
    ("/api/gpu-bench", Here),
    ("/api/gpu-test", Here),
    ("/api/gpu-test/crashes", Here),
    ("/api/gpu-test/live", Here),
    ("/api/gpu-test/runs", Here),
    ("/api/gpu-test/runs/{id}", Here),
    ("/api/gpu-test/samples", Here),
    ("/api/gpu-tune", Here),
    ("/api/gpu-tune/results", Here),
    ("/api/gpu-tune/results/{id}", Here),
    ("/api/gpu/import", Here),
    ("/api/groups", Paired),
    ("/api/groups/{id}/scene", Paired),
    ("/api/history", Paired),
    ("/api/history/events", Paired),
    ("/api/history/export", Paired),
    ("/api/history/readings", Paired),
    ("/api/history/settings", Paired),
    ("/api/hotkeys", Paired),
    ("/api/idle", Less), // whether the PC is locked or its screen off
    ("/api/keyboard", Here),
    ("/api/keyboards", Paired),
    ("/api/keyboards/{id}/keys", Paired),
    ("/api/layout", Paired),
    ("/api/lcd/firmware", Paired),
    ("/api/lcd/firmware/downloads", Paired),
    ("/api/lcd/layouts", Paired),
    ("/api/lcd/pictures", Paired),
    ("/api/lcd/pictures/{id}", Paired),
    ("/api/lcd/presets", Paired),
    ("/api/lcd/themes", Paired),
    ("/api/lcd/windows", Paired),
    ("/api/lcds", Less), // colours that copy the monitor
    ("/api/lcds/{id}", Less),
    ("/api/lcds/{id}/hand_back", Paired),
    ("/api/lcds/{id}/preview", Less),
    ("/api/licences/{which}", Paired),
    ("/api/lighting/animations", Paired),
    ("/api/lighting/import", Here),
    ("/api/lighting/library", Paired),
    ("/api/lighting/quick", Paired),
    ("/api/live", Paired),
    ("/api/local", Here),
    ("/api/log", Here),
    ("/api/makers", Paired),
    ("/api/makers/texts/{language}", Paired),
    ("/api/makers/{id}/files/{*name}", Paired),
    ("/api/makers/{id}/versions", Here),
    ("/api/media/art", Here),
    ("/api/micfx", Less), // whether a program records a microphone, its level
    ("/api/micfx/listeners", Here),
    ("/api/micfx/measure", Here),
    ("/api/micfx/test-recording", Here),
    ("/api/micfx/test-recording/{file}", Here),
    ("/api/mixes", Less), // whether a program records the microphone
    ("/api/mixes/levels", Less), // the levels
    ("/api/mixes/programs", Here),
    ("/api/modules", Paired),
    ("/api/mqtt", Here),
    ("/api/netlights", Paired),
    ("/api/osd", Paired),
    ("/api/osd/groups/{id}/picture", Paired),
    ("/api/osd/layers/{id}/picture", Paired),
    ("/api/packs/common_names", Paired), // the sensors' ids, as /api/sensors has them
    ("/api/pairing", Here),
    ("/api/parts", Paired),
    ("/api/processes", Here),
    ("/api/profiles", Less), // what an automatic profile waits for
    ("/api/profiles/{name}", Paired),
    ("/api/profiles/{name}/export", Paired),
    ("/api/profiles/{name}/settings", Paired),
    ("/api/programs", Here),
    ("/api/programs/icons/steam/{app}", Here),
    ("/api/programs/start-menu", Here),
    ("/api/quick", Less), // the sound and the song
    ("/api/quick/actions", Paired),
    ("/api/quick/sensors", Paired),
    ("/api/report", Here),
    ("/api/scene", Paired),
    ("/api/scene/clock", Paired),
    ("/api/screens", Paired),
    ("/api/sensors", Paired),
    ("/api/sensors/calculated", Paired),
    ("/api/sessions", Paired),
    ("/api/sessions/{id}", Paired),
    ("/api/settings", Less), // paths, what an automatic profile waits for
    ("/api/setup/backups", Here),
    ("/api/setup/backups/{name}", Here),
    ("/api/setup/backups/{name}/read", Here),
    ("/api/setup/export", Here),
    ("/api/signals", Paired),
    ("/api/sounds", Paired),
    ("/api/status", Less), // the settings file's path, why a game holds the lighting
    ("/api/supported", Paired),
    ("/api/system", Here),
    ("/api/system/appearance", Paired),
    ("/api/system/pawnio", Here),
    ("/api/themes", Paired),
    ("/api/themes/openvsx/search", Here),
    ("/api/themes/{id}", Paired),
    ("/api/themes/{id}/css", Paired),
    ("/api/thresholds", Paired),
    ("/api/tray", Paired),
    ("/api/triggers", Here),
    ("/api/update", Paired),
    ("/api/update/notes", Paired),
    ("/api/update/versions", Paired),
    ("/api/wavelink", Paired),
];

/// The same walk as [`routes_that_change`], for the routes that read.
fn routes_that_read() -> std::collections::BTreeSet<String> {
    routes(&["get"]).into_iter().map(|(_, path)| path).collect()
}

#[tokio::test]
async fn every_route_that_reads_says_who_may_read_it() {
    let routes = routes_that_read();
    assert!(routes.len() > 100, "the routes were read from the source: {}", routes.len());
    let missing: Vec<&String> = routes.iter().filter(|p| !READS.iter().any(|(r, _)| r == p)).collect();
    assert!(missing.is_empty(), "GET routes not on READS: {missing:?}");
    for (path, _) in READS {
        assert!(routes.contains(*path), "{path} is no GET route");
        assert_eq!(READS.iter().filter(|(p, _)| p == path).count(), 1, "{path} twice");
    }
    let app = TestApp::new("route-reads");
    for (path, _) in READS.iter().filter(|(_, who)| *who == Here) {
        let uri = path.split('/').map(|part| if part.starts_with('{') { "nope" } else { part }).collect::<Vec<_>>().join("/");
        let (status, v) = app.lan_call("GET", &uri, None).await;
        assert_eq!(status, FORBIDDEN, "GET {uri} from another computer: {v}");
    }
}

#[tokio::test]
async fn paths_the_session_and_the_song_stay_on_this_pc() {
    let app = TestApp::new("reads-less");
    let folder = app.state.config_path.parent().unwrap().display().to_string();
    for uri in ["/api/status", "/api/settings"] {
        let (status, v) = app.lan_call("GET", uri, None).await;
        assert_eq!((status, &v["config_path"]), (OK, &Value::Null), "{uri}");
        assert!(!v.to_string().contains(&folder), "{uri}: {v}");
        assert!(app.get(uri).await["config_path"].is_string(), "{uri} on this PC");
    }
    let (_, v) = app.lan_call("GET", "/api/adapters", None).await;
    assert!(v["dir"].is_null() && v.get("adapters").is_some(), "{v}");
    assert!(app.get("/api/adapters").await["dir"].is_string());
    let (_, v) = app.lan_call("GET", "/api/idle", None).await;
    assert_eq!((&v["session"], &v["dim"]), (&Value::Null, &Value::Null), "{v}");
    assert!(app.get("/api/idle").await["session"].is_object());
    let (_, v) = app.lan_call("GET", "/api/audio", None).await;
    assert_eq!((&v["media"], &v["texts"]), (&Value::Null, &json!({})), "{v}");
    assert!(!app.get("/api/audio").await["media"].is_null());
}

/// A browser that asks for the website by a name is shown the address that works:
/// `localhost` on this PC, the address it came in on from elsewhere. The API and
/// changes under a name stay a plain refusal.
#[tokio::test]
async fn a_page_asked_for_by_name_names_the_address_that_works() {
    let app = TestApp::new("wrong-host");
    let ask = |from: std::net::SocketAddr, method: &str, path: &str| {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "my-pc:7733")
            .header("accept-language", "de-DE,de;q=0.9")
            .body(Body::empty())
            .unwrap();
        let local: std::net::SocketAddr = "192.168.1.20:7733".parse().unwrap();
        let addrs = crate::web::ConnAddrs { peer: from, local: Some(if from.ip().is_loopback() { "127.0.0.1:7733".parse().unwrap() } else { local }) };
        req.extensions_mut().insert(axum::extract::ConnectInfo(addrs));
        req.extensions_mut().insert(axum::extract::ConnectInfo(addrs.as_seen()));
        let router = router(Arc::clone(&app.state));
        async move {
            let resp = router.oneshot(req).await.unwrap();
            let status = resp.status();
            let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
            (status, String::from_utf8_lossy(&body).into_owned())
        }
    };
    let (status, page) = ask("192.168.1.50:50000".parse().unwrap(), "GET", "/").await;
    assert_eq!(status, FORBIDDEN);
    assert!(page.contains("Candela öffnen unter <a href=\"http://192.168.1.20:7733/\">"), "{page}");
    let (_, page) = ask("127.0.0.1:50000".parse().unwrap(), "GET", "/devices").await;
    assert!(page.contains("http://localhost:7733/"), "{page}");
    for (method, path) in [("GET", "/api/status"), ("POST", "/")] {
        let (status, body) = ask("127.0.0.1:50000".parse().unwrap(), method, path).await;
        assert_eq!(status, FORBIDDEN);
        assert!(!body.contains("href"), "{method} {path}: {body}");
    }
}
