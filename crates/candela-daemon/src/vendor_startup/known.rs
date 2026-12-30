//! Which watched program an autostart entry belongs to: by the folder its program
//! is installed in, else by the program file's name, as section 5.1 of
//! docs/protocols/windows-autostart.md says (names of Run values and tasks alone
//! are never enough: programs rename them, users name their own tasks). The facts
//! per program are that description's sections 7.1 to 7.24; parts several
//! programs share are section 9.1, Windows' own parts 9.2.
//!
//! Programs the description knows nothing about (T-Force Blitz, ASTRO Command
//! Center, DeepCool's apps; section 7.11, 7.16 to 7.18) have no row: nothing is
//! matched to them rather than a guess.

use std::collections::BTreeMap;

/// Environment variables by upper-case name, for expanding `%VAR%` in commands
/// and for the folders programs install under.
pub type Env = BTreeMap<String, String>;

/// What Candela knows about where one watched program starts from.
pub struct Program {
    /// Its name in `vendors.rs`.
    pub app: &'static str,
    /// Folders it installs into, below one of [`ROOTS`] (any case).
    pub folders: &'static [&'static str],
    /// Its program files' names (any case).
    pub files: &'static [&'static str],
    /// Its Windows services' names, as the description gives them.
    pub services: &'static [&'static str],
    /// Its Store apps' package family names (`<name>_<publisher id>`, any case),
    /// whose startup tasks are its own.
    pub packages: &'static [&'static str],
    /// What may stop working while it doesn't start (section 9.3), for the
    /// confirmation.
    pub warning: Option<&'static str>,
}

/// The environment variables of the folders programs install under.
const ROOTS: &[&str] = &["PROGRAMFILES", "PROGRAMFILES(X86)", "PROGRAMW6432", "LOCALAPPDATA", "APPDATA"];

