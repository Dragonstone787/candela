//! A manufacturer's packages in the releases of its own repository on GitHub, and the
//! public list of manufacturers, a release of a public repository that has nothing else.
//!
//! A release counts when its tag is a version (`v1.4.0`) and it has the package of that
//! version, `<maker>-<version>.candela-maker`. GitHub is only where the files lie: what
//! is downloaded counts by its signature (`candela_maker::Package::open`).

use crate::update::{self, Asset, Client};
use candela_maker::{EXTENSION, Package, Version, package};
use serde::Serialize;
use serde_json::Value;

/// The repository with the list, public also while Candela's own isn't: manufacturers ask
/// for their entry there. Its release, and the file in it.
const LIST_REPO: &str = "Dragonstone787/candela-makers";
const LIST_TAG: &str = "makers-list";
const LIST_FILE: &str = "makers.candela-list";
/// The key the list is signed with. (Another one than the releases': whoever keeps the
/// list can't release a Candela.)
pub const LIST_KEY: &str = include_str!("list.pub");

/// A version in a manufacturer's repository.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Offer {
    pub version: Version,
    pub name: String,
    /// The release notes (Markdown).
    pub notes: String,
    /// The release page.
    pub url: String,
    pub published_at: Option<String>,
    pub prerelease: bool,
    pub size: u64,
    /// The manufacturer's id, as the file's name has it.
    #[serde(skip)]
    pub maker: String,
    #[serde(skip)]
    asset: Asset,
}

/// `owner/name` of a repository on GitHub, from what the user typed or pasted.
pub fn repository(text: &str) -> Result<String, String> {
    let text = text.trim();
    let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")).unwrap_or(text);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let path = match rest.strip_prefix("github.com/") {
        Some(path) => path,
        None if rest.len() == text.len() && rest.matches('/').count() == 1 => rest,
        None => return Err("a repository on GitHub, such as github.com/example/candela".into()),
    };
    let mut parts = path.split(['/', '?', '#']);
    let (owner, name) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    let name = name.strip_suffix(".git").unwrap_or(name);
    let fits = |s: &str| {
        (1..=100).contains(&s.len())
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            && s.bytes().any(|b| b.is_ascii_alphanumeric())
    };
    if fits(owner) && fits(name) {
        Ok(format!("{owner}/{name}"))
    } else {
        Err("a repository on GitHub, such as github.com/example/candela".into())
    }
}

/// The versions in `repo`, the newest first. `beta`: also those before a release.
pub fn offers(client: &Client, repo: &str, beta: bool) -> Result<Vec<Offer>, String> {
    let list = client.release_list(repo, 100).map_err(|e| {
        // (The words for Candela's own repository speak of a token.)
        if e.contains("(404)") { format!("there is no public repository {repo} on GitHub") } else { e }
    })?;
    let mut found: Vec<Offer> = list.as_array().into_iter().flatten().filter_map(offer).collect();
    found.retain(|o| beta || !o.prerelease);
    found.sort_by(|a, b| b.version.cmp(&a.version));
    Ok(found)
}

fn offer(release: &Value) -> Option<Offer> {
    let flag = |k: &str| release.get(k).and_then(Value::as_bool).unwrap_or(false);
    let text = |k: &str| release.get(k).and_then(Value::as_str).unwrap_or_default();
    if flag("draft") {
        return None;
    }
    let version = Version::parse(text("tag_name"))?;
    let end = format!("-{version}{EXTENSION}");
    let (maker, asset) = release
        .get("assets")?
        .as_array()?
        .iter()
        .filter_map(update::asset)
        .find_map(|a| Some((a.name.strip_suffix(&end)?.to_string(), a)))?;
    let short = |s: &str, max: usize| s.chars().take(max).collect::<String>();
    Some(Offer {
        name: short(Some(text("name")).filter(|n| !n.trim().is_empty()).unwrap_or(text("tag_name")), 120),
        notes: short(text("body"), 20_000),
        url: Some(text("html_url")).filter(|u| u.starts_with("https://github.com/")).unwrap_or_default().to_string(),
        published_at: release.get("published_at").and_then(Value::as_str).map(str::to_string),
        prerelease: flag("prerelease") || version.is_before_release(),
        size: asset.size,
        version,
        maker,
        asset,
    })
}

