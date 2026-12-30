//! Sets `CANDELA_VERSION` from the workspace's Cargo.toml (this crate is outside the
//! workspace but released with it) and, for Windows, embeds the icon, the manifest
//! and the version information.

use std::path::{Path, PathBuf};
use std::{env, fs};

// The notifications' icon from the program's icon (shared with the app).
#[path = "src/ico.rs"]
mod ico;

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

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let root_manifest = manifest_dir.join("../../Cargo.toml");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/ico.rs");
    println!("cargo:rerun-if-changed=resources");
    println!("cargo:rerun-if-changed={}", root_manifest.display());
    let version = workspace_version(&root_manifest)
        .unwrap_or_else(|| env::var("CARGO_PKG_VERSION").expect("set by cargo"));
    println!("cargo:rustc-env=CANDELA_VERSION={version}");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let [a, b, c, d] = version_numbers(&version);
    let resources = manifest_dir.join("resources");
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
      VALUE "FileDescription", "Candela"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "candela-app"
      VALUE "OriginalFilename", "candela-app.exe"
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
        icon = rc_path(&resources.join("candela.ico")),
        manifest = rc_path(&resources.join("candela-app.manifest")),
    );
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("set by cargo"));
    // The notifications' icon (`win/notify.rs`): the 256-pixel PNG of the icon.
    let icon = fs::read(resources.join("candela.ico")).expect("reading the icon");
    let png = ico::largest_png(&icon).expect("candela.ico needs a 256-pixel PNG picture (the notifications' icon)");
    fs::write(out_dir.join("notify-icon.png"), png).expect("writing the notifications' icon");
    let out = out_dir.join("candela-app.rc");
    fs::write(&out, rc).expect("writing the resource script");
    embed_resource::compile(&out, embed_resource::NONE)
        .manifest_required()
        .expect(
            "embedding the icon and manifest (needs windres for the GNU target, rc.exe for MSVC)",
        );
}
