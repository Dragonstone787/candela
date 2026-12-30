//! Other programs that drive the same lighting controllers.
//!
//! The ENE controller's two-step writes are only safe when Candela is the only
//! writer, so the graphics card is not opened while a known ASUS lighting program,
//! OpenRGB or SignalRGB runs. A Gigabyte card likewise, for Gigabyte's software,
//! OpenRGB and SignalRGB: each maker's program keeps only its own maker's cards
//! closed. For Corsair's RAM ([`RAM_CONFLICTS`]) a clash only makes colours flicker,
//! so it is just reported; other makers' sticks can be harmed by one, so they don't
//! start, or are handed back ([`dram_clash`]). Process names are read, and for the
//! three names that only a program's folder tells ([`BY_FOLDER`]) where the program's
//! file is (Windows: the process is opened for that query alone); nothing is
//! signalled.

/// Programs that write to ASUS graphics card lighting: Armoury Crate's and Aura
/// Sync's lighting service, OpenRGB and SignalRGB.
pub const GPU_CONFLICTS: &[&str] = &["LightingService.exe", "OpenRGB.exe", "openrgb", "SignalRgb.exe"];

/// Programs that write to Gigabyte graphics card lighting, as [`DRAM_CONFLICTS`]
/// gives them. Gigabyte Control Center's own process is [`GIGABYTE_CENTER`]. RGB
/// Fusion runs as `RGBFusion.exe` (docs/protocols/gpu-lighting.md, questions 17 and
/// 81), which `rgbfusion` takes in.
const GIGABYTE_GPU_CONFLICTS: &[(&str, &[&str])] = &[
    ("OpenRGB", &["openrgb"]),
    ("SignalRGB", &["signalrgb"]),
    (GIGABYTE_APP, &["rgbfusion", "gigabytecontrolcenter"]),
];
const GIGABYTE_APP: &str = "Gigabyte Control Center / RGB Fusion";
/// Gigabyte Control Center's process. Compared as it is, letter case too: `gcc.exe`
/// and `gcc` are a compiler.
const GIGABYTE_CENTER: &str = "GCC.exe";

/// The programs among `running` that write to a Gigabyte card's lighting.
pub fn gigabyte_gpu_clash(running: &[String]) -> Vec<&'static str> {
    with_gigabyte_center(running, find_prefixed(running, GIGABYTE_GPU_CONFLICTS))
}

/// Programs that write to EVGA graphics card lighting, as [`DRAM_CONFLICTS`] gives
/// them. Precision X1 runs as `PrecisionX_x64.exe` and `PrecisionXServer.exe` (three
/// sources), EVGA LED Sync as `LEDSync.exe` (one source, matched whole); section 1 of
/// docs/research/makers-programs-process-names.md.
const EVGA_GPU_CONFLICTS: &[(&str, &[&str])] = &[
    ("OpenRGB", &["openrgb"]),
    ("SignalRGB", &["signalrgb"]),
    ("EVGA Precision X1", &["precisionx"]),
    ("EVGA LED Sync", &["ledsync"]),
];

/// The programs among `running` that write to an EVGA card's lighting.
pub fn evga_gpu_clash(running: &[String]) -> Vec<&'static str> {
    find_prefixed(running, EVGA_GPU_CONFLICTS)
}

/// Programs that write to Galax and KFA2 graphics card lighting. The older Xtreme Tuner
/// versions run as `Xtreme Tuner.exe` and `XtremeTuner Plus.exe` (one source each); what
/// today's version runs as is in no source (section 2 of
/// docs/research/makers-programs-process-names.md).
const GALAX_GPU_CONFLICTS: &[(&str, &[&str])] = &[
    ("OpenRGB", &["openrgb"]),
    ("SignalRGB", &["signalrgb"]),
    ("Xtreme Tuner", &["xtreme tuner", "xtremetuner"]),
];

/// The programs among `running` that write to a Galax or KFA2 card's lighting.
pub fn galax_gpu_clash(running: &[String]) -> Vec<&'static str> {
    find_prefixed(running, GALAX_GPU_CONFLICTS)
}

/// Programs that write to the lighting of Palit, Gainward and PNY cards with Palit's
/// controller. ThunderMaster runs as `ThPanel.exe` (three sources), Gainward's EXPERTool
/// as `TBPanel.exe` (four file sites), PNY's VelocityX as `VelocityX.exe` (one source);
/// sections 3 to 5 of docs/research/makers-programs-process-names.md.
const PALIT_GPU_CONFLICTS: &[(&str, &[&str])] = &[
    ("OpenRGB", &["openrgb"]),
    ("SignalRGB", &["signalrgb"]),
    ("ThunderMaster", &["thpanel"]),
    ("EXPERTool", &["tbpanel"]),
    ("PNY VelocityX", &["velocityx"]),
];

/// The programs among `running` that write to such a card's lighting.
pub fn palit_gpu_clash(running: &[String]) -> Vec<&'static str> {
    find_prefixed(running, PALIT_GPU_CONFLICTS)
}

/// Programs that write to ASRock graphics card lighting. Polychrome runs as
/// `AsrPolychromeRGB.exe` (four sources), its launcher as `PolychromeLauncher.exe` (one
/// source); section 10 of docs/research/makers-programs-process-names.md.
const ASROCK_GPU_CONFLICTS: &[(&str, &[&str])] = &[
    ("OpenRGB", &["openrgb"]),
    ("SignalRGB", &["signalrgb"]),
    ("ASRock Polychrome", &["asrpolychrome", "polychromelauncher"]),
];

/// The programs among `running` that write to an ASRock card's lighting.
pub fn asrock_gpu_clash(running: &[String]) -> Vec<&'static str> {
    find_prefixed(running, ASROCK_GPU_CONFLICTS)
}