/// Downloads an offer and opens its package: the version and the maker must be the ones
/// its name says.
pub fn package(client: &Client, o: &Offer) -> Result<(Package, Vec<u8>), String> {
    if o.size > package::MAX_SIZE {
        return Err(format!("the package is larger than {} MB", package::MAX_SIZE >> 20));
    }
    let bytes = client.bytes(&o.asset, package::MAX_SIZE)?;
    let package = Package::open(&bytes)?;
    let m = &package.manifest;
    if (m.maker.as_str(), &m.version) != (o.maker.as_str(), &o.version) {
        return Err(format!("the file says it is {} {}, but it is {} {}", o.maker, o.version, m.maker, m.version));
    }
    Ok((package, bytes))
}

/// The public list of manufacturers, as a file; `None` while there is none.
pub fn list(client: &Client) -> Result<Option<Vec<u8>>, String> {
    file(client, LIST_REPO, LIST_TAG, LIST_FILE, candela_maker::list::MAX_SIZE)
}

/// The file `name` of the release `tag` in `repo`; `None` where there is none.
pub fn file(client: &Client, repo: &str, tag: &str, name: &str, max: u64) -> Result<Option<Vec<u8>>, String> {
    let release = match client.tagged(repo, tag) {
        Err(e) if e.contains("(404)") => return Ok(None),
        r => r?,
    };
    let assets = release.get("assets").and_then(Value::as_array).into_iter().flatten();
    let Some(asset) = assets.filter_map(update::asset).find(|a| a.name == name) else { return Ok(None) };
    client.bytes(&asset, max).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_repository_is_read_from_what_people_paste() {
        for text in [
            "example/candela",
            " https://github.com/example/candela ",
            "github.com/example/candela.git",
            "https://www.github.com/example/candela/releases/tag/v1.0.0",
            "https://github.com/example/candela?tab=readme",
        ] {
            assert_eq!(repository(text).unwrap(), "example/candela", "{text}");
        }
        for bad in [
            "",
            "example",
            "https://example.com/a/b",
            "github.com.evil.example/a/b",
            "example/..",
            "a/b/c",
            "https://github.com/example",
            "example/can dela",
            "../candela",
        ] {
            assert!(repository(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_release_counts_with_its_versions_package() {
        let release = |tag: &str, file: &str| {
            offer(&json!({ "tag_name": tag, "assets": [{ "name": "notes.txt", "url": "u" }, { "name": file, "url": "v", "size": 7 }] }))
        };
        let o = release("v1.4.0", "example-1.4.0.candela-maker").unwrap();
        assert_eq!((o.maker.as_str(), o.size, o.prerelease, o.name.as_str()), ("example", 7, false, "v1.4.0"));
        assert!(release("v1.5.0-beta.1", "example-1.5.0-beta.1.candela-maker").unwrap().prerelease);
        assert!(release("v1.4.0", "example-1.3.0.candela-maker").is_none(), "another version's package");
        assert!(release("nightly", "example-1.4.0.candela-maker").is_none());
        assert!(offer(&json!({ "tag_name": "v1.4.0", "draft": true, "assets": [] })).is_none());
    }

    #[test]
    fn the_lists_key_is_a_key_and_not_the_releases() {
        candela_maker::signed::check_key(LIST_KEY.trim()).unwrap();
        let line = LIST_KEY.trim().lines().last().unwrap();
        assert!(!update::signature::release_key().is_some_and(|keys| keys.contains(line)));
    }
}
