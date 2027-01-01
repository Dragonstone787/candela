//! Graphics card fans as fan channels.
//!
//! Each fan the driver numbers is a channel of its GPU: the device id is the GPU's
//! (`nvml:GPU-…`), the channels are `fan1`, `fan2`, … named "Fan 1", "Fan 2", …
//! (NVML gives fans no names). They take the same settings as any fan
//! (`fans.{gpu}.{fan}` in the configuration): the modes, curves, shared curves and
//! the too-hot override. "Hand back" (hardware) is the card's own control. The GPU
//! service sets them ([`candela_gpu::Service::set_fan`]).
//!
//! Safety:
//! - Nothing is set on a GPU fan until the user gives it a mode that sets a speed
//!   (fixed, preset, curve). At start the GPU drivers stay closed unless such a
//!   mode is saved, or [`FILE`] says a fan was left at a fixed speed; the Fan
//!   control page opens them to list the fans, as the GPU page does.
//! - A GPU fan always goes back to the card's own control when Candela lets go of
//!   it, whatever its exit setting: when its mode changes, when Candela stops, the
//!   PC goes to sleep or the session ends ([`hand_back`]), when fan control keeps
//!   failing, when no tick ran for [`WATCHDOG`] (a thread of its own checks), and
//!   when the drivers are closed or opened again (the GPU service does that).
//! - While Candela runs a GPU fan, [`FILE`] next to the configuration lists it.
//!   Found at start, Candela didn't get to hand the fan back (a crash, a kill), so
//!   [`recover`] does it before fan control starts.
//! - Speeds stay in the range the driver states (30-100 % on an RTX 3090).
//! - Setting a speed needs administrator rights (root on Linux), as GPU tuning
//!   does: without them the speed modes are refused, and the page says why.
//! - A card that takes a fan back by itself (a driver reset) is given its speed
//!   again; a card that is gone shows an error on its channels, and the drivers
//!   are opened afresh, as one opened before a driver update may not find it again.
//! - A card whose lighting is handed back (`crate::handback`, matched by PCI
//!   address: `asus_ene_gpu:pci-01:00.0`) has its fans handed back too: they go
//!   back to the card's own control until the lighting is taken back, then follow
//!   their settings again ([`with_lighting`] says so before).

use super::config::FanMode;
use super::{FanConfig, PutError};
use crate::devices::{
    DeviceSnapshot, DeviceSource, FanReply, FanRequest, WorkerState, WorkerStatus,
};
use crate::state::{AppState, lock};
use candela_core::{Capabilities, DeviceInfo, DeviceKind, FanChannel, FanReading, FanSet};
use candela_gpu::fans::{FanSpeed, GpuFans as Card, is_gpu_id};
use candela_gpu::{Context, FanError, Refusal, Service, Vendor, WriteError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What a graphics card's fans say once the card is gone.
pub(crate) const GONE: &str = "the graphics card isn't there any more";

/// The file that lists the GPU fans Candela runs now, next to the configuration.
pub const FILE: &str = "gpu-fans.json";
/// No fan-control tick for this long while Candela runs a GPU fan: the fans go
/// back to their cards.
pub const WATCHDOG: Duration = Duration::from_secs(10);
/// The GPUs are read with every tick for this long after the Fan control page
/// listed the channels.
const ASKED_FOR: Duration = Duration::from_secs(10);
/// A reading this fresh is used again rather than read anew.
const FRESH: Duration = Duration::from_millis(1500);
/// A hand-back that failed is tried again after this long.
const RETRY: Duration = Duration::from_secs(10);
/// Ticks (one a second) a card with a speed mode may be gone before the drivers
/// are opened afresh, and between two such tries.
const REOPEN_AFTER: u32 = 5;
const REOPEN_AGAIN: u32 = 30;
/// The sensor a GPU fan's curve follows unless the user picks another.
pub const GPU_SENSOR: &str = "gpu.temp";

/// The GPU fans' part of fan control ([`super::FanManager`]).
#[derive(Default)]
pub struct GpuFans {
    /// When the Fan control page last listed the channels.
    asked: Mutex<Option<Instant>>,
    /// The cards' fans as last read, and when.
    last: Mutex<Option<(Instant, Vec<Card>)>>,
    /// Every card read this session, to show its channels as an error once gone.
    known: Mutex<BTreeMap<String, Card>>,
    /// Ticks in a row a card with a speed mode was gone.
    gone: Mutex<u32>,
    /// The speed each fan was last set to: (GPU id, fan) → percent.
    sent: Mutex<HashMap<(String, u32), f64>>,
    /// Hand-backs that failed, not tried again before then.
    retry_at: Mutex<HashMap<(String, u32), Instant>>,
    /// Held while GPU fans are set or handed back. `true` while Candela keeps
    /// off them: asleep, the session ending, stopping.
    gate: Mutex<bool>,
    /// When a tick last ran the GPU fans: the watchdog's clock.
    clock: Arc<Mutex<Option<Instant>>>,
    /// A watchdog thread runs.
    watching: Arc<AtomicBool>,
    /// The watchdog's wait in ms (0: [`WATCHDOG`]); shorter in tests.
    watchdog_ms: Arc<AtomicU64>,
    /// What [`FILE`] lists now.
    listed: Arc<Mutex<Vec<(String, u32)>>>,
    /// Fans a crash left at a fixed speed that couldn't be handed back at start:
    /// they stay in [`FILE`] for the next start.
    leftover: Mutex<Vec<(String, u32)>>,
}

/// A GPU fan's channel id: `fan1` for the driver's fan 0.
fn channel_id(index: u32) -> String {
    format!("fan{}", index + 1)
}

/// The driver's fan number of channel `fan<n>`.
fn fan_index(channel: &str) -> Option<u32> {
    channel
        .strip_prefix("fan")?
        .parse::<u32>()
        .ok()?
        .checked_sub(1)
}

fn vendor_name(v: Vendor) -> &'static str {
    match v {
        Vendor::Nvidia => "NVIDIA",
        Vendor::Amd => "AMD",
    }
}

