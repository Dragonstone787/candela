//! For Windows: gives the library a version resource with the file version of
//! Logitech's own last library. Logitech's loaders read a file's version numbers;
//! SDK 9.00's engine wrapper takes this one. The texts name Candela: the file
//! must not pass as Logitech's.

use std::path::PathBuf;
use std::{env, fs};

/// The same numbers as `SDK_VERSION` in `src/lib.rs` (a test compares them).
const FILE_VERSION: &str = "9,4,49,0";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let version = env::var("CARGO_PKG_VERSION").expect("set by cargo");
    let rc = PathBuf::from(env::var("OUT_DIR").expect("set by cargo")).join("version.rc");
    let script = format!(
        r#"#pragma code_page(65001)
1 VERSIONINFO
FILEVERSION {FILE_VERSION}
PRODUCTVERSION {FILE_VERSION}
FILEOS 0x40004
FILETYPE 0x2
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "FileDescription", "Candela's lighting library for games"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "candela-logiled"
      VALUE "ProductName", "Candela"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    fs::write(&rc, script).expect("writing the resource script");
    // Only a warning, so checking the code needs no windres for the target;
    // scripts/build-windows.sh fails when the numbers aren't in the library.
    if let Err(e) = embed_resource::compile_for_cdylib(&rc, embed_resource::NONE).manifest_required() {
        println!("cargo:warning=candela-logiled gets no version numbers: {e}");
    }
}
