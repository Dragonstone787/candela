//! Who made a mix ring's section that was there already (section 13.3 of
//! docs/protocols/windows-audio-mixes.md). A section is found by its name, and
//! a name can be taken first by any program that may make objects in the same
//! namespace; whoever maps it then shares memory with that program: it could
//! put sound into the microphone, or listen to the mix. So a section that
//! exists is only used when Windows says its maker is one Candela expects:
//!
//! - its **owner** (the account that made it) is one of those named, when the
//!   side that looks knows who that must be;
//! - its **integrity label** isn't below medium: a low-integrity program (a
//!   browser's sandbox) runs as the same user, so the owner alone doesn't tell
//!   it from the service. A section without a label counts as medium, as
//!   Windows treats it.
//!
//! The decision is plain Rust, tested everywhere; reading the two from Windows
//! is in [`windows`].

/// The integrity level "medium", as the last part of a label's SID.
pub const MEDIUM: u32 = 0x2000;
/// Windows' own accounts the audio engine may run as.
pub const SYSTEM: &str = "S-1-5-18";
pub const LOCAL_SERVICE: &str = "S-1-5-19";

/// What Windows says about a section's maker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Maker {
    /// The owner's SID as text.
    pub owner: String,
    /// The integrity level of its label, `None` without one.
    pub label: Option<u32>,
}

