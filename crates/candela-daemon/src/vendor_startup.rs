//! "Start with Windows" for the other lighting programs Candela watches
//! (`vendors.rs`): their autostart entries, found and matched to the program
//! (`known.rs`), switched off the way Windows' own tools do, and back on exactly
//! as they were. Settings → This PC and the Devices page's notice offer it next to
//! Stop.
//!
//! The protocol is docs/protocols/windows-autostart.md. In short:
//!
//! - **Run values and Startup-folder files** are switched by their "Startup apps"
//!   value under `...\Explorer\StartupApproved` ([`approved`], section 4.1): off is
//!   bit 0 of byte 0 and the time; on again is the exact bytes that were there,
//!   or no value when there was none.
//! - **Scheduled tasks** (logon, boot or session triggers) by their Enabled flag.
//! - **Services** by their start type: Manual (3), or Disabled (4) when the user
//!   asks for that; their start type and delayed flag are recorded and put back.
//! - **Store apps' startup tasks** are only shown: whether a foreign package's
//!   state can be written is open (question 4 there), so the user is sent to
//!   Windows' Settings → Apps → Startup.
//!
//! Nothing is deleted, renamed or rewritten, and only the writes of [`Write`] can
//! be made at all (section 11 there; [`Write::check`] and the tests prove it).
//! What Candela changed is kept in the settings ([`ProgramChoice`]), so turning a
//! program back on still knows it after a restart or a reinstall of Candela.
//!
//! **Keep it off.** While the user wants a program off, [`spawn`]'s thread looks
//! again when Candela starts, when one of the program's processes appears, and
//! when its "Installed apps" version changes (an update): an entry turned on
//! again, or a new one (iCUE 4's Run value became iCUE 5's), is turned off again
//! and noted once. The description asks for these events and no timer (section
//! 8): the thread reads the process list Candela keeps anyway, and the installed
//! versions every 10 minutes, a few registry reads; the entries themselves are
//! listed only then and while Settings → This PC is open.
//!
//! Windows only: on Linux the programs' autostart is left for later (section 10
//! there; OpenRGB rewrites its own desktop file, so an override in it doesn't
//! last).

pub mod approved;
pub mod keep_stopped;
pub mod known;
#[cfg(test)]
mod tests;
#[cfg(windows)]
pub(crate) mod win;

use crate::state::lock;
use known::{Env, Owner};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Where an entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// This user's Run key.
    RunUser,
    /// The machine's Run key.
    RunMachine,
    /// The machine's Run key for 32-bit programs (`WOW6432Node`).
    RunMachine32,
    /// This user's Startup folder.
    StartupUser,
    /// The all-users Startup folder.
    StartupAll,
    Task,
    Service,
    /// A Store app's startup task.
    Packaged,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::RunUser => "run_user",
            Kind::RunMachine => "run_machine",
            Kind::RunMachine32 => "run_machine_32",
            Kind::StartupUser => "startup_user",
            Kind::StartupAll => "startup_all",
            Kind::Task => "task",
            Kind::Service => "service",
            Kind::Packaged => "packaged",
        }
    }

    /// Its "Startup apps" value's place, for Run values and Startup-folder files.
    pub fn approved_at(self) -> Option<ApprovedAt> {
        Some(match self {
            Kind::RunUser => ApprovedAt::UserRun,
            Kind::RunMachine => ApprovedAt::MachineRun,
            Kind::RunMachine32 => ApprovedAt::MachineRun32,
            Kind::StartupUser => ApprovedAt::UserStartupFolder,
            Kind::StartupAll => ApprovedAt::MachineStartupFolder,
            _ => return None,
        })
    }

    /// Whether switching it needs administrator rights: the machine's keys,
    /// services, and tasks (except those this account made; known only by trying).
    pub fn needs_admin(self) -> bool {
        matches!(self, Kind::RunMachine | Kind::RunMachine32 | Kind::StartupAll | Kind::Service | Kind::Task)
    }

    /// In this user's own part of the registry.
    pub fn users_own(self) -> bool {
        matches!(self, Kind::RunUser | Kind::StartupUser)
    }
}

/// A "Startup apps" value's key: `...\Explorer\StartupApproved\<Run|Run32|StartupFolder>`
/// in this user's hive or the machine's. RunOnce has no place here (section 11).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovedAt {
    UserRun,
    MachineRun,
    MachineRun32,
    UserStartupFolder,
    MachineStartupFolder,
}

impl ApprovedAt {
    pub fn kind(self) -> Kind {
        match self {
            ApprovedAt::UserRun => Kind::RunUser,
            ApprovedAt::MachineRun => Kind::RunMachine,
            ApprovedAt::MachineRun32 => Kind::RunMachine32,
            ApprovedAt::UserStartupFolder => Kind::StartupUser,
            ApprovedAt::MachineStartupFolder => Kind::StartupAll,
        }
    }
}

/// An entry's switch as found.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Switch {
    /// Its "Startup apps" value's bytes, `None` without one.
    Approved(Option<Vec<u8>>),
    Task { enabled: bool },
    /// The start type (2 automatic, 3 Manual, 4 Disabled) and the delayed flag.
    Service { start: u32, delayed: bool },
    /// A Store app's task state (2 and 4 on).
    Packaged { state: u32 },
}

/// An autostart entry as Windows has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub kind: Kind,
    /// The Run value's or file's name, the task's path, the service's name, or
    /// `<package family>!<task id>`.
    pub name: String,
    /// A name to show: a service's display name.
    pub label: Option<String>,
    /// The command line, a shortcut's target and arguments, a task's program and
    /// arguments, a service's program, or a Store app's program.
    pub command: String,
    /// The program, when known apart from the command (shortcuts, tasks, Store
    /// apps); else the command's first part.
    pub program: Option<String>,
    pub switch: Switch,
}

impl Found {
    pub fn program(&self) -> String {
        self.program.clone().unwrap_or_else(|| known::program_of(&self.command))
    }

