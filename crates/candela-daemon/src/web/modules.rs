//! `/api/modules`: the Modules page. Every module (protocol) Candela has, whether
//! it is installed, the devices it supports (tested on real hardware, or only
//! written from the protocol), the hardware of it on this PC, and what can be
//! added to it; then the tools (`kind: "tool"`), which have no devices, and,
//! on Windows, the Virtual cable (`kind: "external"`: VB-Audio's VB-CABLE, which
//! VB-Audio's installer installs, never Candela; `virtual_cable.rs`).
//! `PUT /api/modules/{id}` installs or removes one. See "Modules" in `docs/develop/api/modules.md`
//! and `modules.rs`.

use super::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc, hardware_info, lock, supported_list};
use crate::modules::{self, FoundHw};
use crate::state::AppState;
use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Installs or removes a module.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ModulePatch {
    installed: bool,
}

/// A device open now, as the Modules page shows it.
struct Open {
    id: String,
    name: String,
    kind: Value,
    setup: Option<String>,
    /// USB ids from a HID device's id (`driver:vid:pid:…`); none for SMBus devices,
    /// wireless fan clusters and screens on raw USB.
    ids: Option<(String, String)>,
}

/// `driver:vid:pid:…` → the ids, when the parts look like USB ids.
fn ids_of(id: &str) -> Option<(String, String)> {
    let mut parts = id.split(':').skip(1);
    let (vid, pid) = (parts.next()?, parts.next()?);
    let hex4 = |s: &str| s.len() == 4 && s.chars().all(|c| c.is_ascii_hexdigit());
    (hex4(vid) && hex4(pid)).then(|| (vid.to_ascii_lowercase(), pid.to_ascii_lowercase()))
}

/// The module of a driver's devices and screens, by its id (the driver's own name
/// when it has none, so nothing is lost).
fn module_id(driver: &str) -> String {
    modules::of_driver(driver).map_or(driver, |p| p.id).to_string()
}

/// Whether the device `vid`:`pid` (hex) of `module` may be a device rule's `like`:
/// a HID device of that module's driver that `rules::may_be_like` allows.
fn rule_like(module: &str, vid: &str, pid: &str) -> bool {
    let (Ok(vid), Ok(pid)) = (u16::from_str_radix(vid, 16), u16::from_str_radix(pid, 16)) else {
        return false;
    };
    let id = candela_drivers::rules::UsbId { vid, pid };
    candela_drivers::rules::known_hid(id)
        .is_some_and(|k| module_id(k.driver) == module && candela_drivers::rules::may_be_like(k))
}

/// Devices and screens open now, by module.
fn open_devices(s: &AppState) -> BTreeMap<String, Vec<Open>> {
    let cfg = lock(&s.config).clone();
    let mut open: BTreeMap<String, Vec<Open>> = BTreeMap::new();
    for d in s.devices.snapshot() {
        let name = cfg.device(&d.info.id).name.unwrap_or(d.info.name.clone());
        open.entry(module_id(&d.info.driver)).or_default().push(Open {
            ids: ids_of(&d.info.id),
            id: d.info.id,
            name,
            kind: json!(d.info.kind),
            setup: d.setup.as_ref().map(|x| x.kind.clone()),
        });
    }
    for l in s.lcds.snapshot() {
        open.entry(module_id(&l.info.driver)).or_default().push(Open {
            ids: ids_of(&l.id),
            id: l.id,
            name: l.info.name,
            kind: json!("lcd"),
            setup: None,
        });
    }
    open
}

/// What became of one piece of found hardware: `in_use` (open now),
/// `not_installed`, `experimental` (its driver is, and experimental drivers are
/// off) or `not_open` (installed, but not open: another program may hold it).
fn found_state<'a>(f: &FoundHw, installed: bool, open: &'a [Open], experimental_drivers: bool) -> (&'static str, Option<&'a Open>) {
    if !installed {
        return ("not_installed", None);
    }
    let same = open.iter().find(|o| match &o.ids {
        Some((vid, pid)) => *vid == f.vid && *pid == f.pid,
        // A device without USB ids in its id (the wireless controller's fans): the
        // module's hardware is in use.
        None => true,
    });
    match same {
        Some(o) => ("in_use", Some(o)),
        None if !f.tested && !experimental_drivers => ("experimental", None),
        None => ("not_open", None),
    }
}

