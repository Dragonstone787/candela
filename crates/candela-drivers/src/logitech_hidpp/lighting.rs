//! The lighting of one HID++ 2.0 device: the variant its features call for, what
//! its zones, clusters or keys are, and the claim, frame, keepalive and release
//! sequences (sections 2, 4.5 to 4.7, 7 and 8 of `docs/protocols/logitech-hidpp.md`).

use super::Features;
use super::bus::{Bus, Fail, WINDOW_MAX, WINDOW_MIN};
use super::keys;
use super::protocol::{self, EFFECT_OFF, EFFECT_STEADY, be16, clusters, feature, zones};
use crate::hid_util::HidIo;
use candela_core::Rgb;
use std::time::{Duration, Instant};

/// Most zones or clusters, and effects per zone, read from a device.
const MAX_SPOTS: u8 = 32;
const MAX_EFFECTS: u8 = 32;
/// Zones asked for one by one when 0x8070's info function fails.
const PROBED_ZONES: u8 = 8;
/// Location codes from here on describe a device state, not a place (section 4.5).
const STATE_LOCATIONS: u16 = 0x81;
/// Retries of the 0x8071 claim (section 7), each after this wait.
const CLAIM_RETRIES: [u64; 6] = [0, 20, 40, 80, 160, 320];
/// How often the control state is read while Candela holds the lighting.
pub(super) const CHECK_EVERY: Duration = Duration::from_secs(5);
/// A second takeover within this time means another program is active.
const TAKEOVER: Duration = Duration::from_secs(30);
/// Full repaints after a reconnect, in ms (the G502 drops writes for a while).
const REPAINTS_MS: [u64; 5] = [50, 100, 200, 400, 800];
/// Quiet time after a per-key frame end before the next frame (OpenRGB). Section 8
/// may mean a wait before the frame end instead (open question 28); waiting after
/// it keeps the next frame at least as far from the last write either way.
const QUIET: Duration = Duration::from_millis(25);
/// Keys of one colour sent together with function 6 from this many on.
const SAME_MIN: usize = 5;
/// Clean frames after which the window of per-key writes grows again: it doubles,
/// as it halves (section 7 doesn't say by how much, open question 29).
const GROW_AFTER: u32 = 16;

/// How a device's lighting is driven, chosen from its features (section 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Variant {
    /// A: zone effects through 0x8070.
    Zones,
    /// B: cluster effects through 0x8071.
    Clusters,
    /// C: per-key frames through 0x8081, claimed through `claim` (0x8071, or 0x8070
    /// on a device without it, a guess of the description).
    PerKey { claim: u16 },
    /// D: the older per-key feature 0x8080, left out of this version: whether its
    /// commit is saved is undocumented (open question 6).
    OldPerKey,
    /// No lighting feature.
    Unlit,
}

/// The variant for a device with features `f`. The order settles what the
/// description leaves open (questions 21 to 23): 0x8071 with 0x8081 is C even
/// next to 0x8080; any other device with 0x8080 is D; 0x8071 is B even next to
/// 0x8070; 0x8081 alone has no claim to go through and stays unlit.
pub(super) fn choose(f: &Features) -> Variant {
    let has = |n| f.index(n).is_some();
    let (zones, clusters, per_key) = (
        has(feature::ZONES),
        has(feature::CLUSTERS),
        has(feature::PER_KEY),
    );
    if clusters && per_key {
        Variant::PerKey {
            claim: feature::CLUSTERS,
        }
    } else if has(feature::OLD_PER_KEY) {
        Variant::OldPerKey
    } else if zones && per_key {
        Variant::PerKey {
            claim: feature::ZONES,
        }
    } else if clusters {
        Variant::Clusters
    } else if zones {
        Variant::Zones
    } else {
        Variant::Unlit
    }
}

/// One zone (0x8070) or cluster (0x8071): its number, where it is, and the
/// positions of "steady colour" and "off" in its effect list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Spot {
    pub number: u8,
    pub location: u16,
    pub steady: Option<u8>,
    pub off: Option<u8>,
}

impl Spot {
    /// A place with a steady effect: one LED Candela paints. Zones that describe a
    /// device state (a headset's microphone) are left alone.
    pub(super) fn lit(&self) -> bool {
        self.steady.is_some() && self.location < STATE_LOCATIONS
    }
}