    /// Starts with Windows now.
    pub fn on(&self) -> bool {
        match &self.switch {
            Switch::Approved(v) => approved::is_off(v.as_deref()) == Some(false),
            Switch::Task { enabled } => *enabled,
            Switch::Service { start, .. } => *start == StartType::Automatic.code(),
            Switch::Packaged { state } => matches!(state, 2 | 4),
        }
    }

    pub fn id(&self) -> String {
        entry_id(self.kind, &self.name)
    }
}

fn entry_id(kind: Kind, name: &str) -> String {
    format!("{}:{name}", kind.word())
}

/// A service start type Candela may write: never boot or system (drivers,
/// section 11).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartType {
    Automatic,
    Manual,
    Disabled,
}

impl StartType {
    pub fn code(self) -> u32 {
        match self {
            StartType::Automatic => 2,
            StartType::Manual => 3,
            StartType::Disabled => 4,
        }
    }

    pub fn from_code(code: u32) -> Option<Self> {
        match code {
            2 => Some(StartType::Automatic),
            3 => Some(StartType::Manual),
            4 => Some(StartType::Disabled),
            _ => None,
        }
    }
}

/// How a program's services are kept from starting with Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceChoice {
    /// Manual: the program may still start them when it runs.
    #[default]
    Manual,
    /// Disabled: they never start, the user's explicit stronger choice (section 6).
    Disabled,
}

impl ServiceChoice {
    fn start(self) -> StartType {
        match self {
            ServiceChoice::Manual => StartType::Manual,
            ServiceChoice::Disabled => StartType::Disabled,
        }
    }
}

/// Every change Candela can make: the on/off writes of section 6 and nothing
/// else. The Windows side carries out exactly these, each after [`Write::check`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Write {
    /// Sets a "Startup apps" value (at least 12 bytes, section 4.1).
    Approved { at: ApprovedAt, name: String, bytes: Vec<u8> },
    /// Removes a "Startup apps" value that wasn't there before Candela's change.
    ApprovedRemove { at: ApprovedAt, name: String },
    /// A scheduled task's Enabled flag.
    TaskEnabled { path: String, enabled: bool },
    /// A service's start type; everything else of it is left as it is.
    ServiceStart { name: String, start: StartType },
    /// A service's delayed flag, when its recorded start type is put back.
    ServiceDelayed { name: String, delayed: bool },
}

impl Write {
    /// Refuses what section 11 forbids even if a plan asked for it: Windows' own
    /// tasks, Candela's own entries, empty names, values Windows wouldn't read.
    pub fn check(&self) -> Result<(), String> {
        let name = match self {
            Write::Approved { name, bytes, .. } => {
                if bytes.len() < approved::LEN {
                    return Err(format!("{name}: a Startup apps value has at least {} bytes", approved::LEN));
                }
                name
            }
            Write::ApprovedRemove { name, .. } => name,
            Write::TaskEnabled { path, .. } => {
                let lower = path.to_lowercase();
                if !lower.starts_with('\\') || lower.starts_with("\\microsoft\\") {
                    return Err(format!("{path}: not a task Candela may change"));
                }
                path
            }
            Write::ServiceStart { name, .. } | Write::ServiceDelayed { name, .. } => name,
        };
        if name.trim().is_empty() || name.contains('\0') {
            return Err("an entry without a name".into());
        }
        if known::candelas_own(name) {
            return Err(format!("{name}: Candela's own entry"));
        }
        Ok(())
    }

    /// What it reads back as when it worked.
    fn expected(&self) -> Switch {
        match self {
            Write::Approved { bytes, .. } => Switch::Approved(Some(bytes.clone())),
            Write::ApprovedRemove { .. } => Switch::Approved(None),
            Write::TaskEnabled { enabled, .. } => Switch::Task { enabled: *enabled },
            Write::ServiceStart { start, .. } => Switch::Service { start: start.code(), delayed: false },
            Write::ServiceDelayed { delayed, .. } => Switch::Service { start: 0, delayed: *delayed },
        }
    }

    fn target(&self) -> (Kind, &str) {
        match self {
            Write::Approved { at, name, .. } | Write::ApprovedRemove { at, name } => (at.kind(), name),
            Write::TaskEnabled { path, .. } => (Kind::Task, path),
            Write::ServiceStart { name, .. } | Write::ServiceDelayed { name, .. } => (Kind::Service, name),
        }
    }

    /// Whether `now` (read back) shows this write.
    fn took(&self, now: Option<&Switch>) -> bool {
        match (self.expected(), now) {
            (Switch::Approved(want), Some(Switch::Approved(got))) => want == *got,
            (Switch::Task { enabled }, Some(Switch::Task { enabled: got })) => enabled == *got,
            (Switch::Service { start, .. }, Some(Switch::Service { start: got, delayed })) => match self {
                Write::ServiceDelayed { delayed: want, .. } => want == delayed,
                _ => start == *got,
            },
            _ => false,
        }
    }
}

/// Why a write didn't happen.
#[derive(Clone, Debug, PartialEq, Eq)]
// Made by the Windows side and the tests only.
#[cfg_attr(not(windows), allow(dead_code))]
pub enum WriteError {
    /// Access denied: administrator rights are needed (error 5).
    Denied,
    /// The entry is gone (uninstalled, renamed, a service marked for deletion).
    Gone,
    Failed(String),
}

/// Windows' side, behind which the tests put a made-up PC.
pub trait Host {
    /// The environment variables, for expanding commands and the install folders.
    fn env(&self) -> Env;
    /// Every autostart entry there is (Windows' own tasks and drivers left out).
    fn list(&self) -> Result<Vec<Found>, String>;
    /// One entry's switch now.
    fn read(&self, kind: Kind, name: &str) -> Option<Switch>;
    /// Makes one change of the allow-list.
    fn write(&self, w: &Write) -> Result<(), WriteError>;
    /// Seconds since 1970 (UTC).
    fn now(&self) -> u64;
    /// This process has administrator rights.
    fn admin(&self) -> bool;
    /// This process's own part of the registry is the signed-in user's: a Candela
    /// elevated with another account's password would change that account's
    /// entries instead (section 3.1).
    fn users_hive(&self) -> bool;
}