pub const PROGRAMS: &[Program] = &[
    // 7.1. The service's file name comes from one catalogue (14.7).
    Program {
        app: "L-Connect",
        folders: &["L-Connect 3"],
        files: &["L-Connect 3.exe", "L-Connect-Service.exe"],
        services: &[],
        packages: &[],
        warning: Some("Without L-Connect’s service, Lian Li fans may run at full speed."),
    },
    // 7.2.
    Program {
        app: "iCUE",
        // Where Candela also looks for Silicon Labs' library (the AXi power supplies).
        folders: candela_drivers::usbxpress::ICUE_FOLDERS,
        files: &[
            "iCUE Launcher.exe",
            "Corsair.Service.exe",
            "CueLLAccessService.exe",
            "CorsairCpuIdService.exe",
            "iCUEDevicePluginHost.exe",
            "iCUEUpdateService.exe",
        ],
        services: &[
            "CorsairService",
            "CorsairLLAService",
            "CorsairCpuIdService",
            "iCUEDevicePluginHost",
            "iCUEUpdateService",
            "CorsairDeviceListerService",
            "CorsairUniwillService",
        ],
        packages: &[],
        warning: Some(
            "iCUE’s services also run Corsair coolers’ fans and screens, iCUE may not open without them, and its update service gets no updates.",
        ),
    },
    // 7.3. Only the parts the description ties to Armoury Crate and Aura by their
    // folder or file; ASUS's other services and tools (AXSP, ROG Live, the
    // certificate and update services, the driver tools) are shared parts in
    // [`SHARED`] (question 14 there). The Store part: the description has the app
    // as a Store app but not its package (question 8); the owner's PC (listing of
    // 2026-12-19) has Armoury Crate and AURA Creator as these two packages. Its
    // startup tasks are only shown, as every Store app's (question 4).
    Program {
        app: "Armoury Crate / Aura",
        folders: &[
            r"ASUS\ARMOURY CRATE Lite Service",
            r"ASUS\ARMOURY CRATE Service",
            "LightingService",
            r"ASUS\AsusFanControlService",
            r"ASUS\ArmouryDevice",
        ],
        files: &[
            "ArmouryCrate.Service.exe",
            "LightingService.exe",
            "ArmouryCrate.UserSessionHelper.exe",
            "asus_framework.exe",
        ],
        services: &["ArmouryCrateService", "ArmouryCrateSEService", "LightingService", "AsusFanControlService"],
        packages: &["B9ECED6F.ArmouryCrate_qmba6cd70vzyy", "B9ECED6F.AURACreator_qmba6cd70vzyy"],
        warning: Some(
            "FanXpert’s service runs the motherboard’s fans, and Armoury Crate may not open while its services don’t run.",
        ),
    },
    // 7.4.
    Program {
        app: "Logitech G HUB",
        folders: &["LGHUB"],
        files: &["lghub.exe", "lghub_agent.exe", "lghub_updater.exe"],
        services: &["LGHUBUpdaterService"],
        packages: &[],
        warning: Some("G HUB needs its updater service to open, and gets no updates without it."),
    },
    // 7.5.
    Program {
        app: "Logitech Gaming Software",
        folders: &["Logitech Gaming Software"],
        files: &["LCore.exe"],
        services: &[],
        packages: &[],
        warning: None,
    },
    // 7.6. Razer's shared services and the Chroma SDK are in [`SHARED`].
    Program {
        app: "Razer Synapse",
        folders: &[r"Razer\Synapse3", r"Razer\RazerAppEngine"],
        files: &["Razer Synapse 3.exe", "Razer Synapse Service.exe", "RazerAppEngine.exe"],
        services: &["Razer Synapse Service"],
        packages: &[],
        warning: None,
    },
    // 7.7.
    Program {
        app: "NZXT CAM",
        folders: &["NZXT CAM"],
        files: &["NZXT CAM.exe"],
        services: &[],
        packages: &[],
        warning: None,
    },
    // 7.8, with the program names of docs/protocols/hyperx-headsets.md.
    Program {
        app: "HyperX NGENUITY",
        folders: &[],
        files: &["NGenuity2.exe", "NGenuity2Helper.exe"],
        services: &[],
        packages: &[],
        warning: None,
    },
    // 7.9: `HID.exe` alone is far too common a name, so only its folder.
    Program {
        app: "G.Skill Trident Z Lighting Control",
        folders: &[r"G.SKILL\Trident Z Lighting Control"],
        files: &[],
        services: &[],
        packages: &[],
        warning: None,
    },
    // 7.10.
    Program {
        app: "Kingston FURY CTRL",
        folders: &["Kingston FURY"],
        files: &["FuryControllerService.exe"],
        services: &[],
        packages: &[],
        warning: None,
    },
    // 7.12.
    Program {
        app: "MSI Mystic Light",
        folders: &[r"MSI\MSI Center"],
        files: &["MSI_Central_Service.exe", "Mystic_Light_Service.exe", "LightKeeperService.exe", "LEDKeeper2.exe"],
        services: &["MSI_Center_Service", "Mystic_Light_Service", "LightKeeperService"],
        packages: &[],
        // Its whole folder: Mystic Light is a part of MSI Center (question 15 there).
        warning: Some("MSI Center’s other parts (its other modules) don’t start with Windows either."),
    },
    // 7.13. Its firmware-installed programs are never matched ([`NEVER`]).
    Program {
        app: "Gigabyte Control Center / RGB Fusion",
        folders: &["GIGABYTE"],
        files: &[],
        services: &["EasyTuneEngineService", "AorusLcdService", "GBTECService", "OCButtonService"],
        packages: &[],
        warning: Some("Without EasyTune’s service the fans follow the BIOS."),
    },
    // 7.14.
    Program {
        app: "ASRock Polychrome",
        folders: &[r"ASRock Utility\ASRRGBLED"],
        files: &[],
        services: &[],
        packages: &[],
        warning: None,
    },
    // 7.15. The HWiNFO it bundles is never matched: HWiNFO is a program of its
    // own, and one of Candela's sensor sources.
    Program {
        app: "TRCC (Thermalright)",
        folders: &[],
        files: &["TRCC.exe", "USBLCD.exe", "USBLCDNEW.exe"],
        services: &[],
        packages: &[],
        warning: None,
    },
    // 7.19, with the program name of docs/protocols/roccat.md.
    Program {
        app: "Turtle Beach Swarm II",
        folders: &[],
        files: &["Turtle Beach Swarm II.exe"],
        services: &[],
        packages: &[],
        warning: None,
    },
    // 7.20.
    Program {
        app: "ROCCAT Swarm",
        folders: &[r"ROCCAT\ROCCAT Swarm"],
        files: &["ROCCAT_Swarm_Monitor.exe", "ROCCAT_Swarm.exe"],
        services: &[],
        packages: &[],
        warning: None,
    },
    // 7.21. A logon task the user made for it is found by its program.
    Program {
        app: "SignalRGB",
        folders: &["VortxEngine"],
        files: &["SignalRgbLauncher.exe", "SignalRgb.exe"],
        services: &[],
        packages: &[],
        warning: None,
    },
    // 7.22. Its charge-limit task stays on ([`kept_for_battery`]).
    Program {
        app: "G-Helper",
        folders: &[],
        files: &["GHelper.exe"],
        services: &[],
        packages: &[],
        warning: None,
    },
    // 7.23.
    Program {
        app: "OpenRGB",
        folders: &[],
        files: &["OpenRGB.exe"],
        services: &[],
        packages: &[],
        warning: None,
    },
    // 7.24 and vendors.rs.
    Program {
        app: "WireView (Thermal Grizzly)",
        folders: &[],
        files: &["WireView2.exe"],
        services: &[],
        packages: &[],
        warning: None,
    },
];

/// A part several programs use (section 9.1): shown with each of them, switched
/// by none of them alone.
pub struct Shared {
    pub what: &'static str,
    pub folders: &'static [&'static str],
    /// A folder anywhere below [`ROOTS`] whose name starts with this.
    pub folder_prefix: Option<&'static str>,
    pub files: &'static [&'static str],
    /// `files` count only inside `folders`.
    pub files_in_folders: bool,
    pub services: &'static [&'static str],
    /// Store apps' package family names, as for [`Program::packages`].
    pub packages: &'static [&'static str],
    /// The programs that use it, watched or not.
    pub with: &'static [&'static str],
    /// The user may still choose to turn it off with one of `with`, entry by
    /// entry; it is never part of turning a program off by default.
    pub opt_in: bool,
}

