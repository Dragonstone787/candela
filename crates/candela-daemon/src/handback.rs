//! Handing devices back: Candela lets go of a device, so its own lighting or its
//! maker's app takes over until the user takes it back (to capture what the maker's
//! app sends, see `capture.rs`, or to use that app for a while). Unlike turning a
//! device off (the "Use" switch, saved in the settings), a hand-back isn't saved:
//! it lasts until the device is taken back or the service restarts.
//!
//! - Handing back "always" ([`hand_back_always`]) is the saved way: the same
//!   hand-back now, and every device that goes is turned off (and every screen),
//!   so it stays with the other program after a restart. Turned off is the one
//!   saved state for "left to another program"; taking back such a device
//!   ([`take_back`]) turns on again what went with it.
//! - A device can also be handed to a lighting program only while that program
//!   runs (`DeviceSettings::hand_to`, see `handoff.rs`): those hand-backs are the
//!   program's ([`By::App`]); `handoff.rs` takes them back when it ends, and never
//!   one of the user's.
//!
//! - Handing back stops a device exactly as turning it off does: its worker gives
//!   the managed fans their exit settings, then the driver's `stop()` puts the
//!   lighting back in the device's own mode, and the worker ends, which closes the
//!   device so the maker's app can open it (`DeviceManager::set_handed`). Screens
//!   are handed back by their workers the same way (`LcdManager::set_handed`).
//! - Everything Candela has open on the same hardware goes with it ([`group`]): the
//!   devices on one USB device (their HID interfaces' physical device, as the last
//!   scan saw it), an AIO's lighting and its screen, all clusters of the Lian Li
//!   wireless controller (they share its dongles), and all memory sticks of one
//!   maker on one OpenRGB server. SMBus devices (each memory stick has an address
//!   of its own, and every transaction holds the bus), other OpenRGB and network
//!   devices each go alone. A memory kit that is one device (Corsair's) goes
//!   whole; its sticks can each be left to another program on their own instead
//!   (their `lit_by` option), which the plan says.
//! - A graphics card's fans go with its lighting (matched by PCI address): they go
//!   back to the card's own control while it is handed back
//!   (`crate::fans::gpu::with_lighting`). Where they can't be matched, the plan says
//!   that Candela keeps them.
//! - A device handed back stays closed through rescans, the presence check, waking
//!   from sleep and profile changes, and so does its hardware when it is unplugged
//!   and plugged into another port: a device of the same model (and serial number,
//!   when it has one of its own) that turns up while it is missing is it ([`Model`]).
//! - Taking it back runs a user's rescan, which opens and starts it as if it had just
//!   been found. One whose worker is still letting go, or that its maker's app still
//!   holds, stays listed and is opened again as soon as it can be
//!   (`DeviceManager::set_handed`, `LcdManager::set_handed`). Lighting programs
//!   that fight over it and still run are named in the answer.
//! - Fan and pump channels that nothing takes over when Candela lets go
//!   (`FanChannel::can_hand_back`) stay at a speed: handing their device back needs
//!   a confirmation, which says what each of them does ([`crate::fans::exits`]).
//!   None is ever left below its floor: exit speeds are clamped to it, and the last
//!   speed was. Fans elsewhere whose curves follow its sensors are listed too, with
//!   what they do meanwhile ([`crate::fans::sensor_followers`]); alerts don't count its
//!   sensors as lost while it is handed back ([`HandBack::quiet`]).
//! - Each hand-back has a number (`Unit::tickets`): a capture takes back only the
//!   hand-backs it made, never what the user handed back; the user handing back
//!   what a capture handed back makes it theirs.
//!
//! Routes (see docs/develop/api/device-connection.md, lcd-screens.md and device-capture.md):
//! `GET|POST /api/devices/{id}/hand_back`, `POST /api/devices/{id}/take_back`, the
//! same under `/api/lcds/{id}/`, and the capture's own (`capture.rs`).

use crate::fans::{ChannelExit, Follower};
use crate::lcd::LcdSource;
use crate::state::{AppState, lock};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// How long handing back waits for the screens' workers to let go.
const SCREEN_WAIT: Duration = Duration::from_secs(5);
/// How long taking back waits for workers still letting go before its scan looks
/// for what was taken back (those still busy then are opened when they end).
const LET_GO_WAIT: Duration = Duration::from_secs(5);

/// A device (lighting, fans) or an LCD screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Device,
    Screen,
}

/// One device or screen handed back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Member {
    pub id: String,
    /// As the website shows it (the user's name for a device, if they gave one).
    pub name: String,
    pub kind: Kind,
}

impl Member {
    pub fn is(&self, kind: Kind, id: &str) -> bool {
        self.kind == kind && self.id == id
    }
}