/// The page's data: every module, and the hardware found on this PC.
pub(crate) fn view(s: &AppState) -> Value {
    let cfg = lock(&s.config).clone();
    let open = open_devices(s);
    let found = lock(&s.found_hw).clone();
    let search = s.overrides.hid(&cfg);
    // What the user added: components by what they fit, device rules by the
    // driver of the device they are opened like.
    let components = crate::components::list();
    let (rules, _) = crate::device_rules::load(&crate::device_rules::dir(s));
    let mut by_module: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for entry in supported_list() {
        let module = match (entry["module"].as_str(), entry["driver"].as_str()) {
            (Some(module), _) => module.to_string(),
            (None, Some(driver)) => module_id(driver),
            (None, None) => continue,
        };
        let (vid, pid) = (entry["vid"].as_str().unwrap_or(""), entry["pid"].as_str().unwrap_or(""));
        let here = found
            .iter()
            .any(|f| f.module == module && f.vid == vid && (pid.is_empty() || f.pid == pid));
        // Whether a device rule may name it (the rule editor's "Opened like").
        let like = rule_like(&module, vid, pid);
        by_module.entry(module).or_default().push(json!({
            "name": entry["name"],
            "vendor": entry["vendor"],
            "vid": entry["vid"],
            "pid": entry["pid"],
            "tested": entry["experimental"] == false,
            "found": here,
            // For the Modules page's search and its list of supported devices.
            "features": entry["features"],
            "connection": entry["connection"],
            "via": entry["via"],
            "rule_like": like,
        }));
    }
    let mut list: Vec<Value> = modules::all()
        // Keyboard layouts are Windows', and so are Wave Link and the audio plugin.
        .filter(|p| p.id != crate::keyboard::MODULE_ID || crate::keyboard::offered(s))
        .filter(|p| modules::listed_here(p.id, cfg!(windows) || s.audio.demo_devices(), modules::installed(&cfg, p.id)))
        .map(|p| {
            let devices = by_module.remove(p.id).unwrap_or_default();
            let fits = components
                .iter()
                .filter(|c| c.fits.iter().any(|f| modules::fit_modules(f).contains(&p.id)))
                .count();
            let rule_names: Vec<&str> = rules
                .iter()
                .filter(|r| r.known().is_some_and(|k| module_id(k.driver) == p.id))
                .map(|r| r.name.as_str())
                .collect();
            let connected: Vec<Value> = open
                .get(p.id)
                .map(|list| {
                    list.iter()
                        .map(|o| json!({ "id": o.id, "name": o.name, "kind": o.kind, "setup": o.setup }))
                        .collect()
                })
                .unwrap_or_default();
            // Software has no hardware to find: Wave Link counts once when it is on
            // this PC (its port file is there; nothing is read or connected).
            let here = match p.id {
                modules::WAVELINK => usize::from(crate::wavelink::present(s)),
                _ => found.iter().filter(|f| f.module == p.id).map(|f| f.count).sum::<usize>(),
            };
            json!({
                "id": p.id,
                "name": p.name,
                "vendor": p.vendor,
                "about": p.about,
                "kind": p.kind,
                // A tool has no hardware of its own; a game is software, and so are
                // audio effects.
                "category": match p.kind {
                    "tool" => "Tools",
                    "game" => "Games",
                    "sensor" => "Sensors",
                    "mic_effect" => "Audio",
                    _ => hardware_info(p.id).0,
                },
                "built_in": true,
                "installed": modules::installed(&cfg, p.id),
                "devices": devices,
                "connected": connected,
                "found": here,
                "adds": p.adds.iter().map(|a| a.key()).collect::<Vec<_>>(),
                "components": fits,
                "rules": rule_names,
                "switches": switches(&cfg, p.id),
            })
        })
        .collect();
    // The virtual cable: found, never installed by Candela.
    if crate::virtual_cable::offered(s) {
        list.push(crate::virtual_cable::module_view(&crate::virtual_cable::found(s)));
    }
    // The hardware found, with what became of it, then the open devices no search
    // finds (RAM and graphics cards on the SMBus, devices of other kinds).
    let mut hardware: Vec<Value> = Vec::new();
    let mut shown: Vec<String> = Vec::new();
    for f in &found {
        let installed = modules::installed(&cfg, f.module);
        let opened = open.get(f.module).map(Vec::as_slice).unwrap_or_default();
        let (state, device) = found_state(f, installed, opened, cfg.experimental_drivers || s.overrides.experimental(&cfg));
        if let Some(d) = device {
            shown.push(d.id.clone());
        }
        hardware.push(json!({
            "module": f.module,
            "module_name": modules::find(f.module).map_or(f.module, |p| p.name),
            "vendor": f.vendor,
            "name": f.name,
            "vid": f.vid,
            "pid": f.pid,
            "count": f.count,
            "tested": f.tested,
            "rule": f.rule,
            "state": state,
            "device": device.map(|d| json!({ "id": d.id, "name": d.name, "kind": d.kind })),
        }));
    }
    for (module, list) in &open {
        let Some(p) = modules::find(module) else { continue };
        for o in list.iter().filter(|o| !shown.contains(&o.id) && o.ids.is_none()) {
            hardware.push(json!({
                "module": p.id,
                "module_name": p.name,
                "vendor": p.vendor,
                "name": o.name,
                "vid": null,
                "pid": null,
                "count": 1,
                "tested": false,
                "rule": null,
                "state": "in_use",
                "device": { "id": o.id, "name": o.name, "kind": o.kind },
            }));
        }
    }
    json!({
        "modules": list,
        "found": hardware,
        "search": search,
        "decided": cfg.modules.is_some(),
        "experimental_drivers": cfg.experimental_drivers || s.overrides.experimental(&cfg),
        "left_out": left_out(),
    })
}

