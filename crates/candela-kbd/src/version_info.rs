//! The version information of a layout file, so that its properties in Explorer say what
//! it is and that Candela made it.

use crate::write::About;

/// American English in Unicode, the language the texts are filed under.
const LANGUAGE: u16 = 0x0409;
const CODE_PAGE: u16 = 1200;

/// The resource section with the version information in it, for a section that goes to
/// `address`.
pub(crate) fn section(about: &About, address: u32) -> Vec<u8> {
    // Three folders inside each other, each with one entry: the kind (16, a version), its
    // number, its language. Then where the contents are, and the contents.
    const FOLDER: u32 = 24;
    const INSIDE: u32 = 0x8000_0000;
    let contents = contents(about);
    let mut out = Vec::new();
    for (id, next) in [(16, INSIDE | FOLDER), (1, INSIDE | (2 * FOLDER)), (u32::from(LANGUAGE), 3 * FOLDER)] {
        out.extend_from_slice(&[0; 14]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&next.to_le_bytes());
    }
    let start = address + 3 * FOLDER + 16;
    for v in [start, contents.len() as u32, 0, 0] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&contents);
    out
}

fn contents(about: &About) -> Vec<u8> {
    let [a, b, c, d] = about.version.map(u32::from);
    let version = [a << 16 | b, c << 16 | d];
    let fixed = [
        0xFEEF_04BD,
        0x0001_0000,
        version[0],
        version[1],
        version[0],
        version[1],
        0x3F,
        0,
        // For Windows, a library, and that a keyboard's.
        0x0004_0004,
        2,
        2,
        0,
        0,
    ];
    let fixed: Vec<u8> = fixed.iter().flat_map(|v: &u32| v.to_le_bytes()).collect();
    let version = format!("{a}.{b}.{c}.{d}");
    let title: String = about.title.chars().take(200).collect();
    let texts = [
        ("CompanyName", "Candela"),
        ("FileDescription", title.as_str()),
        ("FileVersion", &version),
        ("InternalName", about.file),
        ("OriginalFilename", about.file),
        ("ProductName", "Candela keyboard layout"),
        ("ProductVersion", &version),
    ];
    let texts: Vec<Vec<u8>> = texts.iter().map(|(name, text)| text_block(name, text)).collect();
    let table = block(&format!("{LANGUAGE:04X}{CODE_PAGE:04X}"), &[], 0, true, &texts);
    let translation = [LANGUAGE.to_le_bytes(), CODE_PAGE.to_le_bytes()].concat();
    let translation = block("Translation", &translation, 4, false, &[]);
    let parts = [block("StringFileInfo", &[], 0, true, &[table]), block("VarFileInfo", &[], 0, true, &[translation])];
    block("VS_VERSION_INFO", &fixed, fixed.len() as u16, false, &parts)
}

fn text_block(name: &str, text: &str) -> Vec<u8> {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
    // A text's length counts characters, not bytes.
    block(name, &bytes, units.len() as u16, true, &[])
}

/// One block: its length, its value's length, whether it is text, its name, its value and
/// the blocks inside it, each starting at a multiple of four.
fn block(name: &str, value: &[u8], value_len: u16, text: bool, inside: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0, 0];
    out.extend_from_slice(&value_len.to_le_bytes());
    out.extend_from_slice(&u16::from(text).to_le_bytes());
    out.extend(name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    for part in std::iter::once(value).chain(inside.iter().map(Vec::as_slice)) {
        if !part.is_empty() {
            out.resize(out.len().next_multiple_of(4), 0);
            out.extend_from_slice(part);
        }
    }
    let len = (out.len() as u16).to_le_bytes();
    out[..2].copy_from_slice(&len);
    out
}
