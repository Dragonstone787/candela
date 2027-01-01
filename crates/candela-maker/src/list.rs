//! The public list of verified manufacturers, kept by Candela's owner.
//!
//! An entry says: this key belongs to this manufacturer, for these USB ids. It is made
//! once, after a person checked that the company, its website and its USB ids belong
//! together. The manufacturer signs its packages itself; nobody at Candela's sees or
//! signs them. The list is a signed file ([`crate::signed`]) made with a key of its own,
//! not the one for Candela's releases, and that key is built into Candela.
//!
//! The list can also stop a manufacturer or single versions: PCs obey at their next
//! check.

use crate::manifest::{Manifest, check_id, check_name, looks_like};
use crate::signed;
use crate::version::Version;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const FORMAT: &str = "candela.makers/1";
/// The largest list.
pub const MAX_SIZE: u64 = 4 << 20;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MakersList {
    pub format: String,
    /// Counts up with every change: an older list never replaces a newer one.
    pub version: u64,
    pub makers: Vec<Entry>,
}

/// One manufacturer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub website: String,
    /// Its repository on GitHub, `example/candela`.
    pub repository: String,
    /// Its public key.
    pub key: String,
    /// The USB ids it may name: a vendor's whole range, or single products of a vendor
    /// id that many share.
    pub usb: Vec<Range>,
    /// The last day the entry counts, `2027-12-31`.
    pub until: String,
    /// Why nothing of it may run any more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
    /// Versions that may not run any more, each with the reason.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub blocked: BTreeMap<Version, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Range {
    pub vid: String,
    /// All of the vendor's when it is missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pids: Option<Vec<String>>,
}

impl Range {
    pub fn holds(&self, (vid, pid): (u16, u16)) -> bool {
        let is = |s: &str, v: u16| s.eq_ignore_ascii_case(&format!("{v:04x}"));
        is(&self.vid, vid) && self.pids.as_ref().is_none_or(|l| l.iter().any(|p| is(p, pid)))
    }
}

/// What the list says about a package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listing {
    /// Its maker is on the list, and the key and the USB ids are the listed ones.
    Verified,
    /// Nobody checked its maker.
    Unknown,
    /// Verified until its entry ended on this day (`until`): what is installed after it
    /// counts as unknown, what was installed until then stays verified.
    Ended(String),
    /// It may not run, for this reason.
    Refused(String),
}

impl MakersList {
    /// Reads the list; `key` is the one built into Candela.
    pub fn open(file: &[u8], key: &str) -> Result<Self, String> {
        let signed = signed::read(file).map_err(|e| format!("the list of manufacturers can't be used: {e}"))?;
        if signed.key != key {
            return Err("the list of manufacturers is signed with another key".into());
        }
        let list: Self =
            serde_json::from_slice(signed.contents).map_err(|e| format!("the list of manufacturers: {e}"))?;
        list.check()?;
        if signed.comment != list.comment() {
            return Err("the list of manufacturers has another list's signature".into());
        }
        Ok(list)
    }

    /// The trusted comment of its signature.
    pub fn comment(&self) -> String {
        format!("candela-makers {}", self.version)
    }