/// What an entry was before Candela changed it, to put it back exactly.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Record {
    /// A "Startup apps" value: its bytes, or none.
    Approved {
        at: ApprovedAt,
        name: String,
        #[serde(default, with = "hex_bytes")]
        before: Option<Vec<u8>>,
    },
    Task { path: String, enabled: bool },
    Service { name: String, start: u32, delayed: bool },
}

impl Record {
    fn target(&self) -> (Kind, &str) {
        match self {
            Record::Approved { at, name, .. } => (at.kind(), name),
            Record::Task { path, .. } => (Kind::Task, path),
            Record::Service { name, .. } => (Kind::Service, name),
        }
    }

    fn id(&self) -> String {
        let (kind, name) = self.target();
        entry_id(kind, name)
    }
}

/// Bytes as a hexadecimal string in the settings file.
mod hex_bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &Option<Vec<u8>>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(bytes) => s.serialize_some(&bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<u8>>, D::Error> {
        let Some(text) = Option::<String>::deserialize(d)? else {
            return Ok(None);
        };
        if text.len() % 2 != 0 || !text.is_ascii() {
            return Err(serde::de::Error::custom("bytes as hexadecimal digits"));
        }
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(serde::de::Error::custom))
            .collect::<Result<Vec<u8>, _>>()
            .map(Some)
    }
}

/// The user's choice for one program, and what Candela changed for it (the
/// setting `vendor_autostart`, by program name).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramChoice {
    /// The program stays off: Candela turns its entries off again (see the
    /// module's notes).
    #[serde(default)]
    pub keep_off: bool,
    #[serde(default)]
    pub services: ServiceChoice,
    /// What each entry Candela changed was before, for turning it back on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<Record>,
    /// Shared parts the user chose to turn off with it too ([`known::Shared::opt_in`]),
    /// by entry id; forgotten when it starts with Windows again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub include: Vec<String>,
    /// "Keep it stopped": Candela ends the program whenever it starts
    /// ([`keep_stopped`]), apart from its start with Windows.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_stopped: bool,
}

impl ProgramChoice {
    pub fn is_empty(&self) -> bool {
        !self.keep_off && !self.keep_stopped && self.changed.is_empty() && self.include.is_empty() && self.services == ServiceChoice::Manual
    }
}

/// Why an entry of the program is shown but not switched.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kept {
    /// Other programs use it too (section 9.1).
    Shared,
    /// A Store app's: switched in Windows' Settings (question 4).
    StoreApp,
    /// G-Helper's battery charge limit (section 9.3).
    Battery,
    /// A "Startup apps" value Candela doesn't understand (section 8).
    UnknownValue,
    /// Set by a policy (Store app states 3 and 4).
    Policy,
    /// In this user's registry while Candela runs as another account.
    OtherAccount,
    /// Installed with a driver package, which is Windows' part (section 9.2).
    Driver,
}

/// One entry as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    pub label: Option<String>,
    pub command: String,
    /// Starts with Windows now.
    pub on: bool,
    /// The start type of a service: `automatic`, `automatic_delayed`, `manual`,
    /// `disabled`.
    pub start: Option<&'static str>,
    /// Switched by "Start with Windows" for this program.
    pub switchable: bool,
    pub kept: Option<Kept>,
    /// A shared part: what it is, and who uses it.
    pub shared: Option<&'static str>,
    pub with: Vec<&'static str>,
    /// A shared part the user may choose to turn off with this program.
    pub opt_in: bool,
    /// The user chose so: it is switched with the program.
    pub included: bool,
    /// Candela changed it (and knows how it was).
    pub by_candela: bool,
    pub needs_admin: bool,
}

/// The entries of `app` among `found`, with the entries Candela changed for it.
#[cfg(test)]
fn entries_of<'a>(found: &'a [Found], env: &Env, app: &str, records: &[Record], users_hive: bool) -> Vec<(Entry, &'a Found)> {
    entries_with(found, env, app, records, &[], users_hive)
}

/// As [`entries_of`], with the shared parts the user chose to turn off too
/// (`include`, entry ids): those are switched like the program's own.
fn entries_with<'a>(
    found: &'a [Found],
    env: &Env,
    app: &str,
    records: &[Record],
    include: &[String],
    users_hive: bool,
) -> Vec<(Entry, &'a Found)> {
    let mut out = Vec::new();
    for f in found {
        if f.kind == Kind::Task && f.name.to_lowercase().starts_with("\\microsoft\\") {
            continue;
        }
        if known::candelas_own(&f.name) {
            continue;
        }
        let service = (f.kind == Kind::Service).then_some(f.name.as_str());
        let package = (f.kind == Kind::Packaged).then(|| f.name.split('!').next().unwrap_or(""));
        let id = f.id();
        let (shared, with, opt_in, driver) = match known::owner_of(&f.program(), service, package, env) {
            Owner::Program(p) if p == app => (None, Vec::new(), false, false),
            Owner::Shared { what, with, opt_in } if with.contains(&app) => (Some(what), with, opt_in, false),
            Owner::Driver { what, app: p } if p == app => (Some(what), Vec::new(), false, true),
            _ => continue,
        };
        let included = opt_in && include.contains(&id);
        let kept = if driver {
            Some(Kept::Driver)
        } else if shared.is_some() && !included {
            Some(Kept::Shared)
        } else {
            match &f.switch {
                Switch::Packaged { state: 3 | 4 } => Some(Kept::Policy),
                Switch::Packaged { .. } => Some(Kept::StoreApp),
                Switch::Approved(v) if !approved::understood(v.as_deref()) => Some(Kept::UnknownValue),
                Switch::Service { start, .. } if StartType::from_code(*start).is_none() => continue,
                _ if known::kept_for_battery(app, &f.name, &f.command) => Some(Kept::Battery),
                _ if f.kind.users_own() && !users_hive => Some(Kept::OtherAccount),
                _ => None,
            }
        };
        let start = match &f.switch {
            Switch::Service { start: 2, delayed: true } => Some("automatic_delayed"),
            Switch::Service { start, .. } => StartType::from_code(*start).map(|s| match s {
                StartType::Automatic => "automatic",
                StartType::Manual => "manual",
                StartType::Disabled => "disabled",
            }),
            _ => None,
        };
        out.push((
            Entry {
                by_candela: records.iter().any(|r| r.id() == id),
                id,
                kind: f.kind,
                name: f.name.clone(),
                label: f.label.clone(),
                command: f.command.clone(),
                on: f.on(),
                start,
                switchable: kept.is_none(),
                kept,
                shared,
                with,
                opt_in,
                included,
                needs_admin: f.kind.needs_admin(),
            },
            f,
        ));
    }
    out.sort_by_key(|(e, _)| (e.kind, e.name.to_lowercase()));
    out
}

