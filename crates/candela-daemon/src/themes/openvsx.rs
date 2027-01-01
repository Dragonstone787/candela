//! Colour themes from Open VSX (open-vsx.org), the open registry of VS Code
//! extensions: searching, and installing an open-licensed theme. Nothing is
//! downloaded until the user searches or installs.
//!
//! Ported from T3 Code's `searchOpenVsxThemes`, `extensionFromDetail`,
//! `trustedOpenVsxUrl` and `importOpenVsxThemeExtension`
//! (`apps/web/src/openVsxThemes.ts` at 8d1497d4, MIT, © 2026 T3 Tools Inc.; see
//! THIRD-PARTY-NOTICES.md), with the same limits:
//!
//! - only `https://open-vsx.org` addresses are asked (a download may be sent on
//!   to Open VSX's file storage; the checksum below holds wherever it comes from);
//! - the search answer at most 512 KB and each extension's details 256 KB, with a
//!   10 second timeout; at most 16 extensions looked at (32 when fewer than 8 of
//!   the first 16 can be installed) and 8 offered, each with colour themes in its
//!   manifest;
//! - only extensions under the licences in [`LICENCES`];
//! - the package at most 20 MB, its SHA-256 the one Open VSX publishes, and its
//!   own manifest naming the same extension, version and licence
//!   ([`import::from_package`]).

use super::import::{self, Expected, Imported};
use sha2::{Digest, Sha256};
use std::time::Duration;

const API: &str = "https://open-vsx.org/api";
/// The licences of extensions Candela installs.
pub const LICENCES: [&str; 9] =
    ["0BSD", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "CC0-1.0", "ISC", "MIT", "MPL-2.0", "Unlicense"];
const MAX_SEARCH: u64 = 512 << 10;
const MAX_DETAILS: u64 = 256 << 10;
const MAX_CHECKSUM: u64 = 256;
const LOOKED_AT: usize = 16;
const OFFERED: usize = 8;
/// Fewer than this can be installed of a page of the search: the next page is asked too.
const ASK_MORE: usize = 8;
const TIMEOUT: Duration = Duration::from_secs(10);
/// A package of 20 MB over a slow line.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(120);
/// The longest search.
pub const MAX_QUERY: usize = 100;

/// An extension the search found, as the page shows it.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Extension {
    pub namespace: String,
    pub name: String,
    pub display_name: String,
    pub description: String,
    pub version: String,
    pub licence: String,
    pub downloads: u64,
    /// Its source code or home page (https, no credentials).
    pub source_url: Option<String>,
}

/// What a search found: the extensions Candela can install, and how many more
/// it left out because their licence isn't an open one.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Found {
    pub extensions: Vec<Extension>,
    pub closed: usize,
}

/// An extension's details as far as installing needs them.
#[derive(Clone, Debug, PartialEq)]
struct Details {
    ext: Extension,
    manifest: String,
    sha256: String,
    download: String,
}

/// Why something from Open VSX didn't work, in words for the page.
fn unreadable() -> String {
    "Open VSX sent an answer Candela can't read".into()
}

/// An address on open-vsx.org itself, or `None`.
fn trusted(v: Option<&serde_json::Value>) -> Option<String> {
    let s = v?.as_str()?;
    let lower = s.to_ascii_lowercase();
    (lower.starts_with("https://open-vsx.org/") && !s.chars().any(|c| c.is_whitespace() || c.is_control())).then(|| s.to_string())
}

/// A public https address (no user name or password), or `None`.
fn public(v: Option<&serde_json::Value>) -> Option<String> {
    let s = v?.as_str().or_else(|| v?.get("url")?.as_str())?;
    let rest = s.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    (!host.is_empty() && !host.contains('@') && s.len() <= super::MAX_TEXT && !s.chars().any(|c| c.is_whitespace() || c.is_control()))
        .then(|| s.to_string())
}

/// Open VSX's names: letters, digits, `-`, `_` and `.`, not starting with `.`.
fn valid_part(s: &str) -> bool {
    (1..=128).contains(&s.len()) && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// A version: letters, digits, `.`, `-` and `+`.
fn valid_version(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b))
}

