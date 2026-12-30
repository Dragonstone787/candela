//! A manufacturer's list of firmware versions: `<maker>.candela-firmware`, signed with the
//! same key as its packages, in a release of its repository named `firmware`, with the files
//! beside it.
//!
//! It is apart from the packages, so that new firmware needs no new package. Candela
//! downloads the whole list and compares on the user's PC: nobody learns who has which
//! device. A list with a lower number than the one that is known never counts, so nobody can
//! hold back a version or the news that one was withdrawn.

use crate::manifest::{Manifest, check_id, check_link, check_text};
use crate::signed;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;

pub const FORMAT: &str = "candela.firmware/1";
/// The release its repository has it in, and the end of the file's name.
pub const TAG: &str = "firmware";
pub const EXTENSION: &str = ".candela-firmware";
/// The list, and a firmware file.
pub const MAX_SIZE: u64 = 4 << 20;
pub const MAX_FILE: u64 = 64 << 20;
const MAX_VERSIONS: usize = 200;

/// A firmware's version, one to four numbers: `1.4.0`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct FirmwareVersion([u32; 4], u8);

impl FirmwareVersion {
    pub fn parse(text: &str) -> Option<Self> {
        let mut numbers = [0; 4];
        let mut count = 0;
        for part in text.split('.') {
            let digits = (1..=9).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
            *numbers.get_mut(count)? = digits.then(|| part.parse().ok())??;
            count += 1;
        }
        Some(Self(numbers, count as u8))
    }

    /// What a device says of itself: `v1.4.0`, or `1.4.0 (B)`.
    pub fn read(text: &str) -> Option<Self> {
        let text = text.trim().trim_start_matches(['v', 'V']);
        let end = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
        Self::parse(&text[..end])
    }

    /// Whether both are the same version, whatever zeros one leaves out at its end.
    pub fn same(&self, other: &Self) -> bool {
        self.0 == other.0
    }

    pub fn newer_than(&self, other: &Self) -> bool {
        self.0 > other.0
    }
}

impl fmt::Display for FirmwareVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parts: Vec<String> = self.0[..usize::from(self.1)].iter().map(u32::to_string).collect();
        f.write_str(&parts.join("."))
    }
}

impl From<FirmwareVersion> for String {
    fn from(v: FirmwareVersion) -> Self {
        v.to_string()
    }
}

impl TryFrom<String> for FirmwareVersion {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        Self::parse(&s).ok_or_else(|| format!("{:?}: a firmware's version is one to four numbers, 1.4.0", crate::plain(&s, 40)))
    }
}

/// How much a version matters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Normal,
    Recommended,
    /// It closes a security hole.
    Security,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Firmware {
    pub version: FirmwareVersion,
    /// `2026-12-24`.
    pub date: String,
    #[serde(default)]
    pub kind: Kind,
    /// What is new, for people.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// Where the manufacturer says more, or has its own updater.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub page: String,
    /// The hardware revisions it is for, as the module names them; all if there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hardware: Vec<String>,
    /// The oldest version it may be installed over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<FirmwareVersion>,
    /// Why nobody should have this version any more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withdrawn: Option<String>,
    /// What Candela installs. Without it, there is only the notice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<File>,
}

/// A file beside the list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

impl File {
    /// Whether `bytes` are the file the list means.
    pub fn is(&self, bytes: &[u8]) -> bool {
        bytes.len() as u64 == self.size && hash(bytes) == self.sha256
    }
}

/// The SHA-256 of `bytes` in hexadecimal.
pub fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FirmwareList {
    pub format: String,
    pub maker: String,
    /// Counts up with every list.
    pub number: u64,
    /// By the product's id in the package.
    pub products: BTreeMap<String, Vec<Firmware>>,
}