/// Words for ASUS's parts that other ASUS programs use too (section 7.3,
/// question 14): Armoury Crate is one of them.
const ASUS_TOO: &[&str] = &["Armoury Crate / Aura", "other ASUS programs"];

pub const SHARED: &[Shared] = &[
    Shared {
        what: "Corsair Device Control Service",
        folders: &[r"Corsair\Corsair Device Control Service"],
        folder_prefix: None,
        files: &["CorsairDeviceControlService.exe"],
        files_in_folders: false,
        services: &["CorsairDeviceControlService"],
        packages: &[],
        with: &["iCUE", "Gigabyte Control Center / RGB Fusion"],
        opt_in: false,
    },
    Shared {
        what: "ENE’s lighting parts",
        folders: &["ENE"],
        folder_prefix: Some("aac_"),
        files: &[],
        files_in_folders: false,
        services: &[],
        packages: &[],
        with: &["Armoury Crate / Aura", "Gigabyte Control Center / RGB Fusion", "memory makers’ apps"],
        opt_in: false,
    },
    // The Store package of ASUS's Aura lighting layer (the owner's PC, 2026-12-19):
    // another publisher than Armoury Crate's packages, so it comes with a driver,
    // and section 9.1 has the Aac lighting parts as shared.
    Shared {
        what: "ASUS’s Ambient lighting part (Store app)",
        folders: &[],
        folder_prefix: None,
        files: &[],
        files_in_folders: false,
        services: &[],
        packages: &["ASUSAmbientHAL64_ecvjzhf6c4w7r"],
        with: &["Armoury Crate / Aura", "Gigabyte Control Center / RGB Fusion", "memory makers’ apps"],
        opt_in: false,
    },
    // Section 7.3 lists these with Armoury Crate; question 14 leaves open whether
    // ASUS's other programs use them, so they are shared, and switched only when
    // the user picks them.
    Shared {
        what: "ASUS’s background services",
        folders: &[r"ASUS\AXSP", r"ASUS\ROG Live Service"],
        folder_prefix: None,
        files: &["atkexComSvc.exe", "ROGLiveService.exe"],
        files_in_folders: false,
        services: &["asComSvc", "AsusCertService", "GameSDK Service", "ROG Live Service", "AsusROGLSLService"],
        packages: &[],
        with: ASUS_TOO,
        opt_in: true,
    },
    // ASUS's updater (section 7.3 and 9.3): its tasks and services run
    // `AsusUpdate.exe`; `AsusUpdateCheck.exe` is in Windows' folder, a named
    // exception of [`IN_WINDOWS`]. Off, ASUS's programs get no fixes either.
    Shared {
        what: "ASUS’s updater",
        folders: &[r"ASUS\Update"],
        folder_prefix: None,
        files: &["AsusUpdate.exe", "AsusUpdateCheck.exe"],
        files_in_folders: false,
        services: &["asus", "asusm", "AsusUpdateCheck"],
        packages: &[],
        with: ASUS_TOO,
        opt_in: true,
    },
    // Not in the description; on the owner's PC (2026-12-19) as `\ASUS\` tasks.
    // ASUS's driver installer and board manager serve every ASUS board tool,
    // so they are treated as question 14's parts.
    Shared {
        what: "ASUS’s driver tools",
        folders: &[r"ASUS\AsusDriverHub", r"ASUS\AsusMBManager"],
        folder_prefix: None,
        files: &[],
        files_in_folders: false,
        services: &[],
        packages: &[],
        with: ASUS_TOO,
        opt_in: true,
    },
    Shared {
        what: "Razer Chroma SDK",
        folders: &["Razer Chroma SDK"],
        folder_prefix: None,
        files: &["RzSDKServer.exe", "RzSDKService.exe", "RzChromaStreamServer.exe"],
        files_in_folders: false,
        services: &["Razer Chroma SDK Server", "Razer Chroma SDK Service", "Razer Chroma Stream Server"],
        packages: &[],
        with: &["Razer Synapse", "games with Razer Chroma", "Candela’s Chroma stand-in"],
        opt_in: false,
    },
    // Razer Central and the game manager: the description lists them with Synapse
    // 3, but they sit in Razer's shared services folder, which Razer's other
    // programs may use too (question 13 there).
    Shared {
        what: "Razer’s shared services",
        folders: &[r"Razer\Razer Services"],
        folder_prefix: None,
        files: &[],
        files_in_folders: false,
        services: &["RzActionSvc", "Razer Game Manager Service"],
        packages: &[],
        with: &["Razer Synapse", "other Razer programs"],
        opt_in: false,
    },
    Shared {
        what: "an older ASUS lighting service",
        folders: &[],
        folder_prefix: None,
        files: &["lightservice.exe"],
        files_in_folders: false,
        services: &["AsLedService"],
        packages: &[],
        with: &["G.Skill Trident Z Lighting Control", "Armoury Crate / Aura"],
        opt_in: false,
    },
    Shared {
        what: "the OpenRGB inside L-Connect 3",
        folders: &["L-Connect 3"],
        folder_prefix: None,
        files: &["OpenRGB.exe"],
        files_in_folders: true,
        services: &[],
        packages: &[],
        with: &["L-Connect", "OpenRGB"],
        opt_in: false,
    },
];