/// One change: the write, and the record of how the entry was when Candela
/// changes it for the first time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub id: String,
    pub what: String,
    pub write: Write,
    pub record: Option<Record>,
}

/// A short name of an entry for messages: "Run value LGHUB", "service CorsairService".
fn what(kind: Kind, name: &str) -> String {
    let place = match kind {
        Kind::RunUser | Kind::RunMachine | Kind::RunMachine32 => "Run value",
        Kind::StartupUser | Kind::StartupAll => "Startup folder file",
        Kind::Task => "task",
        Kind::Service => "service",
        Kind::Packaged => "Store app task",
    };
    format!("{place} {name}")
}

/// The changes that turn `app`'s switchable entries off: those in `confirmed`
/// (what the user saw), or every one when `None` (keeping it off). Entries off
/// already need nothing; a record is made only the first time.
pub fn plan_off(entries: &[(Entry, &Found)], choice: ServiceChoice, records: &[Record], now: u64, confirmed: Option<&[String]>) -> Vec<Step> {
    let mut steps = Vec::new();
    for (e, f) in entries {
        if !e.switchable || confirmed.is_some_and(|c| !c.contains(&e.id)) {
            continue;
        }
        let first = !records.iter().any(|r| r.id() == e.id);
        let step = match (&f.switch, f.kind.approved_at()) {
            (Switch::Approved(value), Some(at)) => approved::turned_off(value.as_deref(), now).map(|bytes| {
                let record = Record::Approved { at, name: f.name.clone(), before: value.clone() };
                (Write::Approved { at, name: f.name.clone(), bytes }, record)
            }),
            (Switch::Task { enabled: true }, _) => Some((
                Write::TaskEnabled { path: f.name.clone(), enabled: false },
                Record::Task { path: f.name.clone(), enabled: true },
            )),
            (Switch::Service { start, delayed }, _) => {
                let target = choice.start();
                // Automatic is turned to the choice; Manual becomes Disabled only by
                // that choice; Disabled goes back to Manual only where Candela made it so.
                let change = match StartType::from_code(*start) {
                    Some(StartType::Automatic) => true,
                    Some(StartType::Manual) => target == StartType::Disabled,
                    Some(StartType::Disabled) => target == StartType::Manual && !first,
                    None => false,
                };
                change.then(|| {
                    (
                        Write::ServiceStart { name: f.name.clone(), start: target },
                        Record::Service { name: f.name.clone(), start: *start, delayed: *delayed },
                    )
                })
            }
            _ => None,
        };
        if let Some((write, record)) = step {
            steps.push(Step { id: e.id.clone(), what: what(f.kind, &f.name), write, record: first.then_some(record) });
        }
    }
    steps
}

/// The changes that put back what `records` say, given the entries as they are
/// now (`found`, all of them; `mine`, the ids that are `app`'s now). Only the
/// on/off state goes back, never older content (section 7.0, step 5), and only
/// where the entry is off now. A record whose task or service isn't the
/// program's (any more) is dropped without a write: a settings file can't make
/// Candela switch another program's entries. Returns the steps and the ids of
/// the records that need nothing.
pub fn plan_on(records: &[Record], found: &[Found], mine: &[String]) -> (Vec<Step>, Vec<String>) {
    let mut steps = Vec::new();
    let mut done = Vec::new();
    for r in records {
        let id = r.id();
        let (kind, name) = r.target();
        let now = found.iter().find(|f| f.kind == kind && f.name.eq_ignore_ascii_case(name));
        let ours = mine.contains(&id);
        let writes: Vec<Write> = match r {
            Record::Approved { at, name, before } => {
                // The value is Candela's write: it may be put back while the Run
                // value or file is gone, but not when it is another program's now.
                if now.is_some() && !ours {
                    Vec::new()
                } else {
                    let current = match now.map(|f| &f.switch) {
                        Some(Switch::Approved(v)) => Some(v.clone()),
                        _ => None,
                    };
                    match current {
                        // Gone together with its entry: nothing to put back here;
                        // the read before writing decides (see `restore`).
                        None => vec![restore_approved(*at, name, before)],
                        Some(v) if approved::is_off(v.as_deref()) == Some(true) && v != *before => {
                            vec![restore_approved(*at, name, before)]
                        }
                        Some(_) => Vec::new(),
                    }
                }
            }
            Record::Task { path, enabled } => match now.map(|f| &f.switch) {
                Some(Switch::Task { enabled: false }) if ours && *enabled => {
                    vec![Write::TaskEnabled { path: path.clone(), enabled: true }]
                }
                _ => Vec::new(),
            },
            Record::Service { name, start, delayed } => match (now.map(|f| &f.switch), StartType::from_code(*start)) {
                (Some(Switch::Service { start: current, .. }), Some(back)) if ours && current != start => {
                    let mut w = vec![Write::ServiceStart { name: name.clone(), start: back }];
                    if back == StartType::Automatic {
                        w.push(Write::ServiceDelayed { name: name.clone(), delayed: *delayed });
                    }
                    w
                }
                _ => Vec::new(),
            },
        };
        if writes.is_empty() {
            done.push(id);
            continue;
        }
        for write in writes {
            steps.push(Step { id: id.clone(), what: what(kind, name), write, record: None });
        }
    }
    (steps, done)
}