/// What the list says to somebody with a device.
#[derive(Clone, Debug, PartialEq)]
pub struct Advice<'a> {
    /// The newest version for it, when it is another one than the installed.
    pub newest: Option<&'a Firmware>,
    /// Whether that one is known to be newer than what the device has.
    pub newer: bool,
    /// Why the installed version was withdrawn.
    pub withdrawn: Option<&'a str>,
}

/// The name of `maker`'s list.
pub fn file_name(maker: &str) -> String {
    format!("{maker}{EXTENSION}")
}

/// A name a file beside the list may have: it becomes part of an address.
fn is_file_name(name: &str) -> bool {
    (1..=100).contains(&name.len())
        && !name.starts_with('.')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

fn is_date(date: &str) -> bool {
    let bytes = date.as_bytes();
    bytes.len() == 10 && bytes.iter().enumerate().all(|(i, b)| if i == 4 || i == 7 { *b == b'-' } else { b.is_ascii_digit() })
}

impl Firmware {
    fn check(&self) -> Result<(), String> {
        let at = |e: String| format!("version {}: {e}", self.version);
        if !is_date(&self.date) {
            return Err(at(format!("date {:?}: 2026-12-24", crate::plain(&self.date, 20))));
        }
        for line in self.notes.lines() {
            check_text("a line of its notes", line, 1000, false).map_err(at)?;
        }
        if self.notes.len() > 8000 {
            return Err(at("its notes are too long".into()));
        }
        check_link("page", &self.page).map_err(at)?;
        self.hardware.iter().try_for_each(|h| check_text("a hardware revision", h, 40, true)).map_err(at)?;
        if let Some(why) = &self.withdrawn {
            check_text("withdrawn", why, 300, true).map_err(at)?;
        }
        if let Some(f) = &self.file {
            if !is_file_name(&f.name) {
                return Err(at(format!("file {:?}: letters, digits, - _ .", crate::plain(&f.name, 40))));
            }
            if f.size == 0 || f.size > MAX_FILE {
                return Err(at(format!("file {}: 1 byte to {} MB", f.name, MAX_FILE >> 20)));
            }
            if f.sha256.len() != 64 || !f.sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
                return Err(at(format!("file {}: its sha256", f.name)));
            }
        }
        Ok(())
    }

    /// Whether it is for this hardware. A list that names revisions doesn't guess: one that
    /// isn't known doesn't fit.
    fn fits(&self, hardware: Option<&str>) -> bool {
        self.hardware.is_empty() || hardware.is_some_and(|h| self.hardware.iter().any(|x| x == h))
    }

    /// Why it can't be installed over `installed`, if it can't.
    pub fn refuses(&self, installed: &FirmwareVersion, hardware: Option<&str>) -> Option<String> {
        if self.withdrawn.is_some() {
            return Some("the manufacturer withdrew this version".into());
        }
        if !self.fits(hardware) {
            return Some("this version is for another hardware revision".into());
        }
        let from = self.from.as_ref().filter(|f| f.newer_than(installed))?;
        Some(format!("this version can only be installed over {from} or newer"))
    }
}

impl FirmwareList {
    /// What its signature's comment says.
    pub fn comment(&self) -> String {
        format!("candela-firmware {} {}", self.maker, self.number)
    }

