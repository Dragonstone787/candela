//! The registry: reading values, writing the Run entries Setup re-points, and
//! writing and deleting Candela's "Installed apps" entry: under `HKEY_CURRENT_USER`
//! for an installation for this user, under `HKEY_LOCAL_MACHINE` (which only
//! administrators can change) for all users.

use crate::elevation::why;
use crate::entry::{self, Record, Value};
use crate::folder;
use crate::scope::Scope;
use crate::words::{Said, problems, say};
use std::path::Path;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_WOW64_64KEY, REG_DWORD,
    REG_MULTI_SZ, REG_ROUTINE_FLAGS, REG_SZ, RRF_RT_REG_MULTI_SZ, RRF_RT_REG_SZ, RegCloseKey,
    RegDeleteKeyValueW, RegDeleteKeyW, RegDeleteTreeW, RegGetValueW, RegOpenKeyExW,
    RegQueryInfoKeyW, RegSetKeyValueW,
};
use windows::core::HSTRING;

/// The `Run` key: what starts at login.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Task Manager's and Settings' "Startup apps" switches, a value per Run entry.
pub const APPROVED_RUN_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// The registry root of `scope`, and its short name for messages.
fn root(scope: Scope) -> (HKEY, &'static str) {
    match scope {
        Scope::User => (HKEY_CURRENT_USER, "HKCU"),
        Scope::AllUsers => (HKEY_LOCAL_MACHINE, "HKLM"),
    }
}

fn get(scope: Scope, subkey: &str, value: &str, flags: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    let (hkey, _) = root(scope);
    let subkey = HSTRING::from(subkey);
    let value = HSTRING::from(value);
    let mut size = 0u32;
    // SAFETY: a size query, then a read into a buffer of that size.
    unsafe {
        if RegGetValueW(hkey, &subkey, &value, flags, None, None, Some(&mut size)) != ERROR_SUCCESS
        {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        let status = RegGetValueW(
            hkey,
            &subkey,
            &value,
            flags,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut size),
        );
        if status != ERROR_SUCCESS {
            return None;
        }
        data.truncate(size as usize);
        Some(data)
    }
}

fn utf16(data: &[u8]) -> Vec<u16> {
    data.chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect()
}

/// A `REG_SZ` value.
pub fn string(scope: Scope, subkey: &str, value: &str) -> Option<String> {
    let units = utf16(&get(scope, subkey, value, RRF_RT_REG_SZ)?);
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    Some(String::from_utf16_lossy(&units[..end]))
}

/// A `REG_MULTI_SZ` value.
fn strings(scope: Scope, subkey: &str, value: &str) -> Option<Vec<String>> {
    let units = utf16(&get(scope, subkey, value, RRF_RT_REG_MULTI_SZ)?);
    Some(
        units
            .split(|&u| u == 0)
            .filter(|s| !s.is_empty())
            .map(String::from_utf16_lossy)
            .collect(),
    )
}

fn set(scope: Scope, subkey: &str, name: &str, value: &Value) -> Result<(), Said> {
    let (hkey, root_name) = root(scope);
    let (kind, data): (u32, Vec<u8>) = match value {
        Value::Text(s) => {
            let mut units: Vec<u16> = s.encode_utf16().collect();
            units.push(0);
            (
                REG_SZ.0,
                units.iter().flat_map(|u| u.to_le_bytes()).collect(),
            )
        }
        Value::Number(n) => (REG_DWORD.0, n.to_le_bytes().to_vec()),
        Value::List(items) => {
            let mut units: Vec<u16> = Vec::new();
            for item in items {
                units.extend(item.encode_utf16());
                units.push(0);
            }
            units.push(0);
            (
                REG_MULTI_SZ.0,
                units.iter().flat_map(|u| u.to_le_bytes()).collect(),
            )
        }
    };
    // SAFETY: `data` holds `data.len()` bytes; the key is created if needed.
    let status = unsafe {
        RegSetKeyValueW(
            hkey,
            &HSTRING::from(subkey),
            &HSTRING::from(name),
            kind,
            Some(data.as_ptr().cast()),
            data.len() as u32,
        )
    };
    check(status).map_err(|e| {
        let place = format!("{root_name}\\{subkey}\\{name}");
        say(&problems::NOT_WRITTEN).with("file", place).with("why", e)
    })
}

/// Writes a `REG_SZ` value (a Run entry's command).
pub fn set_string(scope: Scope, subkey: &str, name: &str, value: &str) -> Result<(), Said> {
    set(scope, subkey, name, &Value::Text(value.to_string()))
}

