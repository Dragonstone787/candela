//! The CPU temperature on Windows without HWiNFO or LibreHardwareMonitor,
//! through PawnIO (<https://pawnio.eu>): Tctl on AMD Zen processors (plus Tdie
//! where Tctl has an offset, and each CCD) with the `AMDFamily17` module, and
//! the package temperature on Intel processors with `IntelMSR`.
//!
//! PawnIO is a signed kernel driver that runs small signed modules. Candela
//! loads `PawnIOLib.dll` from the PawnIO installation and the module blob from
//! its own folder (the Windows build ships `AMDFamily17.bin` and `IntelMSR.bin`
//! next to `candela.exe`), with the loader the RAM lighting uses
//! ([`candela_smbus::pawnio`]). PawnIO needs administrator rights.
//!
//! AMD's temperature registers are read over the SMN, whose index and data
//! registers sit in the PCI configuration space of the root complex (00:00.0).
//! HWiNFO, LibreHardwareMonitor and other tools use the same pair and agree to
//! hold the `Global\Access_PCI` mutex around such accesses; this source holds
//! it for each second's reads (a few dozen microseconds). Intel's MSRs need no
//! lock.
//!
//! Without PawnIO, administrator rights or the module file, or on a processor
//! it can't read, the source has no readings and its error says why (the
//! sensors page shows it next to the source). It tries to open PawnIO again
//! after 10 s, 30 s and then every minute, since PawnIO may be installed or
//! the module file put back while Candela runs, except where nothing changes
//! without a restart (no administrator rights, a processor that isn't
//! supported).
//!
//! Readings: `pawnio/cpu/tctl`, `pawnio/cpu/tdie`, `pawnio/cpu/tccd1`... (AMD),
//! `pawnio/cpu/package` (Intel), labelled like Linux's k10temp and coretemp.
//!
//! While an auto-profile rule pauses SMBus devices (to keep Candela away from the
//! kernel driver while a game with anti-cheat runs), this source closes its
//! PawnIO handle too, which unloads its module, and reads nothing until the rule
//! ends ([`crate::pause_kernel_access`]).

// Only the Windows build creates the source; the logic is tested everywhere.
#![cfg_attr(not(windows), allow(dead_code))]

mod amd;
mod cpuid;
mod intel;

use crate::poller::BlockingSource;
use crate::util::{clean_cpu_name, reading};
use candela_core::{DeviceError, SensorKind, SensorReading};
use candela_smbus::pawnio::{E_NOT_SUPPORTED, OpenError, PawnIoExec};
use candela_smbus::sysmutex::{Acquired, SystemMutex};
use cpuid::{CpuId, Vendor};
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The source's name in the UI.
pub(crate) const NAME: &str = "CPU (PawnIO)";
/// The mutex Windows hardware tools hold around PCI configuration accesses.
pub(crate) const PCI_MUTEX_NAME: &str = "Global\\Access_PCI";
/// How long to wait for another program to release it; tools hold it for
/// microseconds at a time.
const PCI_LOCK_TIMEOUT: Duration = Duration::from_millis(100);
/// Wait before the next attempt to open PawnIO after the n-th failure in a row
/// (the last one repeats).
const REOPEN_BACKOFF: [Duration; 3] = [
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_secs(60),
];
/// Values outside this range are read errors, not temperatures.
const PLAUSIBLE: RangeInclusive<f64> = -40.0..=150.0;

/// Set while PawnIO must not be used (see [`crate::pause_kernel_access`]).
pub(crate) use candela_smbus::pawnio::KERNEL_PAUSED;

/// What the source says while paused.
const PAUSED: &str = "Paused while a game runs: an auto-profile rule pauses SMBus devices, so \
Candela stays away from PawnIO (and doesn't read the CPU temperature through it) until the game exits";

pub(crate) const ID_TCTL: &str = "pawnio/cpu/tctl";
pub(crate) const ID_TDIE: &str = "pawnio/cpu/tdie";
pub(crate) const ID_PACKAGE: &str = "pawnio/cpu/package";
/// CCD n (counting from 1) is `pawnio/cpu/tccd<n>`.
const ID_CCD_PREFIX: &str = "pawnio/cpu/tccd";

/// What the source needs from the system: PawnIO modules and the PCI mutex.
pub(crate) trait Platform: Send + 'static {
    type Exec: PawnIoExec + 'static;
    /// Opens PawnIO with the module blob `file` loaded.
    fn open_module(&mut self, file: &str) -> Result<Self::Exec, OpenError>;
    /// Opens (or creates) the mutex called [`PCI_MUTEX_NAME`].
    fn pci_mutex(&mut self) -> std::io::Result<Box<dyn SystemMutex>>;
}

/// What to read on this processor.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Amd(amd::Plan),
    Intel,
}

impl Target {
    fn module_file(self) -> &'static str {
        match self {
            Target::Amd(_) => amd::MODULE_FILE,
            Target::Intel => intel::MODULE_FILE,
        }
    }
}

/// `"AMD Ryzen 9 9950X3D (family 1Ah, model 44h)"`.
fn describe(cpu: &CpuId) -> String {
    let name = clean_cpu_name(&cpu.brand);
    let name = if name.is_empty() {
        "This processor".to_string()
    } else {
        name
    };
    format!(
        "{name} (family {:X}h, model {:02X}h)",
        cpu.family, cpu.model
    )
}

/// Why a processor without CPUID (not x86-64) isn't read.
const NOT_X86: &str = "Candela reads the CPU temperature through PawnIO only on x86-64 \
processors (AMD or Intel); HWiNFO or LibreHardwareMonitor may read this one";

