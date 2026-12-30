//! For Windows: gives `candela.exe` and `candelaw.exe` Candela's icon and a version
//! resource named "Candela Service", which Task Manager (Processes, Startup apps)
//! and the file's properties show instead of a bare file name.

use std::path::{Path, PathBuf};
use std::{env, fs};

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

/// The resource script of one binary.
fn resource_script(icon: &Path, version: &str, binary: &str, description: &str) -> String {
    let [a, b, c, d] = version_numbers(version);
    format!(
        r#"#pragma code_page(65001)
1 ICON "{icon}"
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
      VALUE "FileDescription", "{description}"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "{binary}"
      VALUE "OriginalFilename", "{binary}.exe"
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
        icon = rc_path(icon),
    )
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    // The tray app's icon: one icon for everything Candela installs.
    let icon = manifest_dir.join("../../app/candela-app/resources/candela.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let version = env::var("CARGO_PKG_VERSION").expect("set by cargo");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("set by cargo"));
    // candelaw.exe only starts candela.exe without a window, but Startup apps and the
    // login task show it, so it carries the same name.
    for binary in ["candela", "candelaw"] {
        let rc = out_dir.join(format!("{binary}.rc"));
        fs::write(&rc, resource_script(&icon, &version, binary, "Candela Service"))
            .expect("writing the resource script");
        embed_resource::compile_for(&rc, [binary], embed_resource::NONE)
            .manifest_required()
            .expect("embedding the icon and version (needs windres for the GNU target, rc.exe for MSVC)");
    }
}