/// A program in Windows' own folder that is a watched program's part after all:
/// a named exception to "inside Windows is nobody's" (section 9.2).
pub struct InWindows {
    /// The folder below Windows' folder it is in, or whose name starts with
    /// this (a driver package's folder ends in a hash).
    pub below: &'static str,
    pub file: &'static str,
    /// Its service's name.
    pub service: Option<&'static str>,
    /// Shown with this program but never switched: installed with a driver
    /// package, which section 9.2 has as Windows' part.
    pub driver: Option<(&'static str, &'static str)>,
}

pub const IN_WINDOWS: &[InWindows] = &[
    // Section 7.3 names it, in System32, as one of ASUS's services: a part of
    // "ASUS's updater" in [`SHARED`].
    InWindows { below: "system32", file: "AsusUpdateCheck.exe", service: Some("AsusUpdateCheck"), driver: None },
    // Not in the description; on the owner's PC (2026-12-19) a Manual service
    // in the driver store that can download Armoury Crate again. Section 9.2
    // has driver-store services as Windows' parts, so it is shown, not switched.
    InWindows {
        below: r"system32\driverstore\filerepository\rogms.inf_",
        file: "ArmouryLiveUpdate.exe",
        service: Some("ArmouryCrateDownloadTool"),
        driver: Some(("Armoury Crate / Aura", "ASUS’s Armoury Crate download tool, installed with a driver")),
    },
];

/// Programs never matched: those a motherboard's firmware installs (section 11)
/// and Candela's own.
const NEVER: &[&str] = &[
    "GigabyteUpdateService.exe",
    "GigabyteDownloadAssistant.exe",
    "wpbbin.exe",
    "candela.exe",
    "candelaw.exe",
    "candela-app.exe",
];

/// Whom an entry belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Owner {
    /// No watched program, or a part that is never touched (Windows', a
    /// driver's, the firmware's, Candela's).
    Nobody,
    Program(&'static str),
    /// Used by several programs: `what`, and who uses it; `opt_in` as
    /// [`Shared::opt_in`].
    Shared { what: &'static str, with: Vec<&'static str>, opt_in: bool },
    /// A program's part that came with a driver package ([`InWindows::driver`]):
    /// shown with it, never switched.
    Driver { what: &'static str, app: &'static str },
}