/// Who handed it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    /// The user, on the Devices page (or through the API).
    User,
    /// A device capture, or the capture page: taken back when the capture ends,
    /// unless the user says otherwise.
    Capture,
    /// A lighting program the user hands the device to while it runs
    /// (`DeviceSettings::hand_to`, [`Unit::app`]): taken back when it ends.
    App,
}

impl By {
    /// Which wins when hand-backs join: the user's over a program's over a
    /// capture's. Only the winner takes it back.
    fn rank(self) -> u8 {
        match self {
            By::Capture => 0,
            By::App => 1,
            By::User => 2,
        }
    }
}

/// USB hardware handed back, to know it again when it comes back elsewhere:
/// plugged into another port, it has other paths, and without a serial number of
/// its own another device id too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    /// The same in every copy ([`Handed::models`]), so what a scan learns about it
    /// goes back to its unit ([`after_scan`]).
    pub n: u64,
    pub vid: u16,
    pub pid: u16,
    /// Its serial number when its device ids are made of it, so it tells it apart
    /// from any twin (some models' units all report one: those are told apart by
    /// their port, and this is `None`).
    pub serial: Option<String>,
    /// Where it was last seen: HID paths, or a USB screen's port (`usb 1-4.2`).
    pub places: BTreeSet<String>,
    /// Its physical USB device, for HID (`DeviceManager::seen`).
    pub key: Option<String>,
    /// A USB screen (not HID): the screens' detection looks for it.
    pub bulk: bool,
}

/// Devices and screens on the same hardware, handed back together.
#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    pub members: Vec<Member>,
    /// When, in milliseconds since 1970 (UTC).
    pub since_ms: i64,
    /// The user, if any of its hand-backs was theirs; else a program's, else a
    /// capture's ([`By::rank`]).
    pub by: By,
    /// The program it is handed to while that runs, when `by` is [`By::App`].
    pub app: Option<String>,
    /// The HID paths and USB or serial ports its members held.
    pub paths: BTreeSet<String>,
    /// The physical USB devices of those HID paths, as the scan before saw them.
    pub keys: BTreeSet<String>,
    /// The numbers of the hand-backs it is made of ([`hand_back`]): one, or more
    /// when a later hand-back took in its hardware.
    pub tickets: BTreeSet<u64>,
    /// The USB hardware it holds.
    pub models: Vec<Model>,
}

impl Unit {
    pub fn has(&self, kind: Kind, id: &str) -> bool {
        self.members.iter().any(|m| m.is(kind, id))
    }

}

/// The names of `members` for a line of the log: in quotes, as the user may have given
/// them.
fn said(members: &[Member]) -> String {
    members.iter().map(|m| format!("{:?}", m.name)).collect::<Vec<_>>().join(", ")
}

/// What a manager keeps closed (`DeviceManager::set_handed`,
/// `LcdManager::set_handed`): the ids handed back, and the hardware they held, so
/// detection leaves it alone even when it shows up again under another path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Handed {
    pub ids: BTreeSet<String>,
    /// HID paths, USB and serial ports.
    pub paths: BTreeSet<String>,
    /// Physical USB devices (`candela_drivers::hid_util::usb_key`).
    pub keys: BTreeSet<String>,
    /// The USB hardware, to know it under other paths too.
    pub models: Vec<Model>,
}

/// The units handed back now, part of [`AppState`].
#[derive(Default)]
pub struct HandBack {
    units: Mutex<Vec<Unit>>,
    /// The last number given to a hand-back or a model.
    last: AtomicU64,
    /// When each device and screen was last taken back, for the alerts (see
    /// [`HandBack::quiet`]).
    taken: Mutex<HashMap<(Kind, String), Instant>>,
}

impl HandBack {
    pub fn units(&self) -> Vec<Unit> {
        lock(&self.units).clone()
    }

    pub fn unit_of(&self, kind: Kind, id: &str) -> Option<Unit> {
        lock(&self.units).iter().find(|u| u.has(kind, id)).cloned()
    }