    pub fn check(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err("the list of manufacturers needs a newer version of Candela".into());
        }
        for (i, e) in self.makers.iter().enumerate() {
            check_id("maker", &e.id)?;
            let at = |m: String| format!("{}: {m}", e.id);
            check_name(&e.name).map_err(at)?;
            signed::check_key(&e.key).map_err(at)?;
            if day(&e.until).is_none() {
                return Err(at(format!("until {:?}: a day such as 2027-12-31", e.until)));
            }
            if e.usb.is_empty() {
                return Err(at("no USB ids".into()));
            }
            if self.makers[..i].iter().any(|o| o.id == e.id || o.key == e.key) {
                return Err(at("its id or its key is on the list twice".into()));
            }
        }
        Ok(())
    }

    /// What it says about version `m` signed with `key`, on the day `today`
    /// (`2026-12-27`).
    pub fn about(&self, m: &Manifest, key: &str, today: &str) -> Listing {
        let entry = self.makers.iter().find(|e| e.id == m.maker);
        // A key that was stopped is stopped under every name.
        if let Some((name, why)) =
            self.makers.iter().filter(|e| e.key == key || e.id == m.maker).find_map(|e| Some((&e.name, e.stopped.as_ref()?)))
        {
            return Listing::Refused(format!("Candela stopped {name}: {why}"));
        }
        let Some(e) = entry else {
            // A package that goes by a verified maker's name, or one that looks like it,
            // without being on the list.
            return match self.makers.iter().find(|e| looks_like(&e.name) == looks_like(&m.name)) {
                Some(e) => Listing::Refused(format!("it calls itself {}, but it isn't theirs", e.name)),
                None => Listing::Unknown,
            };
        };
        if e.key != key {
            return Listing::Refused(format!("it isn't signed with {}'s key", e.name));
        }
        if let Some(why) = e.blocked.get(&m.version) {
            return Listing::Refused(format!("version {} was withdrawn: {why}", m.version));
        }
        if let Some((vid, pid)) = m.usb_ids().into_iter().find(|&id| !e.usb.iter().any(|r| r.holds(id))) {
            return Listing::Refused(format!("it names the USB id {vid:04x}:{pid:04x}, which isn't {}'s", e.name));
        }
        if day(today) > day(&e.until) { Listing::Ended(e.until.clone()) } else { Listing::Verified }
    }

    /// The entries that end within `days` days of `today`, or have ended, each with the
    /// days left (below 0 once it has ended), the soonest first.
    pub fn ending(&self, today: &str, days: i64) -> Vec<(&Entry, i64)> {
        let Some(now) = day(today).map(day_number) else { return Vec::new() };
        let mut out: Vec<(&Entry, i64)> = self
            .makers
            .iter()
            .filter_map(|e| Some((e, day_number(day(&e.until)?) - now)))
            .filter(|(_, left)| *left <= days)
            .collect();
        out.sort_by_key(|(_, left)| *left);
        out
    }

    /// The entry whose repository is `repository`.
    pub fn by_repository(&self, repository: &str) -> Option<&Entry> {
        self.makers.iter().find(|e| e.repository.eq_ignore_ascii_case(repository))
    }
}