/// `%NAME%` replaced by the variable's value (any case); unknown ones stay.
pub fn expand(text: &str, env: &Env) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => {
                let name = &after[..end];
                match env.get(&name.to_uppercase()) {
                    Some(v) => {
                        out.push_str(v);
                        rest = &after[end + 1..];
                    }
                    None => {
                        // Left as it is; its closing `%` may open the next one.
                        out.push('%');
                        out.push_str(name);
                        rest = &after[end..];
                    }
                }
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The program a command line starts: the quoted first part, else everything up
/// to the first `.exe` that ends a word (Run values with spaces in an unquoted
/// path), else the first word.
pub fn program_of(command: &str) -> String {
    let c = command.trim();
    if let Some(quoted) = c.strip_prefix('"') {
        return quoted.split('"').next().unwrap_or("").to_string();
    }
    let lower = c.to_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find(".exe") {
        let end = from + at + 4;
        if lower[end..].chars().next().is_none_or(char::is_whitespace) {
            return c[..end].to_string();
        }
        from = end;
    }
    c.split_whitespace().next().unwrap_or("").to_string()
}

/// A path as compared: lower case, backslashes, no doubled or trailing ones.
fn norm(path: &str) -> String {
    let p = path.trim().trim_matches('"').replace('/', "\\").to_lowercase();
    let mut out = String::with_capacity(p.len());
    for ch in p.chars() {
        if ch == '\\' && out.ends_with('\\') && out.len() > 1 {
            continue;
        }
        out.push(ch);
    }
    out.trim_end_matches('\\').to_string()
}

/// The folders programs install under, as compared.
fn roots(env: &Env) -> Vec<String> {
    let mut out: Vec<String> = ROOTS.iter().filter_map(|r| env.get(*r)).map(|v| norm(v)).filter(|v| !v.is_empty()).collect();
    out.dedup();
    out
}

/// Windows' own folder, where its parts and drivers' programs live (section 9.2).
fn windows_dir(env: &Env) -> String {
    env.get("SYSTEMROOT").or_else(|| env.get("WINDIR")).map(|v| norm(v)).unwrap_or_else(|| r"c:\windows".into())
}

/// A folder's name without Windows' duplicate suffix: `corsair icue5 software
/// (1)` is `corsair icue5 software` (a second install next to the first).
fn base_name(part: &str) -> &str {
    let Some(open) = part.strip_suffix(')').and_then(|p| p.rfind(" (").map(|i| (i, p))) else {
        return part;
    };
    let (at, p) = open;
    let digits = &p[at + 2..];
    if !digits.is_empty() && digits.len() <= 3 && digits.bytes().all(|b| b.is_ascii_digit()) {
        &part[..at]
    } else {
        part
    }
}

/// Whether `path` (as [`norm`] gives it) is in `folder` below one of `roots`;
/// each folder name of `path` may carry Windows' duplicate suffix.
fn in_folder(path: &str, folder: &str, roots: &[String]) -> bool {
    let folder = norm(folder);
    let want: Vec<&str> = folder.split('\\').collect();
    roots.iter().any(|r| {
        let Some(rest) = path.strip_prefix(&format!("{r}\\")) else {
            return false;
        };
        let parts: Vec<&str> = rest.split('\\').collect();
        // The folders, then at least the file.
        parts.len() > want.len() && want.iter().zip(&parts).all(|(w, p)| w == p || *w == base_name(p))
    })
}

/// Whether `path` is in a folder below one of `roots` whose name starts with
/// `prefix`.
fn in_prefixed_folder(path: &str, prefix: &str, roots: &[String]) -> bool {
    roots.iter().any(|r| {
        path.strip_prefix(&format!("{r}\\"))
            .is_some_and(|rest| rest.split('\\').rev().skip(1).any(|part| part.starts_with(prefix)))
    })
}

fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

fn has(list: &[&str], name: &str) -> bool {
    list.iter().any(|x| x.eq_ignore_ascii_case(name))
}

/// The named exception of [`IN_WINDOWS`] that `path` (inside Windows' folder
/// `windows`, as [`norm`] gives both) or service `service` is.
fn in_windows(path: &str, service: &str, windows: &str) -> Option<&'static InWindows> {
    IN_WINDOWS.iter().find(|w| {
        let file = file_name(path).eq_ignore_ascii_case(w.file)
            && path.strip_prefix(&format!("{windows}\\")).is_some_and(|rest| {
                let folder = rest.rsplit_once('\\').map_or("", |(f, _)| f);
                let below = w.below.to_lowercase();
                folder == below || (below.ends_with('_') && folder.starts_with(&below) && !folder[below.len()..].contains('\\'))
            });
        file || (path.is_empty() && w.service.is_some_and(|s| s.eq_ignore_ascii_case(service)))
    })
}

/// The owner of an entry that starts `program` (a path, environment variables
/// not yet expanded; empty when unknown), or that is Windows service `service`.
#[cfg(test)]
pub fn owner(program: &str, service: Option<&str>, env: &Env) -> Owner {
    owner_of(program, service, None, env)
}

/// As [`owner`], for a Store app's startup task of package family `package`
/// too: the package decides before its program does.
pub fn owner_of(program: &str, service: Option<&str>, package: Option<&str>, env: &Env) -> Owner {
    if let Some(family) = package.filter(|p| !p.is_empty()) {
        if let Some(part) = SHARED.iter().find(|s| has(s.packages, family)) {
            return Owner::Shared { what: part.what, with: part.with.to_vec(), opt_in: part.opt_in };
        }
        if let Some(p) = PROGRAMS.iter().find(|p| has(p.packages, family)) {
            return Owner::Program(p.app);
        }
    }
    let path = norm(&expand(program, env));
    if path.is_empty() && service.is_none() {
        return Owner::Nobody;
    }
    let windows = windows_dir(env);
    let service = service.unwrap_or("");
    if !path.is_empty() && (path == windows || path.starts_with(&format!("{windows}\\"))) {
        match in_windows(&path, service, &windows) {
            Some(InWindows { driver: Some((app, what)), .. }) => return Owner::Driver { what, app },
            // Matched below by its file name.
            Some(_) => {}
            None => return Owner::Nobody,
        }
    } else if path.is_empty()
        && let Some(InWindows { driver: Some((app, what)), .. }) = in_windows(&path, service, &windows)
    {
        return Owner::Driver { what, app };
    }
    let file = file_name(&path);
    if has(NEVER, file) {
        return Owner::Nobody;
    }
    let roots = roots(env);
    for part in SHARED {
        let folder = part.folders.iter().any(|f| in_folder(&path, f, &roots))
            || part.folder_prefix.is_some_and(|p| in_prefixed_folder(&path, p, &roots));
        let named = has(part.files, file);
        let hit = if part.files_in_folders { folder && named } else { folder || named };
        if hit || (!service.is_empty() && has(part.services, service)) {
            return Owner::Shared { what: part.what, with: part.with.to_vec(), opt_in: part.opt_in };
        }
    }
    // The folder first: makers share file names (section 5.1).
    let by_folder: Vec<&'static str> = PROGRAMS
        .iter()
        .filter(|p| p.folders.iter().any(|f| in_folder(&path, f, &roots)))
        .map(|p| p.app)
        .collect();
    let found = if by_folder.is_empty() {
        PROGRAMS
            .iter()
            .filter(|p| (!file.is_empty() && has(p.files, file)) || (!service.is_empty() && has(p.services, service)))
            .map(|p| p.app)
            .collect()
    } else {
        by_folder
    };
    match found.as_slice() {
        [] => Owner::Nobody,
        [one] => Owner::Program(one),
        many => Owner::Shared { what: "a part of several programs", with: many.to_vec(), opt_in: false },
    }
}