/// Programs that write to PNY graphics card lighting. VelocityX runs as `VelocityX.exe`
/// (section 5 of docs/research/makers-programs-process-names.md, one source).
const PNY_GPU_CONFLICTS: &[(&str, &[&str])] = &[
    ("OpenRGB", &["openrgb"]),
    ("SignalRGB", &["signalrgb"]),
    ("PNY VelocityX", &["velocityx"]),
];

/// The programs among `running` that write to a PNY card's lighting.
pub fn pny_gpu_clash(running: &[String]) -> Vec<&'static str> {
    find_prefixed(running, PNY_GPU_CONFLICTS)
}

/// Programs that write to MSI graphics card lighting: Mystic Light's own processes
/// (docs/protocols/windows-autostart.md, section 7.12), not the rest of MSI Center.
/// MSI Portal X isn't among them: no source names a process of it (section 6 of
/// docs/research/makers-programs-process-names.md).
const MSI_GPU_CONFLICTS: &[(&str, &[&str])] = &[
    ("OpenRGB", &["openrgb"]),
    ("SignalRGB", &["signalrgb"]),
    ("MSI Mystic Light", &["mystic_light", "mysticlight", "lightkeeperservice", "ledkeeper"]),
];

/// The programs among `running` that write to an MSI card's lighting.
pub fn msi_gpu_clash(running: &[String]) -> Vec<&'static str> {
    find_prefixed(running, MSI_GPU_CONFLICTS)
}

/// Programs that write to Colorful graphics card lighting: iGame Center
/// (`iGameCenter.exe` with its service and updater), iGame Center Lite (`iGC.Lite.exe`)
/// and iGame Dynamik Light (`iGame.DynamikLight.exe`, `iGame.LightingService.exe`), one
/// source each (section 7 of docs/research/makers-programs-process-names.md).
const COLORFUL_GPU_CONFLICTS: &[(&str, &[&str])] = &[
    ("OpenRGB", &["openrgb"]),
    ("SignalRGB", &["signalrgb"]),
    ("iGame Center", &["igamecenter", "igc.lite", "igame.dynamiklight", "igame.lightingservice"]),
];

/// The programs among `running` that write to a Colorful card's lighting.
pub fn colorful_gpu_clash(running: &[String]) -> Vec<&'static str> {
    find_prefixed(running, COLORFUL_GPU_CONFLICTS)
}

/// Programs that write to Zotac graphics card lighting. FireStorm runs as `FireStorm.exe`
/// (three sources), matched whole: the Second Life viewer runs as
/// `Firestorm-Releasex64.exe` (section 8 of docs/research/makers-programs-process-names.md).
const ZOTAC_GPU_CONFLICTS: &[(&str, &[&str])] = &[
    ("OpenRGB", &["openrgb"]),
    ("SignalRGB", &["signalrgb"]),
    ("Zotac FireStorm", &["firestorm"]),
];

/// The programs among `running` that write to a Zotac card's lighting.
pub fn zotac_gpu_clash(running: &[String]) -> Vec<&'static str> {
    find_prefixed(running, ZOTAC_GPU_CONFLICTS)
}

/// Programs that write to PowerColor graphics card lighting. KeyStone 25.x runs as
/// `PowerColor_Keystone.exe`, 26.10 as `Keystone.exe` (matched whole), DevilZone, the one
/// before KeyStone, as `DevilZone.exe`; one source each (section 9 of
/// docs/research/makers-programs-process-names.md).
const POWERCOLOR_GPU_CONFLICTS: &[(&str, &[&str])] = &[
    ("OpenRGB", &["openrgb"]),
    ("SignalRGB", &["signalrgb"]),
    ("PowerColor Keystone", &["powercolor_keystone", "keystone", "devilzone"]),
];

/// The programs among `running` that write to a PowerColor card's lighting.
pub fn powercolor_gpu_clash(running: &[String]) -> Vec<&'static str> {
    find_prefixed(running, POWERCOLOR_GPU_CONFLICTS)
}

/// Programs that write to Sapphire graphics card lighting. Sapphire's TriXX runs as
/// `TRIXX.exe` (section 11 of docs/research/makers-programs-process-names.md, three file
/// sites); what its versions 10 and 11 run as isn't known.
const SAPPHIRE_GPU_CONFLICTS: &[(&str, &[&str])] = &[
    ("OpenRGB", &["openrgb"]),
    ("SignalRGB", &["signalrgb"]),
    ("Sapphire TriXX", &["trixx"]),
];

/// The programs among `running` that write to a Sapphire card's lighting.
pub fn sapphire_gpu_clash(running: &[String]) -> Vec<&'static str> {
    find_prefixed(running, SAPPHIRE_GPU_CONFLICTS)
}

/// The programs among `running` that write to an ASUS card's lighting.
pub fn asus_gpu_clash(running: &[String]) -> Vec<&'static str> {
    find(running, GPU_CONFLICTS)
}

/// The programs among `running` that clash with memory-stick lighting
/// ([`DRAM_CONFLICTS`], and Gigabyte Control Center's own process).
pub fn dram_clash(running: &[String]) -> Vec<&'static str> {
    with_gigabyte_center(running, find_prefixed(running, DRAM_CONFLICTS))
}

