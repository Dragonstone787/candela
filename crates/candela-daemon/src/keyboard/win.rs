//! Windows' side of the keyboard layouts: its list of all layouts and Candela's notes
//! (under `HKEY_LOCAL_MACHINE`), its system folders, and the user's languages with the
//! layouts each has.
//!
//! - **Into the user's list and out again** goes a layout by `InstallLayoutOrTip`, the
//!   call Windows' own settings and Microsoft's deployment tools use. It changes the
//!   account's settings and the session at once; without signing out, the layout is there.
//! - **Out of the session** it goes by `UnloadKeyboardLayout`: taken out of the list, a
//!   layout stays loaded otherwise, its file open, until the user signs out.
//! - A layout that is loaded has a handle that says which it is: the language in the
//!   lower half, and above it the layout's own language, or `0xF000` and its number
//!   ([`Entry::number`]).

use super::jobs::{self, ARG, Code, Job};
use super::pc::{Entry, Folder, Language, Listed, Made, NotStarted, OnThread, Pc, Running, System};
use super::recipe::{Klid, Recipe};
use crate::elevation::{self, Elevated, ElevatedRun};
use std::path::PathBuf;
use std::time::Duration;
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, FreeLibrary, LPARAM, WIN32_ERROR,
    WPARAM,
};
use windows::Win32::Globalization::LocaleNameToLCID;
use windows::Win32::Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, HKEY_USERS, KEY_READ, KEY_WOW64_64KEY, KEY_WRITE,
    REG_CREATE_KEY_DISPOSITION, REG_CREATED_NEW_KEY, REG_DWORD, REG_EXPAND_SZ, REG_MULTI_SZ, REG_OPTION_NON_VOLATILE,
    REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteKeyExW, RegDeleteTreeW, RegEnumKeyExW,
    RegEnumValueW, RegLoadMUIStringW, RegOpenKeyExW, RegSetValueExW,
};
use windows::Win32::System::SystemInformation::GetSystemWow64DirectoryW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, GetKeyboardLayoutList, HKL, MAPVK_VSC_TO_VK, MapVirtualKeyExW, UnloadKeyboardLayout,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, PostMessageW, WM_INPUTLANGCHANGEREQUEST,
};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR, s, w};

/// Windows' list of all layouts, under `HKEY_LOCAL_MACHINE`.
const LAYOUTS: &str = r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts";
/// Candela's notes, there too: a key per layout, and the key itself only while there is
/// one, which is what the uninstaller goes by (`KEYBOARD_LAYOUTS_KEY` in its
/// `removal.rs`).
const NOTES: &str = r"SOFTWARE\Candela\KeyboardLayouts";
const CANDELA: &str = r"SOFTWARE\Candela";
/// An account's languages, each a key with the layouts it has.
const LANGUAGES: &str = r"Control Panel\International\User Profile";
/// The layouts Windows loads when an account signs in, and what it loads in their place.
const AT_SIGN_IN: [&str; 2] = [r"Keyboard Layout\Preload", r"Keyboard Layout\Substitutes"];

/// The largest layout file Candela reads; Windows' have 30 KiB at most.
const MAX_FILE: u64 = 1 << 20;
/// How long a file still in use is tried again before it is left to Windows' restart.
const LET_GO_WITHIN: Duration = Duration::from_secs(3);
const TRY_EVERY: Duration = Duration::from_millis(100);
/// A job never takes this long; one that hangs doesn't keep Candela waiting for ever.
const JOB_WITHIN: Duration = Duration::from_secs(120);

/// The PC Candela runs on.
pub struct Windows;

fn message(e: WIN32_ERROR) -> String {
    e.to_hresult().message()
}