fn restore_approved(at: ApprovedAt, name: &str, before: &Option<Vec<u8>>) -> Write {
    match before {
        Some(bytes) => Write::Approved { at, name: name.to_string(), bytes: bytes.clone() },
        None => Write::ApprovedRemove { at, name: name.to_string() },
    }
}

/// An attribute's value in one XML tag.
#[cfg_attr(not(windows), allow(dead_code))]
fn attribute(tag: &str, name: &str) -> Option<String> {
    let at = tag.match_indices(&format!("{name}=\"")).find(|(i, _)| {
        tag[..*i].chars().next_back().is_some_and(char::is_whitespace)
    })?;
    let rest = &tag[at.0 + name.len() + 2..];
    rest.split('"').next().map(str::to_string)
}

/// The tag around byte `at` of `xml`.
#[cfg_attr(not(windows), allow(dead_code))]
fn tag_at(xml: &str, at: usize) -> Option<&str> {
    let start = xml[..at].rfind('<')?;
    let end = at + xml[at..].find('>')?;
    Some(&xml[start..=end])
}

/// A Store app's startup task in its manifest (section 3.5): the program of the
/// `windows.startupTask` extension that declares task `task_id` (else its
/// application's), relative to the package's folder, and the task's display name.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn manifest_task(manifest: &str, task_id: &str) -> Option<(String, Option<String>)> {
    let wanted = format!("TaskId=\"{task_id}\"");
    let at = manifest.match_indices(&wanted).map(|(i, _)| i).find(|i| {
        manifest[..*i].chars().next_back().is_some_and(char::is_whitespace)
    })?;
    let task = tag_at(manifest, at)?;
    let display = attribute(task, "DisplayName");
    let before = &manifest[..at];
    let extension = before.rfind("\"windows.startupTask\"").and_then(|i| tag_at(manifest, i));
    let exe = extension
        .and_then(|t| attribute(t, "Executable"))
        .or_else(|| before.rfind("<Application ").and_then(|i| tag_at(manifest, i + 1)).and_then(|t| attribute(t, "Executable")))?;
    (!exe.trim().is_empty()).then_some((exe, display))
}

/// What a change did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Outcome {
    pub app: String,
    /// The entries changed, as "service CorsairService".
    pub changed: Vec<String>,
    /// Those that weren't, with why.
    pub failed: Vec<String>,
    /// Some failed for want of administrator rights.
    pub needs_admin: bool,
    /// The records now (saved by the caller).
    #[serde(skip)]
    pub records: Vec<Record>,
    /// The shared parts among the ones asked for that the user may turn off
    /// with it ([`Entry::opt_in`]), by id.
    #[serde(skip)]
    pub included: Vec<String>,
}

/// The words for an entry that needs administrator rights Candela doesn't have.
pub const NEEDS_ADMIN: &str = "needs administrator rights: restart Candela with them (Settings → General)";

/// Carries out `steps` one at a time, each read back (section 7.0, step 3), and
/// keeps the records of those that worked in `records`. With `restoring`, a
/// record whose steps all worked is removed instead.
fn run(host: &dyn Host, app: &str, steps: &[Step], mut records: Vec<Record>, restoring: bool) -> Outcome {
    let mut out = Outcome { app: app.to_string(), ..Default::default() };
    let mut failed_ids: Vec<String> = Vec::new();
    for step in steps {
        if failed_ids.contains(&step.id) {
            continue;
        }
        let result = step.write.check().map_err(WriteError::Failed).and_then(|()| {
            // A restore of a value whose entry is gone: put back only what is off.
            if let Write::Approved { .. } | Write::ApprovedRemove { .. } = &step.write
                && restoring
            {
                let (kind, name) = step.write.target();
                match host.read(kind, name) {
                    Some(Switch::Approved(v)) if approved::is_off(v.as_deref()) != Some(true) => return Ok(false),
                    _ => {}
                }
            }
            host.write(&step.write).map(|()| true)
        });
        match result {
            Ok(false) => {}
            Ok(true) => {
                let (kind, name) = step.write.target();
                if step.write.took(host.read(kind, name).as_ref()) {
                    if let Some(r) = &step.record {
                        records.push(r.clone());
                    }
                    if !out.changed.contains(&step.what) {
                        out.changed.push(step.what.clone());
                    }
                } else {
                    failed_ids.push(step.id.clone());
                    out.failed.push(format!("{}: Windows didn't keep the change", step.what));
                }
            }
            Err(e) => {
                failed_ids.push(step.id.clone());
                let why = match e {
                    WriteError::Denied => {
                        out.needs_admin = true;
                        NEEDS_ADMIN.to_string()
                    }
                    WriteError::Gone => "it is gone".to_string(),
                    WriteError::Failed(why) => why,
                };
                out.failed.push(format!("{}: {why}", step.what));
            }
        }
    }
    if restoring {
        let ids: Vec<&String> = steps.iter().map(|s| &s.id).collect();
        records.retain(|r| {
            let id = r.id();
            !ids.contains(&&id) || failed_ids.contains(&id)
        });
    }
    out.records = records;
    out
}

/// Turns `app`'s entries off (those in `confirmed`, or all with `None`), with its
/// services set to `choice`, and returns what happened with the records to save.
#[cfg(test)]
pub fn turn_off(host: &dyn Host, app: &str, choice: ServiceChoice, records: &[Record], confirmed: Option<&[String]>) -> Result<Outcome, String> {
    turn_off_with(host, app, choice, records, &[], confirmed)
}

/// As [`turn_off`], with the shared parts the user chose to turn off too
/// (`include`, entry ids; those of other entries mean nothing).
pub fn turn_off_with(
    host: &dyn Host,
    app: &str,
    choice: ServiceChoice,
    records: &[Record],
    include: &[String],
    confirmed: Option<&[String]>,
) -> Result<Outcome, String> {
    let found = host.list()?;
    let env = host.env();
    let entries = entries_with(&found, &env, app, records, include, host.users_hive());
    let steps = plan_off(&entries, choice, records, host.now(), confirmed);
    let mut out = run(host, app, &steps, records.to_vec(), false);
    out.included = entries.iter().filter(|(e, _)| e.included).map(|(e, _)| e.id.clone()).collect();
    Ok(out)
}