/// What to read on `cpu`, or why it can't be read (for the user).
fn target(cpu: Option<&CpuId>) -> Result<Target, String> {
    let Some(cpu) = cpu else {
        return Err(NOT_X86.into());
    };
    let name = describe(cpu);
    match cpu.vendor {
        Vendor::Amd if amd::is_zen(cpu.family) => Ok(Target::Amd(amd::Plan::new(
            cpu.family, cpu.model, &cpu.brand,
        ))),
        Vendor::Amd if cpu.family < 0x17 => Err(format!(
            "{name} is older than Ryzen: Candela reads the temperature of AMD's Zen processors \
             (Ryzen, Threadripper, EPYC; families 17h, 19h and 1Ah) only. HWiNFO or \
             LibreHardwareMonitor can read this one."
        )),
        Vendor::Amd => Err(format!(
            "{name} is not one of the AMD processor families Candela knows (Zen: 17h, 19h and \
             1Ah), so it doesn't read its temperature. HWiNFO or LibreHardwareMonitor may."
        )),
        Vendor::Intel if cpu.package_thermal => Ok(Target::Intel),
        Vendor::Intel => Err(format!(
            "{name} has no package temperature sensor (CPUID leaf 6), which is what Candela \
             reads on Intel processors. HWiNFO or LibreHardwareMonitor can read its core \
             temperatures."
        )),
        Vendor::Other => Err(format!(
            "{name} is made by neither AMD nor Intel (CPUID vendor \"{}\"), so Candela can't \
             read its temperature. HWiNFO or LibreHardwareMonitor may.",
            cpu.vendor_name
        )),
    }
}

/// Why the source can't read.
#[derive(Debug)]
struct Failure {
    message: String,
    /// Trying again can't help before Candela restarts.
    permanent: bool,
}

impl Failure {
    fn retry(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            permanent: false,
        }
    }

    fn permanent(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            permanent: true,
        }
    }
}

const MEANWHILE: &str = "HWiNFO or LibreHardwareMonitor can provide it meanwhile";

/// What the user is told when the module `file` would not open.
fn open_failure(error: &OpenError, file: &str) -> Failure {
    match error {
        OpenError::NotInstalled => Failure::retry(format!(
            "PawnIO is not installed, so Candela can't read the CPU temperature itself. Install \
             it from https://pawnio.eu (or run `winget install namazso.PawnIO`); {MEANWHILE}."
        )),
        OpenError::NotElevated => Failure::permanent(format!(
            "Candela runs without administrator rights, which PawnIO needs to read the CPU \
             temperature. Use Run with administrator rights on the Devices page (or run \
             `candela install`); {MEANWHILE}."
        )),
        OpenError::ModuleMissing { dir, error } => Failure::retry(format!(
            "{file} not found in {} ({error}), so Candela can't read the CPU temperature. It \
             comes with Candela for Windows: put it back next to candela.exe (it is also in the \
             signed PawnIO.Modules release, https://github.com/namazso/PawnIO.Modules/releases).",
            dir.display()
        )),
        OpenError::ModuleInvalid { path } => Failure::retry(format!(
            "{} is not a PawnIO module; replace it with the one that comes with Candela to read \
             the CPU temperature.",
            path.display()
        )),
        OpenError::LibraryLoad { path, error } => Failure::retry(format!(
            "cannot load {}: {error}; reinstall PawnIO to read the CPU temperature.",
            path.display()
        )),
        OpenError::LibraryFunctions { path } => Failure::retry(format!(
            "{} lacks the PawnIO functions; reinstall PawnIO to read the CPU temperature.",
            path.display()
        )),
        OpenError::Open(code) => Failure::retry(format!(
            "cannot open the PawnIO driver (0x{code:08X}); reinstall PawnIO or restart Windows \
             to read the CPU temperature."
        )),
        OpenError::Load {
            code: E_NOT_SUPPORTED,
            ..
        } => Failure::permanent(format!(
            "PawnIO's {} module doesn't support this processor, so Candela can't read its \
             temperature.",
            file.trim_end_matches(".bin")
        )),
        OpenError::Load { path, code } => Failure::retry(format!(
            "PawnIO refused {} (0x{code:08X}); use the unmodified signed module that comes with \
             Candela to read the CPU temperature.",
            path.display()
        )),
    }
}

/// Why one read went wrong.
enum ReadError {
    /// This second's values are lost; the next poll uses the same session.
    Skip(String),
    /// The session is broken: close it and open PawnIO again later (or never).
    Failed(Failure),
}

/// An open module and what reading through it needs.
enum Session<E> {
    Amd {
        exec: E,
        mutex: Box<dyn SystemMutex>,
        plan: amd::Plan,
    },
    Intel {
        exec: E,
        tjmax: f64,
    },
}

/// Holds a [`SystemMutex`] until dropped.
struct Held<'a>(&'a dyn SystemMutex);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0.release();
    }
}

/// Takes the PCI mutex, or says why this second's reads are skipped.
fn hold(mutex: &dyn SystemMutex) -> Result<Held<'_>, ReadError> {
    match mutex.acquire(PCI_LOCK_TIMEOUT) {
        Ok(Acquired::Clean) => {}
        Ok(Acquired::Abandoned) => {
            tracing::warn!("another program exited while holding {PCI_MUTEX_NAME}; continuing");
        }
        Err(DeviceError::Timeout) => {
            return Err(ReadError::Skip(format!(
                "another program held the PCI lock ({PCI_MUTEX_NAME}) for over {} ms; no CPU \
                 temperature this second",
                PCI_LOCK_TIMEOUT.as_millis()
            )));
        }
        Err(e) => {
            return Err(ReadError::Skip(format!(
                "waiting for the PCI lock ({PCI_MUTEX_NAME}) failed: {e}"
            )));
        }
    }
    Ok(Held(mutex))
}

/// Runs a PawnIO read function that takes one cell and returns one.
fn read_cell<E: PawnIoExec>(exec: &mut E, function: &str, input: u32) -> Result<u64, u32> {
    let mut out = [0u64; 1];
    exec.execute(function, &[u64::from(input)], &mut out)
        .map(|_| out[0])
        .map_err(|hr| hr as u32)
}

