//! Where games find the library behind Logitech's LED SDK: the default value of a key
//! under `HKLM\SOFTWARE\Classes`, one for 64-bit and one for 32-bit programs, holds
//! its path (docs/protocols/game-sdk-logitech-led.md, section 3.3).
//!
//! Logitech's own software writes the same values, so Candela remembers what was
//! there before it points them at its copies: exactly as it was, in a key of its own
//! ([`MEMORY`]), and which keys it had to make. Taking Candela's library away puts
//! that back, or deletes what Candela made and nothing else. A value another program
//! has changed since is left alone.
//!
//! The uninstaller (`app/candela-setup`) includes this file too, so it undoes what
//! the service did. It has no administrator rights for a copy of one account, and
//! then hands the [`Op`]s to Windows' own `reg.exe` ([`Op::reg_exe`]). std only,
//! apart from Windows' registry itself (`win`).

/// Whose entry: that of 64-bit or of 32-bit games.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    X64,
    X86,
}

/// The name of Candela's copies in the system folders, which tells its entries from
/// other programs'.
pub const LIBRARY: &str = "CandelaLogitechLed.dll";

/// Candela's memory: a key per view below it, whose default value is the one that was
/// there before (none: there was none), and here a number per view, the keys Candela
/// made ([`View::made`]).
pub const MEMORY: &str = r"SOFTWARE\Candela\GameLighting";
const CANDELA: &str = r"SOFTWARE\Candela";

impl View {
    pub const ALL: [View; 2] = [View::X64, View::X86];

    /// The key whose default value games read, below `HKLM`.
    pub fn entry(self) -> &'static str {
        match self {
            View::X64 => r"SOFTWARE\Classes\CLSID\{a6519e67-7632-4375-afdf-caa889744403}\ServerBinary",
            View::X86 => r"SOFTWARE\Classes\WOW6432Node\CLSID\{a6519e67-7632-4375-afdf-caa889744403}\ServerBinary",
        }
    }

    /// The key above it.
    fn class(self) -> &'static str {
        self.entry().trim_end_matches(r"\ServerBinary")
    }

    /// Where the value from before is kept.
    fn before(self) -> &'static str {
        match self {
            View::X64 => r"SOFTWARE\Candela\GameLighting\Logitech64",
            View::X86 => r"SOFTWARE\Candela\GameLighting\Logitech32",
        }
    }

    /// The value of [`MEMORY`] that counts the keys Candela made: 1 for the entry, 2
    /// with the key above it.
    fn made(self) -> &'static str {
        match self {
            View::X64 => "Logitech64Keys",
            View::X86 => "Logitech32Keys",
        }
    }
}

/// A registry value, as it is stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    pub kind: u32,
    pub data: Vec<u8>,
}

const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
const REG_DWORD: u32 = 4;

impl Value {
    fn text(s: &str) -> Self {
        let data = s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        Value { kind: REG_SZ, data }
    }

    fn number(n: u32) -> Self {
        Value { kind: REG_DWORD, data: n.to_le_bytes().to_vec() }
    }

    fn as_text(&self) -> Option<String> {
        let units: Vec<u16> = self.data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
        matches!(self.kind, REG_SZ | REG_EXPAND_SZ).then(|| String::from_utf16_lossy(&units[..end]))
    }

    fn as_number(&self) -> Option<u32> {
        (self.kind == REG_DWORD).then(|| self.data.as_slice().try_into().ok().map(u32::from_le_bytes))?
    }

    /// Whether it is a path to Candela's library.
    fn is_ours(&self) -> bool {
        self.as_text().is_some_and(|t| {
            t.trim().trim_matches('"').rsplit(['\\', '/']).next().is_some_and(|name| name.eq_ignore_ascii_case(LIBRARY))
        })
    }
}