/// Puts back what Candela changed for `app`; the records of entries put back (or
/// needing nothing) are dropped, those that failed kept.
#[cfg(test)]
pub fn turn_on(host: &dyn Host, app: &str, records: &[Record]) -> Result<Outcome, String> {
    turn_on_with(host, app, records, &[])
}

/// As [`turn_on`], with the shared parts the user had turned off too.
pub fn turn_on_with(host: &dyn Host, app: &str, records: &[Record], include: &[String]) -> Result<Outcome, String> {
    let found = host.list()?;
    let env = host.env();
    let mine: Vec<String> = entries_with(&found, &env, app, records, include, true)
        .into_iter()
        .filter(|(e, _)| e.switchable)
        .map(|(e, _)| e.id)
        .collect();
    // This user's entries can't be put back from another account's registry:
    // their records wait for a Candela running as the signed-in user.
    let users_hive = host.users_hive();
    let (now, later): (Vec<Record>, Vec<Record>) =
        records.iter().cloned().partition(|r| users_hive || !r.target().0.users_own());
    let (steps, done) = plan_on(&now, &found, &mine);
    let mut out = run(host, app, &steps, now, true);
    out.records.retain(|r| !done.contains(&r.id()));
    for r in later {
        let (kind, name) = r.target();
        out.failed.push(format!("{}: Candela runs as another Windows account than the one signed in", what(kind, name)));
        out.records.push(r);
    }
    Ok(out)
}

/// `app`'s entries and state for the page.
pub fn view(found: &[Found], env: &Env, app: &str, choice: Option<&ProgramChoice>, admin: bool, users_hive: bool, note: Option<&Note>) -> Value {
    let default = ProgramChoice::default();
    let choice = choice.unwrap_or(&default);
    let entries: Vec<Entry> =
        entries_with(found, env, app, &choice.changed, &choice.include, users_hive).into_iter().map(|(e, _)| e).collect();
    let on = entries.iter().any(|e| e.switchable && e.on);
    let admin_needed = !admin && entries.iter().any(|e| e.switchable && e.needs_admin && (e.on || e.by_candela));
    json!({
        "supported": true,
        "known": known::program(app).is_some(),
        "on": on,
        "keep_off": choice.keep_off,
        "services": choice.services,
        "has_services": entries.iter().any(|e| e.kind == Kind::Service && e.switchable),
        "entries": entries,
        "warning": known::program(app).and_then(|p| p.warning),
        "admin_needed": admin_needed,
        "note": note,
    })
}

/// What the page says where Candela doesn't switch other programs' autostart.
pub fn unsupported() -> Value {
    json!({ "supported": false })
}

/// A program that turned itself back on, told once on the page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Note {
    pub text: String,
    /// Seconds since 1970.
    pub at: u64,
}

/// How long a listing of the entries is reused (the page asks every few seconds).
const LISTING_TTL: Duration = Duration::from_secs(20);

/// The service's part: one change at a time, the latest listing, and the notes.
#[derive(Default)]
pub struct Startups {
    busy: Mutex<()>,
    listing: Mutex<Option<(Instant, Arc<Vec<Found>>)>>,
    notes: Mutex<BTreeMap<String, Note>>,
    /// "Keep it stopped" ([`keep_stopped`]).
    pub stopped: keep_stopped::Keepers,
}

impl Startups {
    /// Every entry there is, listed at most every [`LISTING_TTL`].
    fn listing(&self, host: &dyn Host) -> Arc<Vec<Found>> {
        let mut cache = lock(&self.listing);
        if let Some((at, list)) = cache.as_ref()
            && at.elapsed() < LISTING_TTL
        {
            return Arc::clone(list);
        }
        let list = Arc::new(host.list().unwrap_or_else(|e| {
            tracing::warn!("couldn't list what starts with Windows: {e}");
            Vec::new()
        }));
        *cache = Some((Instant::now(), Arc::clone(&list)));
        list
    }

    fn forget_listing(&self) {
        *lock(&self.listing) = None;
    }
}

