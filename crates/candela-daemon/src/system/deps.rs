//! The drivers and programs Candela relies on, what each is needed for, whether it
//! is there, and how to get it. [`probe`] looks at the system (registry, files,
//! the sensor sources' state, the USB device list; nothing is opened) and
//! [`evaluate`] turns what it found into the list Settings → This PC shows. The
//! evaluation is pure, so every case is tested on any platform.

use super::install::{Method, methods};
use super::official;
use crate::state::{AppState, SourceStatus, lock};
use serde::Serialize;

/// The PawnIO package in winget, Windows' package manager.
pub const PAWNIO_PACKAGE: &str = "namazso.PawnIO";
/// The WebView2 Runtime's package in winget.
pub const WEBVIEW2_PACKAGE: &str = "Microsoft.EdgeWebView2Runtime";
/// The PawnIO module files the Windows build ships next to `candela.exe`.
pub const PAWNIO_MODULES: [&str; 5] =
    ["SmbusPIIX4.bin", "AMDFamily17.bin", "IntelMSR.bin", "LpcIO.bin", candela_smbus::nvidia_temps::MODULE_FILE];
/// The sensor source that reads the CPU temperature through PawnIO.
pub const CPU_SOURCE: &str = "CPU (PawnIO)";
/// The oldest PawnIO to keep: FACEIT's anti-cheat blocked 2.0.x (users were still
/// blocked after 2.1.0; 2.2.0's new certificate ended it), and 2.1.0 can crash
/// Windows 10 1809 to 1909 (fixed in 2.2.0). The modules
/// Candela ships use only what 2.0.0 already had, so older ones still work.
pub const PAWNIO_MIN: [u32; 3] = [2, 2, 0];
/// What the PawnIO row says once it is installed (since 2.1 it is a Plug and Play
/// device, which one user found can't be stopped as a service;
/// docs/guide/privacy-and-safety.md says more).
const PAWNIO_STAYS: &str = "It stays loaded until Windows restarts or you uninstall PawnIO.";
/// The oldest winget that still works: Microsoft retired older versions' servers.
pub const WINGET_MIN: [u32; 3] = [1, 6, 3482];

/// Whether version text (`"2.0.1.0"`, `"v1.9.25200"`) is below `min`; `None`
/// when it isn't a version.
pub fn version_below(text: &str, min: &[u32]) -> Option<bool> {
    let parts: Vec<u32> = text
        .trim()
        .trim_start_matches(['v', 'V'])
        .split('.')
        .map(|p| p.trim().parse().ok())
        .collect::<Option<_>>()?;
    if parts.is_empty() {
        return None;
    }
    let pad = |v: &[u32], i: usize| v.get(i).copied().unwrap_or(0);
    let n = parts.len().max(min.len());
    for i in 0..n {
        match pad(&parts, i).cmp(&pad(min, i)) {
            std::cmp::Ordering::Less => return Some(true),
            std::cmp::Ordering::Greater => return Some(false),
            std::cmp::Ordering::Equal => {}
        }
    }
    Some(false)
}

/// A web page about a dependency.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Link {
    pub label: &'static str,
    pub url: &'static str,
}

const fn link(label: &'static str, url: &'static str) -> Link {
    Link { label, url }
}

/// How the System page can install a dependency.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Install {
    /// The way tried first: `"direct"`, the maker's own installer, which Candela
    /// downloads and checks, or `"winget"`.
    pub method: Method,
    /// Every way it may take, in order: winget only follows a direct download that
    /// failed, and never while Candela has administrator rights.
    pub methods: Vec<Method>,
    /// winget's package, for the winget way.
    pub package: &'static str,
    /// Updating an installed version rather than installing it.
    pub update: bool,
    /// The direct way: the version of the maker's installer Candela runs, and
    /// where it comes from ("GitHub", "Microsoft").
    pub version: Option<&'static str>,
    pub source: Option<&'static str>,
    /// The direct way asks for administrator rights with the Windows prompt.
    pub prompt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DepState {
    /// There and working as far as Candela can tell.
    Ok,
    Missing,
    /// Older than Candela recommends; `fix` says why.
    Outdated,
    /// There, but Candela can't use it yet; `fix` says why.
    Problem,
    /// Nothing on this PC needs it now, or it is an optional extra not set up.
    NotNeeded,
    Unknown,
}

/// One dependency as the System page shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Dependency {
    pub id: &'static str,
    pub name: &'static str,
    /// `"Driver"`, `"Runtime"`, `"Program"` or `"Setup"`.
    pub kind: &'static str,
    /// The features that need it, as phrases that read after "Needed for".
    pub needed_for: Vec<&'static str>,
    /// A short status for the badge when the state's own word would mislead
    /// ("Not running" for an optional program).
    pub label: Option<&'static str>,
    /// Candela works without it; it only adds something.
    pub optional: bool,
    pub state: DepState,
    pub version: Option<String>,
    /// What was found, in a sentence.
    pub detail: Option<String>,
    /// What to do about it, in a sentence.
    pub fix: Option<String>,
    /// Set when the page can install (or update) it.
    pub install: Option<Install>,
    pub links: Vec<Link>,
    /// Other things the page can offer: `"admin"` (run with administrator
    /// rights), `"sensors"` (open the sensor settings), `"rescan"`.
    pub actions: Vec<&'static str>,
    /// The latest install of it from the page (filled in by the caller).
    pub job: Option<super::install::JobView>,
}

impl Dependency {
    fn new(id: &'static str, name: &'static str, kind: &'static str, needed_for: Vec<&'static str>) -> Self {
        Dependency {
            id,
            name,
            kind,
            needed_for,
            label: None,
            optional: false,
            state: DepState::Unknown,
            version: None,
            detail: None,
            fix: None,
            install: None,
            links: Vec::new(),
            actions: Vec::new(),
            job: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Os {
    Windows,
    Linux,
    #[default]
    Other,
}

/// A sensor source's state, as the hardware monitor last reported it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Source {
    pub ok: bool,
    pub error: Option<String>,
    pub readings: usize,
}

impl From<&SourceStatus> for Source {
    fn from(s: &SourceStatus) -> Self {
        Source {
            ok: s.ok,
            error: s.error.clone(),
            readings: s.readings,
        }
    }
}

/// How a device that needs WinUSB gets it (docs/research/other-software-windows.md,
/// F.4). Candela never installs or binds a driver itself: this is only what the page
/// tells the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsbAdvice {
    /// Lian Li's wireless dongles: L-Connect 3 installs Lian Li's own driver package.
    LConnect,
    /// The device asks Windows for WinUSB itself (Microsoft's descriptors), so
    /// plugging it in again lets Windows bind it.
    Replug,
    /// Neither: the user puts WinUSB on the part Candela opens with Zadig.
    Zadig,
    /// Corsair's AXi power supplies: Corsair's own driver (iCUE installs it) does
    /// too, through Silicon Labs' library, or WinUSB with Zadig.
    Corsair,
    /// Corsair's older Asetek coolers: the same two ways as [`UsbAdvice::Corsair`],
    /// for a device Candela drives.
    CorsairCooler,
}

impl UsbAdvice {
    /// Corsair's own driver does too.
    fn corsairs(self) -> bool {
        matches!(self, UsbAdvice::Corsair | UsbAdvice::CorsairCooler)
    }
}

/// A connected USB device that needs the WinUSB driver, with the drivers Windows
/// gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsbNeed {
    pub name: String,
    /// The device's own driver.
    pub driver: Option<String>,
    /// For a device of several parts (Windows' composite driver, `usbccgp`): the
    /// interface Candela opens, and the driver of that part, which is the one that
    /// needs WinUSB.
    pub part: Option<(u8, Option<String>)>,
    pub advice: UsbAdvice,
    /// Why the driver it has doesn't do though it would: an AXi or a cooler on
    /// Corsair's driver whose Silicon Labs' library isn't used, or a cooler Candela
    /// leaves alone in this start of the PC ([`UsbNeed::restart`]).
    pub problem: Option<String>,
    /// A cooler on Corsair's driver that a mark of this start of the PC holds back
    /// (`candela_drivers::asetek::left_alone`): restarting the PC is its fix, not iCUE
    /// or Zadig.
    pub restart: bool,
}

impl UsbNeed {
    /// The driver of what Candela opens: the part's on a device of several parts.
    fn needed_driver(&self) -> Option<&str> {
        match &self.part {
            Some((_, driver)) => driver.as_deref(),
            None => self.driver.as_deref(),
        }
    }

    fn usable(&self) -> bool {
        self.problem.is_none() && (self.on_winusb() || self.on_corsairs_driver())
    }

    fn on_winusb(&self) -> bool {
        self.needed_driver().is_some_and(|d| d.eq_ignore_ascii_case("winusb"))
    }

    fn on_corsairs_driver(&self) -> bool {
        self.advice.corsairs()
            && self.needed_driver().is_some_and(|d| d.eq_ignore_ascii_case(candela_drivers::usbxpress::SERVICE))
    }

    /// The device, and the part of it when that is what counts.
    fn label(&self) -> String {
        match &self.part {
            Some((n, _)) => format!("{} (interface {n})", self.name),
            None => self.name.clone(),
        }
    }
}

/// Whether Windows' instance id `instance` (`USB\VID_1E71&PID_3012&MI_00\7&…`) is
/// that of interface `number` of a composite USB device.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn names_interface(instance: &str, number: u8) -> bool {
    let ids = instance.split('\\').nth(1).unwrap_or_default().to_ascii_uppercase();
    ids.split('&').any(|part| part == format!("MI_{number:02X}"))
}

/// PawnIO as installed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PawnIo {
    pub version: Option<String>,
    pub dir: Option<String>,
    /// `PawnIOLib.dll` is there.
    pub lib: bool,
}

/// What [`probe`] found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Probe {
    pub os: Os,
    /// This process has administrator rights (Windows).
    pub admin: Option<bool>,
    /// winget is there and new enough to install anything.
    pub winget: bool,
    /// Why winget can't be used, when it is there but too old.
    pub winget_note: Option<String>,
    pub pawnio: Option<PawnIo>,
    /// The module files, with whether each is in the module folder.
    pub modules: Vec<(&'static str, bool)>,
    pub module_dir: Option<String>,
    /// The CPU temperature source is turned on in the settings.
    pub cpu_enabled: bool,
    pub cpu_source: Option<Source>,
    /// `candela-app.exe` is next to `candela.exe`.
    pub tray_app: bool,
    pub webview2: Option<String>,
    pub nvidia: Option<bool>,
    pub nvml_enabled: bool,
    pub nvml_source: Option<Source>,
    /// Connected devices that need WinUSB (Windows), with their drivers.
    pub usb: Vec<UsbNeed>,
    /// The AXi power supplies may be named: experimental drivers are on and their
    /// module is installed. Otherwise the page says nothing of them.
    pub axi: bool,
    /// The same for Corsair's older Asetek coolers.
    pub asetek: bool,
    pub hwinfo_enabled: bool,
    pub hwinfo_source: Option<Source>,
    pub lhm_url: Option<String>,
    pub lhm_source: Option<Source>,
    /// Linux: Candela's udev rule file is installed.
    pub udev_rule: Option<bool>,
    /// Linux: Candela's rule files name a group that udev skips the line for (missing,
    /// or not a system group): the rules of an older guide.
    pub udev_dropped: bool,
    /// Linux: the USB HID devices here that a driver opens, by name, and whether this
    /// account may open them ([`hid_access`]).
    pub udev_devices: Vec<(String, bool)>,
    /// Linux: the `i2c-dev` kernel module is loaded.
    pub i2c_dev: Option<bool>,
    /// Linux: this account may open the I²C buses (`/dev/i2c-*`); `None` without any.
    pub i2c_access: Option<bool>,
    /// Windows: the AMD graphics cards in this PC, with their drivers.
    pub amd_gpus: Vec<AmdGpu>,
    /// Windows: ADLX, AMD's library that comes with its driver (`amdadlx64.dll` in
    /// System32), is there.
    pub adlx: bool,
}

