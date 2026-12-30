//! Device rules (`candela_drivers::rules`, `candela.device/1`): JSON files in
//! `<config dir>/devices/` that have a driver Candela already has open another USB
//! device, as the device it knows (a new revision of a hub, a rebadged
//! controller). They are read again for every rescan, so a rule the user makes
//! or imports applies as soon as devices are looked for again; detection
//! tries them after every device Candela supports, and only with experimental
//! drivers on.

use crate::state::AppState;
use crate::web::{ApiError, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Path as AxPath, State};
use axum::routing::get;
use axum::{Json, Router};
use candela_drivers::rules::{DeviceRule, UsbId};
use serde_json::{Value, json};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The largest rule file read, in bytes.
pub const MAX_FILE: u64 = 256 * 1024;

/// The folder of rule files.
pub fn dir(state: &AppState) -> PathBuf {
    state
        .config_path
        .parent()
        .unwrap_or(Path::new("."))
        .join("devices")
}

fn read_limited(path: &Path) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(format!("larger than {} KB", MAX_FILE / 1024));
    }
    Ok(bytes)
}

/// Whether another part of Candela drives these ids: an LCD screen or an AIO's
/// lighting. The lighting drivers' own devices are refused by the rule's checks
/// already (`DeviceRule::validate`); a rule mustn't take these either.
pub(crate) fn driven_elsewhere(id: UsbId) -> bool {
    let ids = (id.vid, id.pid);
    candela_lcd::supported_lcds().iter().any(|e| (e.vid, e.pid) == ids)
        || candela_lcd::supported_disk_lcds().iter().any(|e| (e.vid, e.pid) == ids)
        || candela_lcd::supported_lighting().iter().any(|e| (e.vid, e.pid) == ids)
}

/// The ids the screens' drivers leave alone on purpose, with why: they aren't in
/// the drivers' list (`rules::NEVER_OPEN`), which the drivers crate collects.
fn screens_never_open() -> impl Iterator<Item = (UsbId, &'static str)> {
    use candela_lcd::drivers::{asus_rog_lcd::firmware, corsair_lcd::models, deepcool_digital};
    let asus = UsbId { vid: firmware::VID, pid: firmware::UPDATE_PID };
    std::iter::once((asus, "the ASUS board screen while its firmware is written"))
        .chain(deepcool_digital::NEVER_OPENED.iter().map(|&(vid, pid, why)| (UsbId { vid, pid }, why)))
        .chain(models::NEVER.iter().map(|&pid| {
            (UsbId { vid: models::VID, pid }, "a Corsair id of another protocol, or of another of Candela's drivers")
        }))
}

/// Why no rule may take `id` because of the screens and AIO lighting this service
/// drives: one of them, or one their drivers leave alone on purpose.
pub(crate) fn refused_elsewhere(id: UsbId) -> Option<String> {
    if driven_elsewhere(id) {
        return Some(format!("usb {id}: Candela already supports this device (an LCD screen or an AIO's lighting)"));
    }
    screens_never_open().find(|(n, _)| *n == id).map(|(_, why)| format!("usb {id}: {why}; a rule can't open it"))
}

/// `rules` (the manufacturers' packages' rules) without those
/// [`refused_elsewhere`] refuses, each said in the log.
pub(crate) fn takeable(rules: Vec<DeviceRule>) -> Vec<DeviceRule> {
    rules
        .into_iter()
        .filter(|r| match refused_elsewhere(r.usb) {
            Some(why) => {
                tracing::warn!("device rule {}: {why}", r.id);
                false
            }
            None => true,
        })
        .collect()
}

/// Every usable rule in `dir`, in file-name order, with a note per file that can't
/// be used: unreadable, not a valid rule (which includes a known device Candela no
/// longer supports, and ids it now supports itself), or the id or USB ids of a rule
/// before it (the first one is used).
pub fn load(dir: &Path) -> (Vec<DeviceRule>, Vec<String>) {
    let (rules, notes) = load_files(dir);
    (rules.into_iter().map(|(_, r)| r).collect(), notes)
}

/// [`load`], with the file each rule is in.
pub fn load_files(dir: &Path) -> (Vec<(PathBuf, DeviceRule)>, Vec<String>) {
    let (rules, _, notes) = load_all(dir);
    (rules, notes)
}

/// A file that reads as a rule but can't be used: its device is one a rule may not
/// name (a fan hub's, say, refused since), or Candela supports its ids itself. It
/// stays listed, with why, so that it can be deleted.
pub struct Refused {
    pub path: PathBuf,
    pub rule: DeviceRule,
    /// Why, as its note says it after the file's name.
    pub reason: String,
    /// Its note.
    pub note: String,
}

