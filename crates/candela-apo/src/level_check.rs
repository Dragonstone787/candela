//! The reminder to raise the plugin's level (`ids::PLUGIN_LEVEL`): a hash of the
//! plugin's and the effects' Rust sources, kept in `plugin-level` beside this
//! crate, has to be the sources' hash now. When they changed, somebody decides
//! whether what the plugin does changed (then the level goes up), and writes the
//! new hash either way.

use crate::ids::PLUGIN_LEVEL;
use std::path::{Path, PathBuf};

/// The folders whose `.rs` files the plugin is built from.
const SOURCES: [&str; 2] = ["src", "../candela-micfx/src"];

/// Every `.rs` file under `dir`, by its path.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|x| x == "rs") {
            out.push(path);
        }
    }
}

/// FNV-1a over each file's path below its folder and its text, line ends as
/// `\n` (a Windows checkout has `\r\n`).
fn sources_hash() -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut add = |bytes: &[u8]| {
        for b in bytes.iter().filter(|b| **b != b'\r') {
            hash = (hash ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for folder in SOURCES {
        let dir = root.join(folder);
        let mut files = Vec::new();
        rust_files(&dir, &mut files);
        for file in files {
            let name = file.strip_prefix(&dir).unwrap().to_string_lossy().replace('\\', "/");
            add(format!("{folder}/{name}\n").as_bytes());
            add(&std::fs::read(&file).unwrap());
        }
    }
    format!("{hash:016x}")
}

#[test]
fn the_plugins_level_was_looked_at_since_its_sources_changed() {
    let kept = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("plugin-level")).unwrap();
    let value = |key: &str| kept.lines().find_map(|l| l.strip_prefix(key)).map(str::trim).unwrap_or_default().to_string();
    assert_eq!(value("level "), PLUGIN_LEVEL.to_string(), "plugin-level names another level than ids::PLUGIN_LEVEL");
    let now = sources_hash();
    assert!(
        value("sources ") == now,
        "The audio plugin's sources changed (crates/candela-apo/src, crates/candela-micfx/src). If what the plugin does \
         changed, raise PLUGIN_LEVEL and LEVEL_MARK in crates/candela-apo/src/ids.rs and the level in \
         crates/candela-apo/plugin-level; then, either way, write `sources {now}` there."
    );
}
