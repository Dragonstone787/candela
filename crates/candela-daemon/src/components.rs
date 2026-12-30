//! Components (`candela_core::products::component`): Candela's own and
//! the user's, as JSON files in `<config dir>/components/`
//! (one per component, named `<id>.json`). The service puts them all in the
//! registry controllers read when they open; after a change it rescans, so a
//! controller with a fan the change is about picks it up.

use crate::state::AppState;
use candela_core::products::component::{self, ComponentDef, ComponentSet, ComponentSource};
use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The largest component file read, in bytes.
pub const MAX_FILE: u64 = 256 * 1024;

/// The folder of component files.
pub fn dir(state: &AppState) -> PathBuf {
    state
        .config_path
        .parent()
        .unwrap_or(Path::new("."))
        .join("components")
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

/// Every component: Candela's own and every valid file in `dir`, with a note per
/// file that couldn't be used. A file with the id of one of Candela's Lian Li
/// wireless layouts ([`component::replaceable`]) takes its place; any other file of
/// the user's for the same fans still goes before it.
pub fn load(dir: &Path) -> (ComponentSet, Vec<String>) {
    let mut set = ComponentSet::with_builtins();
    let mut notes = Vec::new();
    let mut files: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")) && p.is_file())
            .collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => {
            notes.push(format!("cannot read the components folder {}: {e}", dir.display()));
            Vec::new()
        }
    };
    files.sort();
    let mut found = Vec::new();
    for path in files {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let bytes = match read_limited(&path) {
            Ok(b) => b,
            Err(e) => {
                notes.push(format!("component {name:?}: {e}"));
                continue;
            }
        };
        let def = match std::str::from_utf8(&bytes).map_err(|_| "not UTF-8".to_string()).and_then(ComponentDef::parse) {
            Ok(d) => d,
            Err(e) => {
                notes.push(format!("component {name:?}: {e}"));
                continue;
            }
        };
        if component::reserved(&def.id) {
            notes.push(format!("component {name:?}: the id {:?} is Candela's own component's; rename it", def.id));
            continue;
        }
        found.push(def);
    }
    // Of several that fit, the last one is used.
    found.sort_by_key(|def| !component::replaceable(&def.id));
    for def in found {
        set.add(def, ComponentSource::User);
    }
    (set, notes)
}

/// Loads the components again and puts them in the registry. Returns the notes
/// (files that couldn't be used), which also go to the log.
pub fn reload(state: &AppState) -> Vec<String> {
    let (set, notes) = load(&dir(state));
    for n in &notes {
        tracing::warn!("{n}");
    }
    component::set_registry(set);
    notes
}

/// Writes the user's component as `<id>.json` (replacing a file of that id) after
/// checking it. Candela's own components can't be replaced (but for its Lian Li
/// wireless layouts, see [`load`]), only copied under a new id. Written whole through a temporary file of its own, so saves of one component
/// at once never mix, and never through a link while Candela has administrator
/// rights (`candela_games::files`).
pub fn save(state: &AppState, def: &ComponentDef) -> Result<PathBuf, String> {
    def.validate()?;
    if component::reserved(&def.id) {
        return Err(format!("{} is Candela's own component: save a copy under another id", def.id));
    }
    let path = dir(state).join(format!("{}.json", def.id));
    let text = serde_json::to_string_pretty(def).map_err(|e| e.to_string())? + "\n";
    candela_games::files::write(&path, text.as_bytes()).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(path)
}

/// Deletes the file of the user's component `id`. Candela's own can't be deleted;
/// one the file stood in for is used again.
pub fn delete(state: &AppState, id: &str) -> Result<(), String> {
    let own = || format!("{id} is Candela's own component");
    if component::reserved(id) {
        return Err(own());
    }
    let dir = dir(state);
    // Files are named by id, but look the id up so a renamed file goes too.
    let mut gone = false;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for path in entries.flatten().map(|e| e.path()) {
            if path.extension().is_none_or(|x| !x.eq_ignore_ascii_case("json")) {
                continue;
            }
            let matches = read_limited(&path)
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                .is_some_and(|v| v.get("id").and_then(|i| i.as_str()) == Some(id));
            if matches {
                candela_games::files::remove(&path).map_err(|e| format!("cannot delete {}: {e}", path.display()))?;
                gone = true;
            }
        }
    }
    match gone {
        true => Ok(()),
        false if component::replaceable(id) => Err(own()),
        false => Err(format!("no component {id}")),
    }
}

/// One component as `GET /api/components` lists it.
#[derive(Clone, Debug, Serialize)]
pub struct ComponentInfo {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub kind: component::ComponentKind,
    pub source: ComponentSource,
    pub led_count: usize,
    pub fits: Vec<String>,
    /// Where it fits, named: "Lian Li wireless fan type 36", "iCUE LINK QX RGB".
    pub fits_text: Vec<String>,
    pub version: u32,
    pub description: String,
    pub author: String,
}

/// A fit, named for people.
pub fn fit_text(fit: component::Fit) -> String {
    match fit {
        component::Fit::LianLiWireless(code) => format!("Lian Li wireless fan type {code}"),
        component::Fit::CorsairLink { kind, model } => candela_drivers::corsair_icue_link::fit_name(kind, model),
        component::Fit::CorsairRgb => "Corsair RGB channels and ports (Commander, Lighting Node), and any ARGB port".to_string(),
        component::Fit::Argb => "Any ARGB port (motherboard headers, Lighting Node and Commander PRO channels, ...)".to_string(),
    }
}