    fn number(&self) -> u64 {
        self.last.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// The devices and screens whose sensors aren't "lost" now, for the alerts:
    /// those handed back, and those taken back less than `grace` ago (they are
    /// being opened again, as at start).
    pub fn quiet(&self, now: Instant, grace: Duration) -> BTreeSet<(Kind, String)> {
        let mut out: BTreeSet<(Kind, String)> = lock(&self.units)
            .iter()
            .flat_map(|u| u.members.iter())
            .map(|m| (m.kind, m.id.clone()))
            .collect();
        let mut taken = lock(&self.taken);
        taken.retain(|_, at| now.saturating_duration_since(*at) < grace);
        out.extend(taken.keys().cloned());
        out
    }
}

/// What each manager keeps closed for `units`: the devices' ids, the screens' ids,
/// and for both every path, physical device and model a member held.
fn handed(units: &[Unit]) -> (Handed, Handed) {
    let mut devices = Handed::default();
    let mut screens = Handed::default();
    for u in units {
        for m in &u.members {
            match m.kind {
                Kind::Device => devices.ids.insert(m.id.clone()),
                Kind::Screen => screens.ids.insert(m.id.clone()),
            };
        }
        for h in [&mut devices, &mut screens] {
            h.paths.extend(u.paths.iter().cloned());
            h.keys.extend(u.keys.iter().cloned());
            h.models.extend(u.models.iter().cloned());
        }
    }
    (devices, screens)
}

/// Tells the managers what to keep closed, which stops what of it runs: devices
/// first (fans, then lighting), then screens. Returns what is still letting go.
fn apply(state: &AppState, units: &[Unit]) -> Vec<String> {
    let (devices, mut screens) = handed(units);
    // Screen detection knows HID paths only: the ones the last scan saw for the
    // physical devices handed back.
    screens.paths.extend(state.devices.paths_of(&screens.keys));
    let mut late = state.devices.set_handed(devices);
    late.extend(state.lcds.set_handed(screens, SCREEN_WAIT));
    late
}

/// One device or screen and where it sits, for [`group`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Seat {
    pub member: Member,
    /// The HID path, USB port or serial port it holds.
    pub place: Option<String>,
    /// Its physical USB device (a HID interface's), as the last scan saw it.
    pub usb: Option<String>,
    /// What it shares with whatever sits on the same hardware: `path:…`, `usb:…`,
    /// `bulk:…`, `serial:…`, `wireless`, `memory:…`, or only itself (`id:…`).
    pub keys: Vec<String>,
    /// Candela doesn't open it: turned off in the settings (a device's "Use"
    /// switch, a screen's own), or a screen built into a device turned off.
    pub off: bool,
}

/// Every device and screen listed (dashboard windows aren't hardware, so not
/// them), and which devices the screens are built into: as their drawings say, or
/// when their ids name the same hardware after the driver
/// (`lianli_aio:0416:7391:<port>` and `lianli_hid_lcd:0416:7391:<port>`, as the
/// website pairs them).
pub(crate) fn seats(state: &AppState) -> (Vec<Seat>, Vec<(String, String)>) {
    let cfg = lock(&state.config).clone();
    let mut seats = Vec::new();
    for d in state.devices.seats() {
        let settings = cfg.device(&d.id);
        let mut keys = Vec::new();
        if d.wireless {
            keys.push("wireless".to_string());
        }
        if let Some(p) = &d.path {
            keys.push(format!("path:{p}"));
        }
        if let Some(k) = &d.key {
            keys.push(format!("usb:{k}"));
        }
        if let Some(g) = &d.group {
            keys.push(format!("memory:{g}"));
        }
        if keys.is_empty() {
            keys.push(format!("id:{}", d.id));
        }
        seats.push(Seat {
            member: Member {
                name: settings.name.clone().unwrap_or(d.name),
                id: d.id,
                kind: Kind::Device,
            },
            place: d.path,
            usb: d.key,
            keys,
            off: !settings.enabled,
        });
    }
    let screens: Vec<_> = state
        .lcds
        .seats()
        .into_iter()
        .filter(|s| s.source != LcdSource::Window)
        .collect();
    let screen_ids: Vec<String> = screens.iter().map(|s| s.id.clone()).collect();
    // Screens built into a device that is turned off are off with it.
    let listed: Vec<String> = state.lcds.seats().into_iter().map(|s| s.id).collect();
    let device_off = state.screens_off(&cfg);
    for s in screens {
        let (keys, usb) = match s.source {
            LcdSource::Hid => {
                let usb = state.devices.physical_key(&s.location);
                let mut keys = vec![format!("path:{}", s.location)];
                if let Some(k) = &usb {
                    keys.push(format!("usb:{k}"));
                }
                (keys, usb)
            }
            LcdSource::Usb => (vec![format!("bulk:{}", s.location)], None),
            LcdSource::Serial => (vec![format!("serial:{}", s.location)], None),
            LcdSource::Virtual | LcdSource::Maker | LcdSource::Window => (vec![format!("id:{}", s.id)], None),
        };
        let off = !cfg.lcd(&s.id).enabled || device_off.holds(&s.id, &listed);
        seats.push(Seat {
            place: (!matches!(s.source, LcdSource::Virtual | LcdSource::Maker)).then_some(s.location),
            member: Member {
                id: s.id,
                name: s.name,
                kind: Kind::Screen,
            },
            usb,
            keys,
            off,
        });
    }
    let mut links: Vec<(String, String)> = state
        .screen_devices()
        .into_iter()
        .map(|(screen, (device, _, _))| (device, screen))
        .collect();
    let tail = |id: &str| {
        id.split_once(':')
            .map(|(_, t)| t.to_string())
            .filter(|t| !t.is_empty())
    };
    for d in seats.iter().filter(|s| s.member.kind == Kind::Device) {
        let Some(t) = tail(&d.member.id) else {
            continue;
        };
        for screen in screen_ids
            .iter()
            .filter(|s| tail(s).as_deref() == Some(t.as_str()))
        {
            links.push((d.member.id.clone(), screen.clone()));
        }
    }
    (seats, links)
}