/// A failed SMN read.
fn smn_failure(code: u32) -> ReadError {
    ReadError::Failed(if code == E_NOT_SUPPORTED {
        // The module checks that 00:00.0 is AMD's before every read.
        Failure::permanent(
            "PawnIO can't reach the CPU's temperature registers: PCI device 00:00.0 is not an \
             AMD root complex (is Windows running in a virtual machine?)",
        )
    } else {
        Failure::retry(format!(
            "reading the CPU temperature through PawnIO failed (0x{code:08X})"
        ))
    })
}

fn temperature(
    id: impl Into<String>,
    hardware: &str,
    label: impl Into<String>,
    celsius: f64,
) -> SensorReading {
    reading(id, hardware, SensorKind::Temperature, label, celsius, "°C")
}

/// One second's reads on an AMD processor: everything inside one hold of the
/// PCI mutex, decoded afterwards.
fn read_amd<E: PawnIoExec>(
    exec: &mut E,
    mutex: &dyn SystemMutex,
    plan: &amd::Plan,
    hardware: &str,
) -> Result<Vec<SensorReading>, ReadError> {
    let count = plan.ccds.map_or(0, |c| c.count);
    let mut ccds = Vec::with_capacity(count as usize);
    let tctl_raw = {
        let _held = hold(mutex)?;
        let raw = read_cell(exec, amd::FN_READ_SMN, amd::THM_TCON_CUR_TMP).map_err(smn_failure)?;
        if let Some(regs) = plan.ccds {
            for ccd in 0..regs.count {
                let raw =
                    read_cell(exec, amd::FN_READ_SMN, regs.address(ccd)).map_err(smn_failure)?;
                ccds.push(raw as u32);
            }
        }
        raw as u32
    };
    let tctl = amd::decode_tctl(tctl_raw);
    if !PLAUSIBLE.contains(&tctl) {
        return Err(ReadError::Skip(format!(
            "Tctl read as {tctl:.1} °C (register 0x{tctl_raw:08X}), which can't be right; ignored"
        )));
    }
    let mut out = Vec::with_capacity(2 + ccds.len());
    out.push(temperature(ID_TCTL, hardware, "Tctl", tctl));
    if let Some(offset) = plan.tctl_offset {
        out.push(temperature(ID_TDIE, hardware, "Tdie", tctl - offset));
    }
    for (i, &raw) in ccds.iter().enumerate() {
        if let Some(celsius) = amd::decode_ccd(raw).filter(|t| PLAUSIBLE.contains(t)) {
            let n = i + 1;
            out.push(temperature(
                format!("{ID_CCD_PREFIX}{n}"),
                hardware,
                format!("Tccd{n}"),
                celsius,
            ));
        }
    }
    Ok(out)
}

/// One second's read on an Intel processor.
fn read_intel<E: PawnIoExec>(
    exec: &mut E,
    tjmax: f64,
    hardware: &str,
) -> Result<Vec<SensorReading>, ReadError> {
    let raw =
        read_cell(exec, intel::FN_READ_MSR, intel::IA32_PACKAGE_THERM_STATUS).map_err(|code| {
            ReadError::Failed(Failure::retry(format!(
                "reading the CPU temperature through PawnIO failed (0x{code:08X})"
            )))
        })?;
    let celsius = intel::decode_package(raw, tjmax);
    if !PLAUSIBLE.contains(&celsius) {
        return Err(ReadError::Skip(format!(
            "the package temperature read as {celsius:.0} °C (MSR 1B1h 0x{raw:X}), which can't \
             be right; ignored"
        )));
    }
    Ok(vec![temperature(ID_PACKAGE, hardware, "Package", celsius)])
}

impl<E: PawnIoExec> Session<E> {
    fn read(&mut self, hardware: &str) -> Result<Vec<SensorReading>, ReadError> {
        match self {
            Session::Amd { exec, mutex, plan } => read_amd(exec, &**mutex, plan, hardware),
            Session::Intel { exec, tjmax } => read_intel(exec, *tjmax, hardware),
        }
    }
}

/// The CPU temperature source.
pub(crate) struct PawnIoCpuSource<P: Platform> {
    platform: P,
    /// The processor's name, as the other sources name it.
    hardware: String,
    target: Result<Target, String>,
    session: Option<Session<P::Exec>>,
    /// Why the last attempt failed; returned until the next one.
    last_error: Option<String>,
    /// No more attempts: nothing changes before Candela restarts.
    given_up: bool,
    next_open: Instant,
    /// Failed attempts in a row.
    failures: usize,
    /// The last failure logged, so a repeated one is logged once.
    logged: Option<String>,
    /// Set while PawnIO must not be used.
    paused: &'static AtomicBool,
    /// The last poll was paused.
    was_paused: bool,
}

impl<P: Platform> PawnIoCpuSource<P> {
    /// A source for this machine's processor.
    pub(crate) fn new(platform: P) -> Self {
        Self::with_cpu(platform, cpuid::this_cpu())
    }

    fn with_cpu(platform: P, cpu: Option<CpuId>) -> Self {
        Self::with_pause(platform, cpu, &KERNEL_PAUSED)
    }