/// Windows' side on this system, `None` where Candela doesn't switch other
/// programs' autostart.
pub fn host() -> Option<Box<dyn Host + Send>> {
    #[cfg(windows)]
    {
        Some(Box::new(win::WinHost))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// `app`'s autostart for the page, for each of `apps` (`programs` of
/// `GET /api/system`), by name.
pub fn views(state: &crate::state::AppState, apps: &[&str]) -> BTreeMap<String, Value> {
    let Some(host) = host() else {
        return apps.iter().map(|a| (a.to_string(), unsupported())).collect();
    };
    views_with(state, host.as_ref(), apps)
}

fn views_with(state: &crate::state::AppState, host: &dyn Host, apps: &[&str]) -> BTreeMap<String, Value> {
    let startups = &state.system.startups;
    let found = startups.listing(host);
    let env = host.env();
    let (admin, users_hive) = (host.admin(), host.users_hive());
    let choices = lock(&state.config).vendor_autostart.clone();
    let notes = lock(&startups.notes).clone();
    apps.iter()
        .map(|app| {
            let v = view(&found, &env, app, choices.get(*app), admin, users_hive, notes.get(*app));
            (app.to_string(), v)
        })
        .collect()
}

/// What `POST /api/conflicts/autostart` asks for.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub app: String,
    pub start_with_windows: bool,
    /// The entries the user saw and confirmed (turning off only).
    #[serde(default)]
    pub entries: Vec<String>,
    /// How its services are kept from starting; the saved choice when left out.
    #[serde(default)]
    pub services: Option<ServiceChoice>,
}

/// Carries out `change`: off turns the confirmed entries off and remembers to
/// keep the program off; on puts back everything Candela changed for it and
/// forgets the choice. Returns what happened and the program's view.
pub fn apply(state: &crate::state::AppState, change: Change) -> Result<Value, String> {
    let host = host().ok_or("Candela switches other programs’ start with Windows on Windows only")?;
    apply_with(state, host.as_ref(), change)
}

fn apply_with(state: &crate::state::AppState, host: &dyn Host, change: Change) -> Result<Value, String> {
    let app = crate::vendors::name_of(&change.app).ok_or_else(|| format!("unknown program {:?}", change.app))?;
    let startups = &state.system.startups;
    let _one = lock(&startups.busy);
    let mut choice = lock(&state.config).vendor_autostart.get(app).cloned().unwrap_or_default();
    let outcome = if change.start_with_windows {
        let out = turn_on_with(host, app, &choice.changed, &choice.include)?;
        choice.keep_off = false;
        // The choice stays until every part is back: the rest is tried again at the
        // next start (with administrator rights, say).
        if out.records.is_empty() {
            choice.services = ServiceChoice::Manual;
            choice.include.clear();
        }
        out
    } else {
        if let Some(s) = change.services {
            choice.services = s;
        }
        // The shared parts among the confirmed entries are the user's choice to
        // turn them off too; those chosen before stay chosen.
        let mut include = choice.include.clone();
        include.extend(change.entries.iter().filter(|e| !choice.include.contains(e)).cloned());
        let out = turn_off_with(host, app, choice.services, &choice.changed, &include, Some(&change.entries))?;
        for id in &out.included {
            if !choice.include.contains(id) {
                choice.include.push(id.clone());
            }
        }
        choice.keep_off = true;
        out
    };
    choice.changed = outcome.records.clone();
    for c in &outcome.changed {
        tracing::info!("{app}: {} {c}", if change.start_with_windows { "put back" } else { "turned off" });
    }
    for f in &outcome.failed {
        tracing::warn!("{app}: {f}");
    }
    save_choice(state, app, choice);
    lock(&startups.notes).remove(app);
    startups.forget_listing();
    let view = views_with(state, host, &[app]).remove(app).unwrap_or(Value::Null);
    Ok(json!({
        "app": app,
        "changed": outcome.changed,
        "failed": outcome.failed,
        "needs_admin": outcome.needs_admin,
        "autostart": view,
    }))
}

fn save_choice(state: &crate::state::AppState, app: &str, choice: ProgramChoice) {
    {
        let mut cfg = lock(&state.config);
        if choice.is_empty() {
            cfg.vendor_autostart.remove(app);
        } else {
            cfg.vendor_autostart.insert(app.to_string(), choice);
        }
    }
    state.save_config();
}

/// What [`restore_all`] couldn't put back.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Restored {
    /// "What: why", for each entry.
    pub failed: Vec<String>,
    /// Some of them need administrator rights.
    pub needs_admin: bool,
    /// The choices with only the records still to put back.
    pub left: BTreeMap<String, ProgramChoice>,
}

/// Puts back everything Candela changed for every program in `choices` (the
/// uninstaller's job, and what a start finishes that a turn-on without
/// administrator rights left).
pub fn restore_all(host: &dyn Host, choices: &BTreeMap<String, ProgramChoice>) -> Restored {
    let mut out = Restored::default();
    for (app, choice) in choices {
        if choice.changed.is_empty() || choice.keep_off {
            continue;
        }
        match turn_on_with(host, app, &choice.changed, &choice.include) {
            Ok(done) => {
                out.needs_admin |= done.needs_admin;
                out.failed.extend(done.failed.iter().map(|f| format!("{app}: {f}")));
                if !done.records.is_empty() {
                    out.left.insert(app.clone(), ProgramChoice { changed: done.records, ..choice.clone() });
                }
            }
            Err(e) => {
                out.failed.push(format!("{app}: {e}"));
                out.left.insert(app.clone(), choice.clone());
            }
        }
    }
    out
}

/// `candela --restore-startups [--config FILE]` (Windows; the uninstaller, as the
/// user and, when that isn't enough, with administrator rights): turns back on
/// everything "Stop and keep off" turned off, by the records in the settings
/// (this account's, or `FILE`'s). Prints a line `FAILED <what>: <why>` for each
/// entry that stays off. Exit code 0: all back; 2: some need administrator rights;
/// 1: other failures. Writes nothing of the settings: the service, at its next
/// start, finds the rest back on.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn restore_command(args: &[String]) -> i32 {
    let path = match args {
        [] => crate::config::Config::default_path(),
        [flag, file] if flag == "--config" => std::path::PathBuf::from(file),
        _ => {
            eprintln!("usage: candela --restore-startups [--config FILE]");
            return 1;
        }
    };
    let Some(host) = host() else {
        return 0;
    };
    let choices = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|v| v.get("vendor_autostart").cloned())
        .and_then(|v| serde_json::from_value::<BTreeMap<String, ProgramChoice>>(v).ok())
        .unwrap_or_default();
    // The uninstaller turns them back on whatever "keep it off" said.
    let choices = choices.into_iter().map(|(app, c)| (app, ProgramChoice { keep_off: false, ..c })).collect();
    let restored = restore_all(host.as_ref(), &choices);
    for f in &restored.failed {
        println!("FAILED {f}");
    }
    match (restored.failed.is_empty(), restored.needs_admin) {
        (true, _) => {
            println!("Every program's start with Windows that Candela turned off is back.");
            0
        }
        (false, true) => 2,
        (false, false) => 1,
    }
}