/// The USB ids the drivers leave out on purpose ([`candela_drivers::rules::never_opened`]),
/// each with its module, its name where the driver gives one (`Name: why`), and why, in
/// the words a person reads: "as above" spelled out, the protocol descriptions' section
/// numbers left out. The Modules page's search shows them, in place of a device rule
/// the service would refuse.
fn left_out() -> Vec<Value> {
    use regex::Regex;
    use std::sync::LazyLock;
    static PLACES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r" \((?:part \d+, )?(?:sections? [\d.]+(?: and [\d.]+)?|question \d+)\)").expect("a valid pattern")
    });
    static FILE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\S+\.md \(section \d+\) ").expect("a valid pattern"));
    let mut before: Option<(&str, String)> = None;
    candela_drivers::rules::never_opened()
        .map(|(driver, id, why)| {
            let why = PLACES.replace_all(&FILE.replace_all(why, "its protocol description "), "").into_owned();
            // A name of its own, not "a SteelSeries headset …" or "the Krakens' bootloader …".
            let named = why
                .split_once(": ")
                .filter(|(n, _)| !["a ", "an ", "the "].iter().any(|a| n.starts_with(a)));
            let (name, mut reason) = match named {
                Some((n, r)) => (Some(n.to_string()), r.to_string()),
                None => (None, why.clone()),
            };
            if let Some(rest) = reason.strip_prefix("as above")
                && let Some((_, last)) = before.as_ref().filter(|(d, _)| *d == driver)
            {
                reason = format!("{last}{rest}");
            }
            before = Some((driver, reason.clone()));
            let (vid, pid) = (format!("{:04x}", id.vid), format!("{:04x}", id.pid));
            json!({ "vid": vid, "pid": pid, "module": module_id(driver), "name": name, "why": reason })
        })
        .collect()
}

/// A module's own switches with their values: one per family of memory sticks for
/// `dram_lighting` (`smbus.dram_lighting` in the settings), each with the words
/// and the warning to show before it is turned on; none for the other modules.
fn switches(cfg: &crate::config::Config, id: &str) -> Vec<Value> {
    use candela_smbus::dram_lighting::{DRIVER, SWITCHES};
    if id != DRIVER {
        return Vec::new();
    }
    SWITCHES
        .iter()
        .map(|s| {
            let mut v = json!(s);
            v["on"] = json!(cfg.smbus.dram_lighting.get(s.key).unwrap_or(false));
            v
        })
        .collect()
}

/// `GET /api/modules`.
pub(super) async fn list(State(s): St) -> ApiResult {
    let st = Arc::clone(&s);
    Ok(Json(blocking(move || view(&st)).await?))
}