/// T3 Code's `extensionFromDetail`: `None` when the licence isn't one Candela
/// installs.
fn details(v: &serde_json::Value) -> Result<Option<Details>, String> {
    let text = |key: &str| v.get(key).and_then(|x| x.as_str()).map(str::trim).unwrap_or("").to_string();
    let files = v.get("files").filter(|f| f.is_object()).ok_or_else(unreadable)?;
    let (namespace, name, version, licence) = (text("namespace"), text("name"), text("version"), text("license"));
    let manifest = trusted(files.get("manifest"));
    let sha256 = trusted(files.get("sha256"));
    let download = trusted(files.get("download"));
    let (Some(manifest), Some(sha256), Some(download)) = (manifest, sha256, download) else {
        return Err(unreadable());
    };
    if !valid_part(&namespace) || !valid_part(&name) || !valid_version(&version) {
        return Err(unreadable());
    }
    if !LICENCES.contains(&licence.as_str()) {
        return Ok(None);
    }
    let display = text("displayName");
    Ok(Some(Details {
        ext: Extension {
            display_name: super::clean_text(if display.is_empty() { &name } else { &display }, super::MAX_NAME),
            description: super::clean_text(&text("description"), 300),
            downloads: v.get("downloadCount").and_then(|d| d.as_u64()).unwrap_or(0),
            source_url: public(v.get("repository")).or_else(|| public(v.get("homepage"))).or_else(|| public(v.get("url"))),
            namespace,
            name,
            version,
            licence,
        },
        manifest,
        sha256,
        download,
    }))
}

/// Percent-encodes a query string's value.
fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The HTTPS client: Candela's (rustls, the web PKI roots), https only.
fn client(timeout: Duration) -> ureq::Agent {
    crate::update::agent_config().timeout_global(Some(timeout)).https_only(true).max_redirects(5).build().into()
}

/// GETs `url`, at most `limit` bytes.
fn get(agent: &ureq::Agent, url: &str, limit: u64, what: &str) -> Result<Vec<u8>, String> {
    let mut resp = agent.get(url).call().map_err(|e| format!("Open VSX can't be reached: {e}"))?;
    let status = resp.status().as_u16();
    if !(200..=299).contains(&status) {
        return Err(format!("Open VSX answered HTTP {status} for {what}"));
    }
    if resp.body().content_length().is_some_and(|n| n > limit) {
        return Err(format!("{what} is larger than {} KB", limit >> 10));
    }
    resp.body_mut().with_config().limit(limit).read_to_vec().map_err(|e| match e {
        ureq::Error::BodyExceedsLimit(_) => format!("{what} is larger than {} KB", limit >> 10),
        e => format!("{what} could not be read: {e}"),
    })
}

fn json(bytes: &[u8]) -> Result<serde_json::Value, String> {
    serde_json::from_slice(bytes).map_err(|_| unreadable())
}

/// How many colour themes an extension's manifest contributes, as installing
/// counts them.
fn colour_themes(manifest: &super::jsonc::J) -> usize {
    manifest.get("contributes").and_then(|c| c.get("themes")).and_then(|t| t.as_arr()).map_or(0, |t| t.iter().filter(|c| c.as_obj().is_some()).count())
}

/// Whether the licence a manifest names fits the one Open VSX lists: the same,
/// or none (the package then has Open VSX's).
fn same_licence(manifest: &super::jsonc::J, listed: &str) -> bool {
    let own = manifest.get("license").and_then(|l| l.as_str()).unwrap_or("").trim();
    own.is_empty() || own.eq_ignore_ascii_case(listed)
}

/// What one extension of a search came to.
#[derive(Debug, PartialEq)]
enum Seen {
    /// It can be installed.
    Open(Extension),
    /// Its licence isn't an open one.
    Closed,
    /// No colour themes, or a manifest that names another licence: left out.
    Unfit,
}

/// One page of the search: the extensions' names, at most `LOOKED_AT` from `offset`.
fn search_page(agent: &ureq::Agent, q: &str, offset: usize) -> Result<Vec<(String, String)>, String> {
    let url = format!(
        "{API}/-/search?query={}&category=Themes&sortBy=downloadCount&sortOrder=desc&size={LOOKED_AT}&offset={offset}",
        encode(q)
    );
    let found = json(&get(agent, &url, MAX_SEARCH, "the search")?)?;
    Ok(found
        .get("extensions")
        .and_then(|e| e.as_array())
        .ok_or_else(unreadable)?
        .iter()
        .filter_map(|e| Some((e.get("namespace")?.as_str()?.to_string(), e.get("name")?.as_str()?.to_string())))
        .filter(|(ns, n)| valid_part(ns) && valid_part(n))
        .take(LOOKED_AT)
        .collect())
}

/// Looks at one extension as installing would before the download: its details,
/// then (for an open licence) its manifest.
fn look_at(agent: &ureq::Agent, ns: &str, n: &str) -> Result<Seen, String> {
    let url = format!("{API}/{}/{}", encode(ns), encode(n));
    let Some(d) = details(&json(&get(agent, &url, MAX_DETAILS, "an extension's details")?)?)? else {
        return Ok(Seen::Closed);
    };
    let text = get(agent, &d.manifest, import::MAX_MANIFEST, "the extension's manifest")?;
    let manifest = super::jsonc::parse_object(std::str::from_utf8(&text).map_err(|_| unreadable())?)?;
    Ok(if colour_themes(&manifest) == 0 || !same_licence(&manifest, &d.ext.licence) { Seen::Unfit } else { Seen::Open(d.ext) })
}