/// The seats that share hardware with `seats[start]`, directly or through another
/// one: a key in common, or a device and the screen built into it (`links`, as
/// device id and screen id). `start` comes first.
pub(crate) fn group(seats: &[Seat], links: &[(String, String)], start: usize) -> Vec<usize> {
    let linked = |a: &Seat, b: &Seat| {
        let (device, screen) = match (a.member.kind, b.member.kind) {
            (Kind::Device, Kind::Screen) => (a, b),
            (Kind::Screen, Kind::Device) => (b, a),
            _ => return false,
        };
        links
            .iter()
            .any(|(d, s)| *d == device.member.id && *s == screen.member.id)
    };
    let mut inside = vec![start];
    let mut i = 0;
    while i < inside.len() {
        let here = &seats[inside[i]];
        for (j, other) in seats.iter().enumerate() {
            if !inside.contains(&j)
                && (other.keys.iter().any(|k| here.keys.contains(k)) || linked(here, other))
            {
                inside.push(j);
            }
        }
        i += 1;
    }
    inside
}

/// Whether device id `id` is made of serial number `serial` (`driver:vid:pid:serial`,
/// its awkward characters replaced as `hid_util::device_id` does).
fn id_of_serial(id: &str, serial: &str) -> bool {
    let serial = candela_drivers::hid_util::sanitize_id(serial.trim());
    !serial.is_empty() && id.splitn(4, ':').nth(3).is_some_and(|tail| tail == serial)
}

/// The USB hardware the seats in `inside` hold: each HID one once (its interfaces
/// as the last scan saw them), and the USB screens.
fn models_of(state: &AppState, seats: &[Seat], inside: &[usize]) -> Vec<Model> {
    let mut models: Vec<Model> = Vec::new();
    for &i in inside {
        let seat = &seats[i];
        let Some(place) = &seat.place else {
            continue;
        };
        let ids: Vec<&str> = inside
            .iter()
            .map(|&j| seats[j].member.id.as_str())
            .collect();
        let serial_of =
            |serial: Option<String>| serial.filter(|s| ids.iter().any(|id| id_of_serial(id, s)));
        if seat.keys.iter().any(|k| k.starts_with("bulk:")) {
            if let Some((vid, pid, serial)) = crate::lcd::usb_at(place) {
                models.push(Model {
                    n: state.hand_back.number(),
                    vid,
                    pid,
                    serial: serial_of(serial),
                    places: BTreeSet::from([place.clone()]),
                    key: None,
                    bulk: true,
                });
            }
            continue;
        }
        let Some(seen) = state.devices.seen(place) else {
            continue;
        };
        if let Some(m) = models.iter_mut().find(|m| {
            !m.bulk && (m.places.contains(place) || (seen.usb.is_some() && m.key == seen.usb))
        }) {
            m.places.insert(place.clone());
            continue;
        }
        let mut places = BTreeSet::from([place.clone()]);
        if let Some(k) = &seen.usb {
            places.extend(state.devices.paths_of(&BTreeSet::from([k.clone()])));
        }
        models.push(Model {
            n: state.hand_back.number(),
            vid: seen.vid,
            pid: seen.pid,
            serial: serial_of(seen.serial),
            places,
            key: seen.usb,
            bulk: false,
        });
    }
    models
}

/// What handing a device or screen back does.
#[derive(Clone, Debug)]
pub struct Plan {
    pub target: Member,
    /// Everything that goes, the target first.
    pub together: Vec<Member>,
    /// What the fan and pump channels of the devices that go are left at, and the
    /// fans of a graphics card whose lighting goes.
    pub fans: Vec<ChannelExit>,
    /// Fans and pumps elsewhere whose curves follow a sensor of what goes, and what
    /// they do meanwhile.
    pub following: Vec<Follower>,
    /// What else the user should know (a graphics card's fans Candela keeps).
    pub notes: Vec<String>,
    /// A channel stays at a speed nothing else changes: the user confirms first.
    pub confirm: bool,
    paths: BTreeSet<String>,
    keys: BTreeSet<String>,
    models: Vec<Model>,
}