/// A mode that sets a speed (what needs the drivers and the rights).
fn sets_speed(c: &FanConfig) -> bool {
    c.mode.sets_speed()
}

/// The card's fans as channels: one per fan, within the range the driver states.
fn channels(card: &Card) -> Vec<FanChannel> {
    card.fans
        .iter()
        .map(|f| {
            // The card maker's name for the fan (group), else its number.
            let name = f
                .name
                .clone()
                .unwrap_or_else(|| format!("Fan {}", f.index + 1));
            let mut ch = FanChannel::fan(channel_id(f.index), name, 1)
                .with_min_duty(card.min_percent as f32)
                .with_rpm(f.rpm.is_some())
                .with_stop(card.min_percent <= 0.0);
            ch.max_duty = card.max_percent as f32;
            ch
        })
        .collect()
}

/// The PCI address (`01:00.0`) a device id names after `pci-`, as graphics card
/// lighting has it (`asus_ene_gpu:pci-01:00.0`).
fn pci_in(id: &str) -> Option<String> {
    let at = id.find("pci-")? + 4;
    let addr: String = id[at..]
        .chars()
        .take_while(|c| c.is_ascii_hexdigit() || *c == ':' || *c == '.')
        .collect();
    let addr = addr.trim_end_matches([':', '.']).to_ascii_lowercase();
    (addr.contains(':') && addr.contains('.')).then_some(addr)
}

/// A card's PCI address as [`pci_in`] reads it.
fn pci_of(card: &Card) -> Option<String> {
    card.pci
        .map(|p| format!("{:02x}:{:02x}.{}", p.bus, p.device, p.function))
}

/// The PCI addresses of the graphics cards' lighting handed back, among `snaps`.
fn lit_handed_back(snaps: &[DeviceSnapshot]) -> Vec<String> {
    snaps
        .iter()
        .filter(|d| d.handed_back && d.info.kind == DeviceKind::Gpu)
        .filter_map(|d| pci_in(&d.info.id))
        .collect()
}