/// An AMD graphics card found in the PC (Windows' device list; nothing is opened),
/// with the driver Windows gave it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AmdGpu {
    pub name: String,
    /// The driver's maker: "Advanced Micro Devices, Inc." for AMD's own driver,
    /// "Microsoft" for Windows' basic display driver; `None` without a driver.
    pub provider: Option<String>,
    /// The driver's version (`32.0.12033.1030`).
    pub driver_version: Option<String>,
    /// AMD Software's version (`24.12.1`), as AMD's setup writes it.
    pub software: Option<String>,
}

impl AmdGpu {
    /// The driver is AMD's own.
    fn amd_driver(&self) -> bool {
        self.provider.as_deref().is_some_and(|p| {
            let p = p.to_ascii_lowercase();
            p.contains("advanced micro devices") || p.starts_with("amd") || p.contains("ati technologies")
        })
    }
}

const PAWNIO_LINK: Link = link("pawnio.eu", "https://pawnio.eu");
const LCONNECT_LINK: Link = link("L-Connect 3", "https://lian-li.com/l-connect3/");
const ZADIG_LINK: Link = link("Zadig", "https://zadig.akeo.ie");
const WEBVIEW2_LINK: Link = link("WebView2 Runtime", "https://developer.microsoft.com/microsoft-edge/webview2/");
const NVIDIA_LINK: Link = link("NVIDIA drivers", "https://www.nvidia.com/Download/index.aspx");
const HWINFO_LINK: Link = link("hwinfo.com", "https://www.hwinfo.com");
const AMD_LINK: Link = link("AMD drivers and support", "https://www.amd.com/en/support/download/drivers.html");
const LHM_LINK: Link = link("LibreHardwareMonitor", "https://github.com/LibreHardwareMonitor/LibreHardwareMonitor");
const LINUX_DOC: &str = "docs/linux-permissions.md";

/// Every dependency for the platform `p` describes, required ones first.
pub fn evaluate(p: &Probe) -> Vec<Dependency> {
    match p.os {
        Os::Windows => {
            let mut list = vec![pawnio(p), winusb(p), webview2(p), nvidia(p)];
            // Only listed with an AMD graphics card in the PC.
            list.extend(amd(p));
            list.extend([hwinfo(p), lhm(p)]);
            list
        }
        Os::Linux => vec![udev(p), i2c(p), nvidia(p), lhm(p)],
        Os::Other => Vec::new(),
    }
}

/// How dependency `id` can be installed here: with its maker's own installer when
/// Candela pins one, and with winget `package` while Candela has no
/// administrator rights and winget works ([`methods`]). `None`: not from here.
fn installer(p: &Probe, id: &str, package: &'static str, update: bool) -> Option<Install> {
    let spec = official::official(id);
    let pin = spec.and_then(|s| official::pins_of(s.id).first().copied());
    installer_with(p, spec, pin, package, update)
}

/// [`installer`] with the maker's installer `spec` and its first pin given.
fn installer_with(
    p: &Probe,
    spec: Option<&'static official::Official>,
    pin: Option<&'static official::Pin>,
    package: &'static str,
    update: bool,
) -> Option<Install> {
    let methods = methods(p.admin, pin.is_some(), p.winget);
    let method = *methods.first()?;
    let direct = method == Method::Direct;
    Some(Install {
        method,
        package,
        update,
        version: pin.filter(|_| direct).map(|pin| pin.version.as_str()),
        source: spec.filter(|_| direct).map(|s| s.source),
        prompt: direct && spec.is_some_and(|s| s.needs_admin) && p.admin != Some(true),
        methods,
    })
}

fn pawnio(p: &Probe) -> Dependency {
    let mut d = Dependency::new(
        "pawnio",
        "PawnIO",
        "Driver",
        vec!["RAM lighting", "the CPU temperature", "the motherboard's fan headers"],
    );
    if p.nvidia == Some(true) {
        d.needed_for.push("the hot spot of RTX 50 cards and the memory temperatures of RTX 40 and 50 cards");
    }
    d.links = vec![PAWNIO_LINK];
    let Some(found) = &p.pawnio else {
        d.state = DepState::Missing;
        d.install = installer(p, "pawnio", PAWNIO_PACKAGE, false);
        d.fix = Some(match &d.install {
            Some(how) if how.prompt || how.method == Method::Winget => {
                "Install it here: Windows asks for permission, then Candela uses it right away.".into()
            }
            Some(_) => "Install it here; Candela uses it right away.".into(),
            None => "Download it from pawnio.eu and install it; Candela uses it right away.".into(),
        });
        return d;
    };
    d.version = found.version.clone();
    let place = found.dir.as_deref().map(|dir| format!(" in {dir}")).unwrap_or_default();
    let missing: Vec<&str> = p.modules.iter().filter(|(_, there)| !there).map(|(f, _)| *f).collect();
    let old = found
        .version
        .as_deref()
        .and_then(|v| version_below(v, &PAWNIO_MIN))
        .unwrap_or(false);
    let update_why = "PawnIO before 2.2.0 has known problems: FACEIT's anti-cheat blocks 2.0, and 2.1.0 can \
                      crash Windows 10 versions 1809 to 1909.";
    if old {
        d.install = installer(p, "pawnio", PAWNIO_PACKAGE, true);
    }
    let update_how = if d.install.is_some() {
        "Update it here. If the update fails, uninstall PawnIO under Installed apps, restart Windows and \
         install it again."
    } else {
        "Update it from pawnio.eu. If that fails, uninstall PawnIO under Installed apps first."
    };
    // What blocks it comes first; an old version is said too.
    let blocked = if !found.lib {
        // PawnIO's own setup, run by hand, repairs it (a silent install over it
        // could stop at "a previous installation was found").
        Some((
            format!("Installed, but PawnIOLib.dll isn't{place}."),
            "Run PawnIO's setup from pawnio.eu again, which repairs the installation.".to_string(),
        ))
    } else if !missing.is_empty() {
        let dir = p.module_dir.as_deref().map(|dir| format!(" in {dir}")).unwrap_or_default();
        Some((
            format!("Installed. Candela's module files are missing{dir}: {}.", missing.join(", ")),
            "Install Candela again (Setup or the zip): the module files come with it.".to_string(),
        ))
    } else if p.admin == Some(false) {
        d.actions.push("admin");
        Some((
            format!("Installed{place}. Candela runs without administrator rights, which PawnIO needs."),
            "Run Candela with administrator rights (Settings → General).".to_string(),
        ))
    } else if let Some(err) = p
        .cpu_source
        .as_ref()
        .filter(|_| p.cpu_enabled)
        .and_then(|s| (!s.ok).then_some(s.error.clone()).flatten())
    {
        d.actions.push("sensors");
        Some((format!("Installed{place}. The CPU temperature: {err}"), String::new()))
    } else {
        None
    };
    match blocked {
        Some((detail, fix)) => {
            d.state = DepState::Problem;
            d.detail = Some(if old { format!("{detail} {update_why}") } else { detail });
            let fix = if old { format!("{fix} {update_how}").trim().to_string() } else { fix };
            d.fix = (!fix.is_empty()).then_some(fix);
        }
        None if old => {
            d.state = DepState::Outdated;
            d.detail = Some(format!("Installed{place}. {update_why}"));
            d.fix = Some(update_how.to_string());
        }
        None => {
            d.state = DepState::Ok;
            let cpu = match &p.cpu_source {
                Some(s) if p.cpu_enabled && s.ok && s.readings > 0 => {
                    format!(" Reading the CPU temperature ({}).", plural(s.readings, "value"))
                }
                _ => String::new(),
            };
            d.detail = Some(format!("Installed{place}.{cpu} {PAWNIO_STAYS}"));
        }
    }
    d
}

/// What to do for the devices of each [`UsbAdvice`], after their names
/// (docs/guide/winusb.md explains it at length).
const USB_FIXES: [(UsbAdvice, &str); 5] = [
    (
        UsbAdvice::LConnect,
        "install L-Connect 3 once, which installs Lian Li's driver, then quit it (Candela can stop \
         it below).",
    ),
    (UsbAdvice::Replug, "unplug and plug in again, and Windows gives it WinUSB by itself."),
    (
        UsbAdvice::Zadig,
        "put WinUSB on exactly the part named above with Zadig, never on a keyboard or mouse part. \
         The maker's program may lose the device then. To undo: uninstall the device in Device \
         Manager with its driver, then plug it in again.",
    ),
    (
        UsbAdvice::Corsair,
        "install iCUE, which brings Corsair's driver, then stop iCUE and its Corsair service while \
         Candela reads it; or put WinUSB on it with Zadig, and iCUE, FanControl and HWiNFO lose it \
         until you undo that in Device Manager.",
    ),
    (
        UsbAdvice::CorsairCooler,
        "install iCUE, which brings Corsair's driver, then stop iCUE and its Corsair service while \
         Candela uses it; or put WinUSB on it with Zadig, and iCUE and FanControl lose it until \
         you undo that in Device Manager.",
    ),
];