/// Every component in the registry.
pub fn list() -> Vec<ComponentInfo> {
    let set = component::registry();
    let mut out: Vec<ComponentInfo> = set
        .iter()
        .map(|r| ComponentInfo {
            id: r.def.id.clone(),
            name: r.def.name.clone(),
            vendor: r.def.vendor.clone(),
            kind: r.def.kind,
            source: r.source,
            led_count: r.def.led_count(),
            fits: r.def.fits.clone(),
            fits_text: r.def.fit_list().into_iter().map(fit_text).collect(),
            version: r.def.version,
            description: r.def.description.clone(),
            author: r.def.author.clone(),
        })
        .collect();
    out.sort_by_key(|a| (a.vendor.to_lowercase(), a.name.to_lowercase()));
    out
}

/// A component's LEDs for the editor's preview: positions in millimetres (wire
/// order) and names.
pub fn preview(def: &ComponentDef) -> serde_json::Value {
    let positions: Vec<[f64; 2]> = def
        .positions(false)
        .into_iter()
        .map(|[x, y]| [(f64::from(x) * 100.0).round() / 100.0, (f64::from(y) * 100.0).round() / 100.0])
        .collect();
    serde_json::json!({ "led_count": def.led_count(), "positions": positions, "names": def.led_names() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fan(id: &str) -> serde_json::Value {
        serde_json::json!({
            "id": id, "name": "Test fan", "size_mm": [120, 120],
            "groups": [ { "name": "Ring", "shape": "ring", "count": 12, "center": [60, 60], "radius": 50 } ],
            "fits": ["lianli_wireless:44"]
        })
    }

    #[test]
    fn the_folder_is_read_with_notes_for_bad_files() {
        let dir = std::env::temp_dir().join(format!("candela-components-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("test.fan.json"), fan("test.fan").to_string()).unwrap();
        std::fs::write(dir.join("broken.json"), "{ nope").unwrap();
        std::fs::write(dir.join("taken.json"), fan(component::SL_INF_WIRELESS_ID).to_string()).unwrap();
        std::fs::write(dir.join("readme.txt"), "not a component").unwrap();
        let (set, notes) = load(&dir);
        let mine = set.get("test.fan").expect("loaded");
        assert_eq!(mine.source, ComponentSource::User);
        assert_eq!(set.for_fit(component::Fit::LianLiWireless(44)).unwrap().id, "test.fan");
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(notes.iter().any(|n| n.contains("broken.json")));
        assert!(notes.iter().any(|n| n.contains("Candela's own")));
        // Candela's own is still there.
        assert_eq!(set.get(component::SL_INF_WIRELESS_ID).unwrap().source, ComponentSource::BuiltIn);
        let _ = std::fs::remove_dir_all(&dir);
        let (set, notes) = load(&dir);
        assert!(notes.is_empty() && set.get("test.fan").is_none(), "a missing folder is fine");
    }

    /// Files installed from the library Candela had until 0.1.19: the user's own now, in the
    /// place of the built-in layout with their id, behind the user's other files.
    #[test]
    fn a_file_with_the_id_of_a_built_in_layout_takes_its_place() {
        let dir = std::env::temp_dir().join(format!("candela-components-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = |id: &str, name: &str| {
            let mut v = fan(id);
            v["name"] = name.into();
            std::fs::write(dir.join(format!("{id}.json")), v.to_string()).unwrap();
        };
        file("lianli.sl_inf_v3_wireless", "Installed once");
        let (set, notes) = load(&dir);
        assert!(notes.is_empty(), "{notes:?}");
        let ids = |set: &ComponentSet| set.iter().filter(|r| r.def.id == "lianli.sl_inf_v3_wireless").count();
        assert_eq!(ids(&set), 1, "not twice");
        let r = set.get("lianli.sl_inf_v3_wireless").unwrap();
        assert_eq!((r.def.name.as_str(), r.source), ("Installed once", ComponentSource::User));
        let used = |set: &ComponentSet| set.for_fit(component::Fit::LianLiWireless(44)).unwrap();
        assert_eq!(used(&set).name, "Installed once");
        // One of the user's making for the same fans wins, whatever its file name.
        file("a.mine", "Mine");
        assert_eq!(used(&load(&dir).0).id, "a.mine");
        // Without the files, Candela's own.
        let _ = std::fs::remove_dir_all(&dir);
        let set = load(&dir).0;
        assert_eq!((ids(&set), set.get("lianli.sl_inf_v3_wireless").unwrap().source), (1, ComponentSource::BuiltIn));
        assert_eq!(used(&set).led_count(), 44);
    }

    #[test]
    fn previews_round_positions() {
        let def = ComponentDef::parse(&fan("test.fan").to_string()).unwrap();
        let p = preview(&def);
        assert_eq!(p["led_count"], 12);
        assert_eq!(p["positions"][0], serde_json::json!([60.0, 10.0]));
        assert_eq!(p["names"][11], "Ring 12");
    }
}