/// A card as a device with fan channels, for the fan-control code. `handed_back`:
/// its lighting is, so its fans are on its own control.
fn snapshot(card: &Card, paused: bool, error: Option<String>, handed_back: bool) -> DeviceSnapshot {
    let mut status = WorkerStatus::default();
    status.state = if handed_back {
        status.health = crate::devices::Health::Off;
        WorkerState::Stopped
    } else if error.is_some() {
        WorkerState::Error
    } else {
        WorkerState::Running
    };
    status.error = error;
    // A fan no channel sets goes back to its card at the end of every tick (`apply`).
    status.fans_left = true;
    DeviceSnapshot {
        index: usize::MAX,
        info: DeviceInfo {
            id: card.id.clone(),
            name: card.name.clone(),
            vendor: vendor_name(card.vendor).into(),
            kind: DeviceKind::Gpu,
            driver: card.backend.into(),
            location: String::new(),
            serial: None,
            firmware: None,
            product: None,
        },
        by_rule: false,
        zones: Vec::new(),
        caps: Capabilities::live(0.0),
        options: Vec::new(),
        drawing: None,
        page: None,
        packaged: None,
        setup: None,
        source: DeviceSource::Virtual,
        status,
        paused,
        held: false,
        handed_back,
        fan_channels: channels(card),
        battery: None,
        sleep: candela_core::SleepLighting::none("Fans only: no lights."),
        detection: candela_core::Detection::NONE,
        facts: candela_core::Facts::default(),
        own_effects: Vec::new(),
        count: Vec::new(),
        keeps_keys: false,
        hears_keys: None,
    }
}

/// Reads every card's fans now (opening the drivers if they are closed).
fn read(state: &AppState) -> Vec<Card> {
    let cards = state.gpu.fans(crate::gpu::context(state));
    remember(state, &cards);
    cards
}

fn remember(state: &AppState, cards: &[Card]) {
    let g = &state.fans.gpu;
    {
        let mut known = lock(&g.known);
        for c in cards {
            known.insert(c.id.clone(), c.clone());
        }
    }
    *lock(&g.last) = Some((Instant::now(), cards.to_vec()));
}

/// Like [`read`], but `None` at once while somebody else is in the drivers.
fn read_unless_busy(state: &AppState) -> Option<Vec<Card>> {
    let cards = state.gpu.fans_unless_busy(crate::gpu::context(state))?;
    remember(state, &cards);
    Some(cards)
}

/// The cards' fans as read at most `max_age` ago, else read now.
fn recent(state: &AppState, max_age: Duration) -> Vec<Card> {
    let last = lock(&state.fans.gpu.last)
        .as_ref()
        .filter(|(at, _)| at.elapsed() < max_age)
        .map(|(_, cards)| cards.clone());
    last.unwrap_or_else(|| read(state))
}

/// Adds the cards to `snaps`, and the cards seen before that are gone now while
/// one of their fans has a speed mode, as devices in error.
fn add(
    state: &AppState,
    snaps: &mut Vec<DeviceSnapshot>,
    cards: &[Card],
    configs: &BTreeMap<String, BTreeMap<String, FanConfig>>,
) {
    let paused = *lock(&state.fans.gpu.gate);
    let lit = lit_handed_back(snaps);
    let handed = |c: &Card| pci_of(c).is_some_and(|a| lit.contains(&a));
    snaps.extend(cards.iter().map(|c| snapshot(c, paused, None, handed(c))));
    for (id, card) in lock(&state.fans.gpu.known).iter() {
        let managed = configs.get(id).is_some_and(|m| m.values().any(sets_speed));
        if managed && !cards.iter().any(|c| c.id == *id) {
            snaps.push(snapshot(
                card,
                paused,
                Some(GONE.into()),
                false,
            ));
        }
    }
}

/// The cards read this session, as devices, without reading them again (nor
/// opening their drivers).
pub(super) fn known(state: &AppState) -> Vec<DeviceSnapshot> {
    lock(&state.fans.gpu.known)
        .values()
        .map(|c| snapshot(c, false, None, false))
        .collect()
}