fn with_gigabyte_center(running: &[String], mut found: Vec<&'static str>) -> Vec<&'static str> {
    if !found.contains(&GIGABYTE_APP) && running.iter().any(|r| r == GIGABYTE_CENTER) {
        found.push(GIGABYTE_APP);
    }
    found
}

/// Programs that write to Corsair memory lighting.
pub const RAM_CONFLICTS: &[&str] = &["iCUE.exe", "OpenRGB.exe", "openrgb", "OpenLinkHub"];

/// Programs that drive memory-stick lighting or use the memory bus in ways that
/// clash with [`crate::dram_lighting`]: two programs moving ENE sticks or paging an
/// SPD at once can harm the sticks (docs/protocols/dram-lighting.md, section 12),
/// so its detection and its sticks don't start while one runs. Each program with
/// the starts of its process names, lower case without ".exe". OpenRGB, SignalRGB,
/// iCUE and Open Link Hub are the names Candela already uses. Kingston's service
/// `FuryControllerService.exe` (one source), Armoury Crate's part for Kingston sticks
/// `AacKingstonDramHal_x64.exe` (three sources), ASRock's and Thermaltake's programs
/// are named as sections 10, 13, 15 and 16 of
/// docs/research/makers-programs-process-names.md give them; MSI's are Mystic Light's
/// as `vendors.rs` has them, with MSI Center's central service (section 6 of
/// docs/research/wave1-open-questions.md). Gigabyte Control Center's
/// "gigabytecontrolcenter" is still the project lead's unchecked guess (the
/// description gives none: its question 14). G.Skill's Trident Z Lighting Control
/// and T-Force Blitz are found by their folders ([`BY_FOLDER`]): their prefixes are
/// those folders' parts, which only the processes [`with_folder`] names begin with.
pub const DRAM_CONFLICTS: &[(&str, &[&str])] = &[
    ("OpenRGB", &["openrgb"]),
    ("SignalRGB", &["signalrgb"]),
    ("iCUE", &["icue", "corsair.service"]),
    ("Open Link Hub", &["openlinkhub"]),
    ("Kingston FURY CTRL", &["furycontrollerservice"]),
    ("Armoury Crate", &["armourycrate", "lightingservice", "aackingstondramhal"]),
    (
        "MSI Mystic Light",
        &["msi.centralserver", "msi_central_service", "mystic_light", "mysticlight", "lightkeeperservice", "ledkeeper"],
    ),
    (GIGABYTE_APP, &["rgbfusion", "gigabytecontrolcenter"]),
    ("ASRock Polychrome", &["asrpolychrome", "polychromelauncher"]),
    ("TT RGB Plus", &["tt rgb plus"]),
    ("HyperX NGENUITY", &["ngenuity", "hyperx ngenuity"]),
    (GSKILL_APP, &[GSKILL_FOLDER]),
    (TFORCE_APP, &[TFORCE_FOLDER]),
];

/// G.Skill's Trident Z Lighting Control ([`BY_FOLDER`]).
pub const GSKILL_APP: &str = "G.Skill Trident Z Lighting Control";
/// TeamGroup's T-Force Blitz ([`BY_FOLDER`]).
pub const TFORCE_APP: &str = "T-Force Blitz";
/// The part of G.Skill's program's folder that its path holds, lower case (the folder is
/// `C:\Program Files (x86)\G.SKILL\Trident Z Lighting Control\`).
pub const GSKILL_FOLDER: &str = r"\g.skill\trident z lighting control\";
/// The part of T-Force Blitz's folder that its path holds, lower case (the folder is
/// `C:\Program Files (x86)\Team Group Inc\TeamGroup\`).
pub const TFORCE_FOLDER: &str = r"\team group inc\";
/// Part of G.Skill's program's "Installed apps" name, lower case: "Trident Z Lighting
/// Control" (winget's package: "G.SKILL Trident Z Lighting Control").
pub const GSKILL_INSTALLED: &str = "trident z lighting";

/// Programs whose processes have names that other programs have too, so that only their
/// folder tells them (sections 12 and 14 of docs/research/makers-programs-process-names.md).
/// G.Skill's runs as `Gaming.exe` (its window) and `hid.exe` (the helper that keeps
/// running), three sources each, while Microsoft's `GamingServices.exe` begins with
/// "gaming" and "hid" may be anything's. T-Force Blitz runs as `Blitz.exe` (one source),
/// and so does the Blitz.gg game companion, from the user's `AppData\Local\Programs\Blitz\`.
/// Each program with its file names (lower case, without ".exe", compared whole) and the
/// part of its folder ([`with_folder`]).
pub const BY_FOLDER: &[(&str, &[&str], &str)] = &[
    (GSKILL_APP, &["hid", "gaming"], GSKILL_FOLDER),
    (TFORCE_APP, &["blitz"], TFORCE_FOLDER),
];

/// The name a process of one of [`BY_FOLDER`]'s file names goes by when it is that
/// program's: its folder's part and its file name, lower case and without ".exe"
/// (`\g.skill\trident z lighting control\hid`), which the program's entries in the lists
/// take as a prefix. `None` when it is nobody's, and for every other name. `name` is the
/// process's name as a process list gives it (any case, ".exe" or not); `path` gives its
/// program's whole path as Windows names it, `None` when it can't be read. A path counts
/// when it holds the folder's part, letter case aside (on any drive). Without one,
/// G.Skill's names count as its program's while `gskill_installed` says its "Installed
/// apps" entry is there; `Blitz.exe` without one is nobody's, as the Blitz.gg app is far
/// more common. `path` is asked only for these names, `gskill_installed` only then.
pub fn with_folder(
    name: &str,
    path: impl FnOnce() -> Option<String>,
    gskill_installed: impl FnOnce() -> bool,
) -> Option<String> {
    let lower = name.trim().to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    let (program, _, folder) = BY_FOLDER.iter().find(|(_, files, _)| files.contains(&stem))?;
    let theirs = match path() {
        Some(path) => path.to_lowercase().contains(folder),
        None => *program == GSKILL_APP && gskill_installed(),
    };
    theirs.then(|| format!("{folder}{stem}"))
}

/// The names of `processes` (each its process id and its name as listed) as the checks
/// here take them: a process of [`BY_FOLDER`]'s file names by the name [`with_folder`]
/// gives it when it is that program's, every other as it is. `path_of` gives a process's
/// program path by its id, asked only for those names; `gskill_installed` is asked at
/// most once.
#[cfg_attr(not(windows), allow(dead_code))]
fn named_by_folder(
    processes: Vec<(u32, String)>,
    path_of: impl Fn(u32) -> Option<String>,
    gskill_installed: impl Fn() -> bool,
) -> Vec<String> {
    let mut installed: Option<bool> = None;
    processes
        .into_iter()
        .map(|(pid, name)| {
            with_folder(&name, || path_of(pid), || *installed.get_or_insert_with(&gskill_installed)).unwrap_or(name)
        })
        .collect()
}

/// Whether Windows' "Installed apps" have an entry whose name holds
/// [`GSKILL_INSTALLED`] (false elsewhere).
pub fn gskill_installed() -> bool {
    platform::gskill_installed()
}

/// Names of the lists above matched whole, not as the start of a process name:
/// words other programs' names begin with. Zotac FireStorm's `FireStorm.exe` (the
/// Second Life viewer runs as `Firestorm-Releasex64.exe`), PowerColor KeyStone 26.10's
/// `Keystone.exe` and EVGA LED Sync's `LEDSync.exe` (sections 8, 9 and 1 of
/// docs/research/makers-programs-process-names.md).
pub const WHOLE_NAMES: &[&str] = &["firestorm", "keystone", "ledsync"];

/// Whether process `name` (lower case, without ".exe") is one of `prefix`'s: it
/// starts with it, or is it for a name of [`WHOLE_NAMES`].
fn is_named(name: &str, prefix: &str) -> bool {
    if WHOLE_NAMES.contains(&prefix) {
        name == prefix
    } else {
        name.starts_with(prefix)
    }
}

/// The programs of `wanted` (see [`DRAM_CONFLICTS`]) that run: a process name of
/// `running`, in lower case and without ".exe", starts with one of the program's
/// prefixes, or is one of [`WHOLE_NAMES`].
pub fn find_prefixed<'a>(running: &[String], wanted: &[(&'a str, &[&str])]) -> Vec<&'a str> {
    let names: Vec<String> = running
        .iter()
        .map(|r| {
            let lower = r.to_ascii_lowercase();
            match lower.strip_suffix(".exe") {
                Some(stem) => stem.to_string(),
                None => lower,
            }
        })
        .collect();
    wanted
        .iter()
        .filter(|(_, prefixes)| {
            names
                .iter()
                .any(|n| prefixes.iter().any(|p| is_named(n, p)))
        })
        .map(|(name, _)| *name)
        .collect()
}