/// What a search's pages came to: the open ones (at most `OFFERED`, in the
/// search's order) and how many were closed. An error only when every one failed.
fn sift(seen: Vec<Result<Seen, String>>) -> Result<Found, String> {
    if !seen.is_empty() && seen.iter().all(Result::is_err) {
        return Err(seen.into_iter().find_map(Result::err).unwrap_or_else(unreadable));
    }
    let mut out = Found::default();
    for s in seen.into_iter().flatten() {
        match s {
            Seen::Open(e) if out.extensions.len() < OFFERED => out.extensions.push(e),
            Seen::Closed => out.closed += 1,
            _ => {}
        }
    }
    Ok(out)
}

/// Searches Open VSX's themes for `query`; the most downloaded first, only those
/// Candela can install, and how many it left out for their licence.
pub fn search(query: &str) -> Result<Found, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Found::default());
    }
    if q.chars().count() > MAX_QUERY {
        return Err(format!("a search is at most {MAX_QUERY} characters"));
    }
    let agent = client(TIMEOUT);
    let mut seen = Vec::new();
    for offset in [0, LOOKED_AT] {
        let ids = search_page(&agent, q, offset)?;
        let full = ids.len() == LOOKED_AT;
        // Each one side by side: one slow answer doesn't hold up the rest.
        seen.extend(std::thread::scope(|s| {
            let handles: Vec<_> = ids
                .iter()
                .map(|(ns, n)| {
                    let agent = agent.clone();
                    s.spawn(move || look_at(&agent, ns, n))
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(unreadable()))).collect::<Vec<_>>()
        }));
        let open = seen.iter().filter(|s| matches!(s, Ok(Seen::Open(_)))).count();
        if !full || open >= ASK_MORE {
            break;
        }
    }
    sift(seen)
}