/// `HKLM` in the 64-bit view. The name `""` is a key's default value.
pub trait Registry {
    /// A value; `None` when it or its key isn't there.
    fn read(&self, key: &str, name: &str) -> Result<Option<Value>, String>;
    /// How many keys and values a key holds; `None` when it isn't there.
    fn contents(&self, key: &str) -> Result<Option<(u32, u32)>, String>;
    /// Writes a value, making the key and those above it.
    fn write(&mut self, key: &str, name: &str, value: &Value) -> Result<(), String>;
    /// Deletes a value (a missing one is fine).
    fn delete_value(&mut self, key: &str, name: &str) -> Result<(), String>;
    /// Deletes a key without keys below it (a missing one is fine).
    fn delete_key(&mut self, key: &str) -> Result<(), String>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// Nothing is registered.
    Missing,
    /// Candela's library, by its path.
    Ours(String),
    /// Another program's (Logitech's), by its path if it is one.
    Foreign(Option<String>),
    Unreadable,
}

/// What games find.
pub fn entry(reg: &impl Registry, view: View) -> Entry {
    match reg.read(view.entry(), "") {
        Err(_) => Entry::Unreadable,
        Ok(None) => Entry::Missing,
        Ok(Some(v)) => match v.as_text() {
            Some(path) if v.is_ours() => Entry::Ours(path),
            path => Entry::Foreign(path),
        },
    }
}

/// The path Candela remembers from before it registered its own library: that of
/// Logitech's software, if it was installed.
pub fn before(reg: &impl Registry, view: View) -> Option<String> {
    reg.read(view.before(), "").ok()??.as_text()
}

/// Points games at Candela's copy `path`. What was there is remembered first, so an
/// interruption can't lose it.
pub fn register(reg: &mut impl Registry, view: View, path: &str) -> Result<(), String> {
    let now = reg.read(view.entry(), "")?;
    if !now.as_ref().is_some_and(Value::is_ours) {
        let made = match now {
            Some(_) => 0,
            None if reg.contents(view.class())?.is_none() => 2,
            None if reg.contents(view.entry())?.is_none() => 1,
            // The keys are there without a value: perhaps Candela's from before.
            None => reg.read(MEMORY, view.made())?.and_then(|v| v.as_number()).unwrap_or(0),
        };
        match &now {
            Some(v) => reg.write(view.before(), "", v)?,
            None => reg.delete_value(view.before(), "")?,
        }
        reg.write(MEMORY, view.made(), &Value::number(made))?;
    }
    let ours = Value::text(path);
    if now.as_ref() == Some(&ours) {
        return Ok(());
    }
    reg.write(view.entry(), "", &ours)
}

/// A step of taking Candela's entries away. Keys are below `HKLM`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    /// Copies the default value of one key to another, as it is.
    Restore { from: &'static str, to: &'static str },
    DeleteValue { key: &'static str, name: &'static str },
    /// Only for keys that hold nothing by then.
    DeleteKey { key: &'static str },
}