impl Plan {
    /// One plan for several hand-backs (a capture's devices): everything that
    /// goes, and every fan.
    pub fn merged(plans: Vec<Plan>) -> Option<Plan> {
        let mut plans = plans.into_iter();
        let mut all = plans.next()?;
        for p in plans {
            for m in p.together {
                if !all.together.iter().any(|t| t.is(m.kind, &m.id)) {
                    all.together.push(m);
                }
            }
            for f in p.fans {
                if !all.fans.contains(&f) {
                    all.fans.push(f);
                }
            }
            for f in p.following {
                if !all.following.contains(&f) {
                    all.following.push(f);
                }
            }
            for n in p.notes {
                if !all.notes.contains(&n) {
                    all.notes.push(n);
                }
            }
            all.confirm |= p.confirm;
            all.paths.extend(p.paths);
            all.keys.extend(p.keys);
            all.models.extend(p.models);
        }
        Some(all)
    }

    /// For the API: the target, what goes with it, what the fans do.
    pub fn view(&self) -> Value {
        json!({
            "id": self.target.id,
            "kind": self.target.kind,
            "name": self.target.name,
            "together": self.together,
            "fans": self.fans,
            "following": self.following,
            "notes": self.notes,
            "confirm": self.confirm,
        })
    }
}

/// Why nothing was handed back or taken back.
#[derive(Debug)]
pub enum Refusal {
    /// No such device or screen.
    NotFound(String),
    /// A dashboard window: no hardware to hand back.
    NotHardware(String),
    /// Taking back what isn't handed back.
    NotHandedBack(String),
    /// A fan or pump channel would stay at a speed: the user confirms first.
    Confirm(Box<Plan>),
}

fn what(kind: Kind) -> &'static str {
    match kind {
        Kind::Device => "device",
        Kind::Screen => "LCD screen",
    }
}

/// What handing `id` back would do: everything that goes with it, what their
/// fans are left at, and what follows their sensors.
pub fn plan(state: &AppState, kind: Kind, id: &str) -> Result<Plan, Refusal> {
    let (seats, links) = seats(state);
    let Some(start) = seats.iter().position(|s| s.member.is(kind, id)) else {
        if kind == Kind::Screen && state.lcds.get(id).is_some() {
            return Err(Refusal::NotHardware(format!(
                "{id} is a dashboard window, not hardware: there is nothing to hand back"
            )));
        }
        return Err(Refusal::NotFound(format!("no {} {id}", what(kind))));
    };
    let inside = group(&seats, &links, start);
    let together: Vec<Member> = inside.iter().map(|&i| seats[i].member.clone()).collect();
    let devices: Vec<_> = state
        .devices
        .snapshot()
        .into_iter()
        .filter(|d| together.iter().any(|m| m.is(Kind::Device, &d.info.id)))
        .collect();
    let mut fans = crate::fans::exits(state, &devices);
    let (gpu_fans, mut notes) = crate::fans::gpu::with_lighting(state, &devices);
    fans.extend(gpu_fans);
    // A memory kit that is one device goes whole; its sticks can be left alone.
    for d in &devices {
        let sticks = d
            .options
            .iter()
            .filter(|o| o.key.ends_with(&format!("_{}", candela_core::products::corsair::memory::OPT_LIT_BY)))
            .count();
        if sticks > 1 {
            notes.push(format!(
                "All {sticks} sticks of {} go. To leave only some of them to another program, set \"Lit by\" on those sticks instead.",
                d.info.name
            ));
        }
    }
    let ids: BTreeSet<String> = devices.iter().map(|d| d.info.id.clone()).collect();
    Ok(Plan {
        target: seats[start].member.clone(),
        confirm: fans.iter().any(|f| !f.can_hand_back),
        following: crate::fans::sensor_followers(state, &ids),
        notes,
        models: models_of(state, &seats, &inside),
        together,
        fans,
        paths: inside
            .iter()
            .filter_map(|&i| seats[i].place.clone())
            .collect(),
        keys: inside
            .iter()
            .filter_map(|&i| seats[i].usb.clone())
            .collect(),
    })
}

/// What a hand-back did.
#[derive(Clone, Debug)]
pub struct Outcome {
    pub unit: Unit,
    /// This hand-back's number (`None`: it was handed back already, and this
    /// changed nothing).
    pub ticket: Option<u64>,
    /// What the fans were left at (empty when it was handed back already).
    pub fans: Vec<ChannelExit>,
    /// What follows its sensors meanwhile, and what else the plan said.
    pub following: Vec<Follower>,
    pub notes: Vec<String>,
    /// Devices and screens still letting go (a worker slow to stop): they close as
    /// soon as they can.
    pub late: Vec<String>,
}