/// What a device's lighting is, read at open.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Description {
    pub variant: Variant,
    /// A and B: the zones or clusters. C: the clusters switched off at the claim.
    pub spots: Vec<Spot>,
    /// C: the key ids present, ascending; one LED each.
    pub keys: Vec<u8>,
    /// The device shows one colour only (extra capability 0x0008).
    pub monochrome: bool,
}

impl Description {
    /// LEDs Candela paints.
    pub(super) fn leds(&self) -> usize {
        match self.variant {
            Variant::PerKey { .. } => self.keys.len(),
            Variant::Zones | Variant::Clusters => self.spots.iter().filter(|s| s.lit()).count(),
            Variant::OldPerKey | Variant::Unlit => 0,
        }
    }
}

/// `Ok(None)` for a HID++ 2.0 error (the feature or function can't), the reply
/// otherwise; timeouts and receiver errors go to the caller.
pub(super) fn optional(r: Result<Vec<u8>, Fail>) -> Result<Option<Vec<u8>>, Fail> {
    match r {
        Ok(reply) => Ok(Some(reply)),
        Err(Fail::Error2(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Reads the lighting description of device `dev` for `variant` (section 7, step 7).
pub(super) fn describe<I: HidIo>(
    bus: &mut Bus<I>,
    dev: u8,
    f: &Features,
    variant: Variant,
) -> Result<Description, Fail> {
    let mut d = Description {
        variant,
        spots: Vec::new(),
        keys: Vec::new(),
        monochrome: false,
    };
    match variant {
        Variant::Zones => {
            if let Some(index) = f.index(feature::ZONES) {
                (d.spots, d.monochrome) = read_zones(bus, dev, index)?;
            }
        }
        Variant::Clusters | Variant::PerKey { .. } => {
            let off = matches!(variant, Variant::PerKey { .. });
            if let Some(index) = f.index(feature::CLUSTERS) {
                (d.spots, d.monochrome) = read_clusters(bus, dev, index, off)?;
            }
            if off && let Some(index) = f.index(feature::PER_KEY) {
                d.keys = read_keys(bus, dev, index)?;
            }
        }
        Variant::OldPerKey | Variant::Unlit => {}
    }
    Ok(d)
}

/// 0x8070: each zone's location and the index of its steady effect, and whether the
/// device is monochrome. When the info function fails (the G733 0afe answers
/// error 5), zones are asked for one by one until one fails (open question 26).
fn read_zones<I: HidIo>(bus: &mut Bus<I>, dev: u8, index: u8) -> Result<(Vec<Spot>, bool), Fail> {
    let info = optional(bus.request(&protocol::request(dev, index, zones::INFO, &[])))?;
    let (count, probing, monochrome) = match &info {
        Some(r) => (r[4].min(MAX_SPOTS), false, be16(r, 7) & 0x0008 != 0),
        None => (PROBED_ZONES, true, false),
    };
    let mut spots = Vec::new();
    for zone in 0..count {
        let Some(r) =
            optional(bus.request(&protocol::request(dev, index, zones::ZONE_INFO, &[zone])))?
        else {
            if probing {
                break;
            }
            continue;
        };
        let mut spot = Spot {
            number: zone,
            location: be16(&r, 5),
            steady: None,
            off: None,
        };
        for effect in 0..r[7].min(MAX_EFFECTS) {
            let q = protocol::request(dev, index, zones::EFFECT_INFO, &[zone, effect]);
            if let Some(e) = optional(bus.request(&q))? {
                note_effect(&mut spot, effect, be16(&e, 6));
            }
            // 0x8070 needs nothing but the steady colour: no "off" is sent through it.
            if spot.steady.is_some() {
                break;
            }
        }
        spots.push(spot);
    }
    Ok((spots, monochrome))
}

/// 0x8071: each cluster's location and the indexes of its steady and (for per-key
/// devices, `want_off`) "off" effects, and whether the device is monochrome.
fn read_clusters<I: HidIo>(
    bus: &mut Bus<I>,
    dev: u8,
    index: u8,
    want_off: bool,
) -> Result<(Vec<Spot>, bool), Fail> {
    let q = |a: u8, b: u8| protocol::request(dev, index, clusters::INFO, &[a, b, 0]);
    let Some(info) = optional(bus.request(&q(0xFF, 0xFF)))? else {
        return Ok((Vec::new(), false));
    };
    let monochrome = be16(&info, 9) & 0x0008 != 0;
    let mut spots = Vec::new();
    for cluster in 0..info[6].min(MAX_SPOTS) {
        let Some(r) = optional(bus.request(&q(cluster, 0xFF)))? else {
            continue;
        };
        let mut spot = Spot {
            number: cluster,
            location: be16(&r, 6),
            steady: None,
            off: None,
        };
        for effect in 0..r[8].min(MAX_EFFECTS) {
            if let Some(e) = optional(bus.request(&q(cluster, effect)))? {
                note_effect(&mut spot, effect, be16(&e, 6));
            }
            let done = if want_off {
                spot.off.is_some()
            } else {
                spot.steady.is_some()
            };
            if done {
                break;
            }
        }
        spots.push(spot);
    }
    Ok((spots, monochrome))
}

/// Keeps the first positions of the steady and the "off" effect.
fn note_effect(spot: &mut Spot, position: u8, id: u16) {
    match id {
        EFFECT_STEADY if spot.steady.is_none() => spot.steady = Some(position),
        EFFECT_OFF if spot.off.is_none() => spot.off = Some(position),
        _ => {}
    }
}

/// 0x8081: the key ids present, from the bitmaps of pages 0 to 2.
fn read_keys<I: HidIo>(bus: &mut Bus<I>, dev: u8, index: u8) -> Result<Vec<u8>, Fail> {
    let mut ids = Vec::new();
    for page in 0..=2u8 {
        let q = protocol::request(dev, index, protocol::keys::PRESENT, &[0, page]);
        if let Some(r) = optional(bus.request(&q))? {
            ids.extend(keys::present(page, &r[6..20]));
        }
    }
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

/// Whether Candela holds a device's lighting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Control {
    /// Not claimed: before start, after stop.
    Released,
    /// Candela holds the lighting and paints it.
    Held,
    /// The device refused the claim: its lighting is left alone, read only.
    Refused,
    /// Another program took the lighting back twice within 30 s.
    GaveUp,
    /// The device rejected the lighting for good this session, and why.
    Failed(String),
}

/// One HID++ 2.0 device's lighting at run time.
pub(super) struct Painter {
    pub(super) desc: Description,
    dev: u8,
    /// Index of the feature claimed through (0x8070 or 0x8071).
    claim_index: u8,
    /// Index of 0x8081 (variant C).
    key_index: u8,
    pub(super) control: Control,
    /// What each LED shows, as far as replies confirmed; `None`: unknown.
    shown: Vec<Option<Rgb>>,
    /// The frame in which each key was last sent (C), for the repaints.
    sent: Vec<u64>,
    frame: u64,
    /// Full frames still to send.
    full: u8,
    /// Per-key writes that may wait for their replies at once.
    window: usize,
    clean: u32,
    busy_in_row: u32,
    /// Full repaints due after a reconnect.
    repaint_at: Vec<Instant>,
    /// No per-key frame before this.
    quiet_until: Option<Instant>,
    /// When another program last took the lighting.
    lost_at: Option<Instant>,
    next_check: Option<Instant>,
    /// The control state can be read (0x8070 function 7 may be missing).
    checkable: bool,
    /// A headset behind its receiver: error 5 may mean the headset is off rather
    /// than a lost claim, so it goes to the caller, which asks 0x1F20
    /// (`logitech-headsets.md`, section 5).
    pub(super) off_aware: bool,
}

impl Painter {
    /// A painter for `desc` on device `dev`, `None` when there is nothing to paint
    /// or the features it needs are missing.
    pub(super) fn new(desc: Description, dev: u8, f: &Features) -> Option<Self> {
        let leds = desc.leds();
        if leds == 0 {
            return None;
        }
        let mut p = Self {
            desc,
            dev,
            claim_index: 0,
            key_index: 0,
            control: Control::Released,
            shown: vec![None; leds],
            sent: vec![0; leds],
            frame: 0,
            full: 0,
            window: WINDOW_MAX,
            clean: 0,
            busy_in_row: 0,
            repaint_at: Vec::new(),
            quiet_until: None,
            lost_at: None,
            next_check: None,
            checkable: true,
            off_aware: false,
        };
        p.reindex(f).then_some(p)
    }

    /// The feature the claim goes through.
    fn claim_feature(&self) -> u16 {
        match self.desc.variant {
            Variant::Zones => feature::ZONES,
            Variant::PerKey { claim } => claim,
            _ => feature::CLUSTERS,
        }
    }

    /// Takes the feature indexes from `f` (looked up again after a reconnect);
    /// `false` when one this painter needs is gone.
    pub(super) fn reindex(&mut self, f: &Features) -> bool {
        let Some(claim) = f.index(self.claim_feature()) else {
            return false;
        };
        self.claim_index = claim;
        if matches!(self.desc.variant, Variant::PerKey { .. }) {
            let Some(keys) = f.index(feature::PER_KEY) else {
                return false;
            };
            self.key_index = keys;
        }
        true
    }

    /// LEDs painted.
    pub(super) fn leds(&self) -> usize {
        self.shown.len()
    }

    /// Per-key writes that may wait for their replies at once.
    #[cfg(test)]
    pub(super) fn window(&self) -> usize {
        self.window
    }

    /// Takes the lighting (section 7, "Start"): `Ok(true)` when Candela holds it,
    /// `Ok(false)` when the device refused, and the lighting stays read only.
    pub(super) fn claim<I: HidIo>(&mut self, bus: &mut Bus<I>) -> Result<bool, Fail> {
        let held = if self.claim_feature() == feature::ZONES {
            self.claim_zones(bus)?
        } else {
            self.claim_clusters(bus)?
        };
        if !held {
            self.control = Control::Refused;
            return Ok(false);
        }
        bus.gate.claimed(self.dev, self.claim_feature());
        self.control = Control::Held;
        if let Variant::PerKey { claim } = self.desc.variant
            && claim == feature::CLUSTERS
        {
            self.clusters_dark(bus)?;
        }
        // Per-key frames go out twice: the first sometimes doesn't show.
        self.full = if matches!(self.desc.variant, Variant::PerKey { .. }) {
            2
        } else {
            1
        };
        self.shown.iter_mut().for_each(|s| *s = None);
        self.busy_in_row = 0;
        self.next_check = Some(bus.clock.now() + CHECK_EVERY);
        Ok(true)
    }

    /// 0x8070: read the control state (errors don't matter), then take control
    /// with `01 01`. Any error leaves the lighting alone: on feature versions 0 and
    /// 1 function 3 might be saved without the claim. The saved RAM effect isn't
    /// read (function 14): writing it back at stop isn't among the requests
    /// Candela sends (open question 25).
    fn claim_zones<I: HidIo>(&mut self, bus: &mut Bus<I>) -> Result<bool, Fail> {
        let read = protocol::request(self.dev, self.claim_index, zones::READ_CONTROL, &[]);
        match bus.request(&read) {
            Ok(_) => self.checkable = true,
            Err(Fail::Error2(_) | Fail::Timeout) => self.checkable = false,
            Err(e) => return Err(e),
        }
        match bus.request(&protocol::zone_control(self.dev, self.claim_index, true)) {
            Ok(_) => Ok(true),
            Err(Fail::Error2(c)) => {
                tracing::info!(
                    "device {:#04x} refused zone control ({}); its lighting is left alone",
                    self.dev,
                    protocol::error_text(c)
                );
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    /// 0x8071: read the flags, take control with `01 01 00` (option A), read them
    /// back and check bit 0x01; again after 20, 40, 80, 160 and 320 ms while the
    /// device says no.
    fn claim_clusters<I: HidIo>(&mut self, bus: &mut Bus<I>) -> Result<bool, Fail> {
        let (dev, index) = (self.dev, self.claim_index);
        match bus.request(&protocol::cluster_control(dev, index, None)) {
            Ok(_) | Err(Fail::Error2(_)) => {}
            Err(e) => return Err(e),
        }
        self.checkable = true;
        for wait in CLAIM_RETRIES {
            if wait > 0 {
                bus.clock.sleep(Duration::from_millis(wait));
            }
            match bus.request(&protocol::cluster_control(dev, index, Some(true))) {
                Ok(_) => {}
                // Not now: try again.
                Err(Fail::Error2(1 | 5 | 8)) => continue,
                Err(Fail::Error2(c)) => {
                    tracing::info!(
                        "device {dev:#04x} refused cluster control ({}); its lighting is left alone",
                        protocol::error_text(c)
                    );
                    return Ok(false);
                }
                Err(e) => return Err(e),
            }
            match bus.request(&protocol::cluster_control(dev, index, None)) {
                Ok(r) if r[5] & 0x01 != 0 => return Ok(true),
                Ok(_) | Err(Fail::Error2(_)) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(false)
    }

    /// Variant C: every cluster to "off", or to a steady black with offset 9 = 0
    /// where it has no "off", so the per-key colours show through.
    fn clusters_dark<I: HidIo>(&mut self, bus: &mut Bus<I>) -> Result<(), Fail> {
        for spot in self
            .desc
            .spots
            .iter()
            .filter(|s| s.location < STATE_LOCATIONS)
        {
            let Some(effect) = spot.off.or(spot.steady) else {
                continue;
            };
            let m = protocol::cluster_dark(self.dev, self.claim_index, spot.number, effect);
            match bus.request(&m) {
                Ok(_) => {}
                // Painting goes on: the keys may still show.
                Err(Fail::Error2(c)) => tracing::debug!(
                    "device {:#04x}: cluster {} not switched off ({})",
                    self.dev,
                    spot.number,
                    protocol::error_text(c)
                ),
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Gives the lighting back (section 7, "Stop"): 0x8070 function 8 `00 00`, or
    /// 0x8071 function 5 `01 00 00`. Never the shutdown function.
    pub(super) fn release<I: HidIo>(&mut self, bus: &mut Bus<I>) -> Result<(), Fail> {
        let was = std::mem::replace(&mut self.control, Control::Released);
        if was != Control::Held {
            if matches!(was, Control::Failed(_)) {
                self.control = was;
            }
            return Ok(());
        }
        let r = bus.request(&self.release_message());
        bus.gate.released(self.dev);
        self.repaint_at.clear();
        r.map(|_| ())
    }

    /// The request that gives the lighting back.
    fn release_message(&self) -> Vec<u8> {
        if self.claim_feature() == feature::ZONES {
            protocol::zone_control(self.dev, self.claim_index, false)
        } else {
            protocol::cluster_control(self.dev, self.claim_index, Some(false))
        }
    }

    /// Lets go of a failed or taken-over state before a new start.
    pub(super) fn reset(&mut self) {
        if self.control != Control::Held {
            self.control = Control::Released;
        }
        self.lost_at = None;
    }

    /// Shows `colours` (this device's LEDs). Errors that end the lighting for the
    /// session are handled here; the rest go to the caller.
    pub(super) fn paint<I: HidIo>(
        &mut self,
        bus: &mut Bus<I>,
        colours: &[Rgb],
        fps: f32,
    ) -> Result<(), Fail> {
        if self.control != Control::Held || colours.len() != self.leds() {
            return Ok(());
        }
        let now = bus.clock.now();
        if self.repaint_at.iter().any(|t| now >= *t) {
            self.repaint_at.retain(|t| *t > now);
            self.full = self.full.max(1);
        }
        let result = match self.desc.variant {
            Variant::Zones => self.paint_zones(bus, colours),
            Variant::Clusters => self.paint_clusters(bus, colours),
            Variant::PerKey { .. } => self.paint_keys(bus, colours, fps),
            Variant::OldPerKey | Variant::Unlit => Ok(()),
        };
        match result {
            // Error 5 on a headset: lost, or the headset is off; the caller asks.
            Err(Fail::Error2(5)) if self.off_aware => Err(Fail::Error2(5)),
            // Software control is gone.
            Err(Fail::Error2(5)) => self.lost(bus),
            // Not this frame; what didn't go out is sent with the next one.
            Err(Fail::Error2(1 | 8)) => Ok(()),
            Err(Fail::Error2(c @ (2 | 3 | 4 | 7 | 9))) => {
                self.fail(
                    bus,
                    format!("the device rejected a colour ({})", protocol::error_text(c)),
                );
                Ok(())
            }
            Err(Fail::Refused(why)) => {
                tracing::error!("{why}");
                self.fail(bus, why);
                Ok(())
            }
            other => other,
        }
    }

    /// Ends the lighting for this session: gives it back if Candela still holds it.
    fn fail<I: HidIo>(&mut self, bus: &mut Bus<I>, why: String) {
        tracing::warn!("device {:#04x}: lighting stopped: {why}", self.dev);
        if let Err(e) = self.release(bus) {
            tracing::debug!("device {:#04x}: release: {e}", self.dev);
        }
        self.control = Control::Failed(why);
    }

    /// The device says the claim is gone: claim and repaint once. A second loss
    /// within 30 s means another program is active: Candela stops fighting and
    /// releases, as sections 7 and 12 say. The claim is the device's state, not
    /// Candela's own, so that release may take the lighting from the other program
    /// as well (open question 27).
    pub(super) fn lost<I: HidIo>(&mut self, bus: &mut Bus<I>) -> Result<(), Fail> {
        let now = bus.clock.now();
        bus.gate.released(self.dev);
        self.control = Control::Released;
        if self
            .lost_at
            .is_some_and(|t| now.duration_since(t) < TAKEOVER)
        {
            tracing::warn!(
                "device {:#04x}: another program took the lighting twice within 30 s; Candela lets it go",
                self.dev
            );
            self.control = Control::GaveUp;
            self.repaint_at.clear();
            return match bus.request(&self.release_message()) {
                Ok(_) | Err(Fail::Error2(_)) => Ok(()),
                Err(e) => Err(e),
            };
        }
        self.lost_at = Some(now);
        self.claim(bus).map(|_| ())
    }

    /// The keepalive: every 5 s, reads the control state, and claims again when it
    /// is gone (section 7, "Keepalive").
    pub(super) fn check<I: HidIo>(&mut self, bus: &mut Bus<I>) -> Result<(), Fail> {
        let now = bus.clock.now();
        if self.control != Control::Held
            || !self.checkable
            || self.next_check.is_some_and(|t| now < t)
        {
            return Ok(());
        }
        self.next_check = Some(now + CHECK_EVERY);
        let held = if self.claim_feature() == feature::ZONES {
            let read = protocol::request(self.dev, self.claim_index, zones::READ_CONTROL, &[]);
            match bus.request(&read) {
                Ok(r) => r[4] == 1,
                Err(Fail::Error2(5)) if self.off_aware => return Err(Fail::Error2(5)),
                Err(Fail::Error2(_)) => {
                    self.checkable = false;
                    return Ok(());
                }
                Err(e) => return Err(e),
            }
        } else {
            match bus.request(&protocol::cluster_control(self.dev, self.claim_index, None)) {
                Ok(r) => r[5] & 0x01 != 0,
                Err(Fail::Error2(5)) if self.off_aware => return Err(Fail::Error2(5)),
                Err(Fail::Error2(_)) => false,
                Err(e) => return Err(e),
            }
        };
        if held { Ok(()) } else { self.lost(bus) }
    }

    /// The device reconnected (features looked up again in `f`): claim again if
    /// Candela held the lighting, then the next full frame twice and repaints at
    /// 50, 100, 200, 400 and 800 ms (section 7).
    pub(super) fn woke<I: HidIo>(&mut self, bus: &mut Bus<I>, f: &Features) -> Result<(), Fail> {
        if !self.reindex(f) {
            self.control = Control::Failed("its lighting features are gone".into());
            return Ok(());
        }
        if self.control != Control::Held {
            return Ok(());
        }
        self.control = Control::Released;
        if self.claim(bus)? {
            self.full = 2;
            let now = bus.clock.now();
            self.repaint_at = REPAINTS_MS
                .iter()
                .map(|&ms| now + Duration::from_millis(ms))
                .collect();
        }
        Ok(())
    }

    /// A monochrome device gets grey at the colour's brightness (open question 24).
    fn adjust(&self, c: Rgb) -> Rgb {
        if self.desc.monochrome {
            let v = c.r.max(c.g).max(c.b);
            Rgb::new(v, v, v)
        } else {
            c
        }
    }

    /// The lit zones or clusters: (number, steady effect position).
    fn lit_spots(&self) -> Vec<(u8, u8)> {
        self.desc
            .spots
            .iter()
            .filter(|s| s.lit())
            .filter_map(|s| Some((s.number, s.steady?)))
            .collect()
    }

    /// Variant A: function 3 for each zone whose colour changed.
    fn paint_zones<I: HidIo>(&mut self, bus: &mut Bus<I>, colours: &[Rgb]) -> Result<(), Fail> {
        for (i, (zone, steady)) in self.lit_spots().into_iter().enumerate() {
            let c = self.adjust(colours[i]);
            if self.full == 0 && self.shown[i] == Some(c) {
                continue;
            }
            bus.request(&protocol::zone_colour(
                self.dev,
                self.claim_index,
                zone,
                steady,
                c,
            ))?;
            self.shown[i] = Some(c);
        }
        self.full = self.full.saturating_sub(1);
        Ok(())
    }

    /// Variant B: function 1 for each cluster whose colour changed, or one write to
    /// cluster 0xFF when every cluster gets the same colour.
    fn paint_clusters<I: HidIo>(&mut self, bus: &mut Bus<I>, colours: &[Rgb]) -> Result<(), Fail> {
        let lit = self.lit_spots();
        let cs: Vec<Rgb> = colours.iter().map(|&c| self.adjust(c)).collect();
        let changed: Vec<usize> = (0..lit.len())
            .filter(|&i| self.full > 0 || self.shown[i] != Some(cs[i]))
            .collect();
        if changed.is_empty() {
            return Ok(());
        }
        // 0xFF reaches every cluster, so only when every one is a lit place.
        let everywhere = lit.len() > 1
            && lit.len() == self.desc.spots.len()
            && cs.iter().all(|c| *c == cs[0])
            && lit.iter().all(|s| s.1 == lit[0].1);
        if everywhere {
            bus.request(&protocol::cluster_colour(
                self.dev,
                self.claim_index,
                0xFF,
                lit[0].1,
                cs[0],
            ))?;
            self.shown.iter_mut().for_each(|s| *s = Some(cs[0]));
        } else {
            for i in changed {
                let (cluster, steady) = lit[i];
                bus.request(&protocol::cluster_colour(
                    self.dev,
                    self.claim_index,
                    cluster,
                    steady,
                    cs[i],
                ))?;
                self.shown[i] = Some(cs[i]);
            }
        }
        self.full = self.full.saturating_sub(1);
        Ok(())
    }

    /// Variant C: the changed keys (plus the 1 to 4 sent least recently) in grouped
    /// writes with a window of replies, then the frame end; nothing when nothing
    /// changed.
    fn paint_keys<I: HidIo>(
        &mut self,
        bus: &mut Bus<I>,
        colours: &[Rgb],
        fps: f32,
    ) -> Result<(), Fail> {
        let changes: Vec<usize> = (0..colours.len())
            .filter(|&i| self.full > 0 || self.shown[i] != Some(colours[i]))
            .collect();
        if changes.is_empty() {
            return Ok(());
        }
        let now = bus.clock.now();
        if let Some(t) = self.quiet_until
            && now < t
        {
            bus.clock.sleep(t - now);
        }
        let started = bus.clock.now();
        self.frame += 1;
        let repaint: Vec<usize> = if self.full > 0 {
            Vec::new()
        } else {
            let mut rest: Vec<usize> = (0..colours.len())
                .filter(|i| !changes.contains(i))
                .collect();
            rest.sort_by_key(|&i| (self.sent[i], i));
            rest.truncate(4);
            rest
        };
        let keyed = |list: &[usize]| -> Vec<(u8, Rgb)> {
            list.iter()
                .map(|&i| (self.desc.keys[i], colours[i]))
                .collect()
        };
        let writes = plan(&keyed(&changes), &keyed(&repaint));
        let msgs: Vec<Vec<u8>> = writes
            .iter()
            .map(|w| w.encode(self.dev, self.key_index))
            .collect();
        let (burst, failed) = match bus.burst(&msgs, self.window) {
            Ok(b) => (b, None),
            Err((e, b)) => (b, Some(e)),
        };
        for (w, done) in writes.iter().zip(&burst.done) {
            if !done {
                continue;
            }
            for (id, c) in w.keys() {
                if let Ok(i) = self.desc.keys.binary_search(&id) {
                    self.shown[i] = Some(c);
                    self.sent[i] = self.frame;
                }
            }
        }
        if let Some(e) = failed {
            return Err(e);
        }
        if burst.lost > 0 {
            self.window = (self.window / 2).max(WINDOW_MIN);
            self.clean = 0;
        } else {
            self.clean += 1;
            if self.clean >= GROW_AFTER {
                self.window = (self.window * 2).min(WINDOW_MAX);
                self.clean = 0;
            }
        }
        let deadline = started + Duration::from_secs_f32(1.0 / fps.max(1.0));
        let end = protocol::frame_end(self.dev, self.key_index);
        bus.frame_end(&end, deadline, &mut self.busy_in_row)?;
        self.quiet_until = Some(bus.clock.now() + QUIET);
        self.full = self.full.saturating_sub(1);
        Ok(())
    }
}

/// One 0x8081 colour write of a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum KeyWrite {
    /// Function 6: one colour for up to 13 keys.
    Same(Rgb, Vec<u8>),
    /// Function 2: five keys with neighbouring ids from the first.
    Run(u8, [Rgb; 5]),
    /// Function 1: up to four keys with their own colours.
    Each(Vec<(u8, Rgb)>),
}

impl KeyWrite {
    pub(super) fn encode(&self, dev: u8, index: u8) -> Vec<u8> {
        match self {
            KeyWrite::Same(c, ids) => protocol::same_colour(dev, index, *c, ids),
            KeyWrite::Run(first, cs) => protocol::key_run(dev, index, *first, cs),
            KeyWrite::Each(keys) => protocol::four_keys(dev, index, keys),
        }
    }

    /// The keys it sets, with their colours.
    pub(super) fn keys(&self) -> Vec<(u8, Rgb)> {
        match self {
            KeyWrite::Same(c, ids) => ids.iter().map(|&id| (id, *c)).collect(),
            KeyWrite::Run(first, cs) => (0..5u8).map(|k| (first + k, cs[usize::from(k)])).collect(),
            KeyWrite::Each(keys) => keys.clone(),
        }
    }
}

/// Groups the changed keys of a frame (ascending ids) into writes (section 7):
/// five or more keys of one colour into function 6, 13 at a time; then runs of
/// five neighbouring ids into function 2; the rest into function 1, four at a
/// time. The keys in `repaint`, sent least recently, fill the last function 1
/// write, or get one of their own, so a write the device dropped heals itself.
pub(super) fn plan(changes: &[(u8, Rgb)], repaint: &[(u8, Rgb)]) -> Vec<KeyWrite> {
    let mut out = Vec::new();
    let mut groups: Vec<(Rgb, Vec<u8>)> = Vec::new();
    for &(id, c) in changes {
        match groups.iter_mut().find(|(gc, _)| *gc == c) {
            Some((_, ids)) => ids.push(id),
            None => groups.push((c, vec![id])),
        }
    }
    let mut rest: Vec<(u8, Rgb)> = Vec::new();
    for (c, ids) in groups {
        for chunk in ids.chunks(13) {
            if chunk.len() >= SAME_MIN {
                out.push(KeyWrite::Same(c, chunk.to_vec()));
            } else {
                rest.extend(chunk.iter().map(|&id| (id, c)));
            }
        }
    }
    rest.sort_by_key(|k| k.0);
    let mut each: Vec<(u8, Rgb)> = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let run = rest.get(i..i + 5).filter(|r| {
            r.windows(2)
                .all(|w| u16::from(w[1].0) == u16::from(w[0].0) + 1)
        });
        match run {
            Some(r) => {
                out.push(KeyWrite::Run(
                    r[0].0,
                    [r[0].1, r[1].1, r[2].1, r[3].1, r[4].1],
                ));
                i += 5;
            }
            None => {
                each.push(rest[i]);
                i += 1;
            }
        }
    }
    let mut chunks: Vec<Vec<(u8, Rgb)>> = each.chunks(4).map(<[_]>::to_vec).collect();
    if !repaint.is_empty() {
        match chunks.last_mut() {
            Some(last) if last.len() < 4 => {
                let room = 4 - last.len();
                last.extend(repaint.iter().take(room));
            }
            _ => chunks.push(repaint.iter().take(4).copied().collect()),
        }
    }
    out.extend(chunks.into_iter().map(KeyWrite::Each));
    out
}