/// What handing back `devices` does to the graphics cards' fans, for the plan:
/// the fans Candela sets of a card whose lighting goes (matched by PCI address) go
/// back to the card's own control meanwhile; where a card's lighting can't be
/// matched to its fans while Candela sets GPU fans, a note says that Candela keeps
/// them. Uses the cards as last read (their drivers aren't opened for this).
pub fn with_lighting(
    state: &AppState,
    devices: &[DeviceSnapshot],
) -> (Vec<super::ChannelExit>, Vec<String>) {
    let lights: Vec<&DeviceSnapshot> = devices
        .iter()
        .filter(|d| d.info.kind == DeviceKind::Gpu)
        .collect();
    if lights.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let cards: Vec<Card> = lock(&state.fans.gpu.known).values().cloned().collect();
    let (configs, names) = {
        let cfg = lock(&state.config);
        let names: HashMap<String, String> = lights
            .iter()
            .map(|d| {
                let name = cfg
                    .device(&d.info.id)
                    .name
                    .unwrap_or_else(|| d.info.name.clone());
                (d.info.id.clone(), name)
            })
            .collect();
        (cfg.fans.clone(), names)
    };
    let set = |card: &str, ch: &str| {
        configs
            .get(card)
            .and_then(|m| m.get(ch))
            .filter(|c| sets_speed(c))
    };
    let managed = |card: &Card| {
        configs
            .get(&card.id)
            .is_some_and(|m| m.values().any(sets_speed))
    };
    let (mut fans, mut notes) = (Vec::new(), Vec::new());
    for d in lights {
        let lighting = names.get(&d.info.id).cloned().unwrap_or_default();
        let card = pci_in(&d.info.id).and_then(|a| {
            cards
                .iter()
                .find(|c| pci_of(c).as_deref() == Some(a.as_str()))
        });
        match card {
            Some(card) => {
                for ch in channels(card) {
                    let Some(c) = set(&card.id, &ch.id) else {
                        continue;
                    };
                    let name = c.label.clone().unwrap_or_else(|| ch.name.clone());
                    fans.push(super::ChannelExit {
                        text: format!(
                            "{name} on {}: goes back to the card's own control until you take {lighting} back.",
                            card.name
                        ),
                        device: card.id.clone(),
                        device_name: card.name.clone(),
                        channel: ch.id.clone(),
                        name,
                        kind: ch.kind,
                        can_hand_back: true,
                        after: "hardware",
                        duty: None,
                    });
                }
            }
            None => {
                let kept: Vec<&str> = cards
                    .iter()
                    .filter(|c| managed(c))
                    .map(|c| c.name.as_str())
                    .collect();
                if !kept.is_empty() {
                    notes.push(format!(
                        "Candela keeps setting the fans of {}: it can't tell which graphics card {lighting} is on, so the maker's app may fight Candela over them.",
                        kept.join(", ")
                    ));
                }
            }
        }
    }
    (fans, notes)
}

/// A tick's devices and, while fan control needs them, the GPUs with fans: a
/// GPU fan has a mode that sets a speed, the Fan control page is open, or a fan
/// is still at a speed Candela set.
pub(super) fn for_tick(
    state: &AppState,
    mut snaps: Vec<DeviceSnapshot>,
    configs: &BTreeMap<String, BTreeMap<String, FanConfig>>,
) -> Vec<DeviceSnapshot> {
    let managed = configs
        .iter()
        .any(|(dev, chans)| is_gpu_id(dev) && chans.values().any(sets_speed));
    let asked = lock(&state.fans.gpu.asked).is_some_and(|t| t.elapsed() < ASKED_FOR);
    if managed || !state.gpu.held_fans().is_empty() {
        let cards = read(state);
        add(state, &mut snaps, &cards, configs);
        reopen_for_gone(state, &cards, configs);
    } else if asked {
        // Only for the page: while somebody else is in the drivers (one may hang),
        // the cards as last read do, and the round goes on.
        let cards = read_unless_busy(state).unwrap_or_else(|| {
            lock(&state.fans.gpu.last)
                .as_ref()
                .map(|(_, cards)| cards.clone())
                .unwrap_or_default()
        });
        add(state, &mut snaps, &cards, configs);
    }
    snaps
}

/// Opens the drivers afresh for the next tick when a card seen this session, one of
/// whose fans has a speed mode, stays gone.
fn reopen_for_gone(
    state: &AppState,
    cards: &[Card],
    configs: &BTreeMap<String, BTreeMap<String, FanConfig>>,
) {
    let missing = lock(&state.fans.gpu.known).keys().any(|id| {
        configs.get(id).is_some_and(|m| m.values().any(sets_speed))
            && !cards.iter().any(|c| c.id == *id)
    });
    let due = {
        let mut gone = lock(&state.fans.gpu.gone);
        *gone = if missing { gone.saturating_add(1) } else { 0 };
        *gone % REOPEN_AGAIN == REOPEN_AFTER
    };
    if due {
        state.gpu.reopen();
    }
}