/// An open registry key, closed on drop.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: a key this module opened, closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    /// A key to read; `None` when it isn't there.
    fn open(root: HKEY, path: &str) -> Result<Option<Key>, String> {
        let mut key = HKEY::default();
        // SAFETY: `key` receives the opened key, closed by `Key`.
        match unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ | KEY_WOW64_64KEY, &mut key) } {
            ERROR_SUCCESS => Ok(Some(Key(key))),
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(None),
            e => Err(format!("{path}: {}", message(e))),
        }
    }

    /// A new key under `HKEY_LOCAL_MACHINE` with these texts. One that is there already
    /// is someone else's.
    fn create(path: &str, texts: &[(&str, &str)]) -> Result<(), String> {
        let failed = |e: WIN32_ERROR| format!(r"HKLM\{path}: {}", message(e));
        let mut key = HKEY::default();
        let mut made = REG_CREATE_KEY_DISPOSITION::default();
        let (at, access) = (HSTRING::from(path), KEY_WRITE | KEY_WOW64_64KEY);
        // SAFETY: `key` receives the key, closed by `Key`; the path outlives the call.
        let rc = unsafe {
            let made = Some(&raw mut made);
            RegCreateKeyExW(HKEY_LOCAL_MACHINE, &at, None, None, REG_OPTION_NON_VOLATILE, access, None, &mut key, made)
        };
        if rc != ERROR_SUCCESS {
            return Err(failed(rc));
        }
        let key = Key(key);
        if made != REG_CREATED_NEW_KEY {
            return Err(format!(r"HKLM\{path} is there already"));
        }
        for (name, text) in texts {
            let bytes: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
            // SAFETY: the name and the bytes outlive the call.
            let rc = unsafe { RegSetValueExW(key.0, &HSTRING::from(*name), None, REG_SZ, Some(&bytes)) };
            if rc != ERROR_SUCCESS {
                drop(key);
                let _ = remove_key(path);
                return Err(failed(rc));
            }
        }
        Ok(())
    }

    fn subkeys(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut name = [0u16; 256];
        for index in 0.. {
            let mut len = name.len() as u32;
            // SAFETY: the buffer holds `len` characters, more than a key's name can have.
            let rc = unsafe { RegEnumKeyExW(self.0, index, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) };
            if rc != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        out
    }

    /// Every value that isn't too large to be one of a keyboard's: its name, its type and
    /// its bytes.
    fn values(&self) -> Vec<(String, REG_VALUE_TYPE, Vec<u8>)> {
        let mut out = Vec::new();
        let mut name = [0u16; 512];
        let mut data = vec![0u8; 1 << 16];
        for index in 0.. {
            let (mut name_len, mut data_len) = (name.len() as u32, data.len() as u32);
            let mut kind = 0u32;
            // SAFETY: both buffers hold the lengths given.
            let rc = unsafe {
                let (name, data) = (Some(PWSTR(name.as_mut_ptr())), Some(data.as_mut_ptr()));
                RegEnumValueW(self.0, index, name, &mut name_len, None, Some(&mut kind), data, Some(&mut data_len))
            };
            match rc {
                ERROR_SUCCESS => {}
                ERROR_MORE_DATA => continue,
                _ => break,
            }
            let name = String::from_utf16_lossy(&name[..name_len as usize]);
            out.push((name, REG_VALUE_TYPE(kind), data[..data_len as usize].to_vec()));
        }
        out
    }

    /// The texts of a value that has some.
    fn texts(&self, name: &str) -> Vec<String> {
        let value = self.values().into_iter().find(|(n, ..)| n.eq_ignore_ascii_case(name));
        value.map(|(_, kind, bytes)| texts(kind, &bytes)).unwrap_or_default()
    }

    fn text(&self, name: &str) -> Option<String> {
        self.texts(name).into_iter().next()
    }

    /// A text Windows keeps in its languages (`@%SystemRoot%\system32\input.dll,-5000`),
    /// in the user's.
    fn in_words(&self, name: &str) -> Option<String> {
        let mut text = [0u16; 512];
        let mut size = 0u32;
        // SAFETY: the buffer holds the size given, in bytes.
        let rc = unsafe {
            let buffer = Some(PWSTR(text.as_mut_ptr()));
            RegLoadMUIStringW(self.0, &HSTRING::from(name), buffer, size_of_val(&text) as u32, Some(&mut size), 0, None)
        };
        (rc == ERROR_SUCCESS).then(|| until_nul(&text)).filter(|t| !t.trim().is_empty())
    }
}