/// The day `2027-12-31` (UTC) of a time in seconds since 1970.
pub fn day_of(seconds: u64) -> String {
    // Howard Hinnant's days-to-civil.
    let z = (seconds / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Whether a package installed at `installed` (seconds since 1970) was installed by the
/// end of the day `until`.
pub fn installed_by(installed: u64, until: &str) -> bool {
    matches!((day(&day_of(installed)), day(until)), (Some(a), Some(b)) if a <= b)
}

/// Days since 1970 of a day.
fn day_number((y, m, d): (u16, u8, u8)) -> i64 {
    let (y, m, d) = (i64::from(y) - i64::from(m <= 2), i64::from(m), i64::from(d));
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// A day `2027-12-31` as numbers to compare.
fn day(s: &str) -> Option<(u16, u8, u8)> {
    let mut parts = s.split('-');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    if (y.len(), m.len(), d.len()) != (4, 2, 2) || parts.next().is_some() {
        return None;
    }
    let (y, m, d) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then_some((y, m, d))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sign::SecretKey;
    use serde_json::json;

    const TODAY: &str = "2026-12-27";

    fn list(key: &SecretKey) -> MakersList {
        serde_json::from_value(json!({
            "format": FORMAT, "version": 7,
            "makers": [{ "id": "example", "name": "Example Lighting", "repository": "example/candela",
                "key": key.public(), "usb": [{ "vid": "1209", "pids": ["0001"] }], "until": "2027-12-31" }]
        }))
        .unwrap()
    }

    fn manifest() -> Manifest {
        Manifest::parse(crate::manifest::tests::sample().to_string().as_bytes()).unwrap()
    }

    #[test]
    fn days_are_counted_by_the_calendar() {
        assert_eq!(day_of(0), "1970-01-01");
        assert_eq!(day_of(1_830_297_599), "2027-12-31");
        assert_eq!(day_of(1_709_164_800), "2024-02-29");
        assert!(installed_by(1_830_297_599, "2027-12-31"));
        assert!(!installed_by(1_830_297_600, "2027-12-31"), "the next day");
        assert!(!installed_by(0, "someday"));
        let l = list(&SecretKey::new().unwrap());
        let left = |today: &str| l.ending(today, 60).into_iter().map(|(_, n)| n).collect::<Vec<_>>();
        assert_eq!(left("2027-11-01"), [60]);
        assert!(left("2027-10-31").is_empty(), "61 days left");
        assert_eq!(left("2028-01-02"), [-2], "ended");
    }

    #[test]
    fn the_list_counts_only_with_its_own_key() {
        let (own, other, maker) = (SecretKey::new().unwrap(), SecretKey::new().unwrap(), SecretKey::new().unwrap());
        let l = list(&maker);
        let json = serde_json::to_vec(&l).unwrap();
        let file = own.seal(&json, &l.comment()).unwrap();
        assert_eq!(MakersList::open(&file, &own.public()).unwrap(), l);
        assert!(MakersList::open(&other.seal(&json, &l.comment()).unwrap(), &own.public()).is_err());
        assert!(MakersList::open(&own.seal(&json, "candela-makers 8").unwrap(), &own.public()).is_err());
    }

    #[test]
    fn a_listed_makers_package_is_verified() {
        let (key, other) = (SecretKey::new().unwrap(), SecretKey::new().unwrap());
        let (mut l, m) = (list(&key), manifest());
        assert_eq!(l.about(&m, &key.public(), TODAY), Listing::Verified);
        assert_eq!(l.about(&m, &key.public(), "2028-01-01"), Listing::Ended("2027-12-31".into()), "the entry ran out");
        let refused = |l: &MakersList, m: &Manifest, k: &SecretKey| match l.about(m, &k.public(), TODAY) {
            Listing::Refused(why) => why,
            x => panic!("{x:?}"),
        };
        assert!(refused(&l, &m, &other).contains("isn't signed with"));
        // Somebody else under its name, or under a name that reads the same.
        let mut fake = m.clone();
        fake.maker = "examp1e".into();
        for name in ["Example Lighting", "example-lighting", "Exarnp1e  L1ghting", "Examp!e Lighting.", "3xamp1e L!gh+ing", "Example Li9hting"] {
            fake.name = name.into();
            assert!(refused(&l, &fake, &other).contains("isn't theirs"), "{name}");
        }
        fake.name = "Somebody".into();
        assert_eq!(l.about(&fake, &other.public(), TODAY), Listing::Unknown);
        // A device that isn't its own.
        let mut greedy = m.clone();
        greedy.products[0].usb[0].pid = 2;
        assert!(refused(&l, &greedy, &key).contains("1209:0002"));
        l.makers[0].blocked.insert(m.version.clone(), "it stops the pump".into());
        assert!(refused(&l, &m, &key).contains("it stops the pump"));
        l.makers[0].stopped = Some("its key was stolen".into());
        assert!(refused(&l, &m, &key).contains("stolen"));
        assert!(refused(&l, &fake, &key).contains("stolen"), "also under another name");
    }

    #[test]
    fn a_list_with_mistakes_is_refused() {
        let key = SecretKey::new().unwrap();
        let mut l = list(&key);
        l.makers.push(l.makers[0].clone());
        assert!(l.check().unwrap_err().contains("twice"));
        let mut l = list(&key);
        l.makers[0].until = "next year".into();
        assert!(l.check().is_err());
        let mut l = list(&key);
        l.makers[0].key = "RWnonsense".into();
        assert!(l.check().is_err());
    }
}