fn winusb(p: &Probe) -> Dependency {
    let mut needed_for = vec![
        "Lian Li's wireless and FLEX fans",
        "the screens of NZXT Kraken and ASUS Ryujin coolers",
        "the ASUS ROG motherboard screen",
        "USB screens by Lian Li, Thermalright, Turing, DeepCool and Valkyrie",
    ];
    if p.axi {
        needed_for.push("Corsair AXi power supplies without Corsair's driver");
    }
    if p.asetek {
        needed_for.push("Corsair's older Asetek coolers without Corsair's driver");
    }
    let mut d = Dependency::new("winusb", "WinUSB driver", "Driver", needed_for);
    let named = |u: &&UsbNeed| match u.advice {
        UsbAdvice::Corsair => p.axi,
        UsbAdvice::CorsairCooler => p.asetek,
        _ => true,
    };
    let usb: Vec<&UsbNeed> = p.usb.iter().filter(named).collect();
    if usb.is_empty() {
        d.state = DepState::NotNeeded;
        d.detail = Some("No connected device needs it.".into());
        return d;
    }
    let (good, bad): (Vec<&UsbNeed>, Vec<&UsbNeed>) = usb.into_iter().partition(|u| u.usable());
    if bad.is_empty() {
        d.state = DepState::Ok;
        let on = |corsairs: bool, what: &str| {
            let names: Vec<String> = good.iter().filter(|u| u.on_corsairs_driver() == corsairs).map(|u| u.label()).collect();
            (!names.is_empty()).then(|| format!("{}: {what}.", names.join(", ")))
        };
        let lines: Vec<String> = [on(false, "WinUSB"), on(true, "Corsair's driver")].into_iter().flatten().collect();
        d.detail = Some(lines.join(" "));
        return d;
    }
    // Every device that can't be used has a driver that would do, but for its problem
    // (Silicon Labs' library, a cooler left alone until the PC restarts): there, but not
    // usable yet (fifth fix round, point 3). One without a driver, or the wrong one:
    // missing.
    d.state = if bad.iter().all(|u| u.problem.is_some()) { DepState::Problem } else { DepState::Missing };
    d.detail = Some(
        bad.iter()
            .map(|u| match (&u.problem, u.needed_driver()) {
                (Some(why), _) => format!("{}: {}", u.label(), why.trim_end_matches('.')),
                (None, Some(drv)) => format!("{} has the {drv} driver", u.label()),
                (None, None) => format!("{} has no driver", u.label()),
            })
            .collect::<Vec<_>>()
            .join("; ")
            + ".",
    );
    let names_of = |held: &dyn Fn(&UsbNeed) -> bool| {
        let mut names: Vec<&str> = Vec::new();
        for u in bad.iter().filter(|u| held(u)) {
            if !names.contains(&u.name.as_str()) {
                names.push(&u.name);
            }
        }
        names
    };
    let mut fixes = Vec::new();
    for (advice, fix) in USB_FIXES {
        // A cooler Candela leaves alone until the PC restarts has that as its fix.
        let names = names_of(&|u| u.advice == advice && !u.restart);
        if names.is_empty() {
            continue;
        }
        fixes.push(format!("{}: {fix}", names.join(", ")));
        match advice {
            UsbAdvice::LConnect => d.links.push(LCONNECT_LINK),
            UsbAdvice::Zadig | UsbAdvice::Corsair | UsbAdvice::CorsairCooler if !d.links.contains(&ZADIG_LINK) => {
                d.links.push(ZADIG_LINK)
            }
            UsbAdvice::Zadig | UsbAdvice::Corsair | UsbAdvice::CorsairCooler | UsbAdvice::Replug => {}
        }
    }
    let restart = names_of(&|u| u.restart);
    if !restart.is_empty() {
        fixes.push(format!("{}: restart the PC.", restart.join(", ")));
    }
    d.fix = Some(fixes.join(" "));
    d
}

/// What keeps a device on Corsair's driver (`driver`) from being used, and whether
/// restarting the PC is the fix: Silicon Labs' library's problem first, as the last
/// device search found it (`library`); then, for an Asetek cooler, a mark of this
/// start of the PC (`left_alone`, asked only then). Nothing on another driver: on
/// WinUSB the mark isn't looked at.
#[cfg_attr(not(windows), allow(dead_code))]
fn corsairs_problem(
    advice: UsbAdvice,
    driver: Option<&str>,
    library: impl FnOnce() -> Option<String>,
    left_alone: impl FnOnce() -> Option<&'static str>,
) -> (Option<String>, bool) {
    let corsairs = advice.corsairs() && driver.is_some_and(|d| d.eq_ignore_ascii_case(candela_drivers::usbxpress::SERVICE));
    if !corsairs {
        return (None, false);
    }
    if let Some(why) = library() {
        return (Some(why), false);
    }
    let note = (advice == UsbAdvice::CorsairCooler).then(left_alone).flatten();
    (note.map(str::to_string), note.is_some())
}

fn webview2(p: &Probe) -> Dependency {
    let mut d = Dependency::new("webview2", "Microsoft Edge WebView2 Runtime", "Runtime", vec!["the Candela app's window"]);
    d.links = vec![WEBVIEW2_LINK];
    if !p.tray_app {
        d.state = DepState::NotNeeded;
        d.detail = Some("The Candela app isn't installed next to candela.exe.".into());
        return d;
    }
    match &p.webview2 {
        Some(v) => {
            d.state = DepState::Ok;
            d.version = Some(v.clone());
        }
        None => {
            d.state = DepState::Missing;
            d.detail = Some("Not installed: the app opens Candela in Microsoft Edge or your browser instead.".into());
            d.install = installer(p, "webview2", WEBVIEW2_PACKAGE, false);
            d.fix = Some("Install it for the app's own window.".into());
        }
    }
    d
}

fn nvidia(p: &Probe) -> Dependency {
    let mut d = Dependency::new(
        "nvidia",
        "NVIDIA graphics driver",
        "Driver",
        vec!["GPU sensors", "Graphics-card lighting"],
    );
    d.optional = true;
    d.links = vec![NVIDIA_LINK];
    let source = p.nvml_source.as_ref().filter(|_| p.nvml_enabled);
    match (p.nvidia, source) {
        (_, Some(s)) if s.ok => {
            d.state = DepState::Ok;
            d.detail = Some(format!("Reading the graphics card ({}).", plural(s.readings, "value")));
        }
        (Some(false), _) | (None, None) => {
            d.state = DepState::NotNeeded;
            d.label = Some("Not found");
            d.detail = Some("Only needed with an NVIDIA graphics card.".into());
        }
        (_, Some(s)) => {
            d.state = DepState::NotNeeded;
            d.detail = Some(match &s.error {
                Some(e) => format!("No NVIDIA graphics card answered: {e}"),
                None => "No NVIDIA graphics card answered.".into(),
            });
        }
        (Some(true), None) => {
            d.state = DepState::Ok;
            d.detail = Some(if p.nvml_enabled {
                "Installed.".into()
            } else {
                "Installed. Reading it is off in Settings › This PC.".into()
            });
        }
    }
    d
}

/// AMD's graphics driver, AMD Software: Adrenalin Edition: it brings ADLX (GPU
/// tuning and sensors) and ADL (the I²C bus of AMD cards' lighting). Listed only
/// when an AMD graphics card is in the PC. AMD publishes no winget package of it
/// (only of its Cloud Edition), so the page links AMD's download page.
fn amd(p: &Probe) -> Option<Dependency> {
    if p.amd_gpus.is_empty() {
        return None;
    }
    let mut d = Dependency::new(
        "amd",
        "AMD Software: Adrenalin Edition",
        "Driver",
        vec!["AMD GPU tuning", "AMD GPU sensors", "lighting of AMD graphics cards"],
    );
    d.links = vec![AMD_LINK];
    let names: Vec<&str> = p.amd_gpus.iter().map(|g| g.name.as_str()).collect();
    let cards = names.join(", ");
    let without: Vec<&AmdGpu> = p.amd_gpus.iter().filter(|g| !g.amd_driver()).collect();
    let with = p.amd_gpus.iter().find(|g| g.amd_driver());
    d.version = with.and_then(|g| g.software.clone().or_else(|| g.driver_version.clone()));
    if let Some(g) = without.first() {
        d.state = DepState::Missing;
        d.detail = Some(match g.provider.as_deref() {
            Some(by) => format!("{} has a driver from {by}, not AMD's.", g.name),
            None => format!("{} has no driver.", g.name),
        });
        d.fix = Some("Install AMD Software: Adrenalin Edition from AMD's website (Auto-Detect and Install, or the driver for your card).".into());
        return Some(d);
    }
    let driver = with
        .and_then(|g| g.driver_version.as_deref())
        .map(|v| format!(" (driver {v})"))
        .unwrap_or_default();
    if p.adlx {
        d.state = DepState::Ok;
        d.detail = Some(format!("{cards}: AMD's driver{driver}. ADLX is there for tuning and sensors."));
    } else {
        d.state = DepState::Problem;
        d.detail = Some(format!(
            "{cards}: AMD's driver{driver}, but without ADLX (amdadlx64.dll isn't in System32), which GPU tuning and sensors need."
        ));
        d.fix = Some("Update AMD Software: Adrenalin Edition from AMD's website; ADLX comes with current drivers.".into());
    }
    Some(d)
}

fn hwinfo(p: &Probe) -> Dependency {
    let mut d = Dependency::new("hwinfo", "HWiNFO", "Program", vec!["more sensors"]);
    d.optional = true;
    d.links = vec![HWINFO_LINK];
    d.actions.push("sensors");
    match p.hwinfo_source.as_ref().filter(|_| p.hwinfo_enabled) {
        Some(s) if s.ok && s.readings > 0 => {
            d.state = DepState::Ok;
            d.detail = Some(format!("Running with shared memory on ({}).", plural(s.readings, "value")));
        }
        _ if !p.hwinfo_enabled => {
            d.state = DepState::NotNeeded;
            d.label = Some("Off");
            d.detail = Some("Reading it is off in Settings › This PC.".into());
        }
        _ => {
            d.state = DepState::NotNeeded;
            d.label = Some("Not running");
            d.detail = Some(
                "Candela reads the CPU temperature itself; HWiNFO adds the motherboard's sensors \
                 while it runs with its shared memory support on."
                    .into(),
            );
        }
    }
    d
}

fn lhm(p: &Probe) -> Dependency {
    let mut d = Dependency::new("lhm", "LibreHardwareMonitor", "Program", vec!["more sensors"]);
    d.optional = true;
    d.links = vec![LHM_LINK];
    d.actions.push("sensors");
    match (&p.lhm_url, &p.lhm_source) {
        (None, _) => {
            d.state = DepState::NotNeeded;
            d.label = Some("Not set up");
            d.detail = Some("To use it, turn on its web server and enter its address in Settings › This PC.".into());
        }
        (Some(_), Some(s)) if s.ok => {
            d.state = DepState::Ok;
            d.detail = Some(format!("Reading its web server ({}).", plural(s.readings, "value")));
        }
        (Some(url), s) => {
            d.state = DepState::Problem;
            d.detail = Some(match s.as_ref().and_then(|s| s.error.clone()) {
                Some(e) => format!("Set up at {url}, but it doesn't answer: {e}"),
                None => format!("Set up at {url}, but it doesn't answer yet."),
            });
            d.fix = Some("Start LibreHardwareMonitor with its web server on.".into());
        }
    }
    d
}

/// Up to three names, for a sentence.
fn few(names: &[&str]) -> String {
    names.iter().take(3).copied().collect::<Vec<_>>().join(", ")
}

/// "Installed" only where it is true for a device that is there; otherwise what is
/// missing: the rules, rules udev skips, or access to a device.
fn udev(p: &Probe) -> Dependency {
    let mut d = Dependency::new("udev", "udev rules", "Setup", vec!["USB devices without root"]);
    let names = |open: bool| -> Vec<&str> {
        p.udev_devices.iter().filter(|(_, o)| *o == open).map(|(n, _)| n.as_str()).collect()
    };
    let (open, closed) = (names(true), names(false));
    match p.udev_rule {
        Some(true) if p.udev_dropped => {
            d.state = DepState::Outdated;
            d.detail = Some("60-candela.rules is from an older guide: udev skips its lines here.".into());
            d.fix = Some(format!("Save the rules from {LINUX_DOC} again, then unplug and replug the devices."));
        }
        Some(true) if !closed.is_empty() => {
            d.state = DepState::Problem;
            d.detail = Some(format!("Installed, but this account can't open {}.", few(&closed)));
            d.fix = Some(format!("Unplug and replug it, or restart the PC. If that doesn't help, see {LINUX_DOC}."));
        }
        Some(true) if open.is_empty() => {
            d.state = DepState::Ok;
            d.detail = Some("Installed; no device here to check it with.".into());
        }
        Some(true) => {
            d.state = DepState::Ok;
            d.detail = Some(format!("Installed: this account can open {}.", few(&open)));
        }
        Some(false) => {
            d.state = DepState::Missing;
            d.detail = Some("60-candela.rules isn't installed.".into());
            d.fix = Some(format!("Save the rules from {LINUX_DOC}, then unplug and replug the devices."));
        }
        None => d.detail = Some("Couldn't check.".into()),
    }
    d
}