/// Downloads extension `namespace.name` at `version`, checks it and reads its
/// themes.
pub fn install(namespace: &str, name: &str, version: &str) -> Result<Imported, String> {
    if !valid_part(namespace) || !valid_part(name) || !valid_version(version) {
        return Err("that is not an extension's name and version".into());
    }
    let agent = client(TIMEOUT);
    let url = format!("{API}/{}/{}/{}", encode(namespace), encode(name), encode(version));
    let d = details(&json(&get(&agent, &url, MAX_DETAILS, "the extension's details")?)?)?
        .ok_or("Candela installs open-licensed themes only (MIT, Apache-2.0, BSD, ISC, MPL-2.0, CC0, Unlicense)")?;
    if !d.ext.namespace.eq_ignore_ascii_case(namespace) || !d.ext.name.eq_ignore_ascii_case(name) || d.ext.version != version {
        return Err("Open VSX sent the details of another extension".into());
    }
    // The manifest first: a package without themes, or with another licence, isn't
    // downloaded at all.
    let manifest = super::jsonc::parse_object(
        std::str::from_utf8(&get(&agent, &d.manifest, import::MAX_MANIFEST, "the extension's manifest")?)
            .map_err(|_| unreadable())?,
    )?;
    let themes = colour_themes(&manifest);
    if themes == 0 {
        return Err("the extension has no colour themes".into());
    }
    if themes > import::MAX_THEMES {
        return Err(format!("the extension has more than {} colour themes", import::MAX_THEMES));
    }
    if !same_licence(&manifest, &d.ext.licence) {
        return Err("the extension's manifest names another licence than Open VSX lists".into());
    }
    let package = get(&client(DOWNLOAD_TIMEOUT), &d.download, import::MAX_IMPORT as u64, "the extension")?;
    let checksum = get(&agent, &d.sha256, MAX_CHECKSUM, "the extension's checksum")?;
    let expected = std::str::from_utf8(&checksum).ok().and_then(|t| t.split_whitespace().next()).unwrap_or("");
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Open VSX published no checksum Candela can read".into());
    }
    let actual: String = Sha256::digest(&package).iter().map(|b| format!("{b:02x}")).collect();
    if !actual.eq_ignore_ascii_case(expected) {
        return Err("the download doesn't match the checksum Open VSX publishes".into());
    }
    import::from_package(
        package,
        Some(&Expected { publisher: d.ext.namespace, name: d.ext.name, version: d.ext.version, licence: d.ext.licence }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn detail(licence: &str) -> serde_json::Value {
        json!({
            "namespace": "dracula-theme", "name": "theme-dracula", "version": "2.25.1", "license": licence,
            "displayName": "Dracula Theme Official", "description": "Official Dracula Theme", "downloadCount": 1234,
            "repository": "https://github.com/dracula/visual-studio-code",
            "files": {
                "download": "https://open-vsx.org/api/dracula-theme/theme-dracula/2.25.1/file/x.vsix",
                "manifest": "https://open-vsx.org/api/dracula-theme/theme-dracula/2.25.1/file/package.json",
                "sha256": "https://open-vsx.org/api/dracula-theme/theme-dracula/2.25.1/file/x.sha256"
            }
        })
    }

    #[test]
    fn details_are_read_and_checked() {
        let d = details(&detail("MIT")).unwrap().unwrap();
        assert_eq!(d.ext.display_name, "Dracula Theme Official");
        assert_eq!(d.ext.source_url.as_deref(), Some("https://github.com/dracula/visual-studio-code"));
        assert_eq!(d.ext.downloads, 1234);
        // Other licences are not offered.
        for licence in ["GPL-3.0", "SEE LICENSE IN LICENSE.txt", "", "mit"] {
            assert_eq!(details(&detail(licence)).unwrap(), None, "{licence}");
        }
        // Addresses elsewhere, or none, make the details unusable.
        for (key, url) in [
            ("download", "https://evil.example/x.vsix"),
            ("manifest", "http://open-vsx.org/x"),
            ("sha256", "https://open-vsx.org.evil.example/x"),
            ("download", "https://user@open-vsx.org.evil/x"),
        ] {
            let mut v = detail("MIT");
            v["files"][key] = json!(url);
            assert!(details(&v).is_err(), "{key} {url}");
        }
        let mut v = detail("MIT");
        v["namespace"] = json!("../x");
        assert!(details(&v).is_err());
        let mut v = detail("MIT");
        v["repository"] = json!("https://user:pw@github.com/x");
        assert_eq!(details(&v).unwrap().unwrap().ext.source_url, None);
        let mut v = detail("MIT");
        v["repository"] = json!({"url": "https://github.com/x/y"});
        assert_eq!(details(&v).unwrap().unwrap().ext.source_url.as_deref(), Some("https://github.com/x/y"));
    }

    #[test]
    fn names_and_queries_are_kept_to_what_addresses_take() {
        assert!(valid_part("dracula-theme") && valid_part("theme.dracula_2"));
        for bad in ["", ".x", "a/b", "a b", "a%2f", "é"] {
            assert!(!valid_part(bad), "{bad:?}");
        }
        assert!(valid_version("1.0.0-beta+3") && !valid_version("1/2") && !valid_version(""));
        assert_eq!(encode("rosé pine & co/x"), "ros%C3%A9%20pine%20%26%20co%2Fx");
        assert!(install("a/b", "x", "1").is_err());
        assert!(search(&"x".repeat(MAX_QUERY + 1)).is_err());
        assert_eq!(search("  ").unwrap(), Found::default());
    }

    fn manifest(text: &str) -> crate::themes::jsonc::J {
        crate::themes::jsonc::parse_object(text).unwrap()
    }

    #[test]
    fn a_search_offers_only_what_installing_takes() {
        // Icon themes and other packages without colour themes have none to count.
        assert_eq!(colour_themes(&manifest(r#"{"contributes": {"iconThemes": [{"id": "x", "path": "./i.json"}]}}"#)), 0);
        assert_eq!(colour_themes(&manifest(r#"{"contributes": {"themes": [{"path": "a.json"}, {"path": "b.json"}]}}"#)), 2);
        // A manifest without a licence has the one Open VSX lists; another one is refused.
        assert!(same_licence(&manifest(r#"{"name": "x"}"#), "MIT"));
        assert!(same_licence(&manifest(r#"{"license": "mit"}"#), "MIT"));
        assert!(!same_licence(&manifest(r#"{"license": "GPL-3.0"}"#), "MIT"));
        // The open ones in order, at most eight; the closed ones counted; the unfit ones left out.
        let ext = |n: &str| Extension {
            namespace: "x".into(),
            name: n.into(),
            display_name: n.into(),
            description: String::new(),
            version: "1".into(),
            licence: "MIT".into(),
            downloads: 0,
            source_url: None,
        };
        let mut seen: Vec<Result<Seen, String>> = vec![Ok(Seen::Unfit), Ok(Seen::Closed), Err("slow".into()), Ok(Seen::Closed)];
        seen.extend((0..10).map(|i| Ok(Seen::Open(ext(&format!("t{i}"))))));
        let found = sift(seen).unwrap();
        assert_eq!(found.closed, 2);
        assert_eq!(found.extensions.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7"]);
        // Only when every one failed is the search an error.
        assert_eq!(sift(vec![Err("down".into()), Err("down".into())]), Err("down".into()));
        assert_eq!(sift(Vec::new()), Ok(Found::default()));
    }
}