/// [`load_files`], with the [`Refused`] files. One that has the id of a usable rule
/// isn't among them: deleting by that id deletes the usable one.
pub fn load_all(dir: &Path) -> (Vec<(PathBuf, DeviceRule)>, Vec<Refused>, Vec<String>) {
    let mut notes = Vec::new();
    let mut refused: Vec<Refused> = Vec::new();
    let mut files: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")) && p.is_file())
            .collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => {
            notes.push(format!("cannot read the device rules folder {}: {e}", dir.display()));
            Vec::new()
        }
    };
    files.sort();
    // Each rule with the file it came from, for the notes.
    let mut rules: Vec<(String, PathBuf, DeviceRule)> = Vec::new();
    for path in files {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let bytes = match read_limited(&path) {
            Ok(b) => b,
            Err(e) => {
                notes.push(format!("device rule {name:?}: {e}"));
                continue;
            }
        };
        let text = std::str::from_utf8(&bytes).map_err(|_| "not UTF-8".to_string());
        let rule = match text.clone().and_then(DeviceRule::parse) {
            Ok(r) => r,
            Err(reason) => {
                let note = format!("device rule {name:?}: {reason}");
                notes.push(note.clone());
                // A rule in form whose checks fail (`DeviceRule::validate`).
                if let Some(rule) = text.ok().and_then(|t| serde_json::from_str::<DeviceRule>(t).ok()) {
                    refused.push(Refused { path, rule, reason, note });
                }
                continue;
            }
        };
        if let Some(reason) = refused_elsewhere(rule.usb) {
            let note = format!("device rule {name:?}: {reason}");
            notes.push(note.clone());
            refused.push(Refused { path, rule, reason, note });
            continue;
        }
        if let Some((first, _, _)) = rules.iter().find(|(_, _, r)| r.id == rule.id) {
            notes.push(format!("device rule {name:?}: {first:?} has the id {:?} already; rename one of them", rule.id));
            continue;
        }
        if let Some((first, _, r)) = rules.iter().find(|(_, _, r)| r.usb == rule.usb) {
            notes.push(format!(
                "device rule {name:?}: {first:?} ({:?}) is the rule for {} already; only one rule can open a device",
                r.id, rule.usb
            ));
            continue;
        }
        rules.push((name, path, rule));
    }
    refused.retain(|f| !rules.iter().any(|(_, _, r)| r.id == f.rule.id));
    (rules.into_iter().map(|(_, p, r)| (p, r)).collect(), refused, notes)
}

/// Loads the rules for a rescan. Returns them with the notes (files that couldn't
/// be used), which also go to the log.
pub fn reload(state: &AppState) -> (Vec<DeviceRule>, Vec<String>) {
    let (rules, notes) = load(&dir(state));
    for n in &notes {
        tracing::warn!("{n}");
    }
    (rules, notes)
}

/// A rule as `GET /api/device-rules` lists it: the rule's fields, the device it
/// is opened like and that device's module, and its file.
fn rule_view(path: &Path, rule: &DeviceRule) -> Value {
    let known = rule.known();
    json!({
        "id": rule.id,
        "name": rule.name,
        "vendor": rule.vendor,
        "usb": rule.usb.to_string(),
        "like": rule.like.to_string(),
        "like_name": known.map(|k| format!("{} {}", k.vendor, k.name)),
        "module": known.and_then(|k| crate::modules::of_driver(k.driver)).map(|p| p.id),
        "file": path.file_name().map(|n| n.to_string_lossy().into_owned()),
        "rule": rule,
    })
}

/// A refused file as `GET /api/device-rules` lists it: as [`rule_view`], with why
/// (`reason`) and its note.
fn refused_view(f: &Refused) -> Value {
    let mut v = rule_view(&f.path, &f.rule);
    v["reason"] = json!(f.reason);
    v["note"] = json!(f.note);
    v
}

/// The routes of the device rules, which the import's routes merge in.
pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/device-rules", get(list))
        .route("/api/device-rules/{id}", axum::routing::delete(delete_one))
}

/// `GET /api/device-rules`: `{"rules": [...], "refused": [...], "notes": [...]}`,
/// every usable rule in the folder (see [`rule_view`]), the files that read as a
/// rule but can't be used ([`refused_view`]), and a note per file that can't be
/// used.
async fn list(State(s): St) -> ApiResult {
    let st = Arc::clone(&s);
    let v = blocking(move || {
        let dir = dir(&st);
        let (rules, refused, notes) = load_all(&dir);
        json!({
            "rules": rules.iter().map(|(p, r)| rule_view(p, r)).collect::<Vec<_>>(),
            "refused": refused.iter().map(refused_view).collect::<Vec<_>>(),
            "notes": notes,
        })
    })
    .await?;
    Ok(Json(v))
}