/// Deletes a value (a missing one, or a missing key, is fine).
pub fn delete_value(scope: Scope, subkey: &str, name: &str) -> Result<(), Said> {
    let (hkey, root_name) = root(scope);
    // SAFETY: a plain registry call with valid strings.
    let status = unsafe { RegDeleteKeyValueW(hkey, &HSTRING::from(subkey), &HSTRING::from(name)) };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    check(status).map_err(|e| not_deleted(format!("{root_name}\\{subkey}\\{name}"), e))
}

/// Whether key `subkey` of `scope` is there (in the 64-bit view), also when this
/// account may not read it.
pub fn key_exists(scope: Scope, subkey: &str) -> bool {
    let (hkey, _) = root(scope);
    let mut key = HKEY::default();
    // SAFETY: a plain registry call with a valid string; the key is closed again.
    let status = unsafe {
        RegOpenKeyExW(
            hkey,
            &HSTRING::from(subkey),
            None,
            KEY_QUERY_VALUE | KEY_WOW64_64KEY,
            &mut key,
        )
    };
    if status == ERROR_SUCCESS {
        // SAFETY: the key just opened.
        unsafe {
            let _ = RegCloseKey(key);
        }
    }
    status == ERROR_SUCCESS || status == ERROR_ACCESS_DENIED
}

/// Deletes a key that holds values only (a missing one is fine).
pub fn delete_key(scope: Scope, subkey: &str) -> Result<(), String> {
    let (hkey, root_name) = root(scope);
    // SAFETY: a plain registry call with a valid string.
    let status = unsafe { RegDeleteKeyW(hkey, &HSTRING::from(subkey)) };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    check(status).map_err(|e| format!("cannot delete {root_name}\\{subkey}: {e}"))
}

/// Deletes a key that holds nothing; one with a value or a key in it stays (a missing
/// one is fine). Returns whether it was deleted.
pub fn delete_empty_key(scope: Scope, subkey: &str) -> Result<bool, String> {
    let (hkey, _) = root(scope);
    let mut key = HKEY::default();
    let (mut keys, mut values) = (0u32, 0u32);
    // SAFETY: plain registry calls with valid strings; the two counts outlive the call,
    // and the key is closed again.
    let status = unsafe {
        let opened =
            RegOpenKeyExW(hkey, &HSTRING::from(subkey), None, KEY_QUERY_VALUE | KEY_WOW64_64KEY, &mut key);
        if opened == ERROR_SUCCESS {
            let counted = RegQueryInfoKeyW(
                key,
                None,
                None,
                None,
                Some(&mut keys),
                None,
                None,
                Some(&mut values),
                None,
                None,
                None,
                None,
            );
            let _ = RegCloseKey(key);
            counted
        } else {
            opened
        }
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(false);
    }
    check(status).map_err(|e| format!("cannot read {subkey}: {e}"))?;
    if keys + values > 0 {
        return Ok(false);
    }
    delete_key(scope, subkey).map(|()| true)
}

/// A place in the registry that stays, and why.
fn not_deleted(place: String, why: String) -> Said {
    say(&problems::NOT_DELETED).with("file", place).with("why", why)
}

fn check(status: WIN32_ERROR) -> Result<(), String> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(why(&windows::core::Error::from_hresult(status.to_hresult())))
    }
}

/// The program folder of the "Installed apps" entry of `scope`, if there is one.
pub fn entry_location(scope: Scope) -> Option<String> {
    string(scope, entry::KEY, "InstallLocation").filter(|l| !l.trim().is_empty())
}

/// Whether the "Installed apps" entry of `scope` is the one of the installation in
/// `dir`.
pub fn entry_is_for(scope: Scope, dir: &Path) -> bool {
    entry_location(scope).is_some_and(|l| folder::same(&l, &dir.to_string_lossy()))
}

/// What Setup noted for the uninstaller of the installation in `dir`.
pub fn record(scope: Scope, dir: &Path) -> Option<Record> {
    if !entry_is_for(scope, dir) {
        return None;
    }
    Some(Record {
        files: strings(scope, entry::KEY, entry::FILES).unwrap_or_default(),
    })
}

/// Writes the "Installed apps" entry (for all users only with administrator rights).
pub fn write_entry(scope: Scope, values: &[(&'static str, Value)]) -> Result<(), Said> {
    values
        .iter()
        .try_for_each(|(name, value)| set(scope, entry::KEY, name, value))
}

/// Deletes the "Installed apps" entry (a missing one is fine).
pub fn delete_entry(scope: Scope) -> Result<(), Said> {
    let (hkey, root_name) = root(scope);
    let key = HSTRING::from(entry::KEY);
    // SAFETY: plain registry calls with valid strings.
    let status = unsafe {
        let _ = RegDeleteTreeW(hkey, &key);
        RegDeleteKeyW(hkey, &key)
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    check(status).map_err(|e| not_deleted(format!("{root_name}\\{}", entry::KEY), e))
}