fn i2c(p: &Probe) -> Dependency {
    let mut d = Dependency::new("i2c", "i2c-dev", "Setup", vec!["RAM lighting", "graphics-card lighting"]);
    d.optional = true;
    match p.i2c_dev {
        Some(true) if p.i2c_access == Some(false) => {
            d.state = DepState::Problem;
            d.detail = Some("The i2c-dev kernel module is loaded, but this account can't open /dev/i2c-*.".into());
            d.fix = Some(format!("Allow access as {LINUX_DOC} describes."));
        }
        Some(true) => {
            d.state = DepState::Ok;
            d.detail = Some("The i2c-dev kernel module is loaded.".into());
        }
        Some(false) => {
            d.state = DepState::Missing;
            d.detail = Some("The i2c-dev kernel module isn't loaded.".into());
            d.fix = Some(format!("Load it (sudo modprobe i2c-dev) and allow access as {LINUX_DOC} describes."));
        }
        None => d.detail = Some("Couldn't check.".into()),
    }
    d
}

/// What in this PC needs PawnIO (see [`pawnio_notice`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PawnIoNeeds {
    /// AIOs and other coolers with a pump, by name: their pump and fan curves
    /// follow the CPU temperature, which Candela reads through PawnIO.
    pub aio: Vec<String>,
    /// RAM sticks with lighting Candela drives over the SMBus, by name.
    pub ram: Vec<String>,
    /// Another program (HWiNFO, LibreHardwareMonitor) gives the CPU temperature.
    pub cpu_temp_elsewhere: bool,
}

/// Why PawnIO is needed, for one kind of hardware.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NeedReason {
    /// `"aio"` or `"ram"`.
    pub what: &'static str,
    pub names: Vec<String>,
    /// In a sentence.
    pub text: String,
}

/// The PawnIO notice of the Devices, Fan control and AIO pages.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PawnIoNotice {
    /// Show it: PawnIO is missing (or being installed) and hardware here needs it.
    pub show: bool,
    pub reasons: Vec<NeedReason>,
    /// PawnIO's row of the System page (state, install, links, the running job).
    pub dependency: Option<Dependency>,
}

/// Whether to say that PawnIO must be installed: only on Windows, only while it is
/// missing (or its install runs), and only for hardware that needs it: a cooler
/// with a pump while no other program gives the CPU temperature, or RAM lighting.
pub fn pawnio_notice(dep: Option<Dependency>, needs: &PawnIoNeeds) -> PawnIoNotice {
    let mut reasons = Vec::new();
    if !needs.aio.is_empty() && !needs.cpu_temp_elsewhere {
        reasons.push(NeedReason {
            what: "aio",
            names: needs.aio.clone(),
            text: format!(
                "{}'s pump and fan curves follow the CPU temperature, which Candela reads through PawnIO (or from HWiNFO or LibreHardwareMonitor while one of them runs).",
                needs.aio.join(", ")
            ),
        });
    }
    if !needs.ram.is_empty() {
        reasons.push(NeedReason {
            what: "ram",
            names: needs.ram.clone(),
            text: format!(
                "The lighting of your RAM ({}) is driven over the memory's SMBus, which Candela reaches through PawnIO.",
                needs.ram.join(", ")
            ),
        });
    }
    let missing = dep.as_ref().is_some_and(|d| {
        d.state == DepState::Missing || d.job.as_ref().is_some_and(|j| j.state == super::install::JobState::Running)
    });
    PawnIoNotice {
        show: missing && !reasons.is_empty(),
        reasons,
        dependency: dep,
    }
}

/// The RGB memory sticks among SMBIOS's memory devices (`(maker, part number)`):
/// Corsair's lit kits (Vengeance RGB, Dominator Platinum RGB and Titanium) by the
/// start of their part number. Their names are the part numbers.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn rgb_ram(sticks: &[(String, String)]) -> Vec<String> {
    const CORSAIR_RGB: [&str; 6] = ["CMW", "CMH", "CMG", "CMT", "CMP", "CMN"];
    let mut out: Vec<String> = Vec::new();
    for (maker, part) in sticks {
        let maker = maker.trim().to_ascii_lowercase();
        let part = part.trim();
        let corsair = maker.contains("corsair") || maker.starts_with("029e") || maker == "9e";
        if corsair && CORSAIR_RGB.iter().any(|p| part.to_ascii_uppercase().starts_with(p)) {
            let name = format!("Corsair {part}");
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// The memory devices (SMBIOS type 17) of a raw SMBIOS table as Windows gives it
/// (`GetSystemFirmwareTable('RSMB')`: an 8-byte header, then the structures): the
/// maker and part number of each installed stick. The table is read by
/// candela-smbus, whose memory-stick lighting needs more of it.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn smbios_memory(raw: &[u8]) -> Vec<(String, String)> {
    candela_smbus::dram_lighting::memory_devices(raw)
        .into_iter()
        .map(|d| (d.maker, d.part))
        .collect()
}

fn plural(n: usize, word: &str) -> String {
    if n == 1 { format!("1 {word}") } else { format!("{n} {word}s") }
}

/// Looks at the system for [`evaluate`].
pub fn probe(state: &AppState) -> Probe {
    let cfg = lock(&state.config).clone();
    let sources: Vec<(String, Source)> = lock(&state.sensors)
        .sources
        .iter()
        .map(|s| (s.name.clone(), Source::from(s)))
        .collect();
    let source = |name: &str| sources.iter().find(|(n, _)| n == name).map(|(_, s)| s.clone());
    let mut p = Probe {
        os: if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "linux") {
            Os::Linux
        } else {
            Os::Other
        },
        admin: crate::winctl::is_admin(),
        cpu_enabled: cfg.sensors.pawnio_cpu,
        cpu_source: source(CPU_SOURCE),
        nvml_enabled: cfg.sensors.nvml,
        nvml_source: source("NVML"),
        hwinfo_enabled: cfg.sensors.hwinfo,
        hwinfo_source: source("HWiNFO"),
        lhm_url: cfg.sensors.lhm_url.clone().filter(|u| !u.trim().is_empty()),
        lhm_source: source("LibreHardwareMonitor"),
        axi: state.overrides.experimental(&cfg) && crate::modules::installed(&cfg, candela_drivers::corsair_axi::DRIVER),
        asetek: state.overrides.experimental(&cfg) && crate::modules::installed(&cfg, candela_drivers::asetek::DRIVER),
        ..Probe::default()
    };
    let module_dir = cfg
        .smbus
        .pawnio_module_dir
        .clone()
        .or_else(|| std::env::current_exe().ok().and_then(|e| e.parent().map(std::path::Path::to_path_buf)));
    p.modules = PAWNIO_MODULES
        .iter()
        .map(|f| (*f, module_dir.as_ref().is_some_and(|d| d.join(f).is_file())))
        .collect();
    p.module_dir = module_dir.map(|d| d.display().to_string());
    // With administrator rights winget is left alone (see `install.rs`): the
    // makers' own installers are used then.
    (p.winget, p.winget_note) = state.system.winget(p.admin == Some(true));
    platform(&mut p);
    p
}

/// What in this PC needs PawnIO, for [`pawnio_notice`]: coolers with a pump among
/// the open devices, Corsair RGB memory in the SMBIOS table and other makers'
/// sticks a switched-on family drives (Windows; only while their module is
/// installed), and whether the CPU temperature comes from elsewhere.
pub fn pawnio_needs(state: &AppState) -> PawnIoNeeds {
    use candela_core::DeviceKind;
    use candela_core::fan::FanKind;
    let mut aio: Vec<String> = Vec::new();
    let cfg = lock(&state.config).clone();
    for d in state.devices.snapshot() {
        if d.info.kind == DeviceKind::Cooler || d.fan_channels.iter().any(|c| c.kind == FanKind::Pump) {
            let name = cfg.device(&d.info.id).name.unwrap_or(d.info.name);
            if !aio.contains(&name) {
                aio.push(name);
            }
        }
    }
    #[cfg(windows)]
    let ram = {
        let corsair = crate::modules::installed(&cfg, candela_smbus::corsair_dram::DRIVER);
        // Other makers' sticks count once a family of theirs is switched on.
        let others = crate::modules::installed(&cfg, candela_smbus::dram_lighting::DRIVER)
            && cfg.smbus.dram_lighting.any();
        let table = if corsair || others { super::win::smbios() } else { None };
        let mut ram = match (&table, corsair) {
            (Some(t), true) => rgb_ram(&smbios_memory(t)),
            _ => Vec::new(),
        };
        if let (Some(t), true) = (&table, others) {
            ram.extend(candela_smbus::dram_lighting::driven_sticks(t, &cfg.smbus.dram_lighting));
        }
        ram
    };
    #[cfg(not(windows))]
    let ram = Vec::new();
    // With PawnIO missing, a CPU temperature can only come from another program.
    let cpu_temp_elsewhere = lock(&state.signals).get("cpu.temp").is_some();
    PawnIoNeeds { aio, ram, cpu_temp_elsewhere }
}

#[cfg(windows)]
fn platform(p: &mut Probe) {
    use super::win;
    p.pawnio = win::pawnio().map(|f| PawnIo {
        version: f.version,
        dir: f.dir.map(|d| d.display().to_string()),
        lib: f.lib,
    });
    p.tray_app = std::env::current_exe().is_ok_and(|e| e.with_file_name("candela-app.exe").is_file());
    p.webview2 = win::webview2_version();
    p.nvidia = Some(win::nvidia_driver());
    p.usb = usb_needs();
    p.amd_gpus = win::amd_gpus();
    p.adlx = !p.amd_gpus.is_empty() && win::adlx();
}

#[cfg(target_os = "linux")]
fn platform(p: &mut Probe) {
    use std::path::Path;
    let dirs = ["/etc/udev/rules.d", "/usr/lib/udev/rules.d", "/lib/udev/rules.d"];
    let rule = dirs.iter().any(|d| Path::new(d).join("60-candela.rules").is_file());
    p.udev_rule = Some(rule);
    let groups = std::fs::read_to_string("/etc/group").unwrap_or_default();
    p.udev_dropped = dirs
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("60-candela"))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .any(|text| skipped_groups(&text, &groups));
    // Only asked of the kernel (access(2)): nothing is opened.
    let can_open = |node: &Path| {
        use std::os::unix::ffi::OsStrExt;
        let Ok(c) = std::ffi::CString::new(node.as_os_str().as_bytes()) else {
            return false;
        };
        // SAFETY: a valid C string; access() only reads it.
        unsafe { libc::access(c.as_ptr(), libc::R_OK | libc::W_OK) == 0 }
    };
    p.udev_devices = hid_access(Path::new("/sys/class/hidraw"), Path::new("/dev"), &can_open);
    // Loaded as a module, or built into the kernel (then its class exists).
    p.i2c_dev = Some(Path::new("/sys/module/i2c_dev").exists() || Path::new("/sys/class/i2c-dev").exists());
    let buses: Vec<_> = std::fs::read_dir("/dev")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("i2c-"))
        .map(|e| e.path())
        .collect();
    p.i2c_access = (!buses.is_empty()).then(|| buses.iter().any(|b| can_open(b)));
    p.nvidia = Some(Path::new("/proc/driver/nvidia/version").exists());
}

