//! The name of the login task that starts Candela with administrator rights when
//! someone signs in: one task per Windows account, named after it, so the accounts
//! of one PC each keep their own (an installation for all users serves every
//! account that sets it up).
//!
//! Shared by the service, the tray app and Setup, which include this file (it uses
//! the standard library only).

/// The name Candela 0.1.14 and older gave the task, whichever account made it.
/// Readers still take it for their account's task when it is theirs, or when its
/// account can't be read; whoever creates the account's task removes it.
pub const LEGACY_NAME: &str = "Candela";

/// The task's name for the Windows account `user` (its `USERNAME`):
/// `Candela (user)`. Characters that a task name can't hold become `_`; no name at
/// all gives [`LEGACY_NAME`].
pub fn name_for(user: &str) -> String {
    let user: String = user
        .trim()
        .chars()
        .map(|c| {
            if c.is_control() || r#"\/:*?"<>|"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    if user.is_empty() {
        LEGACY_NAME.to_string()
    } else {
        format!("Candela ({user})")
    }
}

/// The task's name for the account this program runs as.
pub fn current_name() -> String {
    name_for(&std::env::var("USERNAME").unwrap_or_default())
}

/// Whether a task's account (its principal's user id: `DOMAIN\user`,
/// `user@domain` or `user`) is the account `user` of `domain` (`USERNAME` and
/// `USERDOMAIN`). Windows account names ignore case; an id without a domain
/// matches any domain. `None` when the id says nothing about the account (empty,
/// or a security identifier such as `S-1-5-21-…`).
pub fn is_account(principal: &str, domain: &str, user: &str) -> Option<bool> {
    let principal = principal.trim();
    if principal.is_empty() || principal.to_ascii_uppercase().starts_with("S-1-") {
        return None;
    }
    let (their_domain, their_user) = match principal.split_once('\\') {
        Some((d, u)) => (Some(d), u),
        None => match principal.rsplit_once('@') {
            Some((u, d)) => (Some(d), u),
            None => (None, principal),
        },
    };
    let same = |a: &str, b: &str| a.trim().to_lowercase() == b.trim().to_lowercase();
    Some(
        same(their_user, user)
            && their_domain.is_none_or(|d| {
                domain.trim().is_empty() || same(d, domain) || d.trim() == "."
            }),
    )
}

/// [`is_account`] for the account this program runs as.
pub fn is_current_account(principal: &str) -> Option<bool> {
    let var = |name| std::env::var(name).unwrap_or_default();
    is_account(principal, &var("USERDOMAIN"), &var("USERNAME"))
}

/// Whether the legacy task (see [`LEGACY_NAME`]) counts as this account's: its
/// account is this one, or can't be told (an unreadable task, or a security
/// identifier). Before per-account tasks there was one task per PC, made by the
/// account that set Candela up. Prefer [`legacy_is_account`], which also tells
/// security identifiers apart.
pub fn legacy_is_current(principal: Option<&str>) -> bool {
    principal.and_then(is_current_account).unwrap_or(true)
}

/// [`legacy_is_current`], with this account's security identifier (`own_sid`, from
/// the process token) to compare with a task whose account the Task Scheduler
/// reports as one (`S-1-5-21-…`). Otherwise every account would take another
/// account's legacy task for its own, and delete it.
pub fn legacy_is_account(principal: Option<&str>, own_sid: Option<&str>) -> bool {
    match (principal.map(str::trim), own_sid.map(str::trim)) {
        (Some(id), Some(sid)) if id.to_ascii_uppercase().starts_with("S-1-") && !sid.is_empty() => {
            id.eq_ignore_ascii_case(sid)
        }
        _ => legacy_is_current(principal),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_per_account_and_valid() {
        assert_eq!(name_for("Jo"), "Candela (Jo)");
        assert_eq!(name_for("  Jo Co "), "Candela (Jo Co)");
        assert_eq!(name_for(r#"a\b/c:d*e?f"g<h>i|j"#), "Candela (a_b_c_d_e_f_g_h_i_j)");
        assert_eq!(name_for("tab\there"), "Candela (tab_here)");
        assert_eq!(name_for(""), LEGACY_NAME);
        assert_eq!(name_for("   "), LEGACY_NAME);
        assert_ne!(name_for("Jo"), name_for("Sam"), "two accounts, two tasks");
    }

    #[test]
    fn accounts_are_matched_by_name_and_domain() {
        assert_eq!(is_account(r"PC\Jo", "PC", "Jo"), Some(true));
        assert_eq!(is_account(r"pc\jo", "PC", "Jo"), Some(true), "case is ignored");
        assert_eq!(is_account("Jo", "PC", "Jo"), Some(true), "no domain: any");
        assert_eq!(is_account("jo@corp.example", "corp.example", "Jo"), Some(true));
        assert_eq!(is_account(r".\Jo", "PC", "Jo"), Some(true), "the local machine");
        assert_eq!(is_account(r"PC\Sam", "PC", "Jo"), Some(false));
        assert_eq!(is_account(r"OTHER\Jo", "PC", "Jo"), Some(false));
        assert_eq!(is_account("S-1-5-21-1-2-3-1001", "PC", "Jo"), None);
        assert_eq!(is_account("  ", "PC", "Jo"), None);
    }

    #[test]
    fn an_unreadable_legacy_task_counts_as_ours() {
        assert!(legacy_is_current(None));
        assert!(legacy_is_current(Some("S-1-5-21-1-2-3-1001")));
    }

    #[test]
    fn security_identifiers_are_compared_with_our_own() {
        const JO: &str = "S-1-5-21-1-2-3-1001";
        const SAM: &str = "S-1-5-21-1-2-3-1002";
        assert!(legacy_is_account(Some(JO), Some(JO)));
        assert!(legacy_is_account(Some(" s-1-5-21-1-2-3-1001 "), Some(JO)), "case and spaces don't matter");
        assert!(!legacy_is_account(Some(SAM), Some(JO)), "another account's task stays");
        // Without our own identifier, or for an unreadable task, as before.
        assert!(legacy_is_account(Some(SAM), None));
        assert!(legacy_is_account(None, Some(JO)));
        // A name goes by the account's name: one that surely isn't this account.
        assert!(!legacy_is_account(Some(r"NO-SUCH-PC-7F3A\no-such-user-7f3a"), Some(JO)));
    }
}