impl Outcome {
    /// Its notes, the late ones last.
    pub fn notes(&self) -> Vec<String> {
        self.notes
            .iter()
            .cloned()
            .chain(
                self.late
                    .iter()
                    .map(|n| format!("{n} is still letting go; it closes as soon as it can")),
            )
            .collect()
    }

    /// For the API, as `kind` `id` sees it.
    pub fn view(&self, kind: Kind, id: &str) -> Value {
        json!({
            "handed_back": view(std::slice::from_ref(&self.unit), kind, id),
            "together": self.unit.members,
            "fans": self.fans,
            "following": self.following,
            "notes": self.notes(),
        })
    }
}

/// Hands `id` back with everything on the same hardware (see the module's notes).
/// `confirmed`: the user knows what the fans do, needed when one stays at a speed.
/// One handed back already answers with its unit as it is.
pub fn hand_back(
    state: &AppState,
    kind: Kind,
    id: &str,
    by: By,
    confirmed: bool,
) -> Result<Outcome, Refusal> {
    hand_back_for(state, kind, id, by, None, confirmed)
}

/// [`hand_back`] to program `app` while it runs ([`By::App`]: `handoff.rs`).
pub fn hand_back_to_app(state: &AppState, id: &str, app: &str, confirmed: bool) -> Result<Outcome, Refusal> {
    hand_back_for(state, Kind::Device, id, By::App, Some(app), confirmed)
}

fn hand_back_for(
    state: &AppState,
    kind: Kind,
    id: &str,
    by: By,
    app: Option<&str>,
    confirmed: bool,
) -> Result<Outcome, Refusal> {
    // No scan runs meanwhile, so none opens what is being let go of.
    let _scan = lock(&state.rescan_lock);
    if let Some(mut unit) = state.hand_back.unit_of(kind, id) {
        // The user handing back what a capture or a program handed back makes it
        // theirs: neither takes it back then. A program's over a capture's alike.
        if by.rank() > unit.by.rank() {
            for u in lock(&state.hand_back.units)
                .iter_mut()
                .filter(|u| u.has(kind, id))
            {
                u.by = by;
                u.app = app.map(str::to_string);
            }
            unit.by = by;
            unit.app = app.map(str::to_string);
            state.rebuild_engine();
        }
        return Ok(Outcome {
            unit,
            ticket: None,
            fans: Vec::new(),
            following: Vec::new(),
            notes: Vec::new(),
            late: Vec::new(),
        });
    }
    let plan = plan(state, kind, id)?;
    if plan.confirm && !confirmed {
        return Err(Refusal::Confirm(Box::new(plan)));
    }
    let ticket = state.hand_back.number();
    let mut unit = Unit {
        members: plan.together,
        since_ms: crate::history::now_ms(),
        by,
        app: app.map(str::to_string),
        paths: plan.paths,
        keys: plan.keys,
        tickets: BTreeSet::from([ticket]),
        models: plan.models,
    };
    let units = {
        let mut units = lock(&state.hand_back.units);
        // Members handed back before with something that joined their hardware
        // since (found later): one unit now, handed back since the first, and the
        // user's if either was (a capture never takes back what they handed back).
        units.retain(|u| {
            let overlaps = u.members.iter().any(|m| unit.has(m.kind, &m.id));
            if overlaps {
                for m in &u.members {
                    if !unit.has(m.kind, &m.id) {
                        unit.members.push(m.clone());
                    }
                }
                unit.paths.extend(u.paths.iter().cloned());
                unit.keys.extend(u.keys.iter().cloned());
                unit.tickets.extend(u.tickets.iter().copied());
                unit.models.extend(u.models.iter().cloned());
                unit.since_ms = unit.since_ms.min(u.since_ms);
                if u.by.rank() > unit.by.rank() {
                    unit.by = u.by;
                    unit.app.clone_from(&u.app);
                }
            }
            !overlaps
        });
        units.push(unit.clone());
        units.clone()
    };
    {
        let mut taken = lock(&state.hand_back.taken);
        for m in &unit.members {
            taken.remove(&(m.kind, m.id.clone()));
        }
    }
    tracing::info!("handed back: {}", said(&unit.members));
    let late = apply(state, &units);
    state.rebuild_engine();
    Ok(Outcome {
        unit,
        ticket: Some(ticket),
        fans: plan.fans,
        following: plan.following,
        notes: plan.notes,
        late,
    })
}