impl Op {
    /// The arguments with which Windows' own `reg.exe` does it.
    pub fn reg_exe(&self) -> String {
        match self {
            // Candela's key holds nothing but that value.
            Op::Restore { from, to } => format!(r#"copy "HKLM\{from}" "HKLM\{to}" /f /reg:64"#),
            Op::DeleteValue { key, name: "" } => format!(r#"delete "HKLM\{key}" /ve /f /reg:64"#),
            Op::DeleteValue { key, name } => format!(r#"delete "HKLM\{key}" /v {name} /f /reg:64"#),
            Op::DeleteKey { key } => format!(r#"delete "HKLM\{key}" /f /reg:64"#),
        }
    }

    pub fn apply(&self, reg: &mut impl Registry) -> Result<(), String> {
        match self {
            Op::Restore { from, to } => match reg.read(from, "")? {
                Some(v) => reg.write(to, "", &v),
                None => Err(format!(r"HKLM\{from} has no value")),
            },
            Op::DeleteValue { key, name } => reg.delete_value(key, name),
            Op::DeleteKey { key } => reg.delete_key(key),
        }
    }
}

/// The steps that take Candela's entries away and put back what was there; none when
/// there is nothing of Candela's. They must run in this order, up to the first that
/// fails: what Candela remembers goes last.
pub fn removal(reg: &impl Registry) -> Result<Vec<Op>, String> {
    let mut ops = Vec::new();
    // What Candela's memory holds once the steps so far are done.
    let mut memory = reg.contents(MEMORY)?;
    for view in View::ALL {
        let (key, class) = (view.entry(), view.class());
        let before = reg.contents(view.before())?;
        let made = reg.read(MEMORY, view.made())?;
        if reg.read(key, "")?.is_some_and(|v| v.is_ours()) {
            let made = made.as_ref().and_then(Value::as_number).unwrap_or(0);
            if reg.read(view.before(), "")?.is_some() {
                ops.push(Op::Restore { from: view.before(), to: key });
            } else if made >= 1 && reg.contents(key)? == Some((0, 1)) {
                ops.push(Op::DeleteKey { key });
                if made >= 2 && reg.contents(class)? == Some((1, 0)) {
                    ops.push(Op::DeleteKey { key: class });
                }
            } else {
                ops.push(Op::DeleteValue { key, name: "" });
            }
        }
        if before.is_some() {
            ops.push(Op::DeleteKey { key: view.before() });
            memory = memory.map(|(keys, values)| (keys.saturating_sub(1), values));
        }
        if made.is_some() {
            ops.push(Op::DeleteValue { key: MEMORY, name: view.made() });
            memory = memory.map(|(keys, values)| (keys, values.saturating_sub(1)));
        }
    }
    if memory == Some((0, 0)) {
        ops.push(Op::DeleteKey { key: MEMORY });
        if reg.contents(CANDELA)? == Some((1, 0)) {
            ops.push(Op::DeleteKey { key: CANDELA });
        }
    }
    Ok(ops)
}

/// Windows' registry, through the including program's `windows` crate.
#[cfg(windows)]
pub mod win {
    use super::{Registry, Value};
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_SET_VALUE, KEY_WOW64_64KEY, REG_OPTION_NON_VOLATILE,
        REG_SAM_FLAGS, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteKeyExW, RegDeleteValueW, RegOpenKeyExW,
        RegQueryInfoKeyW, RegQueryValueExW, RegSetValueExW,
    };
    use windows::core::{HSTRING, PCWSTR};

    /// The largest value read: more than any path.
    const MAX_VALUE: u32 = 1 << 20;

    pub struct LocalMachine;

    struct Key(HKEY);

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: a key this process opened.
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    fn check(key: &str, e: WIN32_ERROR) -> Result<(), String> {
        if e == ERROR_SUCCESS {
            return Ok(());
        }
        Err(format!(r"HKLM\{key}: {}", windows::core::Error::from_hresult(e.to_hresult()).message()))
    }

    /// `None` when it isn't there.
    fn open(path: &str, access: REG_SAM_FLAGS) -> Result<Option<Key>, String> {
        let mut key = HKEY::default();
        // SAFETY: the out pointer is valid; the key is closed by `Key`.
        let e = unsafe {
            RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(path), None, access | KEY_WOW64_64KEY, &mut key)
        };
        if e == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        check(path, e).map(|()| Some(Key(key)))
    }

    impl Registry for LocalMachine {
        fn read(&self, path: &str, name: &str) -> Result<Option<Value>, String> {
            let Some(key) = open(path, KEY_QUERY_VALUE)? else {
                return Ok(None);
            };
            let name = HSTRING::from(name);
            let (mut kind, mut size) = (REG_VALUE_TYPE::default(), 0u32);
            // SAFETY: the type and size pointers are valid; no data is read.
            let e = unsafe { RegQueryValueExW(key.0, &name, None, Some(&mut kind), None, Some(&mut size)) };
            if e == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            check(path, e)?;
            if size > MAX_VALUE {
                return Err(format!(r"HKLM\{path}: the value is too big"));
            }
            let mut data = vec![0u8; size as usize];
            // SAFETY: `data` holds `size` bytes; a value that grew since is an error.
            let e = unsafe {
                RegQueryValueExW(key.0, &name, None, Some(&mut kind), Some(data.as_mut_ptr()), Some(&mut size))
            };
            check(path, e)?;
            data.truncate(size as usize);
            Ok(Some(Value { kind: kind.0, data }))
        }

        fn contents(&self, path: &str) -> Result<Option<(u32, u32)>, String> {
            let Some(key) = open(path, KEY_QUERY_VALUE)? else {
                return Ok(None);
            };
            let (mut keys, mut values) = (0u32, 0u32);
            // SAFETY: the out pointers are valid.
            let e = unsafe {
                RegQueryInfoKeyW(
                    key.0,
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
                )
            };
            check(path, e).map(|()| Some((keys, values)))
        }

        fn write(&mut self, path: &str, name: &str, value: &Value) -> Result<(), String> {
            let mut key = HKEY::default();
            // SAFETY: the out pointer is valid; the key is closed by `Key`.
            let e = unsafe {
                RegCreateKeyExW(
                    HKEY_LOCAL_MACHINE,
                    &HSTRING::from(path),
                    None,
                    PCWSTR::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_QUERY_VALUE | KEY_SET_VALUE | KEY_WOW64_64KEY,
                    None,
                    &mut key,
                    None,
                )
            };
            check(path, e)?;
            let key = Key(key);
            // SAFETY: the data outlives the call.
            let e = unsafe {
                RegSetValueExW(key.0, &HSTRING::from(name), None, REG_VALUE_TYPE(value.kind), Some(&value.data))
            };
            check(path, e)
        }

        fn delete_value(&mut self, path: &str, name: &str) -> Result<(), String> {
            let Some(key) = open(path, KEY_SET_VALUE)? else {
                return Ok(());
            };
            // SAFETY: a valid key.
            match unsafe { RegDeleteValueW(key.0, &HSTRING::from(name)) } {
                ERROR_FILE_NOT_FOUND => Ok(()),
                e => check(path, e),
            }
        }

        fn delete_key(&mut self, path: &str) -> Result<(), String> {
            // SAFETY: a predefined key and a path. Fails while keys are below it.
            match unsafe { RegDeleteKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(path), KEY_WOW64_64KEY.0, None) } {
                ERROR_FILE_NOT_FOUND => Ok(()),
                e => check(path, e),
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// A registry in memory: every key with its values.
    #[derive(Clone, Default, Debug, PartialEq)]
    pub(crate) struct Fake {
        keys: BTreeMap<String, BTreeMap<String, Value>>,
        /// Reading or writing this key fails.
        denied: Option<&'static str>,
    }

    impl Fake {
        fn with(keys: &[&str]) -> Self {
            let mut f = Fake::default();
            keys.iter().for_each(|k| f.make(k));
            f
        }

        fn make(&mut self, key: &str) {
            let ends = key.match_indices('\\').map(|(i, _)| i).chain([key.len()]);
            for end in ends {
                self.keys.entry(key[..end].to_string()).or_default();
            }
        }

        fn check(&self, key: &str) -> Result<(), String> {
            if self.denied == Some(key) { Err("denied".into()) } else { Ok(()) }
        }

        fn below(&self, key: &str) -> usize {
            let start = format!(r"{key}\");
            self.keys.keys().filter(|k| k.strip_prefix(&start).is_some_and(|rest| !rest.contains('\\'))).count()
        }

        pub(crate) fn set_text(&mut self, key: &str, text: &str) {
            self.write(key, "", &Value::text(text)).unwrap();
        }

        fn uninstall(&mut self) {
            for op in removal(self).unwrap() {
                op.apply(self).unwrap();
            }
        }
    }

    impl Registry for Fake {
        fn read(&self, key: &str, name: &str) -> Result<Option<Value>, String> {
            self.check(key)?;
            Ok(self.keys.get(key).and_then(|k| k.get(name)).cloned())
        }
        fn contents(&self, key: &str) -> Result<Option<(u32, u32)>, String> {
            self.check(key)?;
            Ok(self.keys.get(key).map(|k| (self.below(key) as u32, k.len() as u32)))
        }
        fn write(&mut self, key: &str, name: &str, value: &Value) -> Result<(), String> {
            self.check(key)?;
            self.make(key);
            self.keys.get_mut(key).unwrap().insert(name.into(), value.clone());
            Ok(())
        }
        fn delete_value(&mut self, key: &str, name: &str) -> Result<(), String> {
            self.check(key)?;
            if let Some(k) = self.keys.get_mut(key) {
                k.remove(name);
            }
            Ok(())
        }
        fn delete_key(&mut self, key: &str) -> Result<(), String> {
            self.check(key)?;
            assert_eq!(self.below(key), 0, "{key} holds keys");
            self.keys.remove(key);
            Ok(())
        }
    }

    const OURS: &str = r"C:\Windows\System32\CandelaLogitechLed.dll";
    pub(crate) const GHUB: &str = r"C:\Program Files\LGHUB\sdks\sdk_legacy_led_x64.dll";

    /// A PC without Logitech's software.
    pub(crate) fn plain() -> Fake {
        Fake::with(&[r"SOFTWARE\Classes\CLSID", r"SOFTWARE\Classes\WOW6432Node\CLSID"])
    }

    #[test]
    fn without_logitechs_software_everything_candela_made_goes_again() {
        let mut reg = plain();
        for view in View::ALL {
            assert_eq!(entry(&reg, view), Entry::Missing);
            register(&mut reg, view, OURS).unwrap();
            assert_eq!(entry(&reg, view), Entry::Ours(OURS.into()));
            assert_eq!(before(&reg, view), None);
        }
        // Again, as after an update: nothing is forgotten.
        let once = reg.clone();
        register(&mut reg, View::X64, OURS).unwrap();
        assert_eq!(reg, once);
        reg.uninstall();
        assert_eq!(reg, plain());
        assert_eq!(removal(&reg), Ok(vec![]));
    }

    #[test]
    fn logitechs_own_entry_comes_back_exactly() {
        let mut reg = plain();
        // As an expandable text, and with another value next to it.
        let theirs = Value { kind: REG_EXPAND_SZ, ..Value::text(GHUB) };
        reg.write(View::X64.entry(), "", &theirs).unwrap();
        reg.write(View::X64.entry(), "Other", &Value::number(7)).unwrap();
        let start = reg.clone();
        assert_eq!(entry(&reg, View::X64), Entry::Foreign(Some(GHUB.into())));
        for view in View::ALL {
            register(&mut reg, view, OURS).unwrap();
        }
        assert_eq!((before(&reg, View::X64), before(&reg, View::X86)), (Some(GHUB.into()), None));
        reg.uninstall();
        assert_eq!(reg, start);
    }

    #[test]
    fn an_entry_another_program_took_back_is_left_alone() {
        let mut reg = plain();
        register(&mut reg, View::X64, OURS).unwrap();
        reg.write(View::X64.entry(), "", &Value::text(GHUB)).unwrap();
        let mut removed = reg.clone();
        removed.uninstall();
        assert_eq!(entry(&removed, View::X64), Entry::Foreign(Some(GHUB.into())));
        assert_eq!(removed.contents(CANDELA), Ok(None));
        // Registered again, the new one is remembered instead.
        register(&mut reg, View::X64, OURS).unwrap();
        assert_eq!(before(&reg, View::X64), Some(GHUB.into()));
        reg.uninstall();
        assert_eq!(entry(&reg, View::X64), Entry::Foreign(Some(GHUB.into())));
    }

    #[test]
    fn keys_that_hold_more_stay() {
        // The keys were there, without a value.
        let mut reg = Fake::with(&[View::X64.entry()]);
        let start = reg.clone();
        register(&mut reg, View::X64, OURS).unwrap();
        reg.uninstall();
        assert_eq!(reg, start);
        // Candela made them, and something else was put there since.
        let mut reg = plain();
        register(&mut reg, View::X64, OURS).unwrap();
        reg.write(View::X64.class(), "Name", &Value::text("x")).unwrap();
        reg.write(CANDELA, "Else", &Value::number(1)).unwrap();
        reg.uninstall();
        assert_eq!(reg.contents(View::X64.class()), Ok(Some((0, 1))));
        assert_eq!(reg.contents(CANDELA), Ok(Some((0, 1))));
        let mut reg = plain();
        register(&mut reg, View::X64, OURS).unwrap();
        reg.write(View::X64.entry(), "Name", &Value::text("x")).unwrap();
        reg.uninstall();
        assert_eq!(reg.contents(View::X64.entry()), Ok(Some((0, 1))));
        assert_eq!(entry(&reg, View::X64), Entry::Missing);
    }

    #[test]
    fn what_cant_be_read_or_remembered_is_not_overwritten() {
        let mut reg = plain();
        reg.denied = Some(View::X64.entry());
        assert_eq!(entry(&reg, View::X64), Entry::Unreadable);
        assert!(register(&mut reg, View::X64, OURS).is_err());
        assert!(removal(&reg).is_err());
        let mut reg = plain();
        reg.write(View::X64.entry(), "", &Value::text(GHUB)).unwrap();
        reg.denied = Some(View::X64.before());
        assert!(register(&mut reg, View::X64, OURS).is_err());
        assert_eq!(entry(&reg, View::X64), Entry::Foreign(Some(GHUB.into())));
    }

    #[test]
    fn ours_is_told_by_the_file_name() {
        let ours = |t: &str| Value::text(t).is_ours();
        assert!(ours(OURS) && ours(r#""c:\windows\syswow64\candelalogitechled.DLL""#));
        assert!(!ours(GHUB) && !ours("") && !ours(r"C:\CandelaLogitechLed.dll\x.dll"));
        assert!(!Value { kind: 3, ..Value::text(OURS) }.is_ours(), "not a text");
        // Odd data is another program's.
        let mut reg = plain();
        reg.write(View::X64.entry(), "", &Value { kind: 3, data: vec![1] }).unwrap();
        assert_eq!(entry(&reg, View::X64), Entry::Foreign(None));
    }

    #[test]
    fn reg_exe_does_the_same_steps() {
        let mut reg = plain();
        reg.write(View::X64.entry(), "", &Value::text(GHUB)).unwrap();
        for view in View::ALL {
            register(&mut reg, view, OURS).unwrap();
        }
        let id = "{a6519e67-7632-4375-afdf-caa889744403}";
        let lines: Vec<String> = removal(&reg).unwrap().iter().map(Op::reg_exe).collect();
        assert_eq!(
            lines,
            [
                format!(
                    r#"copy "HKLM\SOFTWARE\Candela\GameLighting\Logitech64" "HKLM\SOFTWARE\Classes\CLSID\{id}\ServerBinary" /f /reg:64"#
                ),
                r#"delete "HKLM\SOFTWARE\Candela\GameLighting\Logitech64" /f /reg:64"#.into(),
                r#"delete "HKLM\SOFTWARE\Candela\GameLighting" /v Logitech64Keys /f /reg:64"#.into(),
                format!(r#"delete "HKLM\SOFTWARE\Classes\WOW6432Node\CLSID\{id}\ServerBinary" /f /reg:64"#),
                format!(r#"delete "HKLM\SOFTWARE\Classes\WOW6432Node\CLSID\{id}" /f /reg:64"#),
                r#"delete "HKLM\SOFTWARE\Candela\GameLighting" /v Logitech32Keys /f /reg:64"#.into(),
                r#"delete "HKLM\SOFTWARE\Candela\GameLighting" /f /reg:64"#.into(),
                r#"delete "HKLM\SOFTWARE\Candela" /f /reg:64"#.into(),
            ]
        );
        let clear = Op::DeleteValue { key: "K", name: "" };
        assert_eq!(clear.reg_exe(), r#"delete "HKLM\K" /ve /f /reg:64"#);
    }
}