/// Switches an optional module's own work to match it: removing the Device
/// capture module stops a running capture (its routes follow the setting by
/// themselves); the GPU stability test starts or stops its crash watcher (and
/// removing it stops a running test); War Thunder starts or stops its integration; the WireView's serial
/// source comes or goes with the sensor monitor's restart; Wave Link's client
/// starts or stops (closing its connection). The Audio effects run in Candela's
/// audio plugin (Windows), whose settings follow: the effects off while the module
/// is removed, and the audio mixes stopped (the Windows levels they changed put
/// back). Hotkeys for what a module does follow the settings by themselves.
fn sync_tool(s: &Arc<AppState>, id: &str) {
    match id {
        crate::capture::MODULE_ID => crate::capture::sync(s),
        crate::gpu_test::MODULE_ID => crate::gpu_test::sync(s),
        crate::agents::MODULE_ID => crate::agents::sync(s),
        modules::WAR_THUNDER => {
            crate::games::reload_changed(s);
            crate::profiles::spawn(Arc::clone(s));
        }
        modules::WIREVIEW => crate::monitor::spawn(Arc::clone(s)),
        modules::WAVELINK => crate::wavelink::sync(s),
        modules::MICFX => {
            crate::micfx::sync(s);
            crate::mixes::apply(s);
        }
        _ => {}
    }
}

/// Adding a game gives the selected profile its default reactions unless it has
/// reactions to that game already (new profiles no longer come with them): War
/// Thunder's (a gold ring for a kill, red for damage taken, ...).
fn add_game_reactions(s: &AppState, module: &str) {
    let (id, game, reactions) = match module {
        modules::WAR_THUNDER => {
            (candela_games::WAR_THUNDER_ID, "War Thunder", candela_core::scene::war_thunder_reactions())
        }
        _ => return,
    };
    let ps = lock(&s.profile);
    let mut cfg = lock(&s.config);
    let name = cfg.active_profile.clone();
    let Some(scene) = cfg.profiles.get_mut(&name) else { return };
    let prefix = format!("{id}.");
    if scene.reactions.iter().any(|r| r.event.starts_with(&prefix)) {
        return;
    }
    scene.reactions.extend(reactions);
    if ps.active == name
        && let Err(e) = lock(&s.engine).set_scene(scene.clone())
    {
        tracing::warn!("profile {name:?} with {game:?}'s reactions: {e}");
    }
}