/// Takes back every unit `pick` chooses: the managers may open their members
/// again, and a user's rescan (one for all) opens and starts them as if they had
/// just been found; what can't be opened yet stays listed and is opened as soon as
/// it can be. Returns the members taken back and the notes: the rescan's, and the
/// lighting programs still running that fight over them.
pub fn take_back_where(
    state: &AppState,
    pick: impl Fn(&Unit) -> bool,
) -> (Vec<Member>, Vec<String>) {
    let taken: Vec<Unit> = {
        let _scan = lock(&state.rescan_lock);
        let (taken, units) = {
            let mut units = lock(&state.hand_back.units);
            let (taken, kept): (Vec<Unit>, Vec<Unit>) = units.drain(..).partition(|u| pick(u));
            *units = kept;
            (taken, units.clone())
        };
        if taken.is_empty() {
            return (Vec::new(), Vec::new());
        }
        apply(state, &units);
        taken
    };
    let members: Vec<Member> = taken.into_iter().flat_map(|u| u.members).collect();
    tracing::info!("taken back: {}", said(&members));
    let ids = |kind: Kind| -> BTreeSet<String> {
        members
            .iter()
            .filter(|m| m.kind == kind)
            .map(|m| m.id.clone())
            .collect()
    };
    let (devices, screens) = (ids(Kind::Device), ids(Kind::Screen));
    {
        let now = Instant::now();
        let mut taken = lock(&state.hand_back.taken);
        for m in &members {
            taken.insert((m.kind, m.id.clone()), now);
        }
    }
    // Workers still letting go get a moment, so the rescan can open their devices.
    let deadline = Instant::now() + LET_GO_WAIT;
    state.devices.wait_let_go(&devices, deadline);
    state.lcds.wait_let_go(&screens, deadline);
    let mut notes = state.rescan();
    notes.extend(fighting(state, &devices, &screens));
    (members, notes)
}

/// The lighting programs still running that fight over these devices and screens
/// (`crate::vendors`), in a note each.
fn fighting(
    state: &AppState,
    devices: &BTreeSet<String>,
    screens: &BTreeSet<String>,
) -> Vec<String> {
    let mut seen: Vec<(String, String)> = state
        .devices
        .snapshot()
        .into_iter()
        .filter(|d| devices.contains(&d.info.id))
        .map(|d| (d.info.vendor, d.info.driver))
        .collect();
    // A screen counts by its maker only: no program here is matched by a screen's driver.
    seen.extend(
        state
            .lcds
            .snapshot()
            .into_iter()
            .filter(|s| screens.contains(&s.id))
            .map(|s| (s.info.vendor, String::new())),
    );
    if seen.is_empty() {
        return Vec::new();
    }
    let running = state.game_ctx.processes.running();
    let cfg = lock(&state.config).clone();
    fight_notes(&running, &seen, |app| {
        crate::vendors::matters(app, &cfg, &state.overrides)
    })
}

/// A note for each lighting program among `running` (process names) that fights
/// over these devices (maker and driver) and `matters` (`crate::vendors::matters`).
fn fight_notes(
    running: &[String],
    devices: &[(String, String)],
    matters: impl Fn(&str) -> bool,
) -> Vec<String> {
    crate::vendors::still_running(running, devices)
        .into_iter()
        .filter(|app| matters(app))
        .map(|app| format!("{app} is still running: close it first, or both drive the device"))
        .collect()
}

/// Hands `id` back for good: [`hand_back`] by the user, then every device that
/// went is turned off (the "Use" switch) and every screen too, which is saved, so
/// they stay with the other program after a restart. [`take_back`] turns them on
/// again.
pub fn hand_back_always(state: &AppState, kind: Kind, id: &str, confirmed: bool) -> Result<Outcome, Refusal> {
    let outcome = hand_back(state, kind, id, By::User, confirmed)?;
    {
        let mut cfg = lock(&state.config);
        for m in &outcome.unit.members {
            match m.kind {
                Kind::Device => cfg.devices.entry(m.id.clone()).or_default().enabled = false,
                Kind::Screen => cfg.lcds.entry(m.id.clone()).or_default().enabled = false,
            }
        }
    }
    state.save_config();
    tracing::info!("handed back for good (turned off): {}", said(&outcome.unit.members));
    Ok(outcome)
}

