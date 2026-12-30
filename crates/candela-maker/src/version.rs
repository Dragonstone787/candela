//! A package's version: `1.4.0` or `1.4.0-beta.2`.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fmt;

/// Three numbers, and for a version before a release a word with a number.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Version {
    numbers: [u32; 3],
    before: Option<(String, u32)>,
}

impl Version {
    /// Reads `1.4.0`, `v1.4.0` or `1.4.0-beta.2`.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        let s = s.strip_prefix('v').unwrap_or(s);
        let (numbers, before) = match s.split_once('-') {
            Some((n, b)) => (n, Some(b)),
            None => (s, None),
        };
        let digits = |t: &str| (1..=9).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit());
        let number = |t: &str| digits(t).then(|| t.parse::<u32>().ok()).flatten();
        let mut parts = numbers.split('.').map(number);
        let numbers = [parts.next()??, parts.next()??, parts.next()??];
        if parts.next().is_some() {
            return None;
        }
        let before = match before {
            None => None,
            Some(b) => {
                let (word, n) = b.split_once('.').unwrap_or((b, "0"));
                let fits = (1..=16).contains(&word.len()) && word.bytes().all(|c| c.is_ascii_lowercase());
                Some((fits.then(|| word.to_string())?, number(n)?))
            }
        };
        Some(Self { numbers, before })
    }

    /// Whether it comes before a release (`-beta.2`).
    pub fn is_before_release(&self) -> bool {
        self.before.is_some()
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.numbers.cmp(&other.numbers).then_with(|| match (&self.before, &other.before) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => a.cmp(b),
        })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c] = self.numbers;
        write!(f, "{a}.{b}.{c}")?;
        match &self.before {
            Some((word, n)) => write!(f, "-{word}.{n}"),
            None => Ok(()),
        }
    }
}

impl TryFrom<String> for Version {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        Self::parse(&s).ok_or_else(|| format!("version {s:?}: three numbers such as 1.4.0, or 1.4.0-beta.2"))
    }
}

impl From<Version> for String {
    fn from(v: Version) -> String {
        v.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read_and_ordered() {
        let v = |s: &str| Version::parse(s).unwrap();
        assert!(v("1.4.0") > v("1.4.0-beta.2"));
        assert!(v("1.4.0-beta.10") > v("1.4.0-beta.2"));
        assert!(v("1.10.0") > v("1.9.9"));
        assert_eq!(v("v1.4.0"), v("1.4.0"));
        assert_eq!(v("1.4.0-beta.2").to_string(), "1.4.0-beta.2");
        for bad in ["", "1", "1.2", "1.2.3.4", "1.2.x", "1.2.3-", "1.2.3-Beta.1", "1.2.3-beta.x", "+1.2.3", "1..3"] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
    }
}