fn until_nul(wide: &[u16]) -> String {
    String::from_utf16_lossy(&wide[..wide.iter().position(|c| *c == 0).unwrap_or(wide.len())])
}

/// The texts in a value's bytes; none in a number's.
fn texts(kind: REG_VALUE_TYPE, bytes: &[u8]) -> Vec<String> {
    if ![REG_SZ, REG_EXPAND_SZ, REG_MULTI_SZ].contains(&kind) {
        return Vec::new();
    }
    let wide: Vec<u16> = bytes.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
    wide.split(|c| *c == 0).filter(|t| !t.is_empty()).map(String::from_utf16_lossy).collect()
}

/// Deletes a key under `HKEY_LOCAL_MACHINE` with what is in it; missing already: fine.
fn remove_key(path: &str) -> Result<(), String> {
    // SAFETY: a plain call; the path outlives it.
    match unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(path)) } {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
        e => Err(format!(r"HKLM\{path}: {}", message(e))),
    }
}

/// Deletes a key of Candela's that has nothing in it any more.
fn remove_if_empty(path: &str) {
    let empty = |key: Key| key.subkeys().is_empty() && key.values().is_empty();
    if Key::open(HKEY_LOCAL_MACHINE, path).ok().flatten().is_some_and(empty) {
        // SAFETY: a plain call; the path outlives it. Windows refuses it for a key with
        // keys in it.
        let _ = unsafe { RegDeleteKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(path), KEY_WOW64_64KEY.0, None) };
    }
}

/// A file's name and nothing else: no folder, no stream.
fn plain(file: &str) -> bool {
    !file.is_empty() && !file.starts_with('.') && !file.contains(['\\', '/', ':'])
}

fn path_of(folder: Folder, file: &str) -> Result<PathBuf, String> {
    if !plain(file) {
        return Err(format!("{file:?} is no file's name"));
    }
    let dir = match folder {
        Folder::System => elevation::system_dir(),
        Folder::Wow => {
            let mut dir = [0u16; 260];
            // SAFETY: a buffer of the length the call is given.
            let len = unsafe { GetSystemWow64DirectoryW(Some(&mut dir)) } as usize;
            (len > 0 && len < dir.len()).then(|| PathBuf::from(until_nul(&dir)))
        }
    };
    Ok(dir.ok_or("Windows' system folder can't be found")?.join(file))
}

/// The layouts the values of a language of an account's name: `0409:a0000409`. Others
/// (`0804:{81D4E9C9-…}{FA550B04-…}`) are ways of writing that aren't layouts.
fn listed_in(language: &Key) -> Vec<(u16, Option<Klid>, u32)> {
    let places = language.values().into_iter().filter(|(_, kind, _)| *kind == REG_DWORD);
    places
        .filter_map(|(name, _, order)| {
            let (number, what) = name.split_once(':')?;
            let order = order.try_into().map_or(u32::MAX, u32::from_le_bytes);
            Some((u16::from_str_radix(number, 16).ok()?, Klid::parse(what), order))
        })
        .collect()
}

impl System for Windows {
    fn entries(&self) -> Result<Vec<Entry>, String> {
        let list = Key::open(HKEY_LOCAL_MACHINE, LAYOUTS)?.ok_or("Windows' list of keyboard layouts isn't there")?;
        let entry = |name: String| {
            let id = Klid::parse(&name)?;
            let key = Key::open(HKEY_LOCAL_MACHINE, &format!(r"{LAYOUTS}\{name}")).ok()??;
            let file = key.text("Layout File").filter(|f| plain(f))?;
            let name = key.in_words("Layout Display Name").or_else(|| key.text("Layout Text"));
            let number = key.text("Layout Id").and_then(|n| u16::from_str_radix(n.trim(), 16).ok());
            Some(Entry { id, file, name: name.unwrap_or_else(|| id.to_string()), number })
        };
        Ok(list.subkeys().into_iter().filter_map(entry).collect())
    }