/// Takes back `id` and what went with it (see [`take_back_where`]). One handed
/// back for good (turned off, [`hand_back_always`]) is turned on again with what
/// is turned off on its hardware ([`group`]), then a user's rescan opens them.
pub fn take_back(
    state: &AppState,
    kind: Kind,
    id: &str,
) -> Result<(Vec<Member>, Vec<String>), Refusal> {
    let handed = state.hand_back.unit_of(kind, id).is_some();
    let off = turned_off_with(state, kind, id);
    if !handed && off.is_empty() {
        return Err(Refusal::NotHandedBack(format!(
            "{} {id} isn't handed back",
            what(kind)
        )));
    }
    if !off.is_empty() {
        {
            let mut cfg = lock(&state.config);
            for m in &off {
                match m.kind {
                    Kind::Device => cfg.devices.entry(m.id.clone()).or_default().enabled = true,
                    Kind::Screen => cfg.lcds.entry(m.id.clone()).or_default().enabled = true,
                }
            }
        }
        state.save_config();
        tracing::info!(
            "turned on again: {}",
            said(&off)
        );
    }
    if handed {
        // Taken from a program while it runs: not handed to it again until it ends.
        if let Some(u) = state.hand_back.unit_of(kind, id).filter(|u| u.by == By::App)
            && let Some(app) = &u.app
        {
            let ids = u.members.iter().filter(|m| m.kind == Kind::Device).map(|m| m.id.clone());
            state.handoff.decline(ids, app);
        }
        let (mut members, notes) = take_back_where(state, |u| u.has(kind, id));
        for m in off {
            if !members.contains(&m) {
                members.push(m);
            }
        }
        return Ok((members, notes));
    }
    let mut notes = state.rescan();
    let ids = |k: Kind| -> BTreeSet<String> { off.iter().filter(|m| m.kind == k).map(|m| m.id.clone()).collect() };
    notes.extend(fighting(state, &ids(Kind::Device), &ids(Kind::Screen)));
    Ok((off, notes))
}

/// `id` and what is on its hardware ([`group`]), those of them turned off, when
/// `id` itself is: what taking it back turns on again.
fn turned_off_with(state: &AppState, kind: Kind, id: &str) -> Vec<Member> {
    let (seats, links) = seats(state);
    let Some(start) = seats.iter().position(|s| s.member.is(kind, id)) else {
        return Vec::new();
    };
    if !seats[start].off {
        return Vec::new();
    }
    group(&seats, &links, start)
        .into_iter()
        .filter(|&i| seats[i].off)
        .map(|i| seats[i].member.clone())
        .collect()
}

/// After a scan (call it holding `rescan_lock`, as the scans do): what the scan
/// learnt about the hardware handed back (found under other paths) goes to its
/// unit; members no longer listed are forgotten (their source was turned off, or a
/// user's scan didn't find them), so they open as usual when they are back; and
/// the managers learn the paths the scan saw for the physical devices handed back.
pub fn after_scan(state: &AppState) {
    let units = {
        let mut units = lock(&state.hand_back.units);
        if units.is_empty() {
            return;
        }
        let learnt: Vec<Model> = state
            .devices
            .handed()
            .models
            .into_iter()
            .chain(state.lcds.handed().models)
            .collect();
        for u in units.iter_mut() {
            for m in u.models.iter_mut() {
                // Found elsewhere by either manager (each looks for its kind): the
                // hand-back moves with it, and where it was is free again.
                if let Some(new) = learnt.iter().find(|l| l.n == m.n && **l != *m) {
                    for p in m.places.difference(&new.places) {
                        u.paths.remove(p);
                    }
                    if let Some(k) = m.key.as_ref().filter(|k| new.key.as_ref() != Some(*k)) {
                        u.keys.remove(k);
                    }
                    *m = new.clone();
                }
                u.paths.extend(m.places.iter().cloned());
                u.keys.extend(m.key.iter().cloned());
            }
        }
        let devices: HashSet<String> = state.devices.seats().into_iter().map(|d| d.id).collect();
        let screens: HashSet<String> = state.lcds.seats().into_iter().map(|s| s.id).collect();
        for u in units.iter_mut() {
            u.members.retain(|m| match m.kind {
                Kind::Device => devices.contains(&m.id),
                Kind::Screen => screens.contains(&m.id),
            });
        }
        units.retain(|u| !u.members.is_empty());
        units.clone()
    };
    apply(state, &units);
}

/// A device's or screen's hand-back for the API: `null`, or since when, by whom,
/// and what went with it.
pub fn view(units: &[Unit], kind: Kind, id: &str) -> Value {
    units
        .iter()
        .find(|u| u.has(kind, id))
        .map_or(Value::Null, |u| {
            json!({
                "since": candela_capture::time::rfc3339(u.since_ms.saturating_mul(1000)),
                "by": u.by,
                // The program it is handed to while that runs (`by` "app").
                "app": u.app,
                "with": u.members.iter().filter(|m| !m.is(kind, id)).collect::<Vec<_>>(),
            })
        })
}

#[cfg(test)]
mod tests;
