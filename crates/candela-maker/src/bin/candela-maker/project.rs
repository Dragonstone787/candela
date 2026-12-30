//! `new` writes a project to start from, `library` puts the library into one, and `build`
//! makes its modules.

use crate::{read, write};
use candela_maker::{Manifest, package};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The library modules are written with, as it belongs to this kit.
macro_rules! library {
    ($($file:literal)*) => {
        [$(($file, include_str!(concat!("../../../../../makers/sdk/", $file)))),*]
    };
}
const LIBRARY: &[(&str, &str)] = &library!(
    "Cargo.toml" "LICENSE" "candela.h" "src/canvas.rs" "src/describe.rs" "src/device.rs" "src/error.rs" "src/host.rs"
    "src/json.rs" "src/lib.rs" "src/report.rs" "src/run.rs" "src/testing.rs"
);
/// Its folder in a project.
const LIBRARY_FOLDER: &str = "candela-sdk";

/// Makes the folder of a manufacturer's first product.
pub fn new(folder: &Path, maker: &str, company: &str, product: &str, usb: &str) -> Result<(), String> {
    if folder.read_dir().is_ok_and(|mut d| d.next().is_some()) {
        return Err(format!("{} isn't empty", folder.display()));
    }
    let id = id_of(product);
    let four = |s: &str| s.len() == 4 && s.bytes().all(|b| b.is_ascii_hexdigit());
    let (vid, pid) = usb.split_once(':').filter(|(v, p)| four(v) && four(p)).ok_or("the USB id looks like 1209:0001")?;
    let krate = id.replace('_', "-");
    let fill = |text: &str| {
        let values = [("maker", maker), ("company", company), ("product", product), ("id", &id), ("module", &id), ("crate", &krate), ("vid", vid), ("pid", pid)];
        values.iter().fold(text.to_string(), |t, (k, v)| t.replace(&format!("@{k}@"), v))
    };
    let manifest = fill(include_str!("template/maker.json"));
    Manifest::parse(manifest.as_bytes())?;
    for (name, text) in [
        ("maker.json", manifest),
        ("Cargo.toml", fill(include_str!("template/Cargo.toml"))),
        ("src/module.rs", fill(include_str!("template/module.rs"))),
        (&format!("practice/{id}.json"), include_str!("template/practice.json").into()),
        (".gitignore", include_str!("template/gitignore").into()),
    ] {
        put(folder, name, &text)?;
    }
    library(folder)?;
    println!("{} is ready. Your code goes into src/module.rs, what it may send into maker.json.\n", folder.display());
    println!("  candela-maker build {0}\n  candela-maker try {0}\n  candela-maker dev {0}", folder.display());
    Ok(())
}

/// `Hub Pro 2` as an id: `hub_pro_2`.
fn id_of(name: &str) -> String {
    let words = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty());
    let id = words.collect::<Vec<_>>().join("_").to_ascii_lowercase();
    id.chars().take(32).collect()
}

/// Puts this kit's library into the project, over an older one.
pub fn library(folder: &Path) -> Result<(), String> {
    LIBRARY.iter().try_for_each(|(name, text)| put(&folder.join(LIBRARY_FOLDER), name, text))
}

fn put(folder: &Path, name: &str, text: &str) -> Result<(), String> {
    let path = folder.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    write(&path, text.as_bytes())
}

/// Builds the modules with cargo and puts them where maker.json names them.
pub fn build(folder: &Path) -> Result<(), String> {
    let m = Manifest::parse(&read(&folder.join(package::MANIFEST))?)?;
    let mut modules: Vec<&str> = m.products.iter().filter_map(|p| p.module.as_deref()).collect();
    modules.sort_unstable();
    modules.dedup();
    if modules.is_empty() {
        return Err("no product in maker.json has a module: there is nothing to build".into());
    }
    if !folder.join("Cargo.toml").exists() {
        return Err(format!("{} has no Cargo.toml. Build the module your own way and put it there as {}", folder.display(), modules.join(", ")));
    }
    let built = cargo(folder)?;
    for name in &modules {
        let same = |p: &&PathBuf| p.file_name().is_some_and(|n| n.to_string_lossy() == name.replace('-', "_"));
        let from = match (built.iter().find(same), &built[..], modules.len()) {
            (Some(p), ..) | (None, [p], 1) => p,
            _ => return Err(format!("the project has nothing named {}, which maker.json needs", name.trim_end_matches(".wasm"))),
        };
        let bytes = read(from)?;
        println!("{name}: {} kB", bytes.len().div_ceil(1024));
        // (Only a changed one is written: `dev` looks at the files' times.)
        if std::fs::read(folder.join(name)).ok().as_ref() != Some(&bytes) {
            write(&folder.join(name), &bytes)?;
        }
    }
    Ok(())
}

/// Runs cargo and gives the WebAssembly files it made.
fn cargo(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let here = std::fs::canonicalize(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    // A crash's message names the file it is in: without the folders of this PC.
    let mut flags: Vec<String> = std::env::var("CARGO_ENCODED_RUSTFLAGS").ok().into_iter().filter(|f| !f.is_empty()).collect();
    for (from, to) in [(std::env::home_dir(), "~"), (Some(here), ".")] {
        flags.extend(from.map(|f| format!("--remap-path-prefix={}={to}", f.display().to_string().trim_start_matches(r"\\?\"))));
    }
    let out = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args(["build", "--release", "--target", "wasm32-unknown-unknown", "--message-format", "json-render-diagnostics"])
        .current_dir(folder)
        .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"))
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|e| format!("cargo: {e}. Rust is at https://rustup.rs"))?;
    if !out.status.success() {
        return Err("the module wasn't built. If the target is missing: rustup target add wasm32-unknown-unknown".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .flat_map(|v| v["filenames"].as_array().cloned().unwrap_or_default())
        .filter_map(|v| v.as_str().filter(|f| f.ends_with(".wasm")).map(PathBuf::from))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_library_is_in_the_kit() {
        let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../makers/sdk");
        let mut files: Vec<String> = std::fs::read_dir(sdk.join("src")).unwrap().map(|f| format!("src/{}", f.unwrap().file_name().display())).collect();
        files.extend(["Cargo.toml", "LICENSE", "candela.h"].map(str::to_string));
        files.sort();
        assert_eq!(LIBRARY.iter().map(|(name, _)| *name).collect::<Vec<_>>(), files);
    }

    #[test]
    fn a_new_project_is_a_package_but_for_its_module() {
        let dir = std::env::temp_dir().join(format!("candela-kit-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        new(&dir, "acme", "Acme Lighting", "Hub Pro (2)", "1209:00ab").unwrap();
        assert!(new(&dir, "acme", "Acme Lighting", "Hub", "1209:00ab").unwrap_err().contains("isn't empty"));
        let m = Manifest::parse(&read(&dir.join("maker.json")).unwrap()).unwrap();
        assert_eq!((m.maker.as_str(), m.products[0].module.as_deref()), ("acme", Some("hub_pro_2.wasm")));
        assert!(dir.join("practice/hub_pro_2.json").exists() && dir.join("candela-sdk/src/lib.rs").exists());
        for name in ["Cargo.toml", "src/module.rs", "maker.json"] {
            assert!(!String::from_utf8(read(&dir.join(name)).unwrap()).unwrap().contains('@'), "{name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(new(&dir, "Acme", "Acme", "Hub", "1209:00ab").is_err() && new(&dir, "acme", "Acme", "Hub", "hub").is_err());
        assert!(!dir.exists());
    }
}