    fn add_entry(&self, entry: &Entry) -> Result<(), String> {
        let number = entry.number.map(|n| format!("{n:04x}"));
        let mut texts = vec![("Layout Text", entry.name.as_str()), ("Layout File", entry.file.as_str())];
        texts.extend(number.as_deref().map(|n| ("Layout Id", n)));
        Key::create(&format!(r"{LAYOUTS}\{}", entry.id), &texts)
    }

    fn remove_entry(&self, id: Klid) -> Result<(), String> {
        remove_key(&format!(r"{LAYOUTS}\{id}"))
    }

    fn made(&self) -> Result<Vec<Made>, String> {
        let Some(notes) = Key::open(HKEY_LOCAL_MACHINE, NOTES)? else {
            return Ok(Vec::new());
        };
        let note = |name: String| {
            let id = Klid::parse(&name)?;
            let key = Key::open(HKEY_LOCAL_MACHINE, &format!(r"{NOTES}\{name}")).ok()??;
            Some(Made { id, file: key.text("File")?, recipe: key.text("Recipe").and_then(|t| Recipe::from_text(&t)) })
        };
        Ok(notes.subkeys().into_iter().filter_map(note).collect())
    }

    fn add_made(&self, made: &Made) -> Result<(), String> {
        let recipe = made.recipe.as_ref().map(Recipe::text).unwrap_or_default();
        Key::create(&format!(r"{NOTES}\{}", made.id), &[("File", &made.file), ("Recipe", &recipe)])
    }

    fn remove_made(&self, id: Klid) -> Result<(), String> {
        remove_key(&format!(r"{NOTES}\{id}"))?;
        remove_if_empty(NOTES);
        remove_if_empty(CANDELA);
        Ok(())
    }

    fn read(&self, folder: Folder, file: &str) -> Result<Vec<u8>, String> {
        candela_games::files::read(&path_of(folder, file)?, MAX_FILE).map_err(|e| e.to_string())
    }

    fn exists(&self, folder: Folder, file: &str) -> bool {
        path_of(folder, file).is_ok_and(|path| path.exists())
    }