/// `DELETE /api/device-rules/{id}`: deletes the file of the rule with that id, a
/// usable one or a refused one, and looks for devices again:
/// `{"ok": true, "notes": [...]}`. From this PC only.
async fn delete_one(State(s): St, peer: Option<Peer>, AxPath(id): AxPath<String>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let notes = blocking(move || -> Result<Vec<String>, ApiError> {
        let (rules, refused, _) = load_all(&dir(&st));
        let path = rules
            .into_iter()
            .find(|(_, r)| r.id == id)
            .map(|(p, _)| p)
            .or_else(|| refused.into_iter().find(|f| f.rule.id == id).map(|f| f.path))
            .ok_or_else(|| ApiError::not_found(format!("no device rule {id}")))?;
        crate::shared_files::delete(&path).map_err(ApiError::internal)?;
        tracing::info!("device rule {id:?} deleted");
        Ok(st.rescan())
    })
    .await??;
    Ok(Json(json!({ "ok": true, "notes": notes })))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rule like the ASUS Aura LED controller, a lighting device. (It was like the
    /// UNI HUB SL-INF, whose driver runs fans: such a rule is refused now, see
    /// `i_fan_hub.json` below.)
    fn rule(id: &str, pid: &str) -> serde_json::Value {
        serde_json::json!({
            "format": "candela.device/1", "id": id, "name": "Aura LED controller (rev. 2)", "vendor": "ASUS",
            "usb": { "vid": "0cf2", "pid": pid }, "like": { "vid": "0b05", "pid": "19af" }
        })
    }

    #[test]
    fn the_folder_is_read_with_a_note_for_every_file_that_cant_be_used() {
        let dir = std::env::temp_dir().join(format!("candela-device-rules-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let write = |file: &str, text: String| std::fs::write(dir.join(file), text).unwrap();
        write("a_rev2.json", rule("test.aura_rev2", "a1f0").to_string());
        write("b_same_id.json", rule("test.aura_rev2", "a1f1").to_string());
        write("c_same_usb.json", rule("test.other", "a1f0").to_string());
        write("d_broken.json", "{ nope".into());
        let mut gone = rule("test.gone", "a1f2");
        gone["like"]["pid"] = "ffff".into();
        write("e_gone.json", gone.to_string());
        let lcd = candela_lcd::supported_lcds()[0];
        let mut screen = rule("test.screen", "a1f3");
        screen["usb"] = serde_json::json!({ "vid": lcd.vid, "pid": lcd.pid });
        write("f_screen.json", screen.to_string());
        let mut big = rule("test.big", "a1f4");
        big["description"] = "x".repeat(300 * 1024).into();
        write("g_big.json", big.to_string());
        write("h_second.json", rule("test.aura_rev3", "a1f5").to_string());
        // Like a fan hub: refused since such rules are.
        let mut fan_hub = rule("test.fan_hub", "a1f6");
        fan_hub["like"] = serde_json::json!({ "vid": "0cf2", "pid": "a102" });
        write("i_fan_hub.json", fan_hub.to_string());
        let mut same_id = fan_hub.clone();
        same_id["id"] = "test.aura_rev3".into();
        same_id["usb"]["pid"] = "a1f7".into();
        write("j_fan_hub_same_id.json", same_id.to_string());
        // A device a driver never opens: a Wooting keyboard updating its firmware.
        let mut update = rule("test.update", "a1f8");
        update["usb"] = serde_json::json!({ "vid": "03eb", "pid": "2402" });
        write("k_update.json", update.to_string());
        write("readme.txt", "not a rule".into());

        let (rules, notes) = load(&dir);
        assert_eq!(
            rules.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            ["test.aura_rev2", "test.aura_rev3"]
        );
        assert_eq!(notes.len(), 9, "{notes:?}");
        let note = |file: &str| notes.iter().find(|n| n.contains(file)).cloned().unwrap_or_default();
        assert!(note("b_same_id.json").contains(r#""a_rev2.json" has the id"#), "{notes:?}");
        assert!(note("c_same_usb.json").contains("0cf2:a1f0"), "{notes:?}");
        assert!(note("d_broken.json").contains("not a device rule"), "{notes:?}");
        assert!(note("e_gone.json").contains("not a device Candela supports"), "{notes:?}");
        assert!(note("f_screen.json").contains("already supports"), "{notes:?}");
        assert!(note("g_big.json").contains("larger than 256 KB"), "{notes:?}");
        assert!(note("i_fan_hub.json").contains("like 0cf2:a102: its driver runs fans, a pump or power"), "{notes:?}");
        assert!(
            note("k_update.json").ends_with("usb 03eb:2402: a Wooting keyboard in firmware-update mode; a rule can't open it"),
            "{notes:?}"
        );

        // The files that read as a rule but are refused stay listed, with why, so
        // that they can be deleted; one with a usable rule's id doesn't (deleting
        // by that id deletes the usable rule).
        let (usable, refused, all_notes) = load_all(&dir);
        assert_eq!(usable.len(), 2);
        assert_eq!(all_notes, notes);
        let ids: Vec<&str> = refused.iter().map(|f| f.rule.id.as_str()).collect();
        assert_eq!(ids, ["test.gone", "test.screen", "test.fan_hub", "test.update"]);
        for f in &refused {
            assert!(f.note.ends_with(&f.reason) && notes.contains(&f.note), "{}", f.note);
        }
        let hub = &refused[2];
        assert_eq!(hub.path, dir.join("i_fan_hub.json"));
        assert_eq!(hub.reason, "like 0cf2:a102: its driver runs fans, a pump or power; a rule can't open another device with it");
        let v = refused_view(hub);
        assert_eq!(v["id"], "test.fan_hub");
        assert_eq!(v["module"], "lianli_uni_hub_slinf");
        assert_eq!(v["file"], "i_fan_hub.json");
        assert_eq!(v["reason"], hub.reason);
        assert_eq!(v["note"], hub.note);
        // Like no device Candela knows: no module, so the page lists it apart.
        let gone = refused_view(&refused[0]);
        assert!(gone["module"].is_null() && gone["like_name"].is_null(), "{gone}");

        let _ = std::fs::remove_dir_all(&dir);
        let (rules, notes) = load(&dir);
        assert!(rules.is_empty() && notes.is_empty(), "a missing folder is fine");
    }

    /// The drivers' ids that nothing opens (`rules::NEVER_OPEN`) hold no screen or
    /// AIO lighting this service drives, and each id one of its lists leaves to
    /// another driver is one Candela supports.
    #[test]
    fn the_ids_no_rule_takes_are_none_the_screens_take() {
        for (driver, id, _) in candela_drivers::rules::never_opened() {
            assert!(!driven_elsewhere(id), "{driver} {id}");
        }
        let supported = candela_drivers::supported_devices();
        let mut elsewhere = 0;
        for list in candela_drivers::rules::NEVER_OPEN {
            for &(vid, pid) in list.elsewhere {
                let id = UsbId { vid, pid };
                let driver = supported.iter().any(|e| e.vid == vid && e.pid.is_none_or(|p| p == pid));
                assert!(driver, "{} {id}", list.driver);
                elsewhere += 1;
            }
        }
        assert!(elsewhere > 0);
        // The iCUE NEXUS: closed to Corsair's peripherals driver, and the screens'
        // driver never opens it either, so no rule may.
        let nexus = UsbId { vid: 0x1B1C, pid: 0x1B8E };
        assert!(!driven_elsewhere(nexus) && candela_drivers::rules::may_take(nexus).is_err());
    }

    /// Every id the screens' drivers leave alone on purpose is refused to a rule,
    /// and the screens crate has no such list this service doesn't know.
    #[test]
    fn no_rule_takes_an_id_the_screens_leave_alone() {
        let mut ids = 0;
        for (id, _) in screens_never_open() {
            assert!(refused_elsewhere(id).is_some(), "{id}");
            ids += 1;
        }
        assert!(ids > 10);
        for (vid, pid) in [(0x0B05, 0x1C82), (0x3633, 0x002D), (0x2E3C, 0x4382)] {
            let why = refused_elsewhere(UsbId { vid, pid }).unwrap_or_default();
            assert!(why.contains("a rule can't open it"), "{vid:04x}:{pid:04x}: {why:?}");
        }
        assert!(refused_elsewhere(UsbId { vid: 0x0CF2, pid: 0xA1F0 }).is_none());
        // A manufacturer's package names them in vain too.
        let parsed = |pid: &str| DeviceRule::parse(&rule(&format!("test.{pid}"), pid).to_string()).unwrap();
        let mut update = parsed("a1f0");
        update.usb = UsbId { vid: 0x0B05, pid: 0x1C82 };
        let kept: Vec<String> = takeable(vec![parsed("a1f1"), update]).into_iter().map(|r| r.id).collect();
        assert_eq!(kept, ["test.a1f1"]);

        // The lists: public constants named NEVER… or …UPDATE_PID.
        let mut found = Vec::new();
        let mut dirs = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../candela-lcd/src")];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                for line in text.lines() {
                    let Some(rest) = line.trim_start().strip_prefix("pub const ") else {
                        continue;
                    };
                    let name = rest.split(':').next().unwrap_or("").trim();
                    if name.starts_with("NEVER") || name.ends_with("UPDATE_PID") {
                        found.push(name.to_string());
                    }
                }
            }
        }
        found.sort();
        assert_eq!(found, ["NEVER", "NEVER_OPENED", "UPDATE_PID"], "a new list for screens_never_open");
    }
}