#[cfg(not(any(windows, target_os = "linux")))]
fn platform(_p: &mut Probe) {}

/// Whether a rule of `rules` that gives access names a group udev skips the whole
/// line for since systemd 258: one missing from `groups` (`/etc/group`), or one that
/// isn't a system group (an id of 1000 or more).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn skipped_groups(rules: &str, groups: &str) -> bool {
    let gid = |name: &str| {
        groups.lines().find_map(|l| {
            let mut parts = l.split(':');
            (parts.next() == Some(name)).then(|| parts.nth(1).and_then(|g| g.parse::<u32>().ok())).flatten()
        })
    };
    rules
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#') && l.contains("uaccess"))
        .filter_map(|l| l.split_once("GROUP=\"").and_then(|(_, rest)| rest.split('"').next()))
        .any(|group| gid(group).is_none_or(|g| g >= 1000))
}

/// The USB HID devices under `sys` (`/sys/class/hidraw`) that a driver of Candela
/// opens, by the name they give, and whether `can_open` says this account may open
/// their node under `dev`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn hid_access(sys: &std::path::Path, dev: &std::path::Path, can_open: &dyn Fn(&std::path::Path) -> bool) -> Vec<(String, bool)> {
    use candela_drivers::{DRIVERS, Open};
    let opened = |vid: u16, pid: u16| {
        !candela_drivers::rules::never_opened().any(|(_, id, _)| (id.vid, id.pid) == (vid, pid))
            && DRIVERS
                .iter()
                .filter(|d| matches!(d.open, Open::Hid(_)))
                .flat_map(|d| d.devices.iter())
                .any(|e| !e.any_vendor() && e.vid == vid && e.pid.is_none_or(|p| p == pid))
    };
    let mut out: Vec<(String, bool)> = std::fs::read_dir(sys)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|node| {
            let uevent = std::fs::read_to_string(node.path().join("device/uevent")).ok()?;
            let value = |key: &str| uevent.lines().find_map(|l| l.strip_prefix(key)).map(str::trim);
            // HID_ID=0003:00001B1C:00000C10: USB, vendor, product.
            let mut id = value("HID_ID=")?.split(':');
            let usb = id.next()? == "0003";
            let vid = u32::from_str_radix(id.next()?, 16).ok()?;
            let pid = u32::from_str_radix(id.next()?, 16).ok()?;
            let (vid, pid) = (u16::try_from(vid).ok()?, u16::try_from(pid).ok()?);
            if !usb || !opened(vid, pid) {
                return None;
            }
            let name = value("HID_NAME=").filter(|n| !n.is_empty()).map_or_else(|| format!("{vid:04x}:{pid:04x}"), str::to_string);
            Some((name, can_open(&dev.join(node.file_name()))))
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// `name` with `vendor` in front, unless it starts with it.
#[cfg_attr(not(windows), allow(dead_code))]
fn with_vendor(vendor: &str, name: &str) -> String {
    if name.starts_with(vendor) { name.to_string() } else { format!("{vendor} {name}") }
}

/// The interface every driver below opens on a device of several parts: the
/// vendor interface with the bulk endpoints, beside the HID interface the maker's
/// program and Candela's other drivers use.
#[cfg(windows)]
const PICTURE_PART: u8 = 0;

/// The connected devices that need WinUSB, with the drivers Windows gave each
/// (the USB device list and the device tree only; nothing is opened). How each
/// gets WinUSB, by Candela's descriptions: Lian Li's dongles, screens and screen
/// ring from L-Connect 3; the
/// FLEX receivers (an inference there, section 2.3), the Krakens (seen on two of
/// them), the Ryujin coolers and the ROG panel in both modes (an inference too)
/// ask for it themselves; the others aren't known to, and the Turing screens'
/// maker has a driver of its own for some.
#[cfg(windows)]
fn usb_needs() -> Vec<UsbNeed> {
    use UsbAdvice::{Corsair, CorsairCooler, LConnect, Replug, Zadig};
    use candela_lcd::drivers::{
        asus_rog_lcd, asus_ryujin_lcd, deepcool_lcd, lianli_usb_lcd, nzxt_kraken_lcd, thermalright_usb_lcd,
        turing_usb_lcd, valkyrie_lcd,
    };
    use nusb::MaybeFuture;
    let mut wanted: Vec<((u16, u16), String, UsbAdvice)> = Vec::new();
    for (vid, pid) in candela_drivers::lianli_wireless::TX_IDS {
        wanted.push(((vid, pid), "SL-INF Wireless transmitter".into(), LConnect));
    }
    for (vid, pid) in candela_drivers::lianli_wireless::RX_IDS {
        wanted.push(((vid, pid), "SL-INF Wireless receiver".into(), LConnect));
    }
    for r in candela_drivers::lianli_flex_usb::SUPPORTED {
        if let Some(pid) = r.pid {
            wanted.push(((r.vid, pid), with_vendor(r.vendor, r.name), Replug));
        }
    }
    // The AXi power supplies Candela reads (not those known by name only).
    for r in candela_drivers::corsair_axi::SUPPORTED {
        if let Some(pid) = r.pid.filter(|p| !candela_drivers::corsair_axi::LEFT_OUT.contains(p)) {
            wanted.push(((r.vid, pid), with_vendor(r.vendor, r.name), Corsair));
        }
    }
    // Corsair's older Asetek coolers (not the id EVGA's and NZXT's share: never opened).
    for r in candela_drivers::asetek::SUPPORTED.iter().filter(|r| r.vid == 0x1B1C) {
        if let Some(pid) = r.pid {
            wanted.push(((r.vid, pid), with_vendor(r.vendor, r.name), CorsairCooler));
        }
    }
    let screens = [
        // Lian Li's own program installs the binding for its screens too (they were
        // seen with it, held by L-Connect): the maker's way first, Zadig if it fails.
        (lianli_usb_lcd::SUPPORTED, LConnect),
        (thermalright_usb_lcd::SUPPORTED, Zadig),
        (turing_usb_lcd::SUPPORTED, Zadig),
        (deepcool_lcd::SUPPORTED, Zadig),
        (valkyrie_lcd::SUPPORTED, Zadig),
        (asus_ryujin_lcd::SUPPORTED, Replug),
        (asus_rog_lcd::SUPPORTED, Replug),
    ];
    for (table, advice) in screens {
        for lcd in table {
            wanted.push(((lcd.vid, lcd.pid), with_vendor(lcd.vendor, lcd.name), advice));
        }
    }
    // Only the Krakens whose frame interface Candela may open.
    for lcd in nzxt_kraken_lcd::SUPPORTED.iter().filter(|l| nzxt_kraken_lcd::may_use_frame_interface(l.pid)) {
        wanted.push(((lcd.vid, lcd.pid), with_vendor(lcd.vendor, lcd.name), Replug));
    }
    // The ROG panel in update mode, which its firmware page uses.
    if let Some(panel) = asus_rog_lcd::SUPPORTED.iter().find(|l| l.pid == asus_rog_lcd::firmware::NORMAL_PID) {
        let ids = (asus_rog_lcd::firmware::VID, asus_rog_lcd::firmware::UPDATE_PID);
        wanted.push((ids, format!("{} (update mode)", with_vendor(panel.vendor, panel.name)), Replug));
    }
    // The Universal Screen's ring (the HydroShift II's cooler shares its screen's
    // entry above).
    for l in candela_lcd::supported_lighting() {
        if l.usb_bulk && !wanted.iter().any(|(ids, ..)| *ids == (l.vid, l.pid)) {
            wanted.push(((l.vid, l.pid), with_vendor(l.vendor, l.name), LConnect));
        }
    }
    let Ok(list) = nusb::list_devices().wait() else {
        return Vec::new();
    };
    list.filter_map(|dev| {
        let (_, name, advice) = wanted.iter().find(|(ids, ..)| *ids == (dev.vendor_id(), dev.product_id()))?;
        let driver = dev.driver().map(str::to_string);
        // A device of several parts: the part Candela opens is what counts.
        let part = driver.as_deref().is_some_and(|d| d.eq_ignore_ascii_case("usbccgp")).then(|| {
            let instance = dev.instance_id().to_string_lossy();
            (PICTURE_PART, super::win::interface_driver(&instance, PICTURE_PART))
        });
        // On Corsair's driver, what the last device search found of Silicon Labs' library,
        // or a cooler Candela leaves alone until the PC restarts.
        let (problem, restart) = corsairs_problem(
            *advice,
            driver.as_deref(),
            candela_drivers::corsair_axi::library_problem,
            || candela_drivers::asetek::left_alone(&dev),
        );
        Some(UsbNeed { name: name.clone(), driver, part, advice: *advice, problem, restart })
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn windows() -> Probe {
        Probe {
            os: Os::Windows,
            admin: Some(true),
            winget: true,
            pawnio: Some(PawnIo {
                version: Some("2.2.0.0".into()),
                dir: Some(r"C:\Program Files\PawnIO".into()),
                lib: true,
            }),
            modules: PAWNIO_MODULES.iter().map(|f| (*f, true)).collect(),
            module_dir: Some(r"C:\Candela".into()),
            cpu_enabled: true,
            cpu_source: Some(Source { ok: true, error: None, readings: 3 }),
            tray_app: true,
            webview2: Some("131.0.2903.70".into()),
            nvidia: Some(true),
            nvml_enabled: true,
            nvml_source: Some(Source { ok: true, error: None, readings: 9 }),
            hwinfo_enabled: true,
            ..Probe::default()
        }
    }

    fn get<'a>(list: &'a [Dependency], id: &str) -> &'a Dependency {
        list.iter().find(|d| d.id == id).unwrap()
    }

    #[test]
    fn a_complete_windows_setup() {
        let list = evaluate(&windows());
        let ids: Vec<&str> = list.iter().map(|d| d.id).collect();
        assert_eq!(ids, ["pawnio", "winusb", "webview2", "nvidia", "hwinfo", "lhm"]);
        let pawn = get(&list, "pawnio");
        assert_eq!((pawn.state, pawn.version.as_deref()), (DepState::Ok, Some("2.2.0.0")));
        assert!(pawn.detail.as_deref().unwrap().contains("Reading the CPU temperature (3 values)"));
        // What is true of the driver: it stays after Candela lets go.
        let stays = "values). It stays loaded until Windows restarts or you uninstall PawnIO.";
        assert!(pawn.detail.as_deref().unwrap().ends_with(stays));
        assert!(pawn.install.is_none());
        assert_eq!(get(&list, "winusb").state, DepState::NotNeeded);
        assert_eq!(get(&list, "webview2").state, DepState::Ok);
        assert_eq!(get(&list, "nvidia").state, DepState::Ok);
        // Optional programs that aren't set up are not problems.
        assert_eq!(get(&list, "hwinfo").state, DepState::NotNeeded);
        assert_eq!(get(&list, "hwinfo").label, Some("Not running"));
        assert_eq!(get(&list, "lhm").state, DepState::NotNeeded);
        assert_eq!(get(&list, "lhm").label, Some("Not set up"));
        assert!(list.iter().filter(|d| d.optional).all(|d| d.install.is_none()));
    }

    #[test]
    fn pawnio_missing_offers_its_own_installer() {
        // Without administrator rights: PawnIO's setup through the Windows prompt,
        // winget after it.
        let mut p = windows();
        p.admin = Some(false);
        p.pawnio = None;
        let d = pawnio(&p);
        assert_eq!(d.state, DepState::Missing);
        let how = d.install.unwrap();
        assert_eq!((how.method, how.methods.as_slice()), (Method::Direct, [Method::Direct, Method::Winget].as_slice()));
        assert_eq!((how.version, how.source, how.prompt, how.update), (Some("2.2.0"), Some("GitHub"), true, false));
        assert_eq!(how.package, PAWNIO_PACKAGE);
        assert!(d.fix.unwrap().contains("Windows asks for permission"));
        assert_eq!(d.links, [PAWNIO_LINK], "the website stays as the manual way");
        // Without winget the direct way remains.
        p.winget = false;
        assert_eq!(pawnio(&p).install.unwrap().methods, [Method::Direct]);
    }

    #[test]
    fn without_a_pinned_installer_winget_or_the_website() {
        let mut p = windows();
        p.admin = Some(false);
        let how = installer_with(&p, Some(&official::PAWNIO), None, PAWNIO_PACKAGE, false).unwrap();
        assert_eq!((how.method, how.version, how.source, how.prompt), (Method::Winget, None, None, false));
        p.winget = false;
        assert_eq!(installer_with(&p, Some(&official::PAWNIO), None, PAWNIO_PACKAGE, false), None);
        // With administrator rights winget is never offered.
        p.winget = true;
        p.admin = Some(true);
        assert_eq!(installer_with(&p, Some(&official::PAWNIO), None, PAWNIO_PACKAGE, false), None);
    }

    #[test]
    fn with_administrator_rights_the_makers_installers_are_offered() {
        // What `probe` finds then: winget left alone, with the reason.
        let mut p = windows();
        p.winget = false;
        p.winget_note = Some(super::super::install::ELEVATED.to_string());
        p.pawnio = None;
        p.webview2 = None;
        let list = evaluate(&p);
        for id in ["pawnio", "webview2"] {
            let how = get(&list, id).install.clone().unwrap();
            assert_eq!((how.methods.as_slice(), how.prompt), ([Method::Direct].as_slice(), false), "{id}");
        }
        let pawn = get(&list, "pawnio");
        assert_eq!(pawn.fix.as_deref(), Some("Install it here; Candela uses it right away."));
        assert_eq!(pawn.links, [PAWNIO_LINK]);
        assert_eq!(get(&list, "webview2").links, [WEBVIEW2_LINK]);
        // An old PawnIO is updated the same way.
        let mut p = windows();
        p.winget = false;
        p.pawnio.as_mut().unwrap().version = Some("2.0.1.0".into());
        let d = pawnio(&p);
        assert!(d.install.as_ref().is_some_and(|i| i.update && i.methods == [Method::Direct]));
        assert!(d.fix.unwrap().starts_with("Update it here"));
    }

    #[test]
    fn versions_compare_by_number() {
        assert_eq!(version_below("2.0.1.0", &PAWNIO_MIN), Some(true));
        assert_eq!(version_below("2.1.0.0", &PAWNIO_MIN), Some(true));
        assert_eq!(version_below("2.2.0.0", &PAWNIO_MIN), Some(false));
        assert_eq!(version_below("2.10.0", &PAWNIO_MIN), Some(false));
        assert_eq!(version_below("3", &PAWNIO_MIN), Some(false));
        assert_eq!(version_below("v1.9.25200", &WINGET_MIN), Some(false));
        assert_eq!(version_below("v1.6.3133", &WINGET_MIN), Some(true));
        assert_eq!(version_below("1.6.3482", &WINGET_MIN), Some(false));
        assert_eq!(version_below("unknown", &WINGET_MIN), None);
        assert_eq!(version_below("", &WINGET_MIN), None);
    }

    #[test]
    fn an_old_pawnio_is_offered_as_an_update() {
        let mut p = windows();
        p.pawnio.as_mut().unwrap().version = Some("2.0.1.0".into());
        let d = pawnio(&p);
        assert_eq!(d.state, DepState::Outdated);
        assert!(d.install.as_ref().is_some_and(|i| i.update && i.method == Method::Direct));
        assert!(d.detail.unwrap().contains("FACEIT"));
        // Without administrator rights that comes first, and the update is still offered.
        p.admin = Some(false);
        let d = pawnio(&p);
        assert_eq!(d.state, DepState::Problem);
        assert!(d.install.as_ref().is_some_and(|i| i.update));
        assert!(d.fix.unwrap().starts_with("Run Candela with administrator rights"));
        // 2.2.0 and newer are fine; a version that can't be read isn't called old.
        let mut p = windows();
        p.pawnio.as_mut().unwrap().version = Some("2.2.0.0".into());
        assert_eq!(pawnio(&p).state, DepState::Ok);
        p.pawnio.as_mut().unwrap().version = None;
        assert_eq!(pawnio(&p).state, DepState::Ok);
    }

    #[test]
    fn pawnio_problems_name_the_fix() {
        let mut p = windows();
        p.admin = Some(false);
        let d = pawnio(&p);
        assert_eq!((d.state, d.actions.as_slice()), (DepState::Problem, ["admin"].as_slice()));
        let mut p = windows();
        p.modules[1].1 = false;
        let d = pawnio(&p);
        assert_eq!(d.state, DepState::Problem);
        assert!(d.detail.unwrap().contains("AMDFamily17.bin"));
        // The NVIDIA module, new with this version, counts like the others, and what it
        // is for is said where there is such a card.
        let mut p = windows();
        *p.modules.last_mut().unwrap() = ("Nvidia.bin", false);
        let d = pawnio(&p);
        assert!(d.detail.unwrap().contains("Nvidia.bin"));
        assert!(d.needed_for.iter().any(|n| n.contains("hot spot")));
        p.nvidia = Some(false);
        assert!(!pawnio(&p).needed_for.iter().any(|n| n.contains("hot spot")));
        let mut p = windows();
        p.pawnio.as_mut().unwrap().lib = false;
        let d = pawnio(&p);
        assert_eq!(d.state, DepState::Problem);
        assert!(d.install.is_none() && d.fix.unwrap().contains("pawnio.eu"), "winget can't repair it");
        let mut p = windows();
        p.cpu_source = Some(Source { ok: false, error: Some("cannot open the PawnIO driver".into()), readings: 0 });
        let d = pawnio(&p);
        assert_eq!(d.state, DepState::Problem);
        assert!(d.detail.unwrap().ends_with("cannot open the PawnIO driver"));
        // With the CPU source off, its old error doesn't count.
        p.cpu_enabled = false;
        assert_eq!(pawnio(&p).state, DepState::Ok);
    }

    fn usb(name: &str, driver: Option<&str>, advice: UsbAdvice) -> UsbNeed {
        UsbNeed { name: name.into(), driver: driver.map(str::to_string), part: None, advice, problem: None, restart: false }
    }

    /// A device of several parts, with the driver of the part Candela opens.
    fn composite(name: &str, part: Option<&str>, advice: UsbAdvice) -> UsbNeed {
        UsbNeed { part: Some((0, part.map(str::to_string))), ..usb(name, Some("usbccgp"), advice) }
    }

    #[test]
    fn winusb_follows_the_connected_dongles() {
        let mut p = windows();
        p.usb = vec![
            usb("SL-INF Wireless transmitter", Some("WinUSB"), UsbAdvice::LConnect),
            usb("SL-INF Wireless receiver", Some("HidUsb"), UsbAdvice::LConnect),
        ];
        let d = winusb(&p);
        assert_eq!(d.state, DepState::Missing);
        assert_eq!(d.detail.as_deref(), Some("SL-INF Wireless receiver has the HidUsb driver."));
        assert!(d.install.is_none(), "no automatic install for a device driver");
        // The dongles get L-Connect, and no Zadig (it was offered for them before).
        let fix = d.fix.unwrap();
        assert!(fix.starts_with("SL-INF Wireless receiver: install L-Connect 3 once"), "{fix}");
        assert!(!fix.contains("Zadig"), "{fix}");
        assert_eq!(d.links, [LCONNECT_LINK]);
        p.usb[1].driver = Some("winusb".into());
        let d = winusb(&p);
        assert_eq!(d.state, DepState::Ok);
        p.usb[1].driver = None;
        assert!(winusb(&p).detail.unwrap().contains("receiver has no driver"));
    }

    #[test]
    fn winusb_judges_the_part_candela_opens() {
        let mut p = windows();
        // Before, a composite parent counted as fine whatever its parts had.
        p.usb = vec![composite("NZXT Kraken 2024 Elite", Some("HidUsb"), UsbAdvice::Replug)];
        let d = winusb(&p);
        assert_eq!(d.state, DepState::Missing);
        assert_eq!(d.detail.as_deref(), Some("NZXT Kraken 2024 Elite (interface 0) has the HidUsb driver."));
        p.usb[0].part = Some((0, None));
        assert_eq!(winusb(&p).detail.as_deref(), Some("NZXT Kraken 2024 Elite (interface 0) has no driver."));
        p.usb[0].part = Some((0, Some("WinUSB".into())));
        let d = winusb(&p);
        assert_eq!(d.state, DepState::Ok);
        assert_eq!(d.detail.as_deref(), Some("NZXT Kraken 2024 Elite (interface 0): WinUSB."));
        // A device of one part goes by its own driver: the composite driver is none.
        p.usb = vec![usb("Lian Li Vision 9.2\"", Some("usbccgp"), UsbAdvice::LConnect)];
        assert_eq!(winusb(&p).state, DepState::Missing);
    }

    /// An AXi power supply does with Corsair's driver, while Silicon Labs' library from
    /// it is used, or with WinUSB; the fix names both ways and what WinUSB costs.
    #[test]
    fn an_axi_power_supply_takes_corsairs_driver_or_winusb() {
        let mut p = windows();
        p.axi = true;
        p.usb = vec![usb("Corsair AX1500i", Some("SIUSBXP"), UsbAdvice::Corsair)];
        let d = winusb(&p);
        assert_eq!(d.state, DepState::Ok);
        assert_eq!(d.detail.as_deref(), Some("Corsair AX1500i: Corsair's driver."));
        p.usb.push(usb("Valkyrie VK B360-LCD", Some("WinUSB"), UsbAdvice::Zadig));
        assert_eq!(winusb(&p).detail.as_deref(), Some("Valkyrie VK B360-LCD: WinUSB. Corsair AX1500i: Corsair's driver."));
        // Corsair's driver, but its library isn't used.
        p.usb[0].problem = Some("Silicon Labs' library isn't in iCUE's folders".into());
        let d = winusb(&p);
        assert_eq!(d.state, DepState::Problem, "the driver is there");
        assert_eq!(d.detail.as_deref(), Some("Corsair AX1500i: Silicon Labs' library isn't in iCUE's folders."));
        let fix = d.fix.unwrap();
        assert!(fix.starts_with("Corsair AX1500i: install iCUE, which brings Corsair's driver, then stop iCUE and its Corsair service"), "{fix}");
        assert!(fix.contains("with Zadig, and iCUE, FanControl and HWiNFO lose it"), "{fix}");
        assert_eq!(d.links, [ZADIG_LINK]);
        // No driver; WinUSB.
        p.usb = vec![usb("Corsair AX1600i", None, UsbAdvice::Corsair)];
        assert_eq!(winusb(&p).detail.as_deref(), Some("Corsair AX1600i has no driver."));
        p.usb[0].driver = Some("WinUSB".into());
        assert_eq!(winusb(&p).state, DepState::Ok);
        // Corsair's driver does for the AXi only, and Zadig's page is named once.
        p.usb = vec![
            usb("Valkyrie VK B360-LCD", Some("SIUSBXP"), UsbAdvice::Zadig),
            usb("Corsair AX1600i", None, UsbAdvice::Corsair),
        ];
        let d = winusb(&p);
        assert_eq!(d.state, DepState::Missing);
        assert_eq!(d.links, [ZADIG_LINK]);
        assert!(winusb(&p).needed_for.iter().any(|n| n.contains("AXi")));
        // Experimental drivers off or the module not installed: not a word of an AXi.
        p.axi = false;
        let d = winusb(&p);
        assert_eq!(d.state, DepState::Missing, "the Valkyrie still needs it");
        let words = format!("{:?} {:?} {:?} {:?}", d.needed_for, d.detail, d.fix, d.links);
        assert!(!words.contains("AXi") && !words.contains("AX1600i") && !words.contains("iCUE"), "{words}");
        p.usb.remove(0);
        let d = winusb(&p);
        assert_eq!(d.state, DepState::NotNeeded);
        assert!(d.links.is_empty() && d.fix.is_none());
    }

    /// Corsair's older Asetek coolers join the AXi power supplies on the same card: the
    /// same two ways, the fix with "drives" for "reads"; nothing of them while
    /// experimental drivers are off or their module isn't installed.
    #[test]
    fn an_asetek_cooler_takes_corsairs_driver_or_winusb_on_the_same_card() {
        let mut p = windows();
        p.asetek = true;
        p.usb = vec![usb("Corsair Hydro H150i PRO", Some("SIUSBXP"), UsbAdvice::CorsairCooler)];
        let d = winusb(&p);
        assert_eq!(d.state, DepState::Ok);
        assert_eq!(d.detail.as_deref(), Some("Corsair Hydro H150i PRO: Corsair's driver."));
        assert!(d.needed_for.contains(&"Corsair's older Asetek coolers without Corsair's driver"));
        assert!(!d.needed_for.iter().any(|n| n.contains("AXi")));
        p.usb[0].driver = Some("WinUSB".into());
        assert_eq!(winusb(&p).detail.as_deref(), Some("Corsair Hydro H150i PRO: WinUSB."));
        // Its library isn't used; no driver.
        p.usb[0].driver = Some("SIUSBXP".into());
        p.usb[0].problem = Some("Silicon Labs' library isn't in iCUE's folders".into());
        assert_eq!(winusb(&p).state, DepState::Problem, "the driver is there");
        p.usb.push(usb("Corsair Hydro H80i GT", None, UsbAdvice::CorsairCooler));
        let d = winusb(&p);
        assert_eq!(d.state, DepState::Missing, "one has no driver");
        assert_eq!(
            d.detail.as_deref(),
            Some("Corsair Hydro H150i PRO: Silicon Labs' library isn't in iCUE's folders; Corsair Hydro H80i GT has no driver.")
        );
        assert_eq!(
            d.fix.as_deref(),
            Some(
                "Corsair Hydro H150i PRO, Corsair Hydro H80i GT: install iCUE, which brings Corsair's driver, then stop \
                 iCUE and its Corsair service while Candela uses it; or put WinUSB on it with Zadig, and iCUE and \
                 FanControl lose it until you undo that in Device Manager."
            )
        );
        assert_eq!(d.links, [ZADIG_LINK]);
        // With an AXi: each its own words, one card, Zadig's page once.
        p.axi = true;
        p.usb.push(usb("Corsair AX1600i", None, UsbAdvice::Corsair));
        let d = winusb(&p);
        let fix = d.fix.unwrap();
        assert!(fix.contains("Corsair AX1600i: install iCUE") && fix.contains("while Candela reads it"), "{fix}");
        assert!(fix.contains("while Candela uses it"), "{fix}");
        assert_eq!(d.links, [ZADIG_LINK]);
        // Experimental drivers off or the module not installed: not a word of a cooler.
        p.asetek = false;
        let d = winusb(&p);
        let words = format!("{:?} {:?} {:?}", d.needed_for, d.detail, d.fix);
        assert!(!words.contains("Hydro") && !words.contains("Asetek") && !words.contains("Candela uses it"), "{words}");
        p.axi = false;
        let d = winusb(&p);
        assert_eq!(d.state, DepState::NotNeeded);
        assert!(d.links.is_empty() && d.fix.is_none());
    }

    /// Fourth fix round, point 4: a cooler on Corsair's driver that a mark of this start
    /// of the PC holds back is on the card, with the driver's short note as its detail
    /// (fifth fix round, point 4) and restarting the PC as its fix, without Zadig's page;
    /// the card's state is "Problem", the driver being there (fifth fix round, point 3),
    /// and "Missing" beside a device that has no driver. Beside a dongle that needs
    /// L-Connect both fixes show. On WinUSB the mark isn't looked at, and Silicon Labs'
    /// library's problem comes first.
    #[test]
    fn a_cooler_left_alone_until_the_pc_restarts_is_on_the_winusb_card() {
        let note = candela_drivers::asetek::NOTE_HUNG_SHORT;
        let held = |driver: &str| corsairs_problem(UsbAdvice::CorsairCooler, Some(driver), || None, || Some(note));
        assert_eq!(held("SIUSBXP"), (Some(note.to_string()), true));
        assert_eq!(held("WinUSB"), (None, false), "on WinUSB the mark isn't looked at");
        let library = || Some("Silicon Labs' library isn't in iCUE's folders".to_string());
        assert_eq!(
            corsairs_problem(UsbAdvice::CorsairCooler, Some("SIUSBXP"), library, || Some(note)),
            (library(), false),
            "the library's problem first"
        );
        assert_eq!(corsairs_problem(UsbAdvice::Corsair, Some("SIUSBXP"), || None, || Some(note)), (None, false), "an AXi");

        let mut p = windows();
        p.asetek = true;
        let (problem, restart) = held("SIUSBXP");
        p.usb = vec![UsbNeed { problem, restart, ..usb("Corsair Hydro H150i PRO", Some("SIUSBXP"), UsbAdvice::CorsairCooler) }];
        let d = winusb(&p);
        assert_eq!(d.state, DepState::Problem);
        assert_eq!(d.detail.as_deref(), Some("Corsair Hydro H150i PRO: Corsair's driver stopped answering."));
        assert_eq!(d.fix.as_deref(), Some("Corsair Hydro H150i PRO: restart the PC."));
        assert!(d.links.is_empty(), "no Zadig");
        // Listed before another device, it keeps the card's saying device by device.
        p.usb.push(usb("Valkyrie VK B360-LCD", None, UsbAdvice::Zadig));
        let d = winusb(&p);
        assert_eq!(d.state, DepState::Missing, "one has no driver");
        assert_eq!(
            d.detail.as_deref(),
            Some("Corsair Hydro H150i PRO: Corsair's driver stopped answering; Valkyrie VK B360-LCD has no driver.")
        );
        p.usb.pop();
        p.usb.push(usb("SL-INF Wireless receiver", Some("HidUsb"), UsbAdvice::LConnect));
        let d = winusb(&p);
        assert_eq!(d.state, DepState::Missing, "the receiver has the wrong driver");
        let fix = d.fix.unwrap();
        assert!(fix.starts_with("SL-INF Wireless receiver: install L-Connect 3"), "{fix}");
        assert!(fix.ends_with(" Corsair Hydro H150i PRO: restart the PC."), "{fix}");
        assert_eq!(d.links, [LCONNECT_LINK]);
        // On WinUSB with a mark for its place: fine.
        let (problem, restart) = held("WinUSB");
        p.usb = vec![UsbNeed { problem, restart, ..usb("Corsair Hydro H150i PRO", Some("WinUSB"), UsbAdvice::CorsairCooler) }];
        let d = winusb(&p);
        assert_eq!((d.state, d.detail.as_deref()), (DepState::Ok, Some("Corsair Hydro H150i PRO: WinUSB.")));
    }

    #[test]
    fn winusb_advice_goes_by_the_device() {
        let mut p = windows();
        p.usb = vec![
            composite("ASUS ROG Ryujin II screen", Some("HidUsb"), UsbAdvice::Replug),
            usb("Valkyrie VK B360-LCD", None, UsbAdvice::Zadig),
            usb("Valkyrie VK B360-LCD", None, UsbAdvice::Zadig),
            usb("Lian Li UNI FAN TL FLEX (USB cable)", Some("WinUSB"), UsbAdvice::Replug),
        ];
        let d = winusb(&p);
        let fix = d.fix.unwrap();
        assert!(fix.starts_with("ASUS ROG Ryujin II screen: unplug and plug in again"), "{fix}");
        // Each device is named once; one with WinUSB isn't named at all.
        assert!(fix.contains(" Valkyrie VK B360-LCD: put WinUSB on exactly the part named above with Zadig"), "{fix}");
        assert_eq!(fix.matches("Valkyrie").count(), 1, "{fix}");
        assert!(!fix.contains("FLEX") && !fix.contains("L-Connect"), "{fix}");
        // The warning and the way back come with Zadig.
        assert!(fix.contains("never on a keyboard or mouse part"), "{fix}");
        assert!(fix.contains("may lose the device") && fix.contains("Device Manager"), "{fix}");
        assert_eq!(d.links, [ZADIG_LINK]);
        // Nothing connected needs it: nothing to download.
        p.usb.clear();
        assert!(winusb(&p).links.is_empty());
        // Every device it checks is named where it is needed.
        let needed = winusb(&p).needed_for.join(", ");
        let checked = ["FLEX", "Kraken", "Ryujin", "ROG motherboard", "Thermalright", "Turing", "DeepCool", "Valkyrie"];
        for device in checked {
            assert!(needed.contains(device), "{device}: {needed}");
        }
    }

    #[test]
    fn an_interface_is_told_by_its_instance_id() {
        let id = r"USB\VID_1E71&PID_3012&MI_00\7&1A2B3C4D&0&0000";
        assert!(names_interface(id, 0));
        assert!(!names_interface(id, 1));
        assert!(names_interface(r"usb\vid_0b05&pid_1988&mi_01\8&2&0&0001", 1));
        // The device itself, and an instance part that only looks like it.
        assert!(!names_interface(r"USB\VID_1E71&PID_3012\A1B2C3", 0));
        assert!(!names_interface(r"USB\VID_1E71&PID_3012\MI_00", 0));
        assert!(names_interface(r"USB\VID_1234&PID_0001&MI_0A\1", 10));
        assert_eq!(with_vendor("Turing", "Turing 9.2″ USB screen"), "Turing 9.2″ USB screen");
        assert_eq!(with_vendor("NZXT", "Kraken 2024 Elite"), "NZXT Kraken 2024 Elite");
    }

    #[test]
    fn webview2_only_matters_with_the_tray_app() {
        let mut p = windows();
        p.webview2 = None;
        let d = webview2(&p);
        assert_eq!(d.state, DepState::Missing);
        assert_eq!(d.install.unwrap().package, WEBVIEW2_PACKAGE);
        p.tray_app = false;
        assert_eq!(webview2(&p).state, DepState::NotNeeded);
    }

    #[test]
    fn nvidia_and_sensor_programs() {
        let mut p = windows();
        p.nvidia = Some(false);
        p.nvml_source = Some(Source { ok: false, error: Some("NVML not found".into()), readings: 0 });
        assert_eq!(nvidia(&p).state, DepState::NotNeeded);
        p.hwinfo_source = Some(Source { ok: true, error: None, readings: 120 });
        assert_eq!(hwinfo(&p).state, DepState::Ok);
        p.hwinfo_enabled = false;
        let d = hwinfo(&p);
        assert_eq!(d.label, Some("Off"));
        assert!(d.detail.unwrap().contains("off in Settings"));
        p.lhm_url = Some("http://127.0.0.1:8085/data.json".into());
        p.lhm_source = Some(Source { ok: false, error: Some("connection refused".into()), readings: 0 });
        let d = lhm(&p);
        assert_eq!(d.state, DepState::Problem);
        assert!(d.detail.unwrap().contains("connection refused"));
    }

    fn gpu(provider: Option<&str>) -> AmdGpu {
        AmdGpu {
            name: "AMD Radeon RX 7900 XTX".into(),
            provider: provider.map(str::to_string),
            driver_version: Some("32.0.12033.1030".into()),
            software: Some("24.12.1".into()),
        }
    }

    #[test]
    fn the_amd_driver_is_listed_only_with_an_amd_card() {
        let mut p = windows();
        assert!(!evaluate(&p).iter().any(|d| d.id == "amd"));
        p.amd_gpus = vec![gpu(Some("Advanced Micro Devices, Inc."))];
        p.adlx = true;
        let list = evaluate(&p);
        let ids: Vec<&str> = list.iter().map(|d| d.id).collect();
        assert_eq!(ids, ["pawnio", "winusb", "webview2", "nvidia", "amd", "hwinfo", "lhm"]);
        let d = get(&list, "amd");
        assert_eq!((d.state, d.version.as_deref()), (DepState::Ok, Some("24.12.1")));
        assert!(d.detail.as_deref().unwrap().contains("ADLX is there"));
        // No winget package of Adrenalin: AMD's page.
        assert!(d.install.is_none() && d.links == [AMD_LINK]);
        p.adlx = false;
        let d = amd(&p).unwrap();
        assert_eq!(d.state, DepState::Problem);
        assert!(d.detail.unwrap().contains("amdadlx64.dll"));
        // Windows' basic display driver, or none.
        p.amd_gpus = vec![gpu(Some("Microsoft"))];
        let d = amd(&p).unwrap();
        assert_eq!(d.state, DepState::Missing);
        assert_eq!(d.detail.as_deref(), Some("AMD Radeon RX 7900 XTX has a driver from Microsoft, not AMD's."));
        assert!(d.fix.unwrap().contains("AMD's website"));
        p.amd_gpus = vec![gpu(None)];
        assert!(amd(&p).unwrap().detail.unwrap().ends_with("has no driver."));
    }

    /// A raw SMBIOS table: the 8-byte header, then `structures`.
    fn smbios(structures: &[Vec<u8>]) -> Vec<u8> {
        let mut out = vec![0u8; 8];
        for s in structures {
            out.extend_from_slice(s);
        }
        out
    }

    /// A memory device (type 17) of `size` MB with its maker and part number.
    fn stick(size: u16, maker: &str, part: &str) -> Vec<u8> {
        let mut f = vec![0u8; 0x28];
        f[0] = 17;
        f[1] = 0x28;
        f[0x0C..0x0E].copy_from_slice(&size.to_le_bytes());
        if maker.is_empty() {
            // No strings (index 0): the set is two zeros.
            f.extend_from_slice(&[0, 0]);
            return f;
        }
        f[0x17] = 1;
        f[0x1A] = 2;
        for t in [maker, part] {
            f.extend_from_slice(t.as_bytes());
            f.push(0);
        }
        f.push(0);
        f
    }

    #[test]
    fn rgb_memory_is_found_in_the_smbios_table() {
        let bios = vec![0u8, 4, 0, 0, b'X', 0, 0];
        let no_strings = vec![32u8, 4, 1, 0, 0, 0];
        let table = smbios(&[
            bios,
            no_strings,
            stick(16384, "Corsair", "CMP32GX5M2X6600C32"),
            stick(0, "", ""),
            stick(16384, "Corsair", "CMP32GX5M2X6600C32"),
            stick(8192, "Kingston", "KF560C40-16"),
            stick(16384, "Corsair", "CMK32GX5M2B5600C36"),
            vec![127, 4, 2, 0, 0, 0],
        ]);
        let sticks = smbios_memory(&table);
        assert_eq!(sticks.len(), 4, "{sticks:?}");
        assert_eq!(sticks[0], ("Corsair".to_string(), "CMP32GX5M2X6600C32".to_string()));
        // Vengeance without RGB (CMK) and other makers don't count; the same kit once.
        assert_eq!(rgb_ram(&sticks), ["Corsair CMP32GX5M2X6600C32"]);
        assert!(smbios_memory(&[1, 2, 3]).is_empty());
        assert!(smbios_memory(&smbios(&[vec![17, 0x28, 0, 0]])).is_empty(), "cut short");
    }

    #[test]
    fn the_pawnio_notice_shows_only_when_hardware_needs_it() {
        let mut p = windows();
        p.pawnio = None;
        let missing = Some(pawnio(&p));
        let aio = PawnIoNeeds { aio: vec!["Galahad II LCD".into()], ..PawnIoNeeds::default() };
        let n = pawnio_notice(missing.clone(), &aio);
        assert!(n.show);
        assert_eq!(n.reasons[0].what, "aio");
        assert!(n.reasons[0].text.starts_with("Galahad II LCD's pump"));
        assert!(n.dependency.as_ref().unwrap().install.is_some(), "with its install");
        // Nothing that needs it, HWiNFO giving the CPU temperature, or PawnIO there.
        assert!(!pawnio_notice(missing.clone(), &PawnIoNeeds::default()).show);
        let elsewhere = PawnIoNeeds { cpu_temp_elsewhere: true, ..aio.clone() };
        assert!(!pawnio_notice(missing.clone(), &elsewhere).show);
        assert!(!pawnio_notice(Some(pawnio(&windows())), &aio).show);
        // RAM lighting needs it whatever gives the CPU temperature.
        let ram = PawnIoNeeds { ram: vec!["Corsair CMP32GX5M2X6600C32".into()], cpu_temp_elsewhere: true, ..PawnIoNeeds::default() };
        let n = pawnio_notice(missing, &ram);
        assert!(n.show && n.reasons.len() == 1 && n.reasons[0].what == "ram");
        // Not on Linux, which has no PawnIO row.
        assert!(!pawnio_notice(None, &aio).show);
    }

    #[test]
    fn linux_lists_its_own_setup() {
        let p = Probe { os: Os::Linux, udev_rule: Some(false), i2c_dev: Some(true), nvidia: Some(false), ..Probe::default() };
        let list = evaluate(&p);
        let ids: Vec<&str> = list.iter().map(|d| d.id).collect();
        assert_eq!(ids, ["udev", "i2c", "nvidia", "lhm"]);
        assert_eq!(get(&list, "udev").state, DepState::Missing);
        assert!(get(&list, "udev").fix.as_deref().unwrap().contains(LINUX_DOC));
        assert_eq!(get(&list, "i2c").state, DepState::Ok);
        assert!(list.iter().all(|d| d.install.is_none()));
        assert!(evaluate(&Probe::default()).is_empty());
    }

    #[test]
    fn the_udev_rules_are_installed_only_where_a_device_opens() {
        let linux = |devices: &[(&str, bool)], dropped| Probe {
            os: Os::Linux,
            udev_rule: Some(true),
            udev_dropped: dropped,
            udev_devices: devices.iter().map(|&(n, o)| (n.to_string(), o)).collect(),
            ..Probe::default()
        };
        let udev = |p: &Probe| get(&evaluate(p), "udev").clone();
        let open = udev(&linux(&[("Corsair Commander PRO", true)], false));
        assert_eq!(open.state, DepState::Ok);
        assert!(open.detail.unwrap().contains("Corsair Commander PRO"));
        // A rule file alone is no proof.
        let closed = udev(&linux(&[("Corsair Commander PRO", true), ("Lian Li UNI HUB", false)], false));
        assert_eq!(closed.state, DepState::Problem);
        let detail = closed.detail.unwrap();
        assert!(detail.contains("Lian Li UNI HUB") && !detail.contains("Corsair"), "{detail}");
        assert!(closed.fix.unwrap().contains(LINUX_DOC));
        let none = udev(&linux(&[], false));
        assert_eq!(none.state, DepState::Ok);
        assert!(!none.detail.unwrap().contains("can open"));
        // Rules of an older guide, which udev skips here.
        assert_eq!(udev(&linux(&[], true)).state, DepState::Outdated);
        // The RAM lighting's buses: loaded, but closed to this account.
        let i2c = |access| get(&evaluate(&Probe { os: Os::Linux, i2c_dev: Some(true), i2c_access: access, ..Probe::default() }), "i2c").state;
        assert_eq!((i2c(Some(false)), i2c(Some(true)), i2c(None)), (DepState::Problem, DepState::Ok, DepState::Ok));
    }

    #[test]
    fn rules_of_an_older_guide_are_told_by_their_groups() {
        let old = r#"SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1b1c", TAG+="uaccess", GROUP="plugdev", MODE="0660""#;
        let new = r#"SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1b1c", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660""#;
        let debian = "root:x:0:\nplugdev:x:46:me\nme:x:1000:\n";
        assert!(!skipped_groups(old, debian));
        assert!(skipped_groups(old, "root:x:0:\nme:x:1000:\n"));
        assert!(skipped_groups(&old.replace("plugdev", "me"), debian));
        assert!(!skipped_groups(new, "root:x:0:\n"));
        assert!(!skipped_groups(&format!("# {old}"), "root:x:0:\n"));
    }

    #[test]
    fn the_devices_checked_are_the_usb_hid_devices_a_driver_opens() {
        let root = std::env::temp_dir().join(format!("candela-hid-access-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let node = |name: &str, uevent: &str| {
            let dir = root.join("sys").join(name).join("device");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("uevent"), uevent).unwrap();
        };
        node("hidraw0", "HID_ID=0003:00000627:00000001\nHID_NAME=QEMU QEMU USB Tablet\n");
        node("hidraw1", "HID_ID=0003:00001B1C:00000C10\nHID_NAME=Corsair Commander PRO\n");
        node("hidraw2", "HID_ID=0005:00001B1C:00000C10\nHID_NAME=Over Bluetooth\n");
        node("hidraw3", "HID_ID=0003:00001B1C:00000C10\n");
        let can_open = |p: &std::path::Path| p.ends_with("hidraw1");
        let found = hid_access(&root.join("sys"), &root.join("dev"), &can_open);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found, [("1b1c:0c10".to_string(), false), ("Corsair Commander PRO".to_string(), true)]);
    }
}