/// The devices and GPUs for the Fan control page; the GPUs are read with every
/// tick for a while after.
pub(super) fn for_page(state: &AppState, mut snaps: Vec<DeviceSnapshot>) -> Vec<DeviceSnapshot> {
    *lock(&state.fans.gpu.asked) = Some(Instant::now());
    let cards = recent(state, FRESH);
    let configs = lock(&state.config).fans.clone();
    add(state, &mut snaps, &cards, &configs);
    snaps
}

/// The devices and GPUs for a settings change of `device` (`None`: any).
pub(super) fn for_change(
    state: &AppState,
    mut snaps: Vec<DeviceSnapshot>,
    device: Option<&str>,
) -> Vec<DeviceSnapshot> {
    if device.is_some_and(|d| !is_gpu_id(d)) {
        return snaps;
    }
    let cards = recent(state, Duration::from_secs(5));
    let configs = lock(&state.config).fans.clone();
    add(state, &mut snaps, &cards, &configs);
    snaps
}

/// Hands a tick's requests to the devices, and the GPUs' to the GPU service, and
/// returns the answers of both.
pub(super) fn fan_tick(
    state: &AppState,
    requests: Vec<FanRequest>,
    wait: Duration,
) -> Vec<(String, Result<FanReply, String>)> {
    let (gpus, devices): (Vec<FanRequest>, Vec<FanRequest>) =
        requests.into_iter().partition(|r| is_gpu_id(&r.device));
    let mut replies = state.devices.fan_tick(devices, wait);
    if !gpus.is_empty() || !state.gpu.held_fans().is_empty() {
        replies.extend(apply(state, gpus));
    }
    replies
}

/// Sets the GPU fans as the tick asks: a duty is a fixed speed; "hand back",
/// release and every fan no channel wants at a speed now go back to the card.
/// Exit settings don't apply: a GPU fan always goes back to its card.
fn apply(state: &AppState, requests: Vec<FanRequest>) -> Vec<(String, Result<FanReply, String>)> {
    let g = &state.fans.gpu;
    *lock(&g.clock) = Some(Instant::now());
    let gate = lock(&g.gate);
    let kept_off = *gate;
    let ctx = crate::gpu::context(state);
    let cards = lock(&g.last)
        .as_ref()
        .map(|(_, c)| c.clone())
        .unwrap_or_default();
    let mut at_speed: BTreeSet<(String, u32)> = BTreeSet::new();
    let mut replies = Vec::new();
    for req in &requests {
        let Some(card) = cards.iter().find(|c| c.id == req.device) else {
            replies.push((
                req.device.clone(),
                Err(GONE.to_string()),
            ));
            continue;
        };
        // The last command of each fan this tick.
        let mut wanted: BTreeMap<u32, Option<f64>> = BTreeMap::new();
        for (channel, set) in &req.sets {
            if let Some(index) = fan_index(channel) {
                let duty = match set {
                    FanSet::Duty(d) => Some(f64::from(*d)),
                    FanSet::Hardware | FanSet::Release => None,
                };
                wanted.insert(index, duty);
            }
        }
        let mut errors = Vec::new();
        for (index, duty) in wanted {
            let Some(duty) = duty.filter(|_| !kept_off) else {
                continue;
            };
            match set_speed(state, ctx, card, index, duty) {
                Ok(()) => {
                    at_speed.insert((card.id.clone(), index));
                }
                Err(e) => errors.push((channel_id(index), e)),
            }
        }
        replies.push((
            req.device.clone(),
            Ok(FanReply {
                channels: channels(card),
                readings: card
                    .fans
                    .iter()
                    .map(|f| {
                        FanReading::new(channel_id(f.index), f.rpm, f.percent.map(|p| p as f32))
                    })
                    .collect(),
                sensors: Vec::new(),
                errors,
                // (A fan goes back to its card below, whatever this says.)
                failed: Vec::new(),
                paused: kept_off,
                left: kept_off,
            }),
        ));
    }
    for (id, index) in state.gpu.held_fans() {
        if !at_speed.contains(&(id.clone(), index)) {
            give_back(state, ctx, &id, index);
        }
    }
    drop(gate);
    sync_file(state);
    watch(state);
    replies
}