    pub fn check(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("the list of firmware needs a newer version of Candela (it is {:?})", crate::plain(&self.format, 40)));
        }
        check_id("maker", &self.maker)?;
        for (product, versions) in &self.products {
            check_id("product", product)?;
            let at = |e: String| format!("product {product}: {e}");
            if versions.len() > MAX_VERSIONS {
                return Err(at(format!("at most {MAX_VERSIONS} versions")));
            }
            versions.iter().try_for_each(Firmware::check).map_err(at)?;
            for (i, v) in versions.iter().enumerate() {
                if versions[..i].iter().any(|o| o.version.same(&v.version) && (o.hardware.is_empty() || v.hardware.is_empty() || o.hardware.iter().any(|h| v.hardware.contains(h)))) {
                    return Err(at(format!("version {} is there twice", v.version)));
                }
            }
        }
        Ok(())
    }

    /// Opens a signed list of `maker`, whose packages are signed with `key`.
    pub fn open(file: &[u8], maker: &str, key: &str) -> Result<Self, String> {
        if file.len() as u64 > MAX_SIZE {
            return Err(format!("the list of firmware is larger than {} MB", MAX_SIZE >> 20));
        }
        let signed = signed::read(file).map_err(|e| format!("the list of firmware can't be used: {e}"))?;
        if signed.key != key {
            return Err("the list of firmware is signed with another key than the package".into());
        }
        let list: Self = serde_json::from_slice(signed.contents).map_err(|e| format!("the list of firmware: {e}"))?;
        list.check()?;
        if signed.comment != list.comment() || list.maker != maker {
            return Err(format!("the list of firmware is one of {:?}", crate::plain(signed.comment, 80)));
        }
        Ok(list)
    }

    /// Whether its products are the package's, for the kit.
    pub fn fits(&self, m: &Manifest) -> Result<(), String> {
        if self.maker != m.maker {
            return Err(format!("the list of firmware is of {}, the package of {}", self.maker, m.maker));
        }
        match self.products.keys().find(|id| !m.products.iter().any(|p| p.id == **id)) {
            Some(id) => Err(format!("maker.json has no product {id}")),
            None => Ok(()),
        }
    }

    /// `product`'s version `version` for this hardware.
    pub fn version(&self, product: &str, version: &FirmwareVersion, hardware: Option<&str>) -> Option<&Firmware> {
        self.products.get(product)?.iter().find(|f| f.version.same(version) && f.fits(hardware))
    }

    /// `product`'s versions for this hardware, the newest first.
    pub fn versions(&self, product: &str, hardware: Option<&str>) -> Vec<&Firmware> {
        let all = self.products.get(product).into_iter().flatten();
        let mut found: Vec<&Firmware> = all.filter(|f| f.fits(hardware)).collect();
        found.sort_by(|a, b| b.version.cmp(&a.version));
        found
    }

    /// What it says to somebody whose `product` has the version `installed` (`None`: it
    /// can't be read).
    pub fn advice(&self, product: &str, installed: Option<&FirmwareVersion>, hardware: Option<&str>) -> Advice<'_> {
        let newest = self.versions(product, hardware).into_iter().find(|f| f.withdrawn.is_none());
        let has = installed.and_then(|v| self.version(product, v, hardware));
        let withdrawn = has.and_then(|f| f.withdrawn.as_deref());
        let newer = newest.zip(installed).is_some_and(|(n, i)| n.version.newer_than(i));
        // (Back to an older one only where the installed one was withdrawn.)
        let newest = newest.filter(|_| newer || installed.is_none() || withdrawn.is_some());
        Advice { newest, newer, withdrawn }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sign::SecretKey;
    use serde_json::{Value, json};

    fn v(text: &str) -> FirmwareVersion {
        FirmwareVersion::parse(text).unwrap()
    }

    fn sample() -> Value {
        json!({
            "format": FORMAT, "maker": "example", "number": 3,
            "products": { "hub_pro": [
                { "version": "1.2.0", "date": "2026-10-01" },
                { "version": "1.4.0", "date": "2026-12-20", "kind": "recommended", "notes": "Quieter pump.", "from": "1.2.0",
                  "file": { "name": "hub.bin", "size": 3, "sha256": hash(b"abc") } },
                { "version": "1.5.0", "date": "2026-12-22", "withdrawn": "The pump stops." },
                { "version": "2.0", "date": "2026-12-23", "hardware": ["B"] }
            ] }
        })
    }

    fn list(v: &Value) -> Result<FirmwareList, String> {
        let list: FirmwareList = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
        list.check().map(|()| list)
    }

    #[test]
    fn versions_are_read_and_compared() {
        assert_eq!(FirmwareVersion::read("v1.4.0 (B)"), Some(v("1.4.0")));
        assert!(v("1.10").newer_than(&v("1.9.9")) && v("1.4").same(&v("1.4.0")) && !v("1.4").newer_than(&v("1.4.0")));
        assert_eq!(v("1.4").to_string(), "1.4");
        for bad in ["", "1.", "a", "1.2.3.4.5", "-1", "9999999999"] {
            assert_eq!(FirmwareVersion::parse(bad), None, "{bad}");
        }
        assert_eq!(FirmwareVersion::read("beta"), None);
    }

    #[test]
    fn the_list_says_what_is_new_for_a_device() {
        let l = list(&sample()).unwrap();
        let advice = |has: Option<&str>, hardware| {
            let has = has.map(v);
            let a = l.advice("hub_pro", has.as_ref(), hardware);
            (a.newest.map(|f| f.version.to_string()), a.newer, a.withdrawn.map(str::to_string))
        };
        let new = |version: &str| Some(version.to_string());
        assert_eq!(advice(Some("1.2.0"), None), (new("1.4.0"), true, None));
        assert_eq!(advice(Some("1.2.0"), Some("B")), (new("2.0"), true, None));
        assert_eq!(advice(Some("1.4.0"), None), (None, false, None));
        assert_eq!(advice(Some("1.5.0"), None), (new("1.4.0"), false, Some("The pump stops.".into())));
        assert_eq!(advice(None, None), (new("1.4.0"), false, None), "nothing is claimed");
        assert_eq!(l.advice("other", Some(&v("1")), None).newest, None);
        let f = |version: &str| l.versions("hub_pro", Some("B")).into_iter().find(|f| f.version == v(version)).unwrap();
        assert!(f("1.4.0").refuses(&v("1.0"), None).unwrap().contains("over 1.2.0"));
        assert_eq!(f("1.4.0").refuses(&v("1.3"), None), None);
        assert!(f("2.0").refuses(&v("1.4"), None).is_some() && f("1.5.0").refuses(&v("1.4"), None).is_some());
        let file = f("1.4.0").file.as_ref().unwrap();
        assert!(file.is(b"abc") && !file.is(b"abd"));
    }

    #[test]
    fn a_list_with_mistakes_is_refused() {
        let with = |at: &str, value: Value| {
            let mut v = sample();
            *v.pointer_mut(at).unwrap() = value;
            list(&v)
        };
        for (at, value) in [
            ("/format", json!("candela.firmware/2")),
            ("/maker", json!("../x")),
            ("/products/hub_pro/0/version", json!("one")),
            ("/products/hub_pro/0/version", json!("1.4")),
            ("/products/hub_pro/0/date", json!("yesterday")),
            ("/products/hub_pro/1/file/name", json!("../hub.bin")),
            ("/products/hub_pro/1/file/size", json!(0)),
            ("/products/hub_pro/1/file/sha256", json!("abc")),
            ("/products/hub_pro/1/notes", json!("a\u{202e}b")),
        ] {
            assert!(with(at, value.clone()).is_err(), "{at} {value}");
        }
    }

    #[test]
    fn a_list_counts_with_the_packages_key_only() {
        let key = SecretKey::new().unwrap();
        let l = list(&sample()).unwrap();
        let bytes = serde_json::to_vec(&l).unwrap();
        let file = key.seal(&bytes, &l.comment()).unwrap();
        assert_eq!(FirmwareList::open(&file, "example", &key.public()).unwrap(), l);
        assert!(FirmwareList::open(&file, "other", &key.public()).is_err());
        assert!(FirmwareList::open(&file, "example", &SecretKey::new().unwrap().public()).unwrap_err().contains("another key"));
        let other = key.seal(&bytes, "candela-firmware example 4").unwrap();
        assert!(FirmwareList::open(&other, "example", &key.public()).is_err(), "the number is signed for");
    }
}