    fn with_pause(platform: P, cpu: Option<CpuId>, paused: &'static AtomicBool) -> Self {
        let hardware = cpu
            .as_ref()
            .map(|c| clean_cpu_name(&c.brand))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "CPU".to_string());
        if let Some(c) = &cpu {
            tracing::debug!(
                "{NAME}: {} {:?}, family {:X}h model {:02X}h stepping {}",
                c.vendor_name,
                c.brand,
                c.family,
                c.model,
                c.stepping
            );
        }
        let target = target(cpu.as_ref());
        if let Err(why) = &target {
            tracing::info!("{NAME}: {why}");
        }
        Self {
            platform,
            hardware,
            target,
            session: None,
            last_error: None,
            given_up: false,
            next_open: Instant::now(),
            failures: 0,
            logged: None,
            paused,
            was_paused: false,
        }
    }

    fn open(&mut self, target: Target) -> Result<Session<P::Exec>, Failure> {
        let file = target.module_file();
        let mut exec = self
            .platform
            .open_module(file)
            .map_err(|e| open_failure(&e, file))?;
        let (session, what) = match target {
            Target::Amd(plan) => {
                let mutex = self.platform.pci_mutex().map_err(|e| {
                    Failure::retry(format!(
                        "cannot open the PCI lock {PCI_MUTEX_NAME} ({e}); Candela doesn't read \
                         the CPU temperature without it, so its reads never mix with those of \
                         another program that takes the lock"
                    ))
                })?;
                let mut what = String::from("Tctl");
                if plan.tctl_offset.is_some() {
                    what.push_str(", Tdie");
                }
                if let Some(c) = plan.ccds {
                    what.push_str(&format!(
                        " and up to {} CCDs (SMN 0x{:08X})",
                        c.count, c.first
                    ));
                }
                (Session::Amd { exec, mutex, plan }, what)
            }
            Target::Intel => {
                let raw = read_cell(&mut exec, intel::FN_READ_MSR, intel::MSR_TEMPERATURE_TARGET)
                    .map_err(|code| {
                    Failure::retry(format!(
                        "reading TjMax through PawnIO failed (0x{code:08X}), so the CPU \
                         temperature can't be worked out"
                    ))
                })?;
                let tjmax = intel::decode_tjmax(raw).ok_or_else(|| {
                    Failure::permanent(
                        "this processor reports no TjMax (MSR 1A2h), so Candela can't work out \
                         its temperature",
                    )
                })?;
                (
                    Session::Intel { exec, tjmax },
                    format!("the package temperature (TjMax {tjmax} °C)"),
                )
            }
        };
        tracing::info!(
            "{NAME}: reading {what} of the {} through PawnIO's {file}",
            self.hardware
        );
        Ok(session)
    }

    /// Records a failure: when to try again (or never), and the message.
    fn fail(&mut self, failure: Failure) -> anyhow::Error {
        if failure.permanent {
            self.given_up = true;
        } else {
            let wait = REOPEN_BACKOFF[self.failures.min(REOPEN_BACKOFF.len() - 1)];
            self.failures += 1;
            self.next_open = Instant::now() + wait;
        }
        if self.logged.as_deref() != Some(failure.message.as_str()) {
            tracing::info!("{NAME}: {}", failure.message);
            self.logged = Some(failure.message.clone());
        }
        self.last_error = Some(failure.message.clone());
        anyhow::anyhow!(failure.message)
    }
}

impl<P: Platform> BlockingSource for PawnIoCpuSource<P> {
    fn name(&self) -> &str {
        NAME
    }

    fn poll(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        let target = match &self.target {
            Ok(target) => *target,
            Err(why) => anyhow::bail!("{why}"),
        };
        if self.paused.load(Ordering::SeqCst) {
            // Closing the handle unloads the module: nothing of PawnIO stays in use.
            if self.session.take().is_some() {
                tracing::info!("{NAME}: PawnIO closed while a game runs (a rule pauses SMBus devices)");
            }
            self.was_paused = true;
            anyhow::bail!("{PAUSED}");
        }
        if std::mem::take(&mut self.was_paused) {
            // Back: open again now rather than after a pending wait.
            self.next_open = Instant::now();
            if !self.given_up {
                self.last_error = None;
            }
        }
        if self.session.is_none() {
            if (self.given_up || Instant::now() < self.next_open)
                && let Some(error) = &self.last_error
            {
                anyhow::bail!("{error}");
            }
            match self.open(target) {
                Ok(session) => {
                    self.session = Some(session);
                    self.failures = 0;
                    self.last_error = None;
                    self.logged = None;
                }
                Err(failure) => return Err(self.fail(failure)),
            }
        }
        let Some(session) = self.session.as_mut() else {
            return Ok(Vec::new());
        };
        match session.read(&self.hardware) {
            Ok(readings) => Ok(readings),
            Err(ReadError::Skip(message)) => {
                tracing::debug!("{NAME}: {message}");
                Err(anyhow::anyhow!(message))
            }
            Err(ReadError::Failed(failure)) => {
                self.session = None;
                Err(self.fail(failure))
            }
        }
    }
}

#[cfg(windows)]
pub(crate) use system::WindowsPlatform;

#[cfg(windows)]
mod system {
    use super::{PCI_MUTEX_NAME, Platform};
    use candela_smbus::pawnio::{self, Executor, OpenError};
    use candela_smbus::sysmutex::{NamedMutex, SystemMutex};
    use std::path::PathBuf;

    /// PawnIO's driver, the module blobs next to `candela.exe` and the named
    /// PCI mutex.
    pub(crate) struct WindowsPlatform {
        dir: PathBuf,
    }

    impl WindowsPlatform {
        pub(crate) fn new() -> Self {
            Self {
                dir: pawnio::exe_dir().unwrap_or_default(),
            }
        }
    }

    impl Platform for WindowsPlatform {
        type Exec = Executor;

        fn open_module(&mut self, file: &str) -> Result<Executor, OpenError> {
            pawnio::open_module(&self.dir, file)
        }