/// Sets one fan to `duty` (kept in the card's range, whole percent), unless it
/// already runs at it.
fn set_speed(
    state: &AppState,
    ctx: Context,
    card: &Card,
    index: u32,
    duty: f64,
) -> Result<(), String> {
    let g = &state.fans.gpu;
    let percent = card.clamp(duty).round();
    let key = (card.id.clone(), index);
    let held = state.gpu.held_fans().contains(&key);
    // The card says its own control runs the fan again: a driver reset, or another
    // program handed it back.
    let taken_back = card
        .fans
        .iter()
        .any(|f| f.index == index && f.auto == Some(true));
    if held && !taken_back && lock(&g.sent).get(&key) == Some(&percent) {
        return Ok(());
    }
    if held && taken_back {
        tracing::info!(
            "{}, fan {}: the card took it back (a driver reset?); setting it again",
            card.name,
            index + 1
        );
    }
    match state
        .gpu
        .set_fan(&card.id, index, FanSpeed::Percent(percent), ctx)
    {
        Ok(_) => {
            lock(&g.sent).insert(key, percent);
            Ok(())
        }
        Err(e) => {
            lock(&g.sent).remove(&key);
            Err(error_text(&e))
        }
    }
}

/// Hands one fan back to its card; a failure is tried again after [`RETRY`].
fn give_back(state: &AppState, ctx: Context, id: &str, index: u32) {
    let g = &state.fans.gpu;
    let key = (id.to_string(), index);
    if lock(&g.retry_at)
        .get(&key)
        .is_some_and(|t| Instant::now() < *t)
    {
        return;
    }
    lock(&g.sent).remove(&key);
    match state.gpu.set_fan(id, index, FanSpeed::Auto, ctx) {
        Ok(_) => {
            lock(&g.retry_at).remove(&key);
        }
        Err(e) => {
            tracing::warn!(
                "Graphics card {id}, fan {}: handing it back to the card failed: {e}",
                index + 1
            );
            lock(&g.retry_at).insert(key, Instant::now() + RETRY);
        }
    }
}

fn error_text(e: &FanError) -> String {
    match e {
        FanError::Refused(r) => r.message().to_string(),
        FanError::NotFound(m) => m.clone(),
        FanError::Driver(e) => format!("the driver refused it: {e}"),
    }
}

/// Hands every GPU fan Candela runs back to its card. With `keep_off`, Candela
/// stays off them until [`resume`]: quit, sleep, the session ending.
pub fn hand_back(state: &AppState, why: &str, keep_off: bool) {
    let g = &state.fans.gpu;
    let mut gate = lock(&g.gate);
    *gate |= keep_off;
    if !state.gpu.held_fans().is_empty() {
        tracing::info!("{why}: the graphics card fans go back to their cards");
        for (id, index, e) in state.gpu.hand_back_fans() {
            tracing::warn!(
                "Graphics card {id}, fan {}: still at a fixed speed: {e}",
                index + 1
            );
        }
    }
    lock(&g.sent).clear();
    drop(gate);
    sync_file(state);
}

/// Candela may run GPU fans again (the PC woke up).
pub fn resume(state: &AppState) {
    *lock(&state.fans.gpu.gate) = false;
}

/* ───────────────────── The file, the start after a crash ───────────────────── */

