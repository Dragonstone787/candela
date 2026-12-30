//! Sets `CANDELA_VERSION` from the workspace's Cargo.toml (this crate is outside the
//! workspace but released with it), embeds the package and the uninstaller when the
//! release scripts name them, and for Windows embeds the icon, the manifest and the
//! version information.
//!
//! - `CANDELA_SETUP_PAYLOAD`: path of `candela-windows-x64.zip`. Set: this build is
//!   `Candela-Setup.exe`. Unset: it is the uninstaller.
//! - `CANDELA_SETUP_UNINSTALLER`: path of the uninstaller build (needed with the
//!   payload; Setup writes it to the program folder as `uninstall.exe`).

use std::path::{Path, PathBuf};
use std::{env, fs};

/// The `version = "..."` of `[workspace.package]` in the root Cargo.toml.
fn workspace_version(root_manifest: &Path) -> Option<String> {
    let text = fs::read_to_string(root_manifest).ok()?;
    let mut in_package = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[workspace.package]";
        } else if in_package
            && let Some(value) = line.strip_prefix("version")
            && let Some(value) = value.trim_start().strip_prefix('=')
        {
            return Some(value.trim().trim_matches('"').to_string());
        }
    }
    None
}

/// `1.2.3-beta.1` as the four numbers of a Windows version resource.
fn version_numbers(version: &str) -> [u16; 4] {
    let core = version.split(['-', '+']).next().unwrap_or_default();
    let mut out = [0u16; 4];
    for (slot, part) in out.iter_mut().zip(core.split('.')) {
        *slot = part.parse().unwrap_or(0);
    }
    out
}

/// A path for an .rc file: forward slashes, which windres and rc.exe both read.
fn rc_path(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// An environment variable naming a file, if set and not empty.
fn file_from_env(name: &str) -> Option<PathBuf> {
    println!("cargo:rerun-if-env-changed={name}");
    let value = env::var_os(name).filter(|v| !v.is_empty())?;
    let path = fs::canonicalize(&value)
        .unwrap_or_else(|e| panic!("{name}={}: {e}", PathBuf::from(&value).display()));
    println!("cargo:rerun-if-changed={}", path.display());
    Some(path)
}

/// `pub static NAME: &[u8] = include_bytes!(...)`, or an empty slice.
fn embed(name: &str, path: Option<&Path>) -> String {
    match path {
        Some(p) => format!(
            "pub static {name}: &[u8] = include_bytes!({:?});\n",
            p.display().to_string()
        ),
        None => format!("pub static {name}: &[u8] = &[];\n"),
    }
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let root_manifest = manifest_dir.join("../../Cargo.toml");
    let icon = manifest_dir.join("../candela-app/resources/candela.ico");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=resources");
    println!("cargo:rerun-if-changed={}", root_manifest.display());
    println!("cargo:rerun-if-changed={}", icon.display());
    let version = workspace_version(&root_manifest)
        .unwrap_or_else(|| env::var("CARGO_PKG_VERSION").expect("set by cargo"));
    println!("cargo:rustc-env=CANDELA_VERSION={version}");

    let payload = file_from_env("CANDELA_SETUP_PAYLOAD");
    let uninstaller = file_from_env("CANDELA_SETUP_UNINSTALLER");
    assert!(
        payload.is_none() || uninstaller.is_some(),
        "CANDELA_SETUP_PAYLOAD needs CANDELA_SETUP_UNINSTALLER too (scripts/build-windows.sh --setup sets both)"
    );
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("set by cargo"));
    let code = embed("PAYLOAD", payload.as_deref()) + &embed("UNINSTALLER", uninstaller.as_deref());
    fs::write(out_dir.join("embedded.rs"), code).expect("writing embedded.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let (description, file) = if payload.is_some() {
        ("Candela Setup", "Candela-Setup.exe")
    } else {
        ("Uninstall Candela", "uninstall.exe")
    };
    let [a, b, c, d] = version_numbers(&version);
    let rc = format!(
        r#"#pragma code_page(65001)
1 ICON "{icon}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {a},{b},{c},{d}
PRODUCTVERSION {a},{b},{c},{d}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Candela"
      VALUE "FileDescription", "{description}"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "candela-setup"
      VALUE "OriginalFilename", "{file}"
      VALUE "ProductName", "Candela"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        icon = rc_path(&icon),
        manifest = rc_path(
            &manifest_dir
                .join("resources")
                .join("candela-setup.manifest")
        ),
    );
    let rc_file = out_dir.join("candela-setup.rc");
    fs::write(&rc_file, rc).expect("writing the resource script");
    embed_resource::compile(&rc_file, embed_resource::NONE)
        .manifest_required()
        .expect(
            "embedding the icon and manifest (needs windres for the GNU target, rc.exe for MSVC)",
        );
}