    fn write(&self, folder: Folder, file: &str, bytes: &[u8]) -> Result<(), String> {
        let path = path_of(folder, file)?;
        candela_games::files::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn delete(&self, folder: Folder, file: &str) -> Result<(), String> {
        let path = path_of(folder, file)?;
        let mut waited = Duration::ZERO;
        while let Err(e) = std::fs::remove_file(&path) {
            if e.kind() == std::io::ErrorKind::NotFound {
                break;
            }
            // Whoever had the layout loaded lets go of its file in a moment.
            if waited >= LET_GO_WITHIN {
                // SAFETY: a plain file operation on a path passed as a string.
                let later = unsafe { MoveFileExW(&HSTRING::from(path.as_os_str()), None, MOVEFILE_DELAY_UNTIL_REBOOT) };
                return later.map_err(|_| format!("{}: {e}", path.display()));
            }
            self.pause(TRY_EVERY);
            waited += TRY_EVERY;
        }
        Ok(())
    }

    fn listed(&self, id: Klid) -> bool {
        // The accounts that are signed in: their settings are loaded, under their
        // security identifier. The others' can't be read.
        let accounts = Key::open(HKEY_USERS, "").ok().flatten().map(|k| k.subkeys()).unwrap_or_default();
        let person = |sid: &&String| (sid.starts_with("S-1-5-21-") || sid.starts_with("S-1-12-1-")) && !sid.ends_with("_Classes");
        accounts.iter().filter(person).any(|sid| {
            let open = |path: &str| Key::open(HKEY_USERS, &format!(r"{sid}\{path}")).ok().flatten();
            let languages = open(LANGUAGES).map(|k| k.subkeys()).unwrap_or_default();
            let mut languages = languages.iter().filter_map(|tag| open(&format!(r"{LANGUAGES}\{tag}")));
            let named = |value: &(String, REG_VALUE_TYPE, Vec<u8>)| texts(value.1, &value.2).iter().any(|t| Klid::parse(t) == Some(id));
            languages.any(|l| listed_in(&l).iter().any(|(_, layout, _)| *layout == Some(id)))
                || AT_SIGN_IN.iter().filter_map(|path| open(path)).any(|key| key.values().iter().any(named))
        })
    }

    fn pause(&self, time: Duration) {
        std::thread::sleep(time);
    }
}

/// Windows' `InstallLayoutOrTip` (`input.dll`, which has no import library): puts what
/// `text` names (`0409:a0000409`) into the user's list, or takes it out.
fn install_layout_or_tip(text: &str, out: bool) -> Result<(), String> {
    type InstallLayoutOrTip = unsafe extern "system" fn(PCWSTR, u32) -> BOOL;
    const ILOT_UNINSTALL: u32 = 0x1;
    // SAFETY: the library comes from System32 and stays loaded until the call is over; the
    // function has this signature (Microsoft's "InstallLayoutOrTip function").
    let done = unsafe {
        let library = LoadLibraryExW(w!("input.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).map_err(|e| e.message())?;
        let call = GetProcAddress(library, s!("InstallLayoutOrTip"));
        let done = call.map(|call| {
            let call: InstallLayoutOrTip = std::mem::transmute(call);
            call(PCWSTR(HSTRING::from(text).as_ptr()), if out { ILOT_UNINSTALL } else { 0 }).as_bool()
        });
        let _ = FreeLibrary(library);
        done
    };
    match done {
        Some(true) => Ok(()),
        Some(false) => Err(format!("Windows didn't {} {text}", if out { "take out" } else { "take in" })),
        None => Err("this version of Windows can't change the list of keyboards for a program".into()),
    }
}

/// The handle a layout has while it is loaded under `language`.
fn handle(entry: &Entry, language: u16) -> HKL {
    let layout = entry.number.map_or(entry.id.language(), |n| 0xF000 | n);
    let value = u32::from(layout) << 16 | u32::from(language);
    // Handles are the same number in 32-bit and 64-bit programs, by its sign.
    HKL(value.cast_signed() as isize as *mut _)
}

/// Whether two handles are the same layout's; their upper halves are only the sign.
fn same(a: HKL, b: HKL) -> bool {
    a.0 as u32 == b.0 as u32
}

/// Whether the session has it loaded.
fn is_loaded(layout: HKL) -> bool {
    // SAFETY: the first call asks for the count only, the second fills the list.
    unsafe {
        let count = usize::try_from(GetKeyboardLayoutList(None)).unwrap_or(0);
        let mut list = vec![HKL::default(); count];
        let filled = usize::try_from(GetKeyboardLayoutList(Some(&mut list))).unwrap_or(0);
        list.iter().take(filled).any(|l| same(*l, layout))
    }
}

impl Windows {
    fn entry(&self, id: Klid) -> Result<Entry, String> {
        self.entries()?.into_iter().find(|e| e.id == id).ok_or_else(|| format!("Windows has no layout {id}"))
    }
}

impl Pc for Windows {
    fn languages(&self) -> Result<Vec<Language>, String> {
        let list = Key::open(HKEY_CURRENT_USER, LANGUAGES)?.ok_or("Windows has no list of this account's languages")?;
        let language = |tag: String| {
            let key = Key::open(HKEY_CURRENT_USER, &format!(r"{LANGUAGES}\{tag}")).ok().flatten();
            let mut listed = key.map(|k| listed_in(&k)).unwrap_or_default();
            listed.sort_by_key(|(.., order)| *order);
            // SAFETY: a plain call; the name outlives it.
            let own = || u16::try_from(unsafe { LocaleNameToLCID(&HSTRING::from(tag.as_str()), 0) }).unwrap_or(0);
            let number = listed.first().map_or_else(own, |(number, ..)| *number);
            let layouts = listed.iter().filter_map(|(_, layout, _)| *layout).collect();
            let others = listed.iter().any(|(_, layout, _)| layout.is_none());
            (number != 0).then_some(Language { tag, number, layouts, others })
        };
        Ok(list.texts("Languages").into_iter().filter_map(language).collect())
    }

    fn switch_on(&self, language: u16, id: Klid) -> Result<(), String> {
        install_layout_or_tip(&format!("{language:04x}:{id}"), false)
    }

    fn switch_off(&self, language: u16, id: Klid) -> Result<(), String> {
        // Asked first: a job may be waiting for the layout to leave the list, and takes
        // Windows' entry away as soon as it has.
        let layout = self.entry(id).map(|entry| handle(&entry, language));
        install_layout_or_tip(&format!("{language:04x}:{id}"), true)?;
        if let Some(layout) = layout.ok().filter(|layout| is_loaded(*layout)) {
            // SAFETY: a handle Windows just listed. When it isn't let go, the user's
            // list is right all the same.
            let _ = unsafe { UnloadKeyboardLayout(layout) };
        }
        Ok(())
    }

    /// Asks the window in front, as Windows' own switcher does: one layout is in use for
    /// all windows, and it follows that one.
    fn go_on_with(&self, before: &[Listed], next: Listed) {
        let entries = self.entries().unwrap_or_default();
        let handle_of = |(language, id): &Listed| Some(handle(entries.iter().find(|e| e.id == *id)?, *language));
        let Some(next) = handle_of(&next) else { return };
        // SAFETY: plain calls on a window that may be gone, which Windows then says.
        unsafe {
            let window = GetForegroundWindow();
            let now = GetKeyboardLayout(GetWindowThreadProcessId(window, None));
            if before.iter().filter_map(handle_of).any(|l| same(l, now)) {
                let _ = PostMessageW(Some(window), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(next.0 as isize));
            }
        }
    }

    fn key_at(&self, language: u16, id: Klid, scan: u8) -> Option<u8> {
        let layout = handle(&self.entry(id).ok()?, language);
        if !is_loaded(layout) {
            return None;
        }
        // SAFETY: a handle Windows just listed.
        let key = unsafe { MapVirtualKeyExW(u32::from(scan), MAPVK_VSC_TO_VK, Some(layout)) };
        u8::try_from(key).ok().filter(|k| *k != 0)
    }

    fn start(&self, job: Job) -> Result<Box<dyn Running>, NotStarted> {
        if elevation::is_elevated() {
            return Ok(Box::new(OnThread::run(move || jobs::run(&job, &Windows))));
        }
        let program = std::env::current_exe().map_err(|e| NotStarted::Failed(e.to_string()))?;
        let words = [vec![ARG.to_string()], jobs::words(&job)].concat().join(" ");
        match elevation::start_elevated(&program, &words, None) {
            Ok(run) => Ok(Box::new(run)),
            Err(Elevated::Declined) => Err(NotStarted::Declined),
            Err(Elevated::Failed(why)) => Err(NotStarted::Failed(why)),
        }
    }
}

impl Running for ElevatedRun {
    fn ended(&mut self) -> Option<Code> {
        self.wait(Some(Duration::ZERO)).map(Code::from_exit_code)
    }

    fn wait(self: Box<Self>) -> Code {
        ElevatedRun::wait(&self, Some(JOB_WITHIN)).map_or(Code::Failed, Code::from_exit_code)
    }
}