#[derive(Debug, Default, Serialize, Deserialize)]
struct Listed {
    /// Each fan: the GPU's id and the driver's fan number (from 0).
    fans: Vec<ListedFan>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ListedFan {
    gpu: String,
    fan: u32,
}

fn file_path(state: &AppState) -> PathBuf {
    state.config_path.with_file_name(FILE)
}

fn write_file(path: &Path, fans: &[(String, u32)]) -> std::io::Result<()> {
    if fans.is_empty() {
        return match candela_games::files::remove(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let listed = Listed {
        fans: fans
            .iter()
            .map(|(gpu, fan)| ListedFan {
                gpu: gpu.clone(),
                fan: *fan,
            })
            .collect(),
    };
    candela_games::files::write(path, &serde_json::to_vec_pretty(&listed).unwrap_or_default())
}

/// Makes [`FILE`] list the fans Candela runs now (and any a crash left over).
fn sync_file(state: &AppState) {
    let g = &state.fans.gpu;
    let mut fans = state.gpu.held_fans();
    fans.extend(lock(&g.leftover).iter().cloned());
    fans.sort();
    fans.dedup();
    let mut listed = lock(&g.listed);
    if *listed == fans {
        return;
    }
    match write_file(&file_path(state), &fans) {
        Ok(()) => *listed = fans,
        Err(e) => tracing::warn!("cannot update {FILE}: {e}"),
    }
}

/// At start, before fan control runs: fans [`FILE`] lists were left at a fixed
/// speed (Candela crashed or was killed while it ran them), so they go back to
/// their cards now. Opens the GPU drivers only when the file is there.
pub fn recover(state: &AppState) {
    let Some(left) = recover_listed(&state.gpu, crate::gpu::context(state), &file_path(state)) else {
        return;
    };
    *lock(&state.fans.gpu.listed) = left.clone();
    *lock(&state.fans.gpu.leftover) = left;
}

/// Hands the fans the file at `path` lists back through `gpu`; what couldn't be
/// handed back stays listed. `None` without the file.
pub(crate) fn recover_listed(gpu: &Arc<Service>, ctx: Context, path: &PathBuf) -> Option<Vec<(String, u32)>> {
    let text = std::fs::read_to_string(path).ok()?;
    let listed: Listed = serde_json::from_str(&text).unwrap_or_default();
    tracing::warn!(
        "Candela didn't get to hand {} graphics card fan(s) back when it last stopped: handing them back now",
        listed.fans.len()
    );
    let mut left = Vec::new();
    for f in listed.fans {
        match gpu.set_fan(&f.gpu, f.fan, FanSpeed::Auto, ctx) {
            Ok(_) => tracing::info!(
                "Graphics card {}, fan {}: back under the card's own control",
                f.gpu,
                f.fan + 1
            ),
            Err(FanError::NotFound(m) | FanError::Driver(WriteError::NotFound(m))) => {
                tracing::info!(
                    "Graphics card {}, fan {}: not there now ({m})",
                    f.gpu,
                    f.fan + 1
                )
            }
            Err(e) => {
                tracing::warn!(
                    "Graphics card {}, fan {}: can't hand it back ({e}); restart the PC, or start Candela with administrator rights, to give the card its fan back",
                    f.gpu,
                    f.fan + 1
                );
                left.push((f.gpu, f.fan));
            }
        }
    }
    // The file keeps what is left for the next start, or goes.
    if let Err(e) = write_file(path, &left) {
        tracing::warn!("cannot update {FILE}: {e}");
    }
    Some(left)
}

/// Makes sure a thread hands the GPU fans back should the ticks stop for
/// [`WATCHDOG`] while Candela runs one. The thread ends once no fan is run.
fn watch(state: &AppState) {
    let g = &state.fans.gpu;
    if state.gpu.held_fans().is_empty() || g.watching.swap(true, Ordering::SeqCst) {
        return;
    }
    let service = Arc::clone(&state.gpu);
    let clock = Arc::clone(&g.clock);
    let watching = Arc::clone(&g.watching);
    let listed = Arc::clone(&g.listed);
    let after = match g.watchdog_ms.load(Ordering::Relaxed) {
        0 => WATCHDOG,
        ms => Duration::from_millis(ms),
    };
    let path = file_path(state);
    let every = (after / 10).clamp(Duration::from_millis(5), Duration::from_secs(1));
    let spawned = std::thread::Builder::new()
        .name("gpu-fans-watch".into())
        .spawn(move || {
            loop {
                std::thread::sleep(every);
                if service.held_fans().is_empty() {
                    watching.store(false, Ordering::SeqCst);
                    // A fan may have been taken just now, seeing this thread run.
                    if service.held_fans().is_empty() || watching.swap(true, Ordering::SeqCst) {
                        return;
                    }
                    continue;
                }
                let quiet = lock(&clock).is_none_or(|t| t.elapsed() > after);
                if quiet {
                    tracing::warn!(
                        "fan control stopped running: the graphics card fans go back to their cards"
                    );
                    if service.hand_back_fans().is_empty() {
                        // The file goes, and with it what it is known to list: fans
                        // taken again when the ticks are back are written anew.
                        let mut listed = lock(&listed);
                        match write_file(&path, &[]) {
                            Ok(()) => listed.clear(),
                            Err(e) => tracing::warn!("cannot remove {FILE}: {e}"),
                        }
                    }
                }
            }
        });
    if let Err(e) = spawned {
        tracing::warn!("cannot start the thread that watches the graphics card fans: {e}");
        g.watching.store(false, Ordering::SeqCst);
    }
}

/* ───────────────────────────── Settings ───────────────────────────── */

/// Whether Candela may set the speed of GPU `device`'s fans now; `None` for
/// devices that aren't GPUs (or GPUs not read). Taken before the configuration
/// is locked.
pub(super) fn access(state: &AppState, device: &str) -> Option<Result<(), Refusal>> {
    if !is_gpu_id(device) {
        return None;
    }
    let ctx = crate::gpu::context(state);
    recent(state, Duration::from_secs(5))
        .iter()
        .find(|c| c.id == device)
        .map(|c| c.access(ctx))
}

/// Whether Candela can't set the speed of `device`'s fans now, being a graphics card.
pub(super) fn blocked(state: &AppState, device: &str) -> bool {
    matches!(access(state, device), Some(Err(_)))
}

/// Refuses a mode that sets a speed where [`access`] says no.
pub(super) fn check(access: &Option<Result<(), Refusal>>, cfg: &FanConfig) -> Result<(), PutError> {
    match access {
        Some(Err(r)) if sets_speed(cfg) => Err(match r {
            Refusal::NeedsAdmin(m) => PutError::NeedsAdmin(m.clone()),
            other => PutError::Invalid(other.message().to_string()),
        }),
        _ => Ok(()),
    }
}

/// Refuses a shared curve for GPU fans whose speed Candela can't set now.
pub(super) fn check_listed(
    state: &AppState,
    channels: &[(String, String)],
) -> Result<(), PutError> {
    let curve = FanConfig {
        mode: FanMode::Curve,
        ..Default::default()
    };
    let mut seen = BTreeSet::new();
    for (device, _) in channels {
        if seen.insert(device.clone()) {
            check(&access(state, device), &curve)?;
        }
    }
    Ok(())
}

/// A settings change of a GPU fan: a curve follows the GPU's temperature unless
/// the user picked a sensor, and the exit setting is always the card's own
/// control.
pub(super) fn prepare(
    device: &str,
    current: &FanConfig,
    patch: &Map<String, Value>,
) -> Result<Map<String, Value>, PutError> {
    let mut patch = patch.clone();
    if !is_gpu_id(device) {
        return Ok(patch);
    }
    let on_exit_hardware = patch
        .get("on_exit")
        .is_none_or(|v| v.is_null() || v == "hardware");
    if !on_exit_hardware || patch.get("exit_duty").is_some_and(|v| !v.is_null()) {
        return Err(PutError::Invalid(
            "on_exit: a graphics card's fans always go back to the card's own control when Candela lets go of them".into(),
        ));
    }
    let picks_sensor = patch.contains_key("sensor") || patch.contains_key("sensors");
    if !picks_sensor && current.sensor.is_none() && current.sensors.is_none() {
        patch.insert("sensor".into(), json!(GPU_SENSOR));
    }
    Ok(patch)
}

/// What the Fan control page shows of a GPU fan besides its channel: the card,
/// the fan's speed as the card reports it, and why Candela can't set it (if so).
pub(super) fn extend_view(state: &AppState, v: &mut Value, device: &str, channel: &str) {
    if !is_gpu_id(device) {
        return;
    }
    let card = lock(&state.fans.gpu.known).get(device).cloned();
    let (Some(card), Some(index)) = (card, fan_index(channel)) else {
        return;
    };
    let fan = card.fans.iter().find(|f| f.index == index);
    let access = card.access(crate::gpu::context(state));
    v["gpu"] = json!({
        "name": card.name,
        "vendor": card.vendor,
        "fan": index + 1,
        "percent": fan.and_then(|f| f.percent),
        "auto": fan.and_then(|f| f.auto),
        "min": card.min_percent,
        "max": card.max_percent,
        "blocked": access.as_ref().err().map(Refusal::message),
        "needs_admin": matches!(access, Err(Refusal::NeedsAdmin(_))),
    });
}

#[cfg(test)]
mod tests;