/// The names in `wanted` that appear (case-insensitively) among `running`.
pub fn find<'a>(running: &[String], wanted: &[&'a str]) -> Vec<&'a str> {
    wanted
        .iter()
        .copied()
        .filter(|w| running.iter().any(|r| r.eq_ignore_ascii_case(w)))
        .collect()
}

/// Executable names of the running processes (empty if they cannot be listed). On
/// Windows a process of [`BY_FOLDER`]'s file names that is that program's goes by the
/// name [`with_folder`] gives it.
pub fn running_processes() -> Vec<String> {
    platform::process_names()
}

#[cfg(windows)]
mod platform {
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_MORE_DATA, ERROR_SUCCESS, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW,
        RegGetValueW, RegOpenKeyExW,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };

    pub(super) fn process_names() -> Vec<String> {
        super::named_by_folder(processes(), image_path, gskill_installed)
    }

    /// Each running process's id and executable name.
    fn processes() -> Vec<(u32, String)> {
        let mut names = Vec::new();
        // SAFETY: plain Toolhelp enumeration; the snapshot is closed below and the
        // entry carries its own size as the API requires.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return names;
            }
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut more = Process32FirstW(snapshot, &mut entry) != 0;
            while more {
                let exe = &entry.szExeFile;
                let len = exe.iter().position(|&c| c == 0).unwrap_or(exe.len());
                names.push((entry.th32ProcessID, String::from_utf16_lossy(&exe[..len])));
                more = Process32NextW(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
        }
        names
    }

    /// The whole path of process `pid`'s program as Windows names it; `None` when the
    /// process can't be opened (it ended, or Windows doesn't let Candela look) or its
    /// path can't be read. It is opened for this query only.
    fn image_path(pid: u32) -> Option<String> {
        if pid == 0 {
            return None;
        }
        let mut buf = vec![0u16; 32 * 1024];
        let mut len = buf.len() as u32;
        // SAFETY: the handle is opened here and closed before returning; `buf` holds
        // `len` UTF-16 units.
        let ok = unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }
            let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) != 0;
            CloseHandle(handle);
            ok
        };
        let len = (len as usize).min(buf.len());
        (ok && len > 0).then(|| String::from_utf16_lossy(&buf[..len]))
    }

    /// "Installed apps": the uninstall keys of the machine (64-bit and 32-bit) and of
    /// the account Candela runs as.
    const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    const UNINSTALL_32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";

    pub(super) fn gskill_installed() -> bool {
        [(HKEY_LOCAL_MACHINE, UNINSTALL), (HKEY_LOCAL_MACHINE, UNINSTALL_32), (HKEY_CURRENT_USER, UNINSTALL)]
            .into_iter()
            .any(|(root, key)| {
                subkeys(root, key).iter().any(|sub| {
                    display_name(root, &format!(r"{key}\{sub}"))
                        .is_some_and(|name| name.to_lowercase().contains(super::GSKILL_INSTALLED))
                })
            })
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    /// The names of `key`'s subkeys (none when it can't be opened).
    fn subkeys(root: HKEY, key: &str) -> Vec<String> {
        let path = wide(key);
        let mut handle: HKEY = std::ptr::null_mut();
        // SAFETY: the path ends in a NUL; `handle` receives the opened key, closed below.
        if unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, KEY_READ, &mut handle) } != ERROR_SUCCESS {
            return Vec::new();
        }
        let mut names = Vec::new();
        let mut buf = [0u16; 256];
        // Key names are at most 255 characters; the cap guards against a key that
        // keeps changing while it is listed.
        for index in 0..20_000u32 {
            let mut len = buf.len() as u32;
            // SAFETY: `buf` holds `len` UTF-16 units; the optional outputs are left out.
            let rc = unsafe {
                RegEnumKeyExW(
                    handle,
                    index,
                    buf.as_mut_ptr(),
                    &mut len,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if rc == ERROR_MORE_DATA {
                continue;
            }
            if rc != ERROR_SUCCESS {
                break;
            }
            names.push(String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]));
        }
        // SAFETY: opened above, closed once.
        unsafe { RegCloseKey(handle) };
        names
    }

    /// The `DisplayName` of uninstall key `key`.
    fn display_name(root: HKEY, key: &str) -> Option<String> {
        let (key, value) = (wide(key), wide("DisplayName"));
        let mut buf = vec![0u16; 1024];
        let mut size = (buf.len() * 2) as u32;
        // SAFETY: all pointers are valid for the sizes given.
        let rc = unsafe {
            RegGetValueW(
                root,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut size,
            )
        };
        (rc == ERROR_SUCCESS).then(|| {
            let len = (size as usize / 2).min(buf.len());
            let end = buf[..len].iter().position(|&c| c == 0).unwrap_or(len);
            String::from_utf16_lossy(&buf[..end])
        })
    }
}