/// `PUT /api/modules/{id}` with `{"installed": true}`: installs a module (Candela
/// then looks for its devices) or removes it (its devices go back to their own
/// lighting, its screens to their own picture, and nothing looks for them). A tool
/// has no devices: it is switched on or off, and nothing is looked for.
/// Answers with the module and the notes of the device search. From this PC only.
pub(super) async fn put(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<ModulePatch>,
) -> ApiResult {
    from_this_pc(peer)?;
    if id == crate::virtual_cable::MODULE_ID {
        return Err(ApiError::bad(crate::virtual_cable::REFUSED));
    }
    let Some(module) = modules::find(&id) else {
        return Err(ApiError::not_found(format!("no module {id}")));
    };
    // Optional modules (tools, games, sensor sources, microphone effects) drive no
    // device.
    let tool = matches!(module.kind, "tool" | "game" | "sensor" | "mic_effect");
    let changed = {
        let mut cfg = lock(&s.config);
        let changed = modules::set_installed(&mut cfg, &id, body.installed);
        // Adding War Thunder means using it, also where it was switched off before.
        if changed && body.installed && id == modules::WAR_THUNDER && !cfg.games.war_thunder.enabled {
            cfg.games.war_thunder.enabled = true;
        }
        if changed && body.installed && id == modules::WIREVIEW && !cfg.sensors.wireview {
            cfg.sensors.wireview = true;
        }
        changed
    };
    if changed && body.installed && id == modules::WAR_THUNDER {
        add_game_reactions(&s, &id);
    }
    if changed && body.installed && id == crate::agents::MODULE_ID {
        crate::agents::add_lights(&s);
    }
    // The HP OMEN laptops' module installed again: their keyboard is looked for
    // again, also after a call that failed or didn't answer.
    if changed && body.installed && id == candela_drivers::hp_omen_laptop::DRIVER {
        s.devices.omen_look_again();
    }
    let st = Arc::clone(&s);
    let (notes, all) = blocking(move || {
        let notes = if !changed {
            Vec::new()
        } else if tool {
            st.save_config();
            sync_tool(&st, module.id);
            Vec::new()
        } else {
            st.save_config();
            let notes = st.rescan();
            // The motherboard's sensors (the Super I/O chip) come and go with the
            // module of its fan headers.
            if module.id == candela_sensors::superio::DRIVER {
                crate::monitor::spawn(Arc::clone(&st));
            }
            notes
        };
        (notes, view(&st))
    })
    .await?;
    let module = all["modules"]
        .as_array()
        .and_then(|l| l.iter().find(|x| x["id"] == id.as_str()).cloned())
        .unwrap_or(Value::Null);
    Ok(Json(json!({ "module": module, "notes": notes })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hw(vid: &str, pid: &str, tested: bool) -> FoundHw {
        FoundHw {
            module: "corsair_lighting_node",
            vendor: "Corsair".into(),
            name: "iCUE LS100".into(),
            vid: vid.into(),
            pid: pid.into(),
            tested,
            count: 1,
            rule: None,
        }
    }

    fn open(id: &str) -> Open {
        Open { ids: ids_of(id), id: id.into(), name: "x".into(), kind: Value::Null, setup: None }
    }

    /// The rule editor's "Opened like" offers what a rule may name, by the drivers'
    /// own check (`rules::may_be_like`), in the device's own module only.
    #[test]
    fn a_device_is_a_rules_like_as_the_drivers_say() {
        use candela_drivers::Control;
        assert!(rule_like("asus_aura_usb", "0b05", "19af"));
        assert!(rule_like("corsair_lighting_node", "1b1c", "0c0b"), "the Lighting Node Pro: lighting only");
        assert!(!rule_like("corsair_lighting_node", "1b1c", "0c10"), "the Commander Pro runs fans");
        assert!(!rule_like("lianli_uni_hub_slinf", "0cf2", "a102"), "a fan hub");
        assert!(!rule_like("corsair_icue_link", "1b1c", "0c3f"), "a fan hub");
        assert!(!rule_like("razer", "0b05", "19af"), "another module's device");
        assert!(!rule_like("asus_aura_usb", "", ""), "no ids");
        // In the page's data: every device of a module that takes rules says so.
        for entry in supported_list() {
            let (Some(vid), Some(pid), Some(driver)) = (entry["vid"].as_str(), entry["pid"].as_str(), entry["driver"].as_str()) else {
                continue;
            };
            let id = candela_drivers::rules::UsbId {
                vid: u16::from_str_radix(vid, 16).unwrap(),
                pid: u16::from_str_radix(pid, 16).unwrap(),
            };
            let Some(known) = candela_drivers::rules::known_hid(id).filter(|k| k.driver == driver) else {
                continue;
            };
            let runs = candela_drivers::descriptor(driver)
                .is_some_and(|d| [Control::Fans, Control::Pump, Control::Power].into_iter().any(|c| d.has(c)));
            if runs && !candela_drivers::rules::RULE_GETS_LIGHTING_ONLY.iter().any(|&(d, i)| d == driver && i == id) {
                assert!(!rule_like(&module_id(known.driver), vid, pid), "{driver} {vid}:{pid}");
            }
        }
    }

    #[test]
    fn found_hardware_says_what_became_of_it() {
        let ls100 = hw("1b1c", "0c1e", false);
        assert_eq!(found_state(&ls100, false, &[], true).0, "not_installed");
        assert_eq!(found_state(&ls100, true, &[], false).0, "experimental");
        assert_eq!(found_state(&ls100, true, &[], true).0, "not_open");
        let here = [open("corsair_lighting_node:1b1c:0c1e:usb-1-4")];
        assert_eq!(found_state(&ls100, true, &here, false).0, "in_use");
        let other = [open("corsair_lighting_node:1b1c:0c0b:usb-1-5")];
        assert_eq!(found_state(&ls100, true, &other, true).0, "not_open");
        // Fans of the wireless controller carry no USB ids: in use with the dongle.
        assert_eq!(found_state(&ls100, true, &[open("lianli_wireless:a1b2c3")], false).0, "in_use");
        assert_eq!(ids_of("asus_ene_gpu:0000:01:00.0"), None);
        assert_eq!(ids_of("keychron_qmk:3434:1060:ABC"), Some(("3434".into(), "1060".into())));
    }
}
