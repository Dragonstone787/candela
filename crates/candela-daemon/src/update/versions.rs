//! The versions the user can choose from: every release that could be installed over
//! this one, older ones too. Candela never goes down by itself; the user may, when a
//! new version broke something the old one did.

use super::Version;
use serde::Serialize;

/// The oldest version Candela can be taken back to: the last one before the betas of
/// 0.1.19. It confirms its own trial (see `trial.rs`), so one that doesn't work here is
/// put back, and it reads the settings of newer versions, leaving out what it doesn't
/// know.
pub const OLDEST: &str = "0.1.18";

/// A fault of some versions that can harm the PC or stop it. The website has the
/// words, by `id`.
struct Problem {
    id: &'static str,
    from: &'static str,
    to: &'static str,
}

/// The known ones. Add a fault here with the release that repairs it; a version that
/// nobody should have any more is deleted on GitHub instead.
const PROBLEMS: &[Problem] = &[
    // Its search for the highest clock had no limit of its own and a test load that
    // was too light: an RTX 5090 froze until a reset (repaired in 0.2.0-beta.4).
    Problem { id: "gpu_tuning", from: "0.1.19-beta.19", to: "0.2.0-beta.3" },
    // Fans took the clock message's filler for a speed below the one they start at
    // (repaired in 0.2.0-beta.4).
    Problem { id: "wireless_fans", from: "0.1.0", to: "0.2.0-beta.3" },
];

/// The ids of the known problems of `version`.
pub fn problems(version: &Version) -> Vec<&'static str> {
    let v = |s: &str| Version::parse(s).expect("the table's versions are valid");
    PROBLEMS
        .iter()
        .filter(|p| v(p.from) <= *version && *version <= v(p.to))
        .map(|p| p.id)
        .collect()
}

/// Whether Candela can be taken to `version` at all.
pub fn reachable(version: &Version) -> bool {
    *version >= Version::parse(OLDEST).expect("a valid version")
}

/// A version in the list (`GET /api/update/versions`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Entry {
    pub version: String,
    pub name: String,
    /// The release page.
    pub url: String,
    pub published_at: Option<String>,
    pub prerelease: bool,
    /// Older than this build.
    pub older: bool,
    /// Size of this platform's package in bytes.
    pub size: u64,
    pub problems: Vec<&'static str>,
    /// When the newest backup of the setup made with this version was made, in seconds
    /// since 1970: it can be put back along with the version.
    pub settings_from: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_know_their_faults() {
        let of = |s: &str| problems(&Version::parse(s).unwrap());
        assert_eq!(of("0.1.18"), ["wireless_fans"]);
        assert_eq!(of("0.1.19-beta.19"), ["gpu_tuning", "wireless_fans"]);
        assert_eq!(of("0.2.0-beta.3"), ["gpu_tuning", "wireless_fans"]);
        assert!(of("0.2.0-beta.4").is_empty());
        assert!(of("0.2.0").is_empty());
    }

    #[test]
    fn versions_without_a_trial_are_out_of_reach() {
        let can = |s: &str| reachable(&Version::parse(s).unwrap());
        assert!(can("0.1.18") && can("0.1.19-beta.1") && can(env!("CARGO_PKG_VERSION")));
        assert!(!can("0.1.17") && !can("0.1.18-beta.1"));
    }
}