#[cfg(target_os = "linux")]
mod platform {
    pub(super) fn process_names() -> Vec<String> {
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_str()
                    .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
            })
            .filter_map(|e| std::fs::read_to_string(e.path().join("comm")).ok())
            .map(|s| s.trim().to_string())
            .collect()
    }

    /// Neither program of [`super::BY_FOLDER`] runs here.
    pub(super) fn gskill_installed() -> bool {
        false
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    pub(super) fn process_names() -> Vec<String> {
        Vec::new()
    }

    pub(super) fn gskill_installed() -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_conflicts_case_insensitively() {
        let running: Vec<String> = ["explorer.exe", "LIGHTINGSERVICE.EXE", "openrgb"]
            .map(String::from)
            .to_vec();
        assert_eq!(
            find(&running, GPU_CONFLICTS),
            ["LightingService.exe", "openrgb"]
        );
        assert_eq!(find(&running, RAM_CONFLICTS), ["openrgb"]);
        assert!(find(&[], GPU_CONFLICTS).is_empty());
    }

    #[test]
    fn each_makers_program_clashes_with_its_own_cards_only() {
        let clash = |names: &[&str]| {
            let running: Vec<String> = names.iter().map(|n| n.to_string()).collect();
            (find(&running, GPU_CONFLICTS), gigabyte_gpu_clash(&running))
        };
        assert_eq!(clash(&["LightingService.exe"]), (vec!["LightingService.exe"], vec![]));
        for theirs in ["GCC.exe", "RGBFusion.exe", "RgbFusion_Service.exe", "GigabyteControlCenter.exe"] {
            assert_eq!(clash(&[theirs]), (vec![], vec![GIGABYTE_APP]), "{theirs}");
        }
        assert_eq!(clash(&["GCC.exe", "RGBFusion.exe"]).1, [GIGABYTE_APP], "named once");
        assert_eq!(clash(&["OpenRGB.exe"]), (vec!["OpenRGB.exe"], vec!["OpenRGB"]));
        assert_eq!(clash(&["SignalRgb.exe"]), (vec!["SignalRgb.exe"], vec!["SignalRGB"]));
        // Compilers.
        for not_theirs in ["gcc", "gcc.exe", "gcc-13", "GCC", "x86_64-w64-mingw32-gcc.exe"] {
            assert_eq!(clash(&[not_theirs]), (vec![], vec![]), "{not_theirs}");
        }
    }

    #[test]
    fn the_other_makers_programs_clash_with_their_cards() {
        let clash = |name: &str| {
            let running = [name.to_string()];
            [evga_gpu_clash(&running), galax_gpu_clash(&running), palit_gpu_clash(&running), asrock_gpu_clash(&running)]
        };
        assert_eq!(clash("PrecisionX_x64.exe"), [vec!["EVGA Precision X1"], vec![], vec![], vec![]]);
        assert_eq!(clash("LEDSync.exe"), [vec!["EVGA LED Sync"], vec![], vec![], vec![]]);
        assert_eq!(clash("Xtreme Tuner.exe"), [vec![], vec!["Xtreme Tuner"], vec![], vec![]]);
        assert_eq!(clash("ThPanel.exe"), [vec![], vec![], vec!["ThunderMaster"], vec![]]);
        // EXPERTool runs as TBPanel.exe, ASRock's program as AsrPolychromeRGB.exe
        // (docs/research/makers-programs-process-names.md, sections 4 and 10). Until
        // 2026-12-24 this test pinned the guessed "EXPERTool.exe", "ThunderMaster.exe"
        // and "PolychromeRGB.exe", which no source names.
        assert_eq!(clash("TBPanel.exe"), [vec![], vec![], vec!["EXPERTool"], vec![]]);
        assert_eq!(clash("VelocityX.exe"), [vec![], vec![], vec!["PNY VelocityX"], vec![]]);
        assert_eq!(clash("AsrPolychromeRGB.exe"), [vec![], vec![], vec![], vec!["ASRock Polychrome"]]);
        for guessed in ["ThunderMaster.exe", "EXPERTool.exe", "PolychromeRGB.exe"] {
            assert_eq!(clash(guessed), [const { Vec::<&str>::new() }; 4], "{guessed}");
        }
        for (name, all) in [("OpenRGB.exe", "OpenRGB"), ("openrgb", "OpenRGB"), ("SignalRgb.exe", "SignalRGB")] {
            assert_eq!(clash(name), [vec![all], vec![all], vec![all], vec![all]]);
        }
        assert_eq!(clash("explorer.exe"), [const { Vec::<&str>::new() }; 4]);
    }

    #[test]
    fn pny_msi_and_colorful_programs_clash_with_their_cards() {
        let clash = |name: &str| {
            let running = [name.to_string()];
            [pny_gpu_clash(&running), msi_gpu_clash(&running), colorful_gpu_clash(&running)]
        };
        assert_eq!(clash("VelocityX.exe"), [vec!["PNY VelocityX"], vec![], vec![]]);
        for theirs in ["LEDKeeper2.exe", "Mystic_Light_Service.exe", "LightKeeperService.exe"] {
            assert_eq!(clash(theirs), [vec![], vec!["MSI Mystic Light"], vec![]], "{theirs}");
        }
        assert_eq!(clash("iGameCenter.exe"), [vec![], vec![], vec!["iGame Center"]]);
        for (name, all) in [("OpenRGB.exe", "OpenRGB"), ("SignalRgb.exe", "SignalRGB")] {
            assert_eq!(clash(name), [vec![all], vec![all], vec![all]]);
        }
        // MSI Center without Mystic Light sets no colours.
        for not_theirs in ["MSI_Central_Service.exe", "explorer.exe"] {
            assert_eq!(clash(not_theirs), [const { Vec::<&str>::new() }; 3], "{not_theirs}");
        }
    }

    #[test]
    fn zotacs_and_powercolors_programs_clash_with_their_cards() {
        let clash = |name: &str| {
            let running = [name.to_string()];
            [zotac_gpu_clash(&running), powercolor_gpu_clash(&running)]
        };
        assert_eq!(clash("FireStorm.exe"), [vec!["Zotac FireStorm"], vec![]]);
        for theirs in ["PowerColor_Keystone.exe", "Keystone.exe", "DevilZone.exe"] {
            assert_eq!(clash(theirs), [vec![], vec!["PowerColor Keystone"]], "{theirs}");
        }
        // Whole names only: other programs' names begin with them.
        for not_theirs in ["Firestorm-Releasex64.exe", "FirestormLauncher.exe", "KeystoneSomething.exe"] {
            assert_eq!(clash(not_theirs), [const { Vec::<&str>::new() }; 2], "{not_theirs}");
        }
        for (name, all) in [("OpenRGB.exe", "OpenRGB"), ("SignalRgb.exe", "SignalRGB")] {
            assert_eq!(clash(name), [vec![all], vec![all]]);
        }
        assert_eq!(clash("explorer.exe"), [const { Vec::<&str>::new() }; 2]);
    }

    /// Wave 2: OpenRGB and SignalRGB for Sapphire's cards; TriXX since its process name
    /// is known (docs/research/makers-programs-process-names.md, section 11).
    #[test]
    fn the_programs_that_light_sapphires_cards_clash_with_them() {
        let clash = |name: &str| sapphire_gpu_clash(&[name.to_string()]);
        for (name, all) in [("OpenRGB.exe", "OpenRGB"), ("openrgb", "OpenRGB"), ("SignalRgb.exe", "SignalRGB")] {
            assert_eq!(clash(name), [all]);
        }
        assert_eq!(clash("TRIXX.exe"), ["Sapphire TriXX"]);
        for not_theirs in ["Keystone.exe", "FireStorm.exe", "explorer.exe"] {
            assert!(clash(not_theirs).is_empty(), "{not_theirs}");
        }
    }

    #[test]
    fn memory_lighting_programs_are_found_by_the_start_of_their_names() {
        // Until 2026-12-24 G.Skill's program was looked for by the guessed "Trident Z
        // Lighting Control.exe" and ASRock's by "polychromergb"; these are the names
        // docs/research/makers-programs-process-names.md gives (sections 13 and 10).
        let running: Vec<String> = [
            "explorer.exe",
            "OpenRGB.exe",
            "FuryControllerService.exe",
            "asrpolychromergb",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            find_prefixed(&running, DRAM_CONFLICTS),
            [
                "OpenRGB",
                "Kingston FURY CTRL",
                "ASRock Polychrome"
            ]
        );
        let linux: Vec<String> = ["openlinkhub", "bash"].map(String::from).to_vec();
        assert_eq!(find_prefixed(&linux, DRAM_CONFLICTS), ["Open Link Hub"]);
        assert!(find_prefixed(&["notepad.exe".into()], DRAM_CONFLICTS).is_empty());
        assert_eq!(dram_clash(&["GCC.exe".into()]), [GIGABYTE_APP]);
        assert_eq!(dram_clash(&["GCC.exe".into(), "RGBFusion.exe".into()]), [GIGABYTE_APP], "named once");
        assert!(dram_clash(&["gcc.exe".into(), "gcc".into()]).is_empty(), "a compiler");
        assert_eq!(dram_clash(&["TT RGB Plus.exe".into(), "NGENUITY.exe".into()]), ["TT RGB Plus", "HyperX NGENUITY"]);
        // Every prefix is lower case and without ".exe", as the names are compared.
        for (_, prefixes) in DRAM_CONFLICTS {
            for p in *prefixes {
                assert_eq!(p.to_ascii_lowercase(), *p);
                assert!(!p.ends_with(".exe"));
            }
        }
    }

    /// The makers' programs of docs/research/makers-programs-process-names.md, by the
    /// process names it gives as Task Manager's Details tab shows them (the lists lower
    /// them and cut ".exe"): each is found by its own list. The look-alikes it names are
    /// found by none, nor are the names no list may take (generic ones, and those only
    /// a program's folder could tell).
    #[test]
    fn the_makers_programs_are_found_by_their_real_names() {
        type Clash = fn(&[String]) -> Vec<&'static str>;
        let lists: [(&str, Clash); 13] = [
            ("asus", asus_gpu_clash),
            ("gigabyte", gigabyte_gpu_clash),
            ("evga", evga_gpu_clash),
            ("galax", galax_gpu_clash),
            ("palit", palit_gpu_clash),
            ("asrock", asrock_gpu_clash),
            ("pny", pny_gpu_clash),
            ("msi", msi_gpu_clash),
            ("colorful", colorful_gpu_clash),
            ("zotac", zotac_gpu_clash),
            ("powercolor", powercolor_gpu_clash),
            ("sapphire", sapphire_gpu_clash),
            ("memory", dram_clash),
        ];
        let list = |key: &str| lists.iter().find(|(k, _)| *k == key).unwrap().1;
        // (list, process, program), by the page's sections.
        let found = [
            ("evga", "PrecisionX_x64.exe", "EVGA Precision X1"),
            ("evga", "PrecisionXServer.exe", "EVGA Precision X1"),
            ("evga", "LEDSync.exe", "EVGA LED Sync"),
            ("galax", "Xtreme Tuner.exe", "Xtreme Tuner"),
            ("galax", "XtremeTuner Plus.exe", "Xtreme Tuner"),
            ("palit", "ThPanel.exe", "ThunderMaster"),
            ("palit", "THPanel.exe", "ThunderMaster"),
            ("palit", "TBPanel.exe", "EXPERTool"),
            ("palit", "VelocityX.exe", "PNY VelocityX"),
            ("pny", "VelocityX.exe", "PNY VelocityX"),
            ("colorful", "iGameCenter.exe", "iGame Center"),
            ("colorful", "iGameCenter.Service.exe", "iGame Center"),
            ("colorful", "iGameCenter.Update.exe", "iGame Center"),
            ("colorful", "iGC.Lite.exe", "iGame Center"),
            ("colorful", "iGame.DynamikLight.exe", "iGame Center"),
            ("colorful", "iGame.LightingService.exe", "iGame Center"),
            ("zotac", "FireStorm.exe", "Zotac FireStorm"),
            ("powercolor", "PowerColor_Keystone.exe", "PowerColor Keystone"),
            ("powercolor", "Keystone.exe", "PowerColor Keystone"),
            ("powercolor", "DevilZone.exe", "PowerColor Keystone"),
            ("asrock", "AsrPolychromeRGB.exe", "ASRock Polychrome"),
            ("asrock", "PolychromeLauncher.exe", "ASRock Polychrome"),
            ("memory", "AsrPolychromeRGB.exe", "ASRock Polychrome"),
            ("memory", "PolychromeLauncher.exe", "ASRock Polychrome"),
            ("sapphire", "TRIXX.exe", "Sapphire TriXX"),
            ("memory", "FuryControllerService.exe", "Kingston FURY CTRL"),
            ("memory", "TT RGB Plus.exe", "TT RGB Plus"),
            ("memory", "ArmouryCrate.exe", "Armoury Crate"),
            ("memory", "ArmouryCrate.Service.exe", "Armoury Crate"),
            ("memory", "ArmouryCrate.UserSessionHelper.exe", "Armoury Crate"),
            ("memory", "LightingService.exe", "Armoury Crate"),
            ("memory", "AacKingstonDramHal_x64.exe", "Armoury Crate"),
            ("memory", "AacKingstonDramHal_x86.exe", "Armoury Crate"),
            ("memory", "MSI.CentralServer.exe", "MSI Mystic Light"),
            ("memory", "LEDKeeper2.exe", "MSI Mystic Light"),
            ("memory", "LightKeeperService.exe", "MSI Mystic Light"),
            ("msi", "LEDKeeper2.exe", "MSI Mystic Light"),
            ("msi", "LightKeeperService.exe", "MSI Mystic Light"),
        ];
        for (key, process, program) in found {
            assert_eq!(list(key)(&[process.to_string()]), [program], "{process} in the {key} list");
        }
        let never = [
            "Firestorm-Releasex64.exe", "Firestorm-Release.exe", "FirestormLauncher.exe", "KeystoneSomething.exe",
            "GamingServices.exe", "GamingServicesNet.exe", "Gaming.exe", "hid.exe", "Blitz.exe", "service.exe",
            "gcc.exe", "portal2.exe", "XtuService.exe", "AsrXTU.exe", "FrameView_x64.exe", "PresentMon_x64.exe",
            "DtsHPXV2Apo4Service.exe", "AacSetup.exe", "AacSetupAIO.exe",
        ];
        for process in never {
            for (key, clash) in &lists {
                assert!(clash(&[process.to_string()]).is_empty(), "{process} in the {key} list");
            }
        }
    }

    /// G.Skill's and T-Force's programs by their folders, through the lister's seam
    /// (the path and "Installed apps" are made up): no real process is looked at.
    #[test]
    fn g_skills_and_t_forces_programs_are_found_by_their_folders() {
        let clash = |name: &str, path: Option<&str>, installed: bool| {
            let path = path.map(str::to_string);
            dram_clash(&named_by_folder(vec![(7, name.to_string())], |_| path.clone(), || installed))
        };
        let gskill = r"C:\Program Files (x86)\G.SKILL\Trident Z Lighting Control";
        assert_eq!(clash("hid.exe", Some(&format!(r"{gskill}\hid.exe")), false), [GSKILL_APP]);
        assert_eq!(clash("Gaming.exe", Some(&format!(r"{gskill}\Gaming.exe")), false), [GSKILL_APP]);
        // Another drive, other letter cases, the system's own form of the path.
        let shouting = r"D:\PROGRAM FILES (X86)\g.skill\TRIDENT Z LIGHTING CONTROL\HID.EXE";
        assert_eq!(clash("HID.EXE", Some(shouting), false), [GSKILL_APP]);
        let device = r"\Device\HarddiskVolume3\Program Files (x86)\G.SKILL\Trident Z Lighting Control\Gaming.exe";
        assert_eq!(clash("Gaming.exe", Some(device), false), [GSKILL_APP]);
        // Elsewhere: nobody's, installed or not.
        assert!(clash("hid.exe", Some(r"C:\Program Files\Another Maker\hid.exe"), true).is_empty());
        assert!(clash("Gaming.exe", Some(r"C:\Games\Gaming.exe"), true).is_empty());
        // Microsoft's Gaming Services, even in that folder: not one of the names.
        assert!(clash("GamingServices.exe", Some(&format!(r"{gskill}\GamingServices.exe")), true).is_empty());
        // T-Force Blitz under Team Group Inc; the Blitz.gg app isn't it.
        let tforce = r"C:\Program Files (x86)\Team Group Inc\TeamGroup\Blitz.exe";
        assert_eq!(clash("Blitz.exe", Some(tforce), false), [TFORCE_APP]);
        assert_eq!(clash("blitz.exe", Some(r"E:\team group inc\teamgroup\BLITZ.EXE"), false), [TFORCE_APP]);
        assert!(clash("Blitz.exe", Some(r"C:\Users\Jo\AppData\Local\Programs\Blitz\Blitz.exe"), true).is_empty());
        // A path that can't be read: G.Skill's names by its "Installed apps" entry,
        // Blitz.exe never.
        assert_eq!(clash("hid.exe", None, true), [GSKILL_APP]);
        assert_eq!(clash("Gaming.exe", None, true), [GSKILL_APP]);
        assert!(clash("hid.exe", None, false).is_empty());
        assert!(clash("Blitz.exe", None, true).is_empty());

        // Only these names are looked at, and "Installed apps" at most once, only for a
        // path that can't be read.
        let looked = std::cell::RefCell::new(Vec::new());
        let asked = std::cell::Cell::new(0);
        let processes = ["explorer.exe", "hid.exe", "Gaming.exe", "OpenRGB.exe", "Blitz.exe", "GamingServices.exe"];
        let names = named_by_folder(
            processes.iter().enumerate().map(|(i, n)| (i as u32, n.to_string())).collect(),
            |pid| {
                looked.borrow_mut().push(pid);
                None
            },
            || {
                asked.set(asked.get() + 1);
                true
            },
        );
        assert_eq!(*looked.borrow(), [1, 2, 4]);
        assert_eq!(asked.get(), 1);
        assert_eq!(
            names,
            [
                "explorer.exe",
                r"\g.skill\trident z lighting control\hid",
                r"\g.skill\trident z lighting control\gaming",
                "OpenRGB.exe",
                "Blitz.exe",
                "GamingServices.exe",
            ]
        );
        assert_eq!(dram_clash(&names), ["OpenRGB", GSKILL_APP]);
        let path = || Some(tforce.to_string());
        assert_eq!(with_folder("Blitz.exe", path, || panic!("a path is known")).as_deref(), Some(r"\team group inc\blitz"));
        assert_eq!(with_folder("OpenRGB.exe", || panic!("not a folder's name"), || panic!()), None);

        // Only the memory list takes these names; the cards' don't.
        type Clash = fn(&[String]) -> Vec<&'static str>;
        let cards: [Clash; 12] = [
            asus_gpu_clash, gigabyte_gpu_clash, evga_gpu_clash, galax_gpu_clash, palit_gpu_clash, asrock_gpu_clash,
            pny_gpu_clash, msi_gpu_clash, colorful_gpu_clash, zotac_gpu_clash, powercolor_gpu_clash,
            sapphire_gpu_clash,
        ];
        for name in [r"\g.skill\trident z lighting control\hid", r"\team group inc\blitz"] {
            assert!(cards.iter().all(|clash| clash(&[name.to_string()]).is_empty()), "{name}");
        }
    }

    #[test]
    fn whole_names_are_lower_case_prefixes_of_the_lists() {
        let all: Vec<&str> = [
            EVGA_GPU_CONFLICTS, GALAX_GPU_CONFLICTS, PALIT_GPU_CONFLICTS, ASROCK_GPU_CONFLICTS, PNY_GPU_CONFLICTS,
            MSI_GPU_CONFLICTS, COLORFUL_GPU_CONFLICTS, ZOTAC_GPU_CONFLICTS, POWERCOLOR_GPU_CONFLICTS,
            SAPPHIRE_GPU_CONFLICTS, GIGABYTE_GPU_CONFLICTS, DRAM_CONFLICTS,
        ]
        .iter()
        .flat_map(|list| list.iter().flat_map(|(_, prefixes)| prefixes.iter().copied()))
        .collect();
        for w in WHOLE_NAMES {
            assert!(all.contains(w), "{w}");
            assert_eq!(w.to_ascii_lowercase(), *w);
        }
        assert!(is_named("keystone", "keystone") && !is_named("keystone2", "keystone"));
        assert!(is_named("precisionxserver", "precisionx"));
    }
}