impl Maker {
    /// Whether the section may be used: its owner is one of `owners` (any owner
    /// when that is `None`: the side that looks can't know the user), and its
    /// label isn't below medium. The refusal in words, for the status.
    pub fn check(&self, owners: Option<&[&str]>) -> Result<(), String> {
        if let Some(level) = self.label.filter(|&l| l < MEDIUM) {
            return Err(format!("a program with low rights made the ring's section first (integrity 0x{level:x}, owner {}), so Candela doesn't use it", self.owner));
        }
        match owners {
            Some(owners) if !owners.iter().any(|o| o.eq_ignore_ascii_case(&self.owner)) => {
                Err(format!("another account made the ring's section first (owner {}), so Candela doesn't use it", self.owner))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(windows)]
pub mod windows {
    //! Reading a section's owner and label, and this process's own SIDs.

    use super::Maker;
    use ::windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, HLOCAL, LocalFree};
    use ::windows::Win32::Security::Authorization::{ConvertSidToStringSidW, GetSecurityInfo, SE_KERNEL_OBJECT};
    use ::windows::Win32::Security::{
        ACL, GetAce, GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, LABEL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
        PSECURITY_DESCRIPTOR, PSID, SYSTEM_MANDATORY_LABEL_ACE, TOKEN_INFORMATION_CLASS, TOKEN_OWNER, TOKEN_QUERY, TOKEN_USER, TokenOwner,
        TokenUser,
    };
    use ::windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use ::windows::core::PWSTR;

    /// The right to read an object's owner and label, which a handle must have
    /// for [`maker`] (`READ_CONTROL`).
    pub const READ_CONTROL: u32 = 0x0002_0000;
    /// The type of a label's entry in the system list
    /// (`SYSTEM_MANDATORY_LABEL_ACE_TYPE`).
    const LABEL_ACE: u8 = 0x11;

    fn sid_text(sid: PSID) -> Option<String> {
        if sid.0.is_null() {
            return None;
        }
        let mut text = PWSTR::null();
        // SAFETY: a valid SID; the text Windows allocates is freed here.
        unsafe {
            ConvertSidToStringSidW(sid, &mut text).ok()?;
            let s = text.to_string().ok();
            let _ = LocalFree(Some(HLOCAL(text.0.cast())));
            s
        }
    }

    /// The owner and integrity label of the kernel object behind `handle`,
    /// which must carry [`READ_CONTROL`]; the problem in words otherwise.
    pub fn maker(handle: HANDLE) -> Result<Maker, String> {
        let mut owner = PSID::default();
        let mut sacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: an open handle of the caller's; out pointers of ours. The
        // owner and the list point into the descriptor, freed below.
        let got = unsafe {
            GetSecurityInfo(
                handle,
                SE_KERNEL_OBJECT,
                OWNER_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION,
                Some(&mut owner),
                None,
                None,
                Some(&mut sacl),
                Some(&mut descriptor),
            )
        };
        if got != ERROR_SUCCESS {
            return Err(format!("who made the ring's section can't be read (error {})", got.0));
        }
        let mut label = None;
        // SAFETY: the list Windows returned (null without a label), read
        // through its own calls; a label's entry holds a SID at `SidStart`.
        unsafe {
            if !sacl.is_null() {
                for i in 0..u32::from((*sacl).AceCount) {
                    let mut ace = std::ptr::null_mut();
                    if GetAce(sacl, i, &mut ace).is_err() || ace.is_null() {
                        continue;
                    }
                    let entry = ace.cast::<SYSTEM_MANDATORY_LABEL_ACE>();
                    if (*entry).Header.AceType != LABEL_ACE {
                        continue;
                    }
                    let sid = PSID(std::ptr::addr_of_mut!((*entry).SidStart).cast());
                    let count = *GetSidSubAuthorityCount(sid);
                    if count > 0 {
                        label = Some(*GetSidSubAuthority(sid, u32::from(count) - 1));
                    }
                }
            }
        }
        let owner = sid_text(owner);
        // SAFETY: allocated by Get Security Info with LocalAlloc; freed once.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        }
        Ok(Maker { owner: owner.ok_or("the ring's section has no owner Candela can read")?, label })
    }

    /// One SID of this process's token, as text.
    fn token_sid(token: HANDLE, class: TOKEN_INFORMATION_CLASS) -> Option<String> {
        let mut len = 0u32;
        // SAFETY: a size query, then a buffer of that size (u64s, aligned for
        // the structures), read only when the second call filled it. TOKEN_USER
        // and TOKEN_OWNER both start with the SID's pointer.
        unsafe {
            let _ = GetTokenInformation(token, class, None, 0, &mut len);
            if len == 0 || len > 64 * 1024 {
                return None;
            }
            let mut buf = vec![0u64; (len as usize).div_ceil(8)];
            GetTokenInformation(token, class, Some(buf.as_mut_ptr().cast()), len, &mut len).ok()?;
            let sid = if class == TokenOwner { (*buf.as_ptr().cast::<TOKEN_OWNER>()).Owner } else { (*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid };
            sid_text(sid)
        }
    }

    /// The accounts a section this process makes is owned by: its user, and its
    /// token's owner when that is another (the Administrators group, for an
    /// elevated program).
    pub fn own_sids() -> Vec<String> {
        let mut token = HANDLE::default();
        // SAFETY: our own process's token, for querying, closed below.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
            return Vec::new();
        }
        let mut sids: Vec<String> = [TokenUser, TokenOwner].into_iter().filter_map(|class| token_sid(token, class)).collect();
        sids.dedup();
        // SAFETY: opened above, closed once.
        unsafe {
            let _ = CloseHandle(token);
        }
        sids
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER: &str = "S-1-5-21-1-2-3-1001";

    #[test]
    fn only_a_section_of_an_expected_maker_is_used() {
        let ours = Maker { owner: USER.to_string(), label: Some(MEDIUM) };
        assert_eq!(ours.check(Some(&[USER])), Ok(()));
        assert_eq!(ours.check(None), Ok(()));
        // No label: medium, as Windows treats it. Higher: fine.
        assert_eq!(Maker { label: None, ..ours.clone() }.check(Some(&[USER])), Ok(()));
        assert_eq!(Maker { label: Some(0x3000), ..ours.clone() }.check(Some(&[USER])), Ok(()));
        // The same user's sandboxed program: refused, whoever may own it.
        let low = Maker { label: Some(0x1000), ..ours.clone() };
        assert!(low.check(Some(&[USER])).unwrap_err().contains("low rights"));
        assert!(low.check(None).unwrap_err().contains("low rights"));
        assert!(Maker { label: Some(0), ..ours.clone() }.check(None).is_err());
        // Another account.
        let other = Maker { owner: "S-1-5-21-1-2-3-1002".to_string(), label: Some(MEDIUM) };
        assert!(other.check(Some(&[USER])).unwrap_err().contains("owner S-1-5-21-1-2-3-1002"));
        assert_eq!(other.check(Some(&[USER, "s-1-5-21-1-2-3-1002"])), Ok(()));
        // The audio engine's accounts, for the ring the plugin makes.
        let engine = Maker { owner: LOCAL_SERVICE.to_string(), label: Some(0x4000) };
        assert_eq!(engine.check(Some(&[SYSTEM, LOCAL_SERVICE])), Ok(()));
        assert!(ours.check(Some(&[SYSTEM, LOCAL_SERVICE])).is_err());
        assert!(ours.check(Some(&[])).is_err());
    }
}