/// At the start, once: what a turn-on left to put back (it had no administrator
/// rights, say) is tried again, and the records of what is back go.
fn finish_turning_on(state: &crate::state::AppState, host: &dyn Host) {
    let pending: BTreeMap<String, ProgramChoice> = lock(&state.config)
        .vendor_autostart
        .iter()
        .filter(|(_, c)| !c.keep_off && !c.changed.is_empty())
        .map(|(a, c)| (a.clone(), c.clone()))
        .collect();
    if pending.is_empty() {
        return;
    }
    let _one = lock(&state.system.startups.busy);
    let restored = restore_all(host, &pending);
    for f in &restored.failed {
        tracing::info!("still off: {f}");
    }
    for (app, choice) in pending {
        let mut done = restored.left.get(&app).cloned().unwrap_or(ProgramChoice { changed: Vec::new(), ..choice });
        if done.changed.is_empty() {
            tracing::info!("{app}: what Candela turned off starts with Windows again");
            done.services = ServiceChoice::Manual;
            done.include.clear();
        }
        // (A change on the page meanwhile is the user's: it stays.)
        let mut cfg = lock(&state.config);
        if cfg.vendor_autostart.get(&app).is_some_and(|c| !c.keep_off) {
            if done.is_empty() {
                cfg.vendor_autostart.remove(&app);
            } else {
                cfg.vendor_autostart.insert(app.clone(), done);
            }
        }
    }
    state.save_config();
}

/// Keeps `app` off: turns off what it turned back on, and new entries of it.
/// Notes it once when something changed.
pub fn recheck(state: &crate::state::AppState, host: &dyn Host, app: &str, why: &str) {
    let startups = &state.system.startups;
    let _one = lock(&startups.busy);
    let Some(mut choice) = lock(&state.config).vendor_autostart.get(app).cloned().filter(|c| c.keep_off) else {
        return;
    };
    let out = match turn_off_with(host, app, choice.services, &choice.changed, &choice.include, None) {
        Ok(out) => out,
        Err(e) => {
            tracing::warn!("{app}: couldn't check what starts with Windows ({why}): {e}");
            return;
        }
    };
    if !out.changed.is_empty() || out.records != choice.changed {
        choice.changed = out.records.clone();
        save_choice(state, app, choice);
        startups.forget_listing();
    }
    if !out.changed.is_empty() {
        let text = format!(
            "{app} turned its start with Windows back on ({}); Candela turned it off again.",
            out.changed.join(", ")
        );
        tracing::warn!("{text} Found {why}.");
        lock(&startups.notes).insert(app.to_string(), Note { text, at: host.now() });
    }
    for f in &out.failed {
        tracing::warn!("{app}: couldn't keep it from starting with Windows: {f}");
    }
}

/// How often the keep-off thread looks at the process list.
const TICK: Duration = Duration::from_secs(3);
/// How long after Candela starts it looks the first time.
const FIRST_LOOK: Duration = Duration::from_secs(30);
/// When it looks after a program's process appeared: at once, and again once the
/// program had time to register itself (G-Helper re-registers its task at start).
const AFTER_START: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(90)];
/// How often the installed versions are compared (an update re-enables entries).
const VERSIONS_EVERY: Duration = Duration::from_secs(600);

/// Starts the keep-off thread: on Windows it keeps programs from starting with
/// Windows; everywhere it keeps the programs the user wants stopped stopped
/// ([`keep_stopped`]). It does nothing while neither is asked for.
pub fn spawn(state: Arc<crate::state::AppState>) {
    let host = host();
    let started = std::thread::Builder::new().name("keep-off".into()).spawn(move || {
        if let Some(host) = host.as_ref() {
            finish_turning_on(&state, host.as_ref());
        }
        let begun = Instant::now();
        let mut first = true;
        let mut running: std::collections::BTreeSet<&'static str> = Default::default();
        let mut due: Vec<(Instant, String, &'static str)> = Vec::new();
        let mut versions: BTreeMap<String, Option<String>> = BTreeMap::new();
        let mut versions_at: Option<Instant> = None;
        loop {
            std::thread::sleep(TICK);
            if state.shutdown.load(std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            let (kept, stopped): (Vec<String>, bool) = {
                let cfg = lock(&state.config);
                let kept = cfg.vendor_autostart.iter().filter(|(_, c)| c.keep_off).map(|(a, _)| a.clone()).collect();
                (kept, cfg.vendor_autostart.values().any(|c| c.keep_stopped))
            };
            if kept.is_empty() && !stopped {
                running.clear();
                due.clear();
                versions.clear();
                continue;
            }
            let now = Instant::now();
            let processes = crate::vendors::running(&state.game_ctx.processes);
            if stopped {
                let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                keep_stopped::tick(&state, &processes, now, at, &mut |app, procs| crate::vendors::stop_with(app, procs, false));
            }
            let Some(host) = host.as_ref() else {
                continue;
            };
            if kept.is_empty() {
                running.clear();
                due.clear();
                versions.clear();
                continue;
            }
            if first && begun.elapsed() >= FIRST_LOOK {
                first = false;
                for app in &kept {
                    due.push((now, app.clone(), "when Candela started"));
                }
            }
            let apps = crate::vendors::running_apps(&processes);
            for app in &kept {
                if apps.contains(app.as_str()) && !running.contains(app.as_str()) {
                    for wait in AFTER_START {
                        due.push((now + wait, app.clone(), "after it started"));
                    }
                }
            }
            running = apps;
            if versions_at.is_none_or(|at| at.elapsed() >= VERSIONS_EVERY) {
                versions_at = Some(now);
                if let Some(installed) = state.system.installed_apps() {
                    for w in crate::vendors::watched(&[], Some(&installed)) {
                        if !kept.iter().any(|k| k == w.app) {
                            continue;
                        }
                        let version = w.installed.and_then(|i| i.version);
                        if let Some(old) = versions.insert(w.app.to_string(), version.clone())
                            && old != version
                        {
                            due.push((now, w.app.to_string(), "after an update"));
                        }
                    }
                }
            }
            let mut ready: Vec<(String, &'static str)> = Vec::new();
            due.retain(|(at, app, why)| {
                if *at <= now {
                    if !ready.iter().any(|(a, _)| a == app) {
                        ready.push((app.clone(), why));
                    }
                    false
                } else {
                    true
                }
            });
            for (app, why) in ready {
                recheck(&state, host.as_ref(), &app, why);
            }
        }
    });
    if let Err(e) = started {
        tracing::error!("cannot start keeping programs from starting with Windows: {e}");
    }
}
