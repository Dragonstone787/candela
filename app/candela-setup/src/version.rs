//! Comparing Candela versions (`0.1.9`, `0.2.0-beta.1`), as the updater does: a
//! pre-release sorts before its release.

use crate::pre_release;
use std::cmp::Ordering;

/// `(major, minor, patch, pre-release)`.
fn parse(s: &str) -> Option<(u64, u64, u64, Option<String>)> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let s = s.split('+').next()?;
    let (core, pre) = match s.split_once('-') {
        Some((c, p)) if !p.is_empty() => (c, Some(p.to_string())),
        Some(_) => return None,
        None => (s, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().map_or(Some(0), |p| p.parse().ok())?;
    let patch = parts.next().map_or(Some(0), |p| p.parse().ok())?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch, pre))
}

/// How version `a` compares to `b`; `None` if either isn't a version.
pub fn compare(a: &str, b: &str) -> Option<Ordering> {
    let (a, b) = (parse(a)?, parse(b)?);
    Some(
        (a.0, a.1, a.2)
            .cmp(&(b.0, b.1, b.2))
            .then_with(|| match (&a.3, &b.3) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(x), Some(y)) => pre_release::compare(x, y),
            }),
    )
}

/// The version in `candela --version`'s answer (`candela 0.1.8`).
pub fn from_version_output(text: &str) -> Option<String> {
    let v = text.split_whitespace().nth(1)?;
    parse(v).map(|_| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_like_the_updaters() {
        assert_eq!(compare("0.1.9", "0.1.8"), Some(Ordering::Greater));
        assert_eq!(compare("0.1.8", "v0.1.8"), Some(Ordering::Equal));
        assert_eq!(compare("0.2.0-beta.1", "0.2.0"), Some(Ordering::Less));
        assert_eq!(compare("0.2.0-beta.10", "0.2.0-beta.9"), Some(Ordering::Greater));
        assert_eq!(compare("0.2.0-rc.1", "0.2.0-beta.10"), Some(Ordering::Greater));
        assert_eq!(compare("0.10.0", "0.9.9"), Some(Ordering::Greater));
        assert_eq!(compare("1.0", "1.0.0"), Some(Ordering::Equal));
        assert_eq!(compare("soon", "0.1.0"), None);
    }

    #[test]
    fn the_version_is_read_from_candelas_answer() {
        assert_eq!(
            from_version_output("candela 0.1.8\r\n").as_deref(),
            Some("0.1.8")
        );
        assert_eq!(
            from_version_output("candela 0.2.0-beta.1").as_deref(),
            Some("0.2.0-beta.1")
        );
        assert_eq!(from_version_output("error: unknown option"), None);
        assert_eq!(from_version_output(""), None);
    }
}