/// Whether Candela knows where `app` starts from.
pub fn program(app: &str) -> Option<&'static Program> {
    PROGRAMS.iter().find(|p| p.app == app)
}

/// G-Helper's charge-limit task (section 7.22): it sets the battery's charge
/// limit at every start of Windows, so it stays on (section 9.3).
pub fn kept_for_battery(app: &str, name: &str, command: &str) -> bool {
    if app != "G-Helper" {
        return false;
    }
    let task = name.rsplit('\\').next().unwrap_or(name);
    task.eq_ignore_ascii_case("GHelperCharge")
        || command.split_whitespace().skip(1).any(|arg| arg.trim_matches('"').eq_ignore_ascii_case("charge"))
}

/// Candela's own entries (section 11): its Run values and login tasks.
pub fn candelas_own(name: &str) -> bool {
    let last = name.rsplit('\\').next().unwrap_or(name);
    let lower = last.to_lowercase();
    lower == "candela" || lower == "candela app" || (lower.starts_with("candela (") && lower.ends_with(')'))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn env() -> Env {
        [
            ("PROGRAMFILES", r"C:\Program Files"),
            ("PROGRAMFILES(X86)", r"C:\Program Files (x86)"),
            ("PROGRAMW6432", r"C:\Program Files"),
            ("LOCALAPPDATA", r"C:\Users\Jo\AppData\Local"),
            ("APPDATA", r"C:\Users\Jo\AppData\Roaming"),
            ("SYSTEMROOT", r"C:\Windows"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
    }

    #[test]
    fn every_program_is_a_watched_one() {
        let watched = crate::vendors::watched(&[], None);
        for p in PROGRAMS {
            assert!(watched.iter().any(|w| w.app == p.app), "{} is in vendors.rs", p.app);
        }
        for s in SHARED {
            for w in s.with {
                if PROGRAMS.iter().all(|p| p.app != *w) {
                    assert!(!watched.iter().any(|x| x.app == *w), "{w}: a watched program needs a row");
                }
            }
        }
    }

    #[test]
    fn golden_matching() {
        let env = env();
        // 13.9: a quoted program, then an argument; a moved install, by its file name.
        let cmd = r#""D:\Apps\Corsair\iCUE\iCUE Launcher.exe" --autorun"#;
        assert_eq!(program_of(cmd), r"D:\Apps\Corsair\iCUE\iCUE Launcher.exe");
        assert_eq!(owner(&program_of(cmd), None, &env), Owner::Program("iCUE"));
        // Expanded before matching.
        let cmd = r"%LOCALAPPDATA%\VortxEngine\SignalRgbLauncher.exe --silent";
        assert_eq!(owner(&program_of(cmd), None, &env), Owner::Program("SignalRGB"));
        // A COM action: Windows' own library, no program.
        assert_eq!(owner(r"C:\Windows\system32\pla.dll", None, &env), Owner::Nobody);
    }

    #[test]
    fn commands_give_their_program() {
        assert_eq!(program_of(r"C:\Program Files\LGHUB\lghub.exe --background"), r"C:\Program Files\LGHUB\lghub.exe");
        assert_eq!(program_of(r#""C:\Program Files\NZXT CAM\NZXT CAM.exe" --startup"#), r"C:\Program Files\NZXT CAM\NZXT CAM.exe");
        assert_eq!(program_of("notepad"), "notepad");
        assert_eq!(program_of(r"C:\a.exed\b.exe /x"), r"C:\a.exed\b.exe");
        assert_eq!(expand("%Unknown%\\x %% %APPDATA%", &env()), r"%Unknown%\x %% C:\Users\Jo\AppData\Roaming");
    }

    #[test]
    fn the_folder_comes_before_the_file_name() {
        let env = env();
        let p = |path: &str| owner(path, None, &env);
        assert_eq!(p(r"C:\Program Files\LGHUB\lghub.exe"), Owner::Program("Logitech G HUB"));
        assert_eq!(p(r"C:\Program Files (x86)\MSI\MSI Center\Mystic Light\LEDKeeper2.exe"), Owner::Program("MSI Mystic Light"));
        assert_eq!(p(r"C:\Program Files\Corsair\Corsair iCUE5 Software\clink\Corsair.Service.exe"), Owner::Program("iCUE"));
        // Only below the folders programs install under, not anywhere.
        assert_eq!(p(r"D:\Games\LGHUB\something.exe"), Owner::Nobody);
        // Another program with an iCUE-like name somewhere else isn't iCUE.
        assert_eq!(p(r"C:\Program Files\Other\iCUE.exe"), Owner::Nobody);
        // MSI Afterburner isn't MSI Center.
        assert_eq!(p(r"C:\Program Files (x86)\MSI Afterburner\MSIAfterburner.exe"), Owner::Nobody);
        // Razer Cortex isn't Synapse.
        assert_eq!(p(r"C:\Program Files (x86)\Razer\Razer Cortex\RazerCortex.exe"), Owner::Nobody);
        // HWiNFO, which TRCC bundles, is never TRCC's.
        assert_eq!(p(r"C:\TRCC\HWINFO.exe"), Owner::Nobody);
        assert_eq!(p(r"C:\TRCC\TRCC.exe"), Owner::Program("TRCC (Thermalright)"));
    }

    #[test]
    fn windows_firmware_and_candela_parts_are_nobodys() {
        let env = env();
        for path in [
            r"C:\Windows\System32\DriverStore\FileRepository\asussci2.inf_amd64_1\ArmouryCrate.Service.exe",
            r"C:\Windows\System32\CorsairGamingAudioCfgService64.exe",
            r"C:\Windows\System32\wpbbin.exe",
            r"C:\Program Files\GIGABYTE\Update\GigabyteUpdateService.exe",
            r"C:\Program Files\Candela\candela.exe",
        ] {
            assert_eq!(owner(path, None, &env), Owner::Nobody, "{path}");
        }
        // The named exceptions only, and only where they are named.
        assert_eq!(owner(r"C:\Windows\System32\AsusUpdate.exe", None, &env), Owner::Nobody);
        assert_eq!(owner(r"C:\Windows\SysWOW64\AsusUpdateCheck.exe", None, &env), Owner::Nobody);
        assert_eq!(
            owner(r"C:\Windows\System32\DriverStore\FileRepository\other.inf_amd64_1\ArmouryLiveUpdate.exe", None, &env),
            Owner::Nobody
        );
        assert_eq!(
            owner(r"C:\Windows\System32\DriverStore\FileRepository\rogms.inf_amd64_1\sub\ArmouryLiveUpdate.exe", None, &env),
            Owner::Nobody
        );
        // A service by its name, unless its program is Windows'.
        assert_eq!(owner(r"C:\Windows\System32\x.exe", Some("CorsairService"), &env), Owner::Nobody);
        assert_eq!(owner(r"C:\Somewhere\x.exe", Some("CorsairService"), &env), Owner::Program("iCUE"));
        assert!(candelas_own("Candela App") && candelas_own(r"\Candela (Jo)") && !candelas_own("CandelaX"));
    }

    #[test]
    fn shared_parts_belong_to_all_their_programs() {
        let env = env();
        let shared = |path: &str, service: Option<&str>| match owner(path, service, &env) {
            Owner::Shared { with, .. } => with,
            other => panic!("{path}: {other:?}"),
        };
        assert!(shared(r"C:\Program Files\Corsair\Corsair Device Control Service\bin\CorsairDeviceControlService.exe", None)
            .contains(&"iCUE"));
        assert!(shared(r"C:\Program Files (x86)\Razer Chroma SDK\bin\RzSDKService.exe", None).contains(&"Razer Synapse"));
        assert!(shared(r"C:\Program Files (x86)\Razer\Razer Services\Razer Central\RazerCentralService.exe", None)
            .contains(&"other Razer programs"));
        assert!(shared(r"C:\Program Files (x86)\ENE\Aac_ENE_DRAM\x.exe", None).len() >= 2);
        assert!(shared(r"C:\Program Files\x\Aac_ASUS_Ext\AacAmbient.exe", None).contains(&"Armoury Crate / Aura"));
        assert_eq!(shared(r"C:\Program Files\L-Connect 3\OpenRGB\OpenRGB.exe", None), ["L-Connect", "OpenRGB"]);
        // L-Connect's own program is L-Connect's, and OpenRGB elsewhere is OpenRGB's.
        assert_eq!(owner(r"C:\Program Files\L-Connect 3\L-Connect 3.exe", None, &env), Owner::Program("L-Connect"));
        assert_eq!(owner(r"C:\Tools\OpenRGB\OpenRGB.exe", None, &env), Owner::Program("OpenRGB"));
        assert!(shared("", Some("AsLedService")).contains(&"G.Skill Trident Z Lighting Control"));
    }

    #[test]
    fn a_duplicate_folder_matches_its_name() {
        let env = env();
        // The owner's iCUE: Windows put the second install into "... (1)".
        let launcher = r#""C:\Program Files\Corsair\Corsair iCUE5 Software (1)\iCUE Launcher.exe" --autorun"#;
        assert_eq!(owner(&program_of(launcher), None, &env), Owner::Program("iCUE"));
        // By its folder alone, not only by the launcher's file name.
        assert_eq!(owner(r"C:\Program Files\Corsair\Corsair iCUE5 Software (1)\other.exe", None, &env), Owner::Program("iCUE"));
        assert_eq!(owner(r"C:\Program Files\Corsair\Corsair iCUE5 Software (12)\clink\x.exe", None, &env), Owner::Program("iCUE"));
        assert_eq!(owner(r"C:\Program Files (x86)\LightingService (2)\x.exe", None, &env), Owner::Program("Armoury Crate / Aura"));
        // Anything else after the name is another folder.
        for path in [
            r"C:\Program Files\Corsair\Corsair iCUE5 Software (x)\other.exe",
            r"C:\Program Files\Corsair\Corsair iCUE5 Software Old\other.exe",
            r"C:\Program Files\Corsair\Corsair iCUE5 Software(1)\other.exe",
            r"C:\Program Files\Corsair\Corsair iCUE5 Software ()\other.exe",
        ] {
            assert_eq!(owner(path, None, &env), Owner::Nobody, "{path}");
        }
        assert_eq!(base_name("corsair icue5 software (1)"), "corsair icue5 software");
        assert_eq!(base_name("a (1234)"), "a (1234)");
        assert_eq!(base_name("(1)"), "(1)");
        assert_eq!(base_name("x (1)"), "x");
    }

    #[test]
    fn asus_parts_have_their_owners() {
        let env = env();
        let shared = |path: &str, service: Option<&str>| match owner(path, service, &env) {
            Owner::Shared { what, with, opt_in } => (what, with, opt_in),
            other => panic!("{path}: {other:?}"),
        };
        // Question 14's services and ASUS's driver tools: shared, and only switched
        // when the user picks them.
        for (path, service) in [
            (r"C:\Program Files\ASUS\ROG Live Service\ROGLiveService.exe", Some("ROG Live Service")),
            (r"C:\Program Files (x86)\ASUS\AXSP\5.00.06\atkexComSvc.exe", Some("asComSvc")),
            (r"C:\Program Files (x86)\ASUS\AsusCertService\AsusCertService.exe", Some("AsusCertService")),
            (r"C:\Windows\System32\AsusUpdateCheck.exe", Some("AsusUpdateCheck")),
            (r"C:\Program Files (x86)\ASUS\Update\AsusUpdate.exe", Some("asus")),
            (r"C:\Program Files (x86)\ASUS\Update\AsusUpdate.exe", Some("asusm")),
            (r"C:\Program Files (x86)\ASUS\AsusROGLSLService\x.exe", Some("AsusROGLSLService")),
            (r"C:\Program Files\ASUS\AsusMBManager\ASUS MB Manager.exe", None),
            (r"C:\Program Files\ASUS\AsusDriverHub\ADU.exe", None),
        ] {
            let (_, with, opt_in) = shared(path, service);
            assert!(opt_in && with.contains(&"Armoury Crate / Aura") && with.contains(&"other ASUS programs"), "{path}");
        }
        // A file called ADU.exe elsewhere is nobody's.
        assert_eq!(owner(r"C:\Program Files\Other\ADU.exe", None, &env), Owner::Nobody);
        // The download tool in the driver store: Armoury Crate's, shown only.
        let tool = r"C:\Windows\System32\DriverStore\FileRepository\rogms.inf_amd64_8b5c2e\ArmouryLiveUpdate.exe";
        assert!(matches!(owner(tool, Some("ArmouryCrateDownloadTool"), &env), Owner::Driver { app: "Armoury Crate / Aura", .. }));
        // The Store packages, by their family.
        let store = |family: &str| owner_of(r"C:\Program Files\WindowsApps\x\y.exe", None, Some(family), &env);
        assert_eq!(store("B9ECED6F.ArmouryCrate_qmba6cd70vzyy"), Owner::Program("Armoury Crate / Aura"));
        assert_eq!(store("b9eced6f.auracreator_qmba6cd70vzyy"), Owner::Program("Armoury Crate / Aura"));
        assert!(matches!(store("ASUSAmbientHAL64_ecvjzhf6c4w7r"), Owner::Shared { opt_in: false, .. }));
        assert_eq!(store("Microsoft.Todos_8wekyb3d8bbwe"), Owner::Nobody);
        // Armoury Crate's own service in the owner's folder spelling.
        assert_eq!(
            owner(r"C:\Program Files\ASUS\Armoury Crate Service\ArmouryCrate.Service.exe", Some("ArmouryCrateService"), &env),
            Owner::Program("Armoury Crate / Aura")
        );
        // The shared parts that were there before stay never switched.
        for s in SHARED {
            if !s.with.contains(&"other ASUS programs") {
                assert!(!s.opt_in, "{}", s.what);
            }
        }
    }

    #[test]
    fn g_helpers_charge_task_is_kept() {
        assert!(kept_for_battery("G-Helper", r"\GHelperCharge", r"C:\Tools\GHelper.exe charge"));
        assert!(kept_for_battery("G-Helper", r"\Other", r#""C:\Tools\GHelper.exe" charge"#));
        assert!(!kept_for_battery("G-Helper", r"\GHelper_S-1-5-21-1", r"C:\Tools\GHelper.exe"));
        assert!(!kept_for_battery("OpenRGB", r"\GHelperCharge", "x charge"));
    }
}