        fn pci_mutex(&mut self) -> std::io::Result<Box<dyn SystemMutex>> {
            Ok(Box::new(NamedMutex::open(PCI_MUTEX_NAME)?))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::amd::tests::{ccd_raw, tctl_raw};
    use super::*;
    use candela_smbus::mock::FakeMutex;
    use std::collections::{HashMap, VecDeque};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    type Journal = Arc<Mutex<Vec<String>>>;

    /// Register contents a test shares with the fake modules.
    #[derive(Clone, Default)]
    struct Registers {
        smn: Arc<Mutex<HashMap<u32, u32>>>,
        msr: Arc<Mutex<HashMap<u32, u64>>>,
        /// Every read fails with this HRESULT while set.
        fail: Arc<Mutex<Option<u32>>>,
    }

    impl Registers {
        fn smn(&self, address: u32, value: u32) {
            self.smn.lock().unwrap().insert(address, value);
        }
        fn msr(&self, msr: u32, value: u64) {
            self.msr.lock().unwrap().insert(msr, value);
        }
        fn fail(&self, code: Option<u32>) {
            *self.fail.lock().unwrap() = code;
        }
    }

    /// A loaded module: answers like `AMDFamily17` or `IntelMSR` would.
    struct FakeModule {
        file: String,
        journal: Journal,
        regs: Registers,
    }

    impl PawnIoExec for FakeModule {
        fn execute(
            &mut self,
            function: &str,
            input: &[u64],
            output: &mut [u64],
        ) -> Result<usize, i32> {
            // Both functions are declared with exactly one cell in and out.
            assert_eq!((input.len(), output.len()), (1, 1), "{function}");
            self.journal
                .lock()
                .unwrap()
                .push(format!("{function} {:x}", input[0]));
            if let Some(code) = *self.regs.fail.lock().unwrap() {
                return Err(code as i32);
            }
            let key = input[0] as u32;
            output[0] = match function {
                amd::FN_READ_SMN => {
                    assert_eq!(self.file, amd::MODULE_FILE);
                    u64::from(
                        self.regs
                            .smn
                            .lock()
                            .unwrap()
                            .get(&key)
                            .copied()
                            .unwrap_or(0),
                    )
                }
                intel::FN_READ_MSR => {
                    assert_eq!(self.file, intel::MODULE_FILE);
                    self.regs
                        .msr
                        .lock()
                        .unwrap()
                        .get(&key)
                        .copied()
                        .unwrap_or(0)
                }
                other => panic!("unexpected function {other}"),
            };
            Ok(1)
        }
    }

    struct FakePlatform {
        journal: Journal,
        regs: Registers,
        mutex: FakeMutex,
        /// The next opens fail with these, first one first.
        open_errors: Arc<Mutex<VecDeque<OpenError>>>,
        mutex_fails: Arc<Mutex<bool>>,
    }

    impl Platform for FakePlatform {
        type Exec = FakeModule;

        fn open_module(&mut self, file: &str) -> Result<FakeModule, OpenError> {
            self.journal.lock().unwrap().push(format!("open {file}"));
            if let Some(error) = self.open_errors.lock().unwrap().pop_front() {
                return Err(error);
            }
            Ok(FakeModule {
                file: file.to_string(),
                journal: Arc::clone(&self.journal),
                regs: self.regs.clone(),
            })
        }

        fn pci_mutex(&mut self) -> std::io::Result<Box<dyn SystemMutex>> {
            if *self.mutex_fails.lock().unwrap() {
                return Err(std::io::Error::other("access is denied"));
            }
            Ok(Box::new(self.mutex.clone()))
        }
    }

    /// A source on a fake system, with handles on that system.
    struct Rig {
        src: PawnIoCpuSource<FakePlatform>,
        journal: Journal,
        regs: Registers,
        mutex: FakeMutex,
        open_errors: Arc<Mutex<VecDeque<OpenError>>>,
        mutex_fails: Arc<Mutex<bool>>,
    }

    impl Rig {
        fn new(cpu: Option<CpuId>) -> Self {
            let journal: Journal = Arc::default();
            let regs = Registers::default();
            let mutex = FakeMutex::new(Arc::clone(&journal));
            let open_errors: Arc<Mutex<VecDeque<OpenError>>> = Arc::default();
            let mutex_fails: Arc<Mutex<bool>> = Arc::default();
            let platform = FakePlatform {
                journal: Arc::clone(&journal),
                regs: regs.clone(),
                mutex: mutex.clone(),
                open_errors: Arc::clone(&open_errors),
                mutex_fails: Arc::clone(&mutex_fails),
            };
            Self {
                src: PawnIoCpuSource::with_cpu(platform, cpu),
                journal,
                regs,
                mutex,
                open_errors,
                mutex_fails,
            }
        }

        fn fail_next_open(&self, error: OpenError) {
            self.open_errors.lock().unwrap().push_back(error);
        }

        /// Takes what happened so far.
        fn events(&self) -> Vec<String> {
            std::mem::take(&mut *self.journal.lock().unwrap())
        }

        /// Pretends the wait before the next attempt is over.
        fn skip_wait(&mut self) {
            self.src.next_open = Instant::now();
        }

        fn poll(&mut self) -> Result<Vec<(String, String, f64)>, String> {
            let readings = self.src.poll().map_err(|e| e.to_string())?;
            for r in &readings {
                assert_eq!(r.kind, SensorKind::Temperature);
                assert_eq!(r.unit, "°C");
                assert_eq!(r.hardware, self.src.hardware);
            }
            Ok(readings
                .into_iter()
                .map(|r| (r.id, r.label, r.value))
                .collect())
        }
    }

    fn cpu(vendor: Vendor, family: u32, model: u32, brand: &str) -> CpuId {
        CpuId {
            vendor,
            vendor_name: match vendor {
                Vendor::Amd => "AuthenticAMD",
                Vendor::Intel => "GenuineIntel",
                Vendor::Other => "HygonGenuine",
            }
            .to_string(),
            family,
            model,
            stepping: 0,
            brand: brand.to_string(),
            package_thermal: vendor == Vendor::Intel,
        }
    }

    fn ryzen_9000() -> CpuId {
        cpu(
            Vendor::Amd,
            0x1A,
            0x44,
            "AMD Ryzen 9 9950X3D 16-Core Processor",
        )
    }

    fn reading(id: &str, label: &str, value: f64) -> (String, String, f64) {
        (id.to_string(), label.to_string(), value)
    }

    fn smn_reads(addresses: impl IntoIterator<Item = u32>) -> Vec<String> {
        addresses
            .into_iter()
            .map(|a| format!("ioctl_read_smn {a:x}"))
            .collect()
    }

    #[test]
    fn ryzen_9000_tctl_and_both_ccds_under_the_pci_lock() {
        let mut rig = Rig::new(Some(ryzen_9000()));
        assert_eq!(rig.src.hardware, "AMD Ryzen 9 9950X3D");
        rig.regs.smn(0x0005_9800, tctl_raw(65.5, true));
        rig.regs.smn(0x0005_9B08, ccd_raw(60.25));
        rig.regs.smn(0x0005_9B0C, ccd_raw(58.0));
        assert_eq!(
            rig.poll().unwrap(),
            [
                reading(ID_TCTL, "Tctl", 65.5),
                reading("pawnio/cpu/tccd1", "Tccd1", 60.25),
                reading("pawnio/cpu/tccd2", "Tccd2", 58.0),
            ]
        );
        let mut expected = vec!["open AMDFamily17.bin".to_string(), "lock Clean".to_string()];
        expected.extend(smn_reads(
            [0x0005_9800]
                .into_iter()
                .chain((0..8).map(|i| 0x0005_9B08 + 4 * i)),
        ));
        expected.push("unlock".into());
        assert_eq!(rig.events(), expected);
        assert!(!rig.mutex.is_held());
        // The module stays loaded: the next second only reads.
        rig.regs.smn(0x0005_9800, tctl_raw(66.0, true));
        assert_eq!(rig.poll().unwrap()[0], reading(ID_TCTL, "Tctl", 66.0));
        let events = rig.events();
        assert_eq!(events.first().map(String::as_str), Some("lock Clean"));
        assert!(!events.iter().any(|e| e.starts_with("open")));
    }

    #[test]
    fn ryzen_1000_x_models_report_tdie_as_well() {
        let mut rig = Rig::new(Some(cpu(
            Vendor::Amd,
            0x17,
            0x01,
            "AMD Ryzen 7 1800X Eight-Core Processor",
        )));
        rig.regs.smn(0x0005_9800, tctl_raw(70.0, false));
        rig.regs.smn(0x0005_9954, ccd_raw(49.5));
        assert_eq!(
            rig.poll().unwrap(),
            [
                reading(ID_TCTL, "Tctl", 70.0),
                reading(ID_TDIE, "Tdie", 50.0),
                reading("pawnio/cpu/tccd1", "Tccd1", 49.5),
            ]
        );
        // Zen 1 has up to four CCD registers.
        let events = rig.events();
        assert_eq!(events.iter().filter(|e| e.starts_with("ioctl")).count(), 5);
        assert!(events.contains(&"ioctl_read_smn 59960".to_string()));
    }

    #[test]
    fn models_without_known_ccd_registers_read_only_tctl() {
        let mut rig = Rig::new(Some(cpu(
            Vendor::Amd,
            0x1A,
            0x24,
            "AMD Ryzen AI 9 HX 370 w/ Radeon 890M",
        )));
        rig.regs.smn(0x0005_9800, tctl_raw(48.125, false));
        assert_eq!(rig.poll().unwrap(), [reading(ID_TCTL, "Tctl", 48.125)]);
        assert_eq!(
            rig.events(),
            [
                "open AMDFamily17.bin",
                "lock Clean",
                "ioctl_read_smn 59800",
                "unlock"
            ]
        );
    }

    #[test]
    fn invalid_and_implausible_values_are_not_readings() {
        let mut rig = Rig::new(Some(ryzen_9000()));
        // A failed read of Tctl (all ones): an error, but the session stays.
        rig.regs.smn(0x0005_9800, u32::MAX);
        let err = rig.poll().unwrap_err();
        assert!(err.contains("can't be right"), "{err}");
        assert!(err.contains("0xFFFFFFFF"), "{err}");
        assert!(!rig.mutex.is_held());
        // CCDs: all ones, a cleared valid bit and an impossible value are skipped.
        rig.regs.smn(0x0005_9800, tctl_raw(40.0, true));
        rig.regs.smn(0x0005_9B08, u32::MAX);
        rig.regs.smn(0x0005_9B0C, ccd_raw(50.0) & !(1 << 11));
        rig.regs.smn(0x0005_9B10, (1 << 11) | 0x7FF);
        rig.regs.smn(0x0005_9B14, ccd_raw(41.0));
        assert_eq!(
            rig.poll().unwrap(),
            [
                reading(ID_TCTL, "Tctl", 40.0),
                reading("pawnio/cpu/tccd4", "Tccd4", 41.0),
            ]
        );
        assert_eq!(
            rig.events()
                .iter()
                .filter(|e| e.starts_with("open"))
                .count(),
            1
        );
    }

    #[test]
    fn without_pawnio_it_says_so_and_tries_again_later() {
        let mut rig = Rig::new(Some(ryzen_9000()));
        rig.fail_next_open(OpenError::NotInstalled);
        let err = rig.poll().unwrap_err();
        assert!(err.contains("PawnIO is not installed"), "{err}");
        assert!(err.contains("https://pawnio.eu"), "{err}");
        assert!(err.contains("HWiNFO or LibreHardwareMonitor"), "{err}");
        // The same message until the next attempt is due, without another one.
        assert_eq!(rig.poll().unwrap_err(), err);
        assert_eq!(rig.events(), ["open AMDFamily17.bin"]);
        // PawnIO was installed meanwhile.
        rig.regs.smn(0x0005_9800, tctl_raw(52.0, true));
        rig.skip_wait();
        assert_eq!(rig.poll().unwrap(), [reading(ID_TCTL, "Tctl", 52.0)]);
        assert_eq!(rig.events()[0], "open AMDFamily17.bin");
        assert!(rig.src.last_error.is_none());
    }

    #[test]
    fn without_administrator_rights_it_gives_up() {
        let mut rig = Rig::new(Some(ryzen_9000()));
        rig.fail_next_open(OpenError::NotElevated);
        let err = rig.poll().unwrap_err();
        assert!(err.contains("without administrator rights"), "{err}");
        assert!(err.contains("Run with administrator rights"), "{err}");
        rig.skip_wait();
        assert_eq!(rig.poll().unwrap_err(), err);
        assert_eq!(rig.events(), ["open AMDFamily17.bin"]);
    }

    #[test]
    fn a_missing_module_file_is_named_with_its_folder() {
        let mut rig = Rig::new(Some(ryzen_9000()));
        let dir = PathBuf::from("C:/Program Files/Candela");
        rig.fail_next_open(OpenError::ModuleMissing {
            dir: dir.clone(),
            error: std::io::Error::other("The system cannot find the file specified."),
        });
        let err = rig.poll().unwrap_err();
        assert!(
            err.starts_with(&format!("AMDFamily17.bin not found in {}", dir.display())),
            "{err}"
        );
        assert!(err.contains("next to candela.exe"), "{err}");
        assert!(err.contains("cannot find the file"), "{err}");
        // Put back later: picked up at the next attempt.
        rig.skip_wait();
        rig.poll().unwrap();
    }

    #[test]
    fn failed_opens_wait_longer_each_time() {
        let mut rig = Rig::new(Some(ryzen_9000()));
        for (attempt, wait) in [10, 30, 60, 60].into_iter().enumerate() {
            rig.fail_next_open(OpenError::Open(0x8007_0002));
            rig.skip_wait();
            let err = rig.poll().unwrap_err();
            assert!(
                err.contains("cannot open the PawnIO driver (0x80070002)"),
                "{err}"
            );
            let left = rig.src.next_open - Instant::now();
            assert!(
                left > Duration::from_secs(wait - 1) && left <= Duration::from_secs(wait),
                "attempt {attempt}: {left:?}"
            );
        }
        assert_eq!(rig.events().len(), 4);
        // Success resets the backoff.
        rig.skip_wait();
        rig.poll().unwrap();
        assert_eq!(rig.src.failures, 0);
    }

    #[test]
    fn every_open_error_has_its_own_message() {
        let lib = PathBuf::from("C:/Program Files/PawnIO/PawnIOLib.dll");
        let module = PathBuf::from("C:/Candela/AMDFamily17.bin");
        let cases = [
            (OpenError::NotInstalled, "PawnIO is not installed", false),
            (OpenError::NotElevated, "without administrator rights", true),
            (
                OpenError::LibraryLoad {
                    path: lib.clone(),
                    error: std::io::Error::other("bad image"),
                },
                "bad image; reinstall PawnIO",
                false,
            ),
            (
                OpenError::LibraryFunctions { path: lib.clone() },
                "lacks the PawnIO functions",
                false,
            ),
            (
                OpenError::ModuleInvalid {
                    path: module.clone(),
                },
                "is not a PawnIO module",
                false,
            ),
            (
                OpenError::Open(0x8007_0015),
                "cannot open the PawnIO driver (0x80070015)",
                false,
            ),
            (
                OpenError::Load {
                    path: module.clone(),
                    code: E_NOT_SUPPORTED,
                },
                "PawnIO's AMDFamily17 module doesn't support this processor",
                true,
            ),
            (
                OpenError::Load {
                    path: module.clone(),
                    code: 0x8007_000D,
                },
                "(0x8007000D); use the unmodified signed module",
                false,
            ),
        ];
        for (error, phrase, permanent) in cases {
            let failure = open_failure(&error, amd::MODULE_FILE);
            assert!(failure.message.contains(phrase), "{failure:?}");
            assert_eq!(failure.permanent, permanent, "{failure:?}");
            assert!(failure.message.contains("temperature"), "{failure:?}");
        }
    }

    #[test]
    fn processors_it_cannot_read_never_touch_pawnio() {
        let cases = [
            (None, "only on x86-64"),
            (
                Some(cpu(
                    Vendor::Amd,
                    0x15,
                    0x02,
                    "AMD FX-8350 Eight-Core Processor",
                )),
                "(family 15h, model 02h) is older than Ryzen",
            ),
            (
                Some(cpu(Vendor::Amd, 0x1B, 0x00, "AMD Ryzen 9 11950X")),
                "is not one of the AMD processor families Candela knows",
            ),
            (
                Some(CpuId {
                    package_thermal: false,
                    ..cpu(
                        Vendor::Intel,
                        0x06,
                        0x0F,
                        "Intel(R) Core(TM)2 Duo CPU E6750 @ 2.66GHz",
                    )
                }),
                "Intel Core2 Duo E6750 (family 6h, model 0Fh) has no package temperature sensor",
            ),
            (
                Some(cpu(
                    Vendor::Other,
                    0x18,
                    0x00,
                    "Hygon C86 3185  8-core Processor",
                )),
                "CPUID vendor \"HygonGenuine\"",
            ),
        ];
        for (cpu, phrase) in cases {
            let mut rig = Rig::new(cpu);
            for _ in 0..2 {
                let err = rig.poll().unwrap_err();
                assert!(err.contains(phrase), "{err}");
            }
            rig.skip_wait();
            rig.poll().unwrap_err();
            assert!(rig.events().is_empty());
        }
    }

    #[test]
    fn a_busy_pci_lock_skips_one_second_without_reading() {
        let mut rig = Rig::new(Some(ryzen_9000()));
        rig.regs.smn(0x0005_9800, tctl_raw(45.0, true));
        rig.mutex.set_outcome(None);
        let err = rig.poll().unwrap_err();
        assert!(err.contains("Global\\Access_PCI"), "{err}");
        assert_eq!(
            rig.events(),
            ["open AMDFamily17.bin", "lock timed out after 100ms"]
        );
        // Free again: read with the same session.
        rig.mutex.set_outcome(Some(Acquired::Clean));
        assert_eq!(rig.poll().unwrap(), [reading(ID_TCTL, "Tctl", 45.0)]);
        assert!(!rig.events().iter().any(|e| e.starts_with("open")));
    }

    #[test]
    fn an_abandoned_pci_lock_is_used_and_released() {
        let mut rig = Rig::new(Some(ryzen_9000()));
        rig.regs.smn(0x0005_9800, tctl_raw(45.0, true));
        rig.mutex.set_outcome(Some(Acquired::Abandoned));
        rig.poll().unwrap();
        let events = rig.events();
        assert_eq!(events[1], "lock Abandoned");
        assert_eq!(events.last().map(String::as_str), Some("unlock"));
        assert!(!rig.mutex.is_held());
    }

    #[test]
    fn without_the_pci_mutex_nothing_is_read() {
        let mut rig = Rig::new(Some(ryzen_9000()));
        *rig.mutex_fails.lock().unwrap() = true;
        let err = rig.poll().unwrap_err();
        assert!(
            err.contains("cannot open the PCI lock Global\\Access_PCI"),
            "{err}"
        );
        assert_eq!(rig.events(), ["open AMDFamily17.bin"]);
        *rig.mutex_fails.lock().unwrap() = false;
        rig.skip_wait();
        rig.poll().unwrap();
    }

    #[test]
    fn a_failing_read_releases_the_lock_and_reopens_later() {
        let mut rig = Rig::new(Some(ryzen_9000()));
        rig.regs.smn(0x0005_9800, tctl_raw(45.0, true));
        rig.poll().unwrap();
        rig.events();
        rig.regs.fail(Some(0x8007_001F));
        let err = rig.poll().unwrap_err();
        assert!(err.contains("failed (0x8007001F)"), "{err}");
        assert_eq!(
            rig.events(),
            ["lock Clean", "ioctl_read_smn 59800", "unlock"]
        );
        assert!(!rig.mutex.is_held());
        rig.regs.fail(None);
        // Closed: nothing happens until the next attempt is due.
        assert_eq!(rig.poll().unwrap_err(), err);
        assert!(rig.events().is_empty());
        rig.skip_wait();
        rig.poll().unwrap();
        assert_eq!(rig.events()[0], "open AMDFamily17.bin");
    }

    #[test]
    fn no_amd_root_complex_means_giving_up() {
        let mut rig = Rig::new(Some(ryzen_9000()));
        rig.regs.fail(Some(E_NOT_SUPPORTED));
        let err = rig.poll().unwrap_err();
        assert!(err.contains("00:00.0 is not an AMD root complex"), "{err}");
        rig.regs.fail(None);
        rig.skip_wait();
        assert_eq!(rig.poll().unwrap_err(), err);
        assert_eq!(
            rig.events(),
            [
                "open AMDFamily17.bin",
                "lock Clean",
                "ioctl_read_smn 59800",
                "unlock"
            ]
        );
    }

    #[test]
    fn intel_package_temperature_without_the_pci_lock() {
        let mut rig = Rig::new(Some(cpu(
            Vendor::Intel,
            0x06,
            0xB7,
            "13th Gen Intel(R) Core(TM) i9-13900K",
        )));
        assert_eq!(rig.src.hardware, "13th Gen Intel Core i9-13900K");
        rig.regs.msr(0x1A2, 0x0064_0000);
        rig.regs.msr(0x1B1, 0x8826_0000);
        assert_eq!(rig.poll().unwrap(), [reading(ID_PACKAGE, "Package", 62.0)]);
        assert_eq!(
            rig.events(),
            [
                "open IntelMSR.bin",
                "ioctl_read_msr 1a2",
                "ioctl_read_msr 1b1"
            ]
        );
        // TjMax is read once.
        rig.regs.msr(0x1B1, 0x8830_0000);
        assert_eq!(rig.poll().unwrap(), [reading(ID_PACKAGE, "Package", 52.0)]);
        assert_eq!(rig.events(), ["ioctl_read_msr 1b1"]);
    }

    #[test]
    fn intel_without_tjmax_gives_up() {
        let mut rig = Rig::new(Some(cpu(
            Vendor::Intel,
            0x06,
            0x9E,
            "Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz",
        )));
        let err = rig.poll().unwrap_err();
        assert!(err.contains("no TjMax"), "{err}");
        rig.skip_wait();
        rig.poll().unwrap_err();
        assert_eq!(rig.events(), ["open IntelMSR.bin", "ioctl_read_msr 1a2"]);
    }

    #[test]
    fn a_pause_closes_pawnio_until_it_ends() {
        static PAUSE: AtomicBool = AtomicBool::new(false);
        let mut rig = Rig::new(Some(ryzen_9000()));
        rig.src.paused = &PAUSE;
        rig.regs.smn(0x0005_9800, tctl_raw(50.0, true));
        rig.poll().unwrap();
        assert!(rig.src.session.is_some());
        rig.events();
        PAUSE.store(true, Ordering::SeqCst);
        for _ in 0..3 {
            let err = rig.poll().unwrap_err();
            assert!(err.starts_with("Paused while a game runs"), "{err}");
        }
        assert!(rig.src.session.is_none(), "the handle is closed");
        assert!(rig.events().is_empty(), "nothing touched PawnIO while paused");
        PAUSE.store(false, Ordering::SeqCst);
        assert_eq!(rig.poll().unwrap(), [reading(ID_TCTL, "Tctl", 50.0)]);
        assert_eq!(rig.events()[0], "open AMDFamily17.bin", "opened again at once");
    }

    #[test]
    fn a_pause_before_the_first_open_never_opens_pawnio() {
        static PAUSE: AtomicBool = AtomicBool::new(true);
        let mut rig = Rig::new(Some(ryzen_9000()));
        rig.src.paused = &PAUSE;
        assert!(rig.poll().is_err());
        assert!(rig.events().is_empty());
    }

    #[test]
    fn its_readings_become_cpu_temp() {
        let mut rig = Rig::new(Some(ryzen_9000()));
        rig.regs.smn(0x0005_9800, tctl_raw(71.25, true));
        rig.regs.smn(0x0005_9B08, ccd_raw(80.0));
        let readings = rig.src.poll().unwrap();
        let aliases = crate::aliases(&readings);
        let temp = aliases
            .iter()
            .find(|(n, _)| n == "cpu.temp")
            .map(|(_, v)| *v);
        // Tctl, not the hotter CCD.
        assert_eq!(temp, Some(71.25));
    }
}
