//! Keychron keyboards on stock QMK firmware (Keychron per-key RGB protocol), and those of
//! Lemokey, its gaming brand, on the same firmware.
//!
//! # Protocol
//!
//! Learned from Keychron's QMK fork (2025q3; GPL, read only, no code copied). Commands
//! travel on QMK's raw HID interface (usage page 0xFF60, usage 0x61) as 32-byte
//! reports without report id. The keyboard echoes every request with the answer
//! filled in; for `A8` commands byte 2 of the reply is a status (0 = done).
//!
//! | Request | Reply | Meaning |
//! |---|---|---|
//! | `A0` | `A0 ver 00 set` | Keychron protocol version |
//! | `A1` | `A1 "v1.0.0 date"` | firmware version |
//! | `A2` | `A2 00 f0 f1` | features: `f0` bit 7 Keychron RGB, bits 1–2 Bluetooth / 2.4 GHz |
//! | `A8 01` | `A8 01 st lo hi` | per-key RGB protocol version (1) |
//! | `A8 05` | `A8 05 st n` | LED count |
//! | `A8 06 row m0 m1 m2` | `A8 06 st led…` | LED index of each matrix column (`FF` = none) |
//! | `A8 07`, `A8 08 t` | | get / set the per-key mode (0 = solid) |
//! | `A8 09 start n` | `A8 09 st (H S V)×n` | read per-key colours, `n` ≤ 9 |
//! | `A8 0A start n (H S V)×n` | `A8 0A st` | set per-key colours in RAM, `n` ≤ 9 |
//! | `A8 02` | | save to EEPROM: **never sent** |
//! | VIA `08 03 id`, `07 03 id v…` | | get / set RGB matrix brightness (1), effect (2), RAM only |
//! | VIA `09 03` | | save to EEPROM: **never sent** |
//! | VIA `02 03 row` | | switch matrix state, used here to count matrix rows (not on boards with a key table) |
//!
//! The keyboard also sends unsolicited reports (`A3 default-layer layer` on every layer
//! change, `A7 …`), which are skipped while waiting for a reply.
//!
//! Quirks handled here:
//! - `A8 06` accepts `row == MATRIX_ROWS` (off by one) and then reads past the
//!   firmware's LED table. The row count is taken from VIA's switch-matrix query
//!   (rows past the end leave the request bytes untouched), and without it rows are
//!   read only until every LED is placed, dropping a row that looks like garbage.
//! - `A8 09` / `A8 0A` don't check `start + n` against the LED count; this driver
//!   never asks for LEDs past the count.
//! - The per-key effect number depends on which QMK animations the board enables (23
//!   on the Q1 HE). It can't be queried, but setting an out-of-range effect makes QMK
//!   clamp it to the last one, which on stock firmware is Keychron's "Mixed RGB",
//!   declared right after "Per Key RGB". `start` uses that unless the user sets the
//!   number in the `per_key_effect` option.
//! - The solid per-key effect replaces each key's V with the global brightness: keys
//!   can't be dimmed one by one, and black shows as white at that brightness. Each
//!   frame sets the global brightness to the brightest key's value.
//! - Raw HID over 2.4 GHz and Bluetooth is compiled out of the public firmware (the
//!   wireless raw HID handler needs `WILRESS_RAW_ENABLE`, which no board defines), so
//!   this works over the USB cable only.
//!
//! # Another program
//!
//! Keychron Launcher, the VIA app and the Vial app talk on the same interface, and every
//! handle gets every reply. Everything goes through the shared watch
//! ([`crate::qmk_guard`]): a reply to none of Candela's requests (VIA's commands, Vial's,
//! Keychron's own) is another program's, and Candela then sends nothing for 10 s, also not
//! to tidy up. The reports the keyboard sends by itself (`A3`, `A7`) never count. A start
//! cut short is owed to the first frame after the pause; a frame cut short is owed whole,
//! with the per-key mode and the effect, which another program may have changed. A stop
//! waits for the rest of the pause, at most 3 s; after that the keyboard keeps Candela's
//! lighting, and what was read at the start stays on disk with what Candela left showing,
//! put back at the next opening when the keyboard is quiet and still shows exactly that
//! ([`Keychron::settle`]). An opening while another program talks, or during a pause a
//! handle before began, is given up and tried later; otherwise it listens first. While the
//! lighting stands still the service's tick only listens ([`Device::keepalive`]), so late
//! echoes are read at once. The Keybinds page's keys wait the same way
//! ([`qmk_guard::Guarded`]).
//!
//! # Layout
//!
//! The protocol gives only each LED's place in the wiring matrix, not where its key
//! is. For boards with a key table (the Q6 HE 8K, see
//! [`candela_core::products::keychron`]) every LED goes to the real centre of the key
//! in its matrix cell, with the key's name; other boards get the matrix as a grid.

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo, classify};
use crate::own_lighting::OwnLighting;
use crate::qmk_guard::{self, Guarded, Pauses, Verdict, Watched};
use crate::via_keymap::KeyStore;
use candela_core::keymap::KeepsKeys;
use candela_core::products::keychron::{self as q6, Q6He8k};
use candela_core::products::{Drawing, Model as BuiltModel, ProductModel};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult, Rgb,
    ZoneInfo, ZoneLayout,
};
use candela_core::sleep::{self, SleepLighting, SleepShow};
use hidapi::HidApi;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "keychron_qmk";

/// Devices handled by this driver: QMK's raw HID interface on any Keychron or Lemokey
/// product. The firmware is identified by its replies, not by product id.
pub const SUPPORTED: &[SupportedDevice] =
    &[qmk("Keychron", "Keychron keyboard (QMK)", 0x3434), qmk("Lemokey", "Lemokey keyboard (QMK)", 0x362D)];

const fn qmk(vendor: &'static str, name: &'static str, vid: u16) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor,
        name,
        vid,
        pid: None,
        interface: None,
        usage_page: Some(0xFF60),
        usage: Some(0x61),
        collection: None,
        experimental: true,
    }
}

const REPORT_LEN: usize = 32;
const QUERY_TIMEOUT: Duration = Duration::from_millis(100);
/// How long a frame waits for the acknowledgements of its packets.
const ACK_TIMEOUT: Duration = Duration::from_millis(50);
/// Between the packets of one frame, so the keyboard isn't handed a whole frame at
/// once: this gap, or less so that they take [`SPREAD_OVER`] at most (of the 25 ms a
/// frame has).
const PACKET_GAP: Duration = Duration::from_micros(1250);
const SPREAD_OVER: Duration = Duration::from_millis(15);
/// Reads per wait before giving up on a chatty interface.
const MAX_READS: usize = 64;
/// The service's tick while the lighting stands still ([`Device::keepalive`]): it only
/// listens, nothing goes out.
const TICK: Duration = Duration::from_millis(2000);

const KC_PROTOCOL: u8 = 0xA0;
const KC_FIRMWARE: u8 = 0xA1;
const KC_FEATURES: u8 = 0xA2;
const KC_RGB: u8 = 0xA8;
const RGB_VERSION: u8 = 0x01;
const RGB_LED_COUNT: u8 = 0x05;
const RGB_LED_INDEX: u8 = 0x06;
const RGB_GET_TYPE: u8 = 0x07;
const RGB_SET_TYPE: u8 = 0x08;
const RGB_GET_COLORS: u8 = 0x09;
const RGB_SET_COLORS: u8 = 0x0A;
const FEATURE_BLUETOOTH: u8 = 1 << 1;
const FEATURE_2_4_GHZ: u8 = 1 << 2;
const FEATURE_KEYCHRON_RGB: u8 = 1 << 7;
const PER_KEY_SOLID: u8 = 0;
const COLORS_PER_PACKET: usize = 9;
/// Columns a row reply can carry (bytes 3..32). The request's column mask has only
/// 24 bits, so columns 24 and up never report an LED.
const MAX_COLUMNS: usize = REPORT_LEN - 3;

const VIA_GET_KEYBOARD_VALUE: u8 = 0x02;
const VIA_SWITCH_MATRIX_STATE: u8 = 0x03;
const VIA_SET: u8 = 0x07;
const VIA_GET: u8 = 0x08;
const VIA_RGB_MATRIX: u8 = 0x03;
const VIA_BRIGHTNESS: u8 = 0x01;
const VIA_EFFECT: u8 = 0x02;
/// First byte of a reply to a command the firmware doesn't handle.
const UNHANDLED: u8 = 0xFF;
const MAX_MATRIX_ROWS: u8 = 16;

/// "Per Key RGB" on the Q1 HE, used when detection fails.
const DEFAULT_PER_KEY_EFFECT: u8 = 23;
const OPTION_EFFECT: &str = "per_key_effect";

/// Why an opening with a record owed fails when the firmware version doesn't answer
/// ([`Keychron::with_records`]).
const NO_FIRMWARE: &str = "no answer to the firmware version read (A1), which the lighting \
    Candela keeps for this keyboard is tied to; the record stays, and Candela tries again later";
const NO_REPLY: &str = "no reply to Keychron raw HID requests (A0) within 100 ms. Keychron's \
    public firmware answers them only over a USB cable (raw HID over 2.4 GHz and Bluetooth \
    is compiled out): connect the cable and set the keyboard's switch to cable mode";

/// Facts about the opened interface, gathered by [`open`].
struct Meta {
    id: String,
    name: String,
    vendor: &'static str,
    /// USB vendor and product id: the second picks a key table, both the keys' places.
    vid: u16,
    pid: u16,
    location: String,
    serial: Option<String>,
    /// Where the end of each pause is kept for the handles opened after
    /// ([`qmk_guard::Pauses`]).
    pauses: Pauses,
}

/// The keyboard's own lighting, put back by `stop`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Saved {
    effect: u8,
    brightness: u8,
    per_key_type: u8,
    /// Per-key HSV colours; `None` if they could not be read.
    colors: Option<Vec<[u8; 3]>>,
}

/// What the keyboard shows as far as Candela knows: what it read, and each value it set
/// since, from the request that went out. `None` where that isn't known.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Shows {
    effect: Option<u8>,
    brightness: Option<u8>,
    per_key_type: Option<u8>,
    /// Per LED; empty while none is known.
    colors: Vec<Option<[u8; 3]>>,
}

impl Shows {
    /// What `read`, just read, says the keyboard shows.
    fn read(read: &Saved) -> Self {
        Self {
            effect: Some(read.effect),
            brightness: Some(read.brightness),
            per_key_type: Some(read.per_key_type),
            colors: read.colors.iter().flatten().map(|&c| Some(c)).collect(),
        }
    }

    /// A request that went out.
    fn sent(&mut self, payload: &[u8]) {
        match *payload {
            [KC_RGB, RGB_SET_COLORS, start, n, ref hsv @ ..] => {
                let start = usize::from(start);
                for (i, c) in hsv.chunks_exact(3).take(usize::from(n)).enumerate() {
                    if self.colors.len() <= start + i {
                        self.colors.resize(start + i + 1, None);
                    }
                    self.colors[start + i] = Some([c[0], c[1], c[2]]);
                }
            }
            [KC_RGB, RGB_SET_TYPE, t, ..] => self.per_key_type = Some(t),
            [VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, v, ..] => self.brightness = Some(v),
            // QMK puts an effect past the last on the last, whose number isn't known here.
            [VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, e, ..] => self.effect = (e != 0xFF).then_some(e),
            _ => {}
        }
    }
}

/// Kept on disk from `start` until `stop` put the lighting back
/// ([`crate::own_lighting`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    own: Saved,
    /// What Candela left showing, as far as it is known: while it runs only the effect it
    /// selects (`None` while it doesn't know its number yet), as the colours and the
    /// brightness change with every frame; everything it set from a stop that left the
    /// put-back owed.
    #[serde(default)]
    shows: Shows,
    /// While Candela changes the effect: the one the keyboard had. Cut short, only the
    /// effect Candela was setting counts as its doing ([`judge`]).
    #[serde(default)]
    was: Option<u8>,
    /// The keyboard it was read from: its LED count and firmware version (`A1`).
    #[serde(default)]
    led_count: usize,
    #[serde(default)]
    firmware: Option<String>,
}

/// What the keyboard shows now (`now`, just read) next to a record of a session before
/// ([`Verdict`]). Colours that couldn't be read leave it untold. The brightness is
/// compared as the board keeps it ([`qmk_guard::about`]).
fn judge(k: &Kept, now: &Saved) -> Verdict {
    let Some(colors) = &now.colors else {
        return Verdict::Unknown;
    };
    let own = &k.own;
    if (now.effect, now.brightness, now.per_key_type) == (own.effect, own.brightness, own.per_key_type)
        && own.colors.as_ref().is_none_or(|c| c == colors)
    {
        return Verdict::Own;
    }
    let s = &k.shows;
    match s.effect {
        Some(effect) if effect == now.effect => {}
        // A change cut short that didn't take: whose lighting that is can't be told.
        _ if k.was == Some(now.effect) => return Verdict::Unknown,
        Some(_) => return Verdict::Changed,
        None => return Verdict::Unknown,
    }
    let same = s.per_key_type.is_none_or(|t| t == now.per_key_type)
        && s.brightness.is_none_or(|b| qmk_guard::about(now.brightness, b))
        && s.colors.iter().zip(colors).all(|(left, c)| left.is_none_or(|l| l == *c));
    if same { Verdict::Candelas } else { Verdict::Changed }
}

/// QMK raw HID: 32-byte reports, sent with hidapi's leading report id 0, through the watch
/// for another program on the interface ([`qmk_guard`]).
struct RawHid<I> {
    io: Watched<I>,
    /// What the keyboard shows, from what went out.
    shows: Shows,
}

impl<I: HidIo> RawHid<I> {
    /// Sends `payload`, padded to 32 bytes with `fill`.
    fn send(&mut self, payload: &[u8], fill: u8) -> DeviceResult<()> {
        let mut buf = [fill; REPORT_LEN + 1];
        buf[0] = 0x00;
        let n = payload.len().min(REPORT_LEN);
        buf[1..1 + n].copy_from_slice(&payload[..n]);
        self.io.write(&buf).map_err(classify)?;
        self.shows.sent(&payload[..n]);
        Ok(())
    }

    /// The next report before `deadline`, or `None` once it passes. Past it, what is
    /// queued already is still taken, without waiting: a late echo left in the buffer
    /// would be read only with the next request.
    fn next(&mut self, deadline: Instant) -> DeviceResult<Option<[u8; REPORT_LEN]>> {
        let mut buf = [0u8; REPORT_LEN];
        let left = deadline.saturating_duration_since(Instant::now());
        if !left.is_zero() {
            let ms = left.as_millis().clamp(1, i32::MAX as u128) as i32;
            match self.io.read_timeout(&mut buf, ms) {
                Ok(_) => return Ok(Some(buf)),
                Err(DeviceError::Timeout) => {}
                Err(e) => return Err(classify(e)),
            }
        }
        match self.io.read_timeout(&mut buf, 0) {
            Ok(_) => Ok(Some(buf)),
            Err(DeviceError::Timeout) => Ok(None),
            Err(e) => Err(classify(e)),
        }
    }

    /// Waits for the reply starting with `prefix`, skipping unrelated reports.
    fn wait(&mut self, prefix: &[u8], timeout: Duration) -> DeviceResult<[u8; REPORT_LEN]> {
        let deadline = Instant::now() + timeout;
        for _ in 0..MAX_READS {
            let Some(r) = self.next(deadline)? else { break };
            if r.starts_with(prefix) {
                return Ok(r);
            }
            if is_unhandled(&r, prefix) {
                return Err(DeviceError::Unsupported(format!(
                    "the firmware does not handle command {prefix:02X?}"
                )));
            }
        }
        Err(DeviceError::Timeout)
    }

    /// Sends a request and returns the reply matching its first `match_len` bytes.
    fn query(
        &mut self,
        payload: &[u8],
        match_len: usize,
        fill: u8,
    ) -> DeviceResult<[u8; REPORT_LEN]> {
        self.send(payload, fill)?;
        self.wait(&payload[..match_len], QUERY_TIMEOUT)
    }
}

/// Whether `reply` is the firmware's "unhandled" answer to a request starting with
/// `prefix`: the first byte replaced by `FF`, the rest echoed. (Nothing else on the
/// raw HID interface starts with `FF`.)
fn is_unhandled(reply: &[u8], prefix: &[u8]) -> bool {
    reply.first() == Some(&UNHANDLED) && reply[1..].starts_with(prefix.get(1..).unwrap_or(&[]))
}

/// A Keychron or Lemokey keyboard with per-key RGB, controlled through Keychron's raw HID
/// protocol.
struct Keychron<I: HidIo> {
    hid: RawHid<I>,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// Zones and drawing from the key table, for boards that have one.
    built: Option<BuiltModel>,
    /// What its keys do, for boards whose keys' places are known.
    keys: Option<KeyStore>,
    led_count: usize,
    wireless: bool,
    /// Per-key effect number from the option; 0 = detect.
    effect_option: u8,
    /// The detected per-key effect number, kept across restarts.
    detected_effect: Option<u8>,
    /// The option changed while running: select the effect again before the next frame.
    effect_dirty: bool,
    /// Set while running: what `stop` puts back.
    saved: Option<Saved>,
    /// Where it is kept for the next start ([`Kept`]).
    kept: OwnLighting,
    /// The firmware version read (`A1`) answered, with a version or with none (FF, or an
    /// empty one): that is the keyboard's, which a record kept from before must match.
    firmware_read: bool,
    /// HSV last sent per LED; `None` forces a resend.
    sent: Vec<Option<[u8; 3]>>,
    sent_brightness: Option<u8>,
    /// Another program cut the start short: the first frame after the pause takes the
    /// keyboard.
    start_owed: bool,
    /// A pause held a frame back: the next one goes out whole, with the per-key mode and
    /// the effect.
    afresh: bool,
    /// A stop couldn't put the lighting back while another program used the keyboard.
    left_showing: bool,
}

impl<I: HidIo> Keychron<I> {
    /// Checks the firmware and reads the LED count and matrix layout. While another
    /// program talks to the keyboard the opening is given up, with nothing more sent
    /// ([`qmk_guard::OPENS_LATER`]); the service opens it again later.
    fn new(io: I, meta: Meta) -> DeviceResult<Self> {
        let pid = meta.pid;
        let io = Watched::new(io).also_counting(qmk_guard::KEYCHRONS_OWN).at(&meta.location, meta.pauses);
        let mut kb = Keychron {
            hid: RawHid {
                io,
                shows: Shows::default(),
            },
            info: DeviceInfo {
                id: meta.id,
                name: meta.name,
                vendor: meta.vendor.into(),
                kind: DeviceKind::Keyboard,
                driver: DRIVER.into(),
                location: meta.location,
                serial: meta.serial,
                firmware: None,
                product: None,
            },
            zones: Vec::new(),
            built: None,
            keys: KeyStore::of(meta.vid, meta.pid),
            led_count: 0,
            wireless: false,
            effect_option: 0,
            detected_effect: None,
            effect_dirty: false,
            saved: None,
            kept: OwnLighting::default(),
            firmware_read: false,
            sent: Vec::new(),
            sent_brightness: None,
            start_owed: false,
            afresh: false,
            left_showing: false,
        };
        // During a pause on this keyboard nothing goes out. Otherwise what is queued before
        // the first request is dropped (late replies to the handle before a reconnect,
        // maybe), and the opening listens first.
        let dropped = kb.hid.io.ready(MAX_READS)?;
        if dropped > 0 {
            tracing::debug!("{}: dropped {dropped} queued reports", kb.info.name);
        }
        let found = kb.find(pid);
        // What was read while another program talked may be its replies: tried later.
        if kb.hid.io.take_held() || kb.hid.io.quiet() {
            return Err(kb.hid.io.give_up());
        }
        found.map(|()| kb)
    }

    /// The opening's end, with the records kept from before (`kept`): a record owed is tied
    /// to the firmware version, so one that didn't answer is read again, up to two more
    /// times; still without an answer the opening fails, the record left as it is and
    /// nothing written. Then what a session before left owed is put back
    /// ([`Keychron::settle`]).
    fn with_records(mut self, kept: OwnLighting) -> DeviceResult<Self> {
        self.kept = kept;
        let owed = self.kept.kept::<serde_json::Value>(&self.info.id).is_some();
        if owed && !self.firmware_read {
            for _ in 0..2 {
                if self.read_firmware() {
                    break;
                }
            }
            if self.hid.io.take_held() || self.hid.io.quiet() {
                return Err(self.hid.io.give_up());
            }
            if !self.firmware_read {
                return Err(DeviceError::Protocol(NO_FIRMWARE.into()));
            }
        }
        self.hid.io.opened();
        self.settle();
        Ok(self)
    }

    /// The firmware version (`A1`); whether the keyboard answered, with one or with none.
    fn read_firmware(&mut self) -> bool {
        self.firmware_read = match self.hid.query(&[KC_FIRMWARE], 1, 0) {
            Ok(r) => {
                self.info.firmware = Some(ascii(&r[1..])).filter(|s| !s.is_empty());
                true
            }
            // Not handled (FF): it has no version to give.
            Err(DeviceError::Unsupported(_)) => {
                self.info.firmware = None;
                true
            }
            Err(_) => false,
        };
        self.firmware_read
    }

    /// The firmware's protocol, features and version, the LED count and each LED's place
    /// in the matrix.
    fn find(&mut self, pid: u16) -> DeviceResult<()> {
        let kb = self;
        match kb.hid.query(&[KC_PROTOCOL], 1, 0) {
            Ok(_) => {}
            Err(DeviceError::Timeout) => return Err(DeviceError::Protocol(NO_REPLY.into())),
            Err(DeviceError::Unsupported(_)) => {
                return Err(DeviceError::Unsupported(
                    "the firmware does not speak Keychron's raw HID protocol (QMK/VIA without \
                     Keychron's extensions)"
                        .into(),
                ));
            }
            Err(e) => return Err(e),
        }
        let features = kb.hid.query(&[KC_FEATURES], 1, 0)?[2];
        kb.wireless = features & (FEATURE_BLUETOOTH | FEATURE_2_4_GHZ) != 0;
        kb.read_firmware();
        // Some firmware doesn't set the feature bit although the RGB commands answer
        // (the Q6 HE 8K's; OpenRGB accepts those boards the same way): the RGB
        // protocol version decides.
        let rgb_version = match kb.rgb(RGB_VERSION, &[]) {
            Ok(r) => u16::from_le_bytes([r[3], r[4]]),
            Err(e) => {
                tracing::debug!("{}: no RGB protocol version: {e}", kb.info.name);
                0
            }
        };
        if features & FEATURE_KEYCHRON_RGB == 0 && rgb_version == 0 {
            return Err(DeviceError::Unsupported(
                "the firmware has no Keychron per-key RGB protocol; update it with Keychron \
                 Launcher"
                    .into(),
            ));
        }
        if rgb_version > 1 {
            tracing::warn!("{}: per-key RGB protocol version {rgb_version} (expected 1)", kb.info.name);
        }
        let count = usize::from(kb.rgb(RGB_LED_COUNT, &[])?[3]);
        if count == 0 {
            return Err(DeviceError::Protocol(
                "the keyboard reports no RGB LEDs".into(),
            ));
        }
        let table = q6::Layout::for_pid(pid);
        // A board with a key table needn't be asked: the question also tells which keys
        // are held, and the Q6 HE 8K answers it twice.
        let rows = table.map_or_else(|| kb.matrix_rows(), |_| Some(q6::ROWS));
        let layout = kb.led_layout(count, rows)?;
        kb.led_count = count;
        kb.built = table.and_then(|l| key_table_model(l, count, &layout));
        if let Some(built) = &kb.built {
            kb.info.product = Some(built.drawing.product.id.clone());
        }
        kb.zones = vec![ZoneInfo::new("Keys", count, layout)];
        kb.sent = vec![None; count];
        Ok(())
    }

    /// Runs an `A8` command and checks its status byte.
    fn rgb(&mut self, sub: u8, args: &[u8]) -> DeviceResult<[u8; REPORT_LEN]> {
        self.rgb_filled(sub, args, 0)
    }

    fn rgb_filled(&mut self, sub: u8, args: &[u8], fill: u8) -> DeviceResult<[u8; REPORT_LEN]> {
        let mut payload = vec![KC_RGB, sub];
        payload.extend_from_slice(args);
        let r = self.hid.query(&payload, 2, fill)?;
        if r[2] != 0 {
            return Err(DeviceError::Protocol(format!(
                "the keyboard rejected A8 {sub:02X}"
            )));
        }
        Ok(r)
    }

    fn via_get(&mut self, value: u8) -> DeviceResult<u8> {
        Ok(self.hid.query(&[VIA_GET, VIA_RGB_MATRIX, value], 3, 0)?[3])
    }

    fn via_set(&mut self, value: u8, data: u8) -> DeviceResult<()> {
        self.hid
            .query(&[VIA_SET, VIA_RGB_MATRIX, value, data], 3, 0)
            .map(|_| ())
    }

    /// The number of matrix rows, from VIA's switch-matrix query: rows at or past the
    /// end leave the request bytes untouched, so a `FF` filler that survives in byte 3
    /// means there is no such row.
    fn matrix_rows(&mut self) -> Option<u8> {
        for row in 0..=MAX_MATRIX_ROWS {
            let r = self
                .hid
                .query(
                    &[VIA_GET_KEYBOARD_VALUE, VIA_SWITCH_MATRIX_STATE, row],
                    3,
                    0xFF,
                )
                .ok()?;
            if r[3] == 0xFF {
                return (row > 0).then_some(row);
            }
        }
        None
    }

    /// Reads the LED index of every matrix position and builds the key grid.
    fn led_layout(&mut self, count: usize, rows: Option<u8>) -> DeviceResult<ZoneLayout> {
        let mut seen = vec![false; count];
        let mut placed = 0;
        let mut grid: Vec<Vec<Option<u16>>> = Vec::new();
        for row in 0..rows.unwrap_or(MAX_MATRIX_ROWS) {
            if placed == count {
                break;
            }
            // Ask for all 24 selectable columns; the 0xFF filler marks columns the
            // firmware does not write as "no LED".
            let r = match self.rgb_filled(RGB_LED_INDEX, &[row, 0xFF, 0xFF, 0xFF], 0xFF) {
                Ok(r) => r,
                Err(DeviceError::Protocol(_)) => break, // row out of range
                Err(e) => return Err(e),
            };
            let mut cells = vec![None; MAX_COLUMNS];
            let mut fresh = Vec::new();
            let mut plausible = true;
            for (col, &v) in r[3..].iter().enumerate() {
                let led = usize::from(v);
                if v == 0xFF {
                    continue;
                }
                if led >= count || seen[led] || fresh.contains(&led) {
                    plausible = false;
                    continue;
                }
                fresh.push(led);
                cells[col] = Some(led as u16);
            }
            if !plausible && rows.is_none() {
                // Most likely the firmware's off-by-one row: past the end of its table.
                break;
            }
            for led in fresh {
                seen[led] = true;
                placed += 1;
            }
            grid.push(cells);
        }
        let height = grid
            .iter()
            .rposition(|r| r.iter().any(Option::is_some))
            .map_or(0, |i| i + 1);
        let width = grid
            .iter()
            .filter_map(|r| r.iter().rposition(Option::is_some))
            .max()
            .map_or(0, |i| i + 1);
        if width == 0 {
            return Ok(ZoneLayout::Linear);
        }
        if placed < count {
            tracing::debug!(
                "{}: {} of {count} LEDs are not under a key; they go along the edge",
                self.info.name,
                count - placed
            );
        }
        let map = grid[..height]
            .iter()
            .flat_map(|r| r[..width].iter().copied())
            .collect();
        Ok(ZoneLayout::Matrix {
            width: width as u16,
            height: height as u16,
            map,
        })
    }

    /// Reads all per-key colours.
    fn read_colors(&mut self) -> DeviceResult<Vec<[u8; 3]>> {
        let mut out = Vec::with_capacity(self.led_count);
        for start in (0..self.led_count).step_by(COLORS_PER_PACKET) {
            let n = COLORS_PER_PACKET.min(self.led_count - start);
            let r = self.rgb(RGB_GET_COLORS, &[start as u8, n as u8])?;
            out.extend((0..n).map(|i| [r[3 + 3 * i], r[4 + 3 * i], r[5 + 3 * i]]));
        }
        Ok(out)
    }

    /// The per-key effect number: the option, or detected from QMK's clamping of an
    /// out-of-range effect to the last one ("Mixed RGB", right after "Per Key RGB").
    fn per_key_effect(&mut self) -> DeviceResult<u8> {
        if self.effect_option != 0 {
            return Ok(self.effect_option);
        }
        if let Some(id) = self.detected_effect {
            return Ok(id);
        }
        self.via_set(VIA_EFFECT, 0xFF)?;
        let last = self.via_get(VIA_EFFECT)?;
        let id = if last >= 3 {
            last - 1
        } else {
            tracing::warn!(
                "{}: could not detect the per-key effect (last effect {last}); using {}",
                self.info.name,
                DEFAULT_PER_KEY_EFFECT
            );
            DEFAULT_PER_KEY_EFFECT
        };
        self.detected_effect = Some(id);
        Ok(id)
    }

    /// Selects the per-key effect, noting its number with the own lighting kept.
    fn select_effect(&mut self) -> DeviceResult<()> {
        let id = self.per_key_effect()?;
        self.keep_own(Some(id));
        self.via_set(VIA_EFFECT, id)
    }

    /// Keeps the lighting read at the start, with `effect`, the one Candela selects.
    fn keep_own(&self, effect: Option<u8>) {
        let Some(own) = self.saved.clone() else { return };
        let shows = Shows { effect, ..Shows::default() };
        let was = self.hid.shows.effect.filter(|&e| Some(e) != effect);
        self.kept.keep(&self.info.id, &self.record(own, shows, was));
    }

    fn record(&self, own: Saved, shows: Shows, was: Option<u8>) -> Kept {
        Kept {
            own,
            shows,
            was,
            led_count: self.led_count,
            firmware: self.info.firmware.clone(),
        }
    }

    /// The record of a session before, if it was read from this keyboard (its LED count
    /// and firmware); one of another is dropped, with nothing written.
    fn kept_here(&self) -> Option<Kept> {
        let k = self.kept.kept::<Kept>(&self.info.id)?;
        if (k.led_count, &k.firmware) == (self.led_count, &self.info.firmware) {
            return Some(k);
        }
        tracing::info!(
            "{}: the lighting kept from before was read with {} LEDs and firmware {}, now {} and \
             {}: dropped, nothing written",
            self.info.name,
            k.led_count,
            k.firmware.as_deref().unwrap_or("unknown"),
            self.led_count,
            self.info.firmware.as_deref().unwrap_or("unknown")
        );
        self.kept.put_back(&self.info.id);
        None
    }

    /// Waits for `colors` per-key acknowledgements and, if `brightness` is set, the
    /// brightness echo. Missing ones force a full resend next frame.
    fn collect_acks(&mut self, colors: usize, brightness: bool) -> DeviceResult<()> {
        let deadline = Instant::now() + ACK_TIMEOUT;
        let (mut got_colors, mut got_brightness) = (0, !brightness);
        let mut reads = 0;
        while (got_colors < colors || !got_brightness) && reads < MAX_READS {
            reads += 1;
            let Some(r) = self.hid.next(deadline)? else {
                break;
            };
            if r.starts_with(&[KC_RGB, RGB_SET_COLORS]) {
                if r[2] != 0 {
                    self.invalidate();
                    return Err(DeviceError::Protocol(
                        "the keyboard rejected a colour packet".into(),
                    ));
                }
                got_colors += 1;
            } else if r.starts_with(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS]) {
                got_brightness = true;
            } else if is_unhandled(&r, &[KC_RGB, RGB_SET_COLORS]) {
                self.invalidate();
                return Err(DeviceError::Unsupported(
                    "the firmware does not handle A8 0A".into(),
                ));
            }
        }
        if got_colors < colors || !got_brightness {
            self.invalidate();
            let nothing_back = got_colors == 0 && !(brightness && got_brightness);
            if nothing_back && colors + usize::from(brightness) > 0 {
                return Err(DeviceError::Timeout);
            }
        }
        Ok(())
    }

    fn invalidate(&mut self) {
        self.sent.fill(None);
        self.sent_brightness = None;
    }

    fn send_brightness(&mut self, value: u8) -> DeviceResult<()> {
        self.hid
            .send(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, value], 0)
    }

    fn effect_option_desc(&self) -> DeviceOption {
        DeviceOption::number(
            OPTION_EFFECT,
            "Per-key effect number",
            "QMK effect number of Keychron's \"Per Key RGB\" mode. 0 detects it (on stock \
             firmware it is the second-to-last effect, 23 on the Q1 HE). Set the number Keychron \
             Launcher shows for \"Per Key RGB\" if detection picks the wrong effect.",
            (0.0, 255.0, 1.0),
            "",
            f64::from(self.effect_option),
            0.0,
        )
    }
}

/// The key-table model of a keyboard whose matrix the firmware reported as `grid`:
/// LED `i` under the key of the cell whose index is `i`. `None` when the firmware
/// gave no matrix.
fn key_table_model(layout: q6::Layout, count: usize, grid: &ZoneLayout) -> Option<BuiltModel> {
    let ZoneLayout::Matrix { width, map, .. } = grid else {
        return None;
    };
    let width = usize::from(*width).max(1);
    let mut cells = vec![None; count];
    for (cell, led) in map.iter().enumerate() {
        if let Some(led) = led.map(usize::from).filter(|&l| l < count) {
            cells[led] = Some(((cell / width) as u8, (cell % width) as u8));
        }
    }
    Some(Q6He8k { layout, cells }.model())
}

impl<I: HidIo> Device for Keychron<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        match &self.built {
            Some(b) => &b.zones,
            None => &self.zones,
        }
    }

    fn drawing(&self) -> Option<Drawing> {
        self.built.as_ref().map(|b| b.drawing.clone())
    }

    /// The keys go through the same watch: while another program uses the keyboard the
    /// Keybinds page's routes refuse, and nothing goes out ([`Guarded`]).
    fn keeps_keys(&mut self) -> Option<Box<dyn KeepsKeys + '_>> {
        let Self { keys, hid, .. } = self;
        let store = keys.as_mut()?;
        let link = &mut hid.io;
        link.listen();
        Some(Box::new(Guarded { store, link }))
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities::live(40.0)
            .with_keepalive(TICK)
            .with_note(
                "Per-key colours with one brightness for the whole keyboard: each frame uses \
                 the brightest key's level, so darker keys show brighter than asked and black \
                 keys light up (white) unless every key is black.",
            )
            .with_note(
                "Changes stay in the keyboard's RAM; its own effect, brightness and per-key \
                 colours come back when Candela stops. If another program is using the \
                 keyboard then, the keyboard keeps Candela's lighting until Candela opens it \
                 again. A lighting key on the keyboard or the VIA app stores whatever shows \
                 at that moment, Candela's colours included.",
            );
        if self.left_showing {
            caps = caps.with_note(qmk_guard::LEFT_SHOWING);
        }
        if self.wireless {
            caps = caps.with_note(
                "USB cable only: Keychron's public firmware ignores lighting commands sent over \
                 2.4 GHz or Bluetooth.",
            );
        }
        if self.built.is_some() {
            caps = caps.with_note(
                "The firmware paints its indicators over Candela's colours: Caps Lock shows \
                 white while on, and the Num Lock key is lit white while Num Lock is off.",
            );
        }
        caps
    }

    /// Reads the keyboard's own lighting and selects the solid per-key mode. While another
    /// program uses the keyboard nothing goes out: the start is owed to the first frame
    /// after the pause.
    fn start(&mut self) -> DeviceResult<()> {
        if self.waits() {
            self.start_owed = true;
            return Ok(());
        }
        self.take_over()
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.led_count {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {}",
                colors.len(),
                self.led_count
            )));
        }
        if self.waits() {
            return Ok(());
        }
        if self.start_owed {
            self.take_over()?;
            if self.start_owed {
                return Ok(());
            }
        }
        self.hid.io.take_held();
        let r = self.frame(colors);
        if self.cut_short(&r) {
            self.afresh = true;
            return Ok(());
        }
        r
    }

    /// The service's tick while the lighting stands still: it reads what is there, so that
    /// late echoes are taken at once and another program is noticed. Nothing goes out.
    fn keepalive(&mut self) -> DeviceResult<()> {
        self.hid.io.listen();
        Ok(())
    }

    /// Missing acknowledgements ask for a full resend with the next frame, which
    /// doesn't come while the lighting stands still: the service's resend is it.
    fn forget_shown(&mut self) {
        self.invalidate();
    }

    fn options(&self) -> Vec<DeviceOption> {
        vec![self.effect_option_desc()]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        if key != OPTION_EFFECT {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        }
        let v = self.effect_option_desc().check(value)?;
        let id = v.as_f64().unwrap_or(0.0).round().clamp(0.0, 255.0) as u8;
        if id != self.effect_option {
            self.effect_option = id;
            self.effect_dirty = self.saved.is_some();
        }
        Ok(())
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::off_and_dim()
            .with_effect("own", "Its own lighting")
            .with_note("Its firmware may also turn the lights off by itself while the PC sleeps.")
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        match *show {
            // What it showed before Candela took it, put back as `stop` does (RAM
            // only); the next `start` takes it again.
            SleepShow::Effect("own") => self.stop(),
            _ => sleep::show_as_frames(self, show),
        }
    }

    /// Puts the lighting read at the start back (RAM only). While another program uses
    /// the keyboard nothing goes out, not even this: it waits for the rest of the pause, at
    /// most 3 s ([`qmk_guard::STOP_WAIT`]). After that the put-back is owed: what was read
    /// stays, for the next start and stop, and on disk for the next opening with what
    /// Candela left showing ([`Keychron::settle`]), and the device says that it still
    /// shows Candela's lighting.
    fn stop(&mut self) -> DeviceResult<()> {
        self.start_owed = false;
        self.afresh = false;
        let Some(saved) = self.saved.clone() else {
            return Ok(());
        };
        let until = self.hid.io.watch.clock.now() + qmk_guard::STOP_WAIT;
        for _ in 0..4 {
            let left = until.saturating_duration_since(self.hid.io.watch.clock.now());
            if !self.hid.io.wait_quiet(left) {
                break;
            }
            self.hid.io.take_held();
            let result = self.put_back(&saved);
            if self.cut_short(&result) {
                continue;
            }
            self.saved = None;
            self.left_showing = false;
            if result.is_ok() {
                self.kept.put_back(&self.info.id);
            }
            return result;
        }
        tracing::info!(
            "{}: another program is using it, so it still shows Candela's lighting; Candela \
             puts the keyboard's own back once it is quiet and opened again",
            self.info.name
        );
        self.left_showing = true;
        let left = self.record(saved, self.hid.shows.clone(), None);
        self.kept.keep(&self.info.id, &left);
        self.kept.leave(&self.info.id);
        Ok(())
    }

    fn warning(&self) -> Option<String> {
        self.hid.io.quiet().then(|| qmk_guard::WARNING.to_string())
    }
}

impl<I: HidIo> Keychron<I> {
    /// Whether Candela must still wait because another program uses the keyboard
    /// ([`qmk_guard`]): it reads what is already there, which keeps the pause going while
    /// the other program talks. The next frame after it goes out whole.
    fn waits(&mut self) -> bool {
        if !self.hid.io.quiet() {
            return false;
        }
        self.hid.io.listen();
        let waits = self.hid.io.quiet();
        self.afresh |= waits;
        waits
    }

    /// Whether the pause cut `r` short: a request held back, or a reply that didn't come
    /// while another program talked to the keyboard. That isn't the device's error.
    fn cut_short<T>(&mut self, r: &DeviceResult<T>) -> bool {
        let held = self.hid.io.take_held();
        match r {
            Ok(_) => false,
            Err(DeviceError::Timeout) => held || self.hid.io.quiet(),
            Err(_) => held,
        }
    }

    /// The start, unless another program cuts it short: then it is owed, and what was
    /// read stays for the next try.
    fn take_over(&mut self) -> DeviceResult<()> {
        self.hid.io.take_held();
        let r = self.take();
        self.start_owed = self.cut_short(&r);
        if self.start_owed {
            return Ok(());
        }
        if let Err(e) = r {
            // The worker won't call `stop` after a failed start: put things back now.
            if matches!(e, DeviceError::Disconnected) {
                self.saved = None;
            } else {
                let _ = self.stop();
            }
            return Err(e);
        }
        self.effect_dirty = false;
        self.afresh = false;
        self.left_showing = false;
        self.invalidate();
        Ok(())
    }

    /// Reads the keyboard's own lighting, unless a start cut short or a stop that
    /// couldn't put it back has it already, then selects the solid per-key mode.
    fn take(&mut self) -> DeviceResult<()> {
        if self.saved.is_none() {
            self.saved = Some(match self.kept_here() {
                // This run's own record, of a handle lost or opened again without a stop:
                // the keyboard shows Candela's lighting, and the stop puts back the record's.
                Some(k) if self.kept.runs(&self.info.id) => k.own,
                Some(k) => {
                    let read = self.read_own()?;
                    match judge(&k, &read) {
                        Verdict::Own | Verdict::Changed => read,
                        // Still on Candela's lighting from a session that didn't end with a
                        // stop, as far as can be told: what was read is Candela's, not the
                        // keyboard's.
                        Verdict::Candelas | Verdict::Unknown => {
                            tracing::info!("{}: still on Candela's lighting from before; its own is the one kept then", self.info.name);
                            k.own
                        }
                    }
                }
                None => self.read_own()?,
            });
        }
        self.keep_own(self.detected_effect.filter(|_| self.effect_option == 0));
        self.per_key_effect()?;
        self.rgb(RGB_SET_TYPE, &[PER_KEY_SOLID])?;
        self.select_effect()
    }

    /// The keyboard's effect, brightness, per-key mode and colours, which is what it shows
    /// from now on as far as Candela knows ([`RawHid::shows`]).
    fn read_own(&mut self) -> DeviceResult<Saved> {
        let (own, colours_failed) = self.read_now()?;
        if let Some(e) = colours_failed {
            tracing::warn!(
                "{}: per-key colours not saved, won't be restored: {e}",
                self.info.name
            );
        }
        self.hid.shows = Shows::read(&own);
        Ok(own)
    }

    /// The keyboard's effect, brightness, per-key mode and colours; the colours `None`,
    /// with why, where they can't be read.
    fn read_now(&mut self) -> DeviceResult<(Saved, Option<DeviceError>)> {
        let effect = self.via_get(VIA_EFFECT)?;
        let brightness = self.via_get(VIA_BRIGHTNESS)?;
        let per_key_type = self.rgb(RGB_GET_TYPE, &[])?[3];
        let (colors, failed) = match self.read_colors() {
            Ok(c) => (Some(c), None),
            // Cut short by another program: the start is owed, not the colours lost.
            Err(e) if matches!(e, DeviceError::Disconnected) || self.hid.io.quiet() => {
                return Err(e);
            }
            Err(e) => (None, Some(e)),
        };
        let now = Saved {
            effect,
            brightness,
            per_key_type,
            colors,
        };
        Ok((now, failed))
    }

    /// One frame. After a pause it goes out whole, with the per-key mode and the effect
    /// first: another program may have changed them.
    fn frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if self.afresh {
            self.invalidate();
            self.rgb(RGB_SET_TYPE, &[PER_KEY_SOLID])?;
            self.effect_dirty = true;
            self.afresh = false;
        }
        if self.effect_dirty {
            self.select_effect()?;
            self.effect_dirty = false;
        }
        let hsv: Vec<[u8; 3]> = colors.iter().map(|&c| rgb_to_hsv(c)).collect();
        let brightness = hsv.iter().map(|c| c[2]).max().unwrap_or(0);
        let brightness_changed = self.sent_brightness != Some(brightness);
        // Dim before new colours and brighten after them, so no key flashes brighter
        // than either frame.
        let dim_first = brightness_changed && self.sent_brightness.is_some_and(|b| brightness < b);
        self.sent_brightness = None;
        if dim_first {
            self.send_brightness(brightness)?;
        }
        let changed = hsv
            .chunks(COLORS_PER_PACKET)
            .zip(self.sent.chunks(COLORS_PER_PACKET))
            .filter(|(want, have)| want.iter().zip(*have).any(|(w, h)| *h != Some(*w)))
            .count() as u32;
        let gap = PACKET_GAP.min(SPREAD_OVER / changed.max(1));
        let begun = Instant::now();
        let mut packets = 0;
        let mut failed = None;
        let chunks = hsv
            .chunks(COLORS_PER_PACKET)
            .zip(self.sent.chunks_mut(COLORS_PER_PACKET));
        for (k, (want, have)) in chunks.enumerate() {
            if want.iter().zip(have.iter()).all(|(w, h)| *h == Some(*w)) {
                continue;
            }
            let start = (k * COLORS_PER_PACKET) as u8;
            let mut payload = vec![KC_RGB, RGB_SET_COLORS, start, want.len() as u8];
            payload.extend(want.iter().flatten());
            std::thread::sleep((gap * packets).saturating_sub(begun.elapsed()));
            if let Err(e) = self.hid.send(&payload, 0) {
                failed = Some(e);
                break;
            }
            for (h, w) in have.iter_mut().zip(want) {
                *h = Some(*w);
            }
            packets += 1;
        }
        if let Some(e) = failed {
            self.invalidate();
            return Err(e);
        }
        if brightness_changed && !dim_first {
            self.send_brightness(brightness)?;
        }
        self.sent_brightness = Some(brightness);
        self.collect_acks(packets as usize, brightness_changed)
    }

    /// Writes the lighting read at `start` back (RAM only), never more colours than the
    /// keyboard has LEDs.
    fn put_back(&mut self, saved: &Saved) -> DeviceResult<()> {
        self.invalidate();
        let mut result = Ok(());
        if let Some(colors) = &saved.colors {
            let colors = &colors[..colors.len().min(self.led_count)];
            for (k, chunk) in colors.chunks(COLORS_PER_PACKET).enumerate() {
                let mut args = vec![(k * COLORS_PER_PACKET) as u8, chunk.len() as u8];
                args.extend(chunk.iter().flatten());
                keep_first(&mut result, self.rgb(RGB_SET_COLORS, &args).map(drop));
                if matches!(result, Err(DeviceError::Disconnected)) {
                    return result;
                }
            }
        }
        keep_first(
            &mut result,
            self.rgb(RGB_SET_TYPE, &[saved.per_key_type]).map(drop),
        );
        keep_first(&mut result, self.put_brightness_back(saved.brightness));
        keep_first(&mut result, self.via_set(VIA_EFFECT, saved.effect));
        result
    }

    /// The brightness read at the start back, by via.md section 4.5's read-back: the
    /// matrix stores a write one step lower than it reads, so the value read, written as
    /// it is, would dim the keyboard by one step at every stop. Write it; read again; while
    /// the new read is lower and the value written below 255, write one more.
    fn put_brightness_back(&mut self, read_at_start: u8) -> DeviceResult<()> {
        let mut value = read_at_start;
        loop {
            self.via_set(VIA_BRIGHTNESS, value)?;
            // The top step can't be written (4.5): 255 stores one below, and that stays.
            if value == u8::MAX {
                return Ok(());
            }
            if self.via_get(VIA_BRIGHTNESS)? >= read_at_start {
                return Ok(());
            }
            value += 1;
        }
    }

    /// Puts back, at the opening, what a session before left owed (a stop while another
    /// program used the keyboard, or none at all), when the keyboard is quiet and still
    /// shows what Candela left ([`judge`]). Its own lighting already, or anything else:
    /// nothing is written. Either way the record goes; cut short, it stays, and the next
    /// start goes by it, with what went out of the put-back. This run's own record, of a
    /// handle lost or opened again without a stop, isn't settled: the start goes on with it.
    fn settle(&mut self) {
        if self.hid.io.quiet() || self.kept.runs(&self.info.id) {
            return;
        }
        let Some(k) = self.kept_here() else {
            return;
        };
        self.hid.io.take_held();
        let mut begun = false;
        let r = self.read_now().and_then(|(now, failed)| {
            if let Some(e) = failed {
                tracing::debug!("{}: per-key colours not read: {e}", self.info.name);
            }
            let verdict = judge(&k, &now);
            if verdict == Verdict::Candelas {
                self.hid.shows = Shows::read(&now);
                begun = true;
                self.put_back(&k.own)?;
            }
            Ok(verdict)
        });
        if r.is_err() && begun {
            // Not finished: the keyboard shows some of its own and some of Candela's. The
            // record says so from now on, its own values as they were, so that the next start
            // doesn't take that mix for the keyboard's own and the next opening finishes.
            self.kept.keep(&self.info.id, &self.record(k.own, self.hid.shows.clone(), None));
            self.kept.leave(&self.info.id);
        }
        if self.cut_short(&r) {
            return;
        }
        match r {
            Ok(verdict) => {
                self.kept.put_back(&self.info.id);
                qmk_guard::settled(&self.info.name, verdict);
            }
            Err(e) => tracing::debug!(
                "{}: putting back what the last session left: {e}",
                self.info.name
            ),
        }
    }
}

fn keep_first(result: &mut DeviceResult<()>, r: DeviceResult<()>) {
    if result.is_ok() {
        *result = r;
    }
}

/// Printable ASCII up to the first NUL.
fn ascii(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    bytes[..end]
        .iter()
        .filter(|b| b.is_ascii_graphic() || **b == b' ')
        .map(|&b| char::from(b))
        .collect::<String>()
        .trim()
        .to_string()
}

/// Converts to QMK's 8-bit HSV (hue 0..=255 for the full circle), the inverse of
/// QMK's `hsv_to_rgb` up to rounding.
pub(crate) fn rgb_to_hsv(c: Rgb) -> [u8; 3] {
    let (r, g, b) = (i32::from(c.r), i32::from(c.g), i32::from(c.b));
    let max = r.max(g).max(b);
    let delta = max - r.min(g).min(b);
    if delta == 0 {
        return [0, 0, max as u8];
    }
    let s = (delta * 255 + max / 2) / max;
    let d = delta as f32;
    // Hue in sixths of the circle.
    let sixths = if max == r {
        (g - b) as f32 / d
    } else if max == g {
        2.0 + (b - r) as f32 / d
    } else {
        4.0 + (r - g) as f32 / d
    };
    let h = (sixths.rem_euclid(6.0) * 255.0 / 6.0).round().min(255.0) as u8;
    [h, s as u8, max as u8]
}

/// Whether a keyboard refused by [`Keychron::new`] answers but has no per-key
/// commands, so that the VIA driver may try it.
fn without_per_key(e: &DeviceError) -> bool {
    matches!(e, DeviceError::Unsupported(_))
}

/// Opens one matched HID interface.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let product = info.product_string().unwrap_or_default().trim();
    let name = if product.is_empty() {
        entry.name
    } else {
        product
    };
    if matches!(info.bus_type(), hidapi::BusType::Bluetooth) {
        return Err(format!(
            "{name} is connected over Bluetooth; Keychron's public firmware ignores lighting \
             commands there. Connect the USB cable and set the switch to cable mode"
        ));
    }
    let dev = hid_util::open_device(api, info)?;
    let meta = Meta {
        id: hid_util::device_id(DRIVER, info),
        name: name.to_string(),
        vendor: entry.vendor,
        vid: info.vendor_id(),
        pid: info.product_id(),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        pauses: Pauses::service(),
    };
    Keychron::new(dev, meta)
        .and_then(|d| d.with_records(OwnLighting::service()))
        .map(|d| Box::new(d) as Box<dyn Device>)
        .or_else(|e| {
            if !without_per_key(&e) {
                // Said as the VIA driver says it.
                return Err(match e {
                    DeviceError::Protocol(why) if why == qmk_guard::OPENS_LATER => why,
                    e => e.to_string(),
                });
            }
            // An older board: its own effects can still be set in VIA's way.
            crate::via::open(api, info, entry).map_err(|via| format!("{e}; as a VIA keyboard: {via}"))
        })
        .map_err(|e| {
            // The match covers every Keychron product, so say which one this is.
            if product.to_ascii_lowercase().contains("link") {
                format!("{name} looks like a Keychron 2.4 GHz receiver: {e}")
            } else {
                format!("{name}: {e}")
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use crate::qmk_guard::{
        HELD, KEYS_REFUSED, LATE, LEFT_SHOWING, OPENS_LATER, QUIET, STOP_WAIT, WARNING, Wire, advance, manual,
    };
    use crate::via_keymap::tests::Fake;
    use candela_core::keymap::{Change, NotWritten, Saved as KeysSaved, Spot};
    use serde_json::json;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    const ID: &str = "keychron_qmk:test";

    fn meta() -> Meta {
        Meta {
            id: "keychron_qmk:test".into(),
            name: "Keychron Q1 HE".into(),
            vendor: "Keychron",
            vid: 0x3434,
            pid: 0x0B10,
            location: "/dev/hidraw-test".into(),
            serial: None,
            pauses: Pauses::default(),
        }
    }

    /// A 32-byte reply.
    fn rep(bytes: &[u8]) -> Vec<u8> {
        let mut r = vec![0u8; REPORT_LEN];
        r[..bytes.len()].copy_from_slice(bytes);
        r
    }

    /// A 33-byte write: report id 0, the payload, then `fill`.
    fn req(bytes: &[u8], fill: u8) -> Vec<u8> {
        let mut w = vec![fill; REPORT_LEN + 1];
        w[0] = 0;
        w[1..1 + bytes.len()].copy_from_slice(bytes);
        w
    }

    /// A row reply: status 0, then LED indices per column, `FF` elsewhere.
    fn row_reply(leds: &[u8]) -> Vec<u8> {
        let mut r = vec![0xFF; REPORT_LEN];
        r[..3].copy_from_slice(&[KC_RGB, RGB_LED_INDEX, 0]);
        r[3..3 + leds.len()].copy_from_slice(leds);
        r
    }

    /// The VIA switch-matrix reply: rows that exist overwrite byte 3 with key states.
    fn matrix_reply(row: u8, exists: bool) -> Vec<u8> {
        let mut r = vec![0xFF; REPORT_LEN];
        r[..3].copy_from_slice(&[VIA_GET_KEYBOARD_VALUE, VIA_SWITCH_MATRIX_STATE, row]);
        if exists {
            r[3] = 0;
            r[4] = 0;
        }
        r
    }

    /// Replies for detection of a 5-LED keyboard with a 2 x 3 matrix:
    /// row 0 = LEDs 0 1 2, row 1 = LEDs 3 _ 4.
    fn queue_detection(io: &MockIo, with_rows: bool) {
        io.push_reply(rep(&[KC_PROTOCOL, 0x02, 0x00, 0x02]));
        io.push_reply(rep(&[
            KC_FEATURES,
            0x00,
            FEATURE_KEYCHRON_RGB | FEATURE_2_4_GHZ,
            0x03,
        ]));
        io.push_reply(rep(b"\xA1v1.0.2 Sep 30 2025"));
        io.push_reply(rep(&[KC_RGB, RGB_VERSION, 0, 1, 0]));
        io.push_reply(rep(&[KC_RGB, RGB_LED_COUNT, 0, 5]));
        if with_rows {
            io.push_reply(matrix_reply(0, true));
            io.push_reply(matrix_reply(1, true));
            io.push_reply(matrix_reply(2, false));
        } else {
            io.push_reply(rep(&[UNHANDLED, VIA_SWITCH_MATRIX_STATE, 0]));
        }
        io.push_reply(row_reply(&[0, 1, 2]));
        io.push_reply(row_reply(&[3, 0xFF, 4]));
    }

    fn open_kb() -> (Keychron<Wire>, MockIo) {
        let io = MockIo::new();
        queue_detection(&io, true);
        let kb = Keychron::new(Wire::over(&io), meta()).unwrap();
        io.clear();
        (kb, io)
    }

    /// Replies for `start`: effect 7, brightness 200, per-key type 1 (breathing),
    /// five stored colours, detection finds "Mixed RGB" at 24.
    fn queue_start(io: &MockIo) {
        io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_EFFECT, 7]));
        io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]));
        io.push_reply(rep(&[KC_RGB, RGB_GET_TYPE, 0, 1]));
        let mut colors = vec![KC_RGB, RGB_GET_COLORS, 0];
        for i in 0..5u8 {
            colors.extend([i * 10, 255, 255]);
        }
        io.push_reply(rep(&colors));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 0xFF]));
        io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_EFFECT, 24]));
        io.push_reply(rep(&[KC_RGB, RGB_SET_TYPE, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 23]));
    }

    fn assert_never_saved(io: &MockIo) {
        for w in io.writes() {
            assert_ne!(w[1..3], [KC_RGB, 0x02], "A8 02 saves to EEPROM");
            assert_ne!(w[1], 0x09, "VIA 09 saves to EEPROM");
        }
    }

    #[test]
    fn detection_reads_the_led_grid_without_the_off_by_one_row() {
        let io = MockIo::new();
        queue_detection(&io, true);
        let kb = Keychron::new(Wire::over(&io), meta()).unwrap();
        assert_eq!(
            io.writes(),
            vec![
                req(&[0xA0], 0),
                req(&[0xA2], 0),
                req(&[0xA1], 0),
                req(&[0xA8, 0x01], 0),
                req(&[0xA8, 0x05], 0),
                req(&[0x02, 0x03, 0], 0xFF),
                req(&[0x02, 0x03, 1], 0xFF),
                req(&[0x02, 0x03, 2], 0xFF),
                req(&[0xA8, 0x06, 0, 0xFF, 0xFF, 0xFF], 0xFF),
                req(&[0xA8, 0x06, 1, 0xFF, 0xFF, 0xFF], 0xFF),
            ]
        );
        assert_eq!(kb.info().firmware.as_deref(), Some("v1.0.2 Sep 30 2025"));
        assert_eq!(kb.total_leds(), 5);
        assert_eq!(
            kb.zones()[0].layout,
            ZoneLayout::Matrix {
                width: 3,
                height: 2,
                map: vec![Some(0), Some(1), Some(2), Some(3), None, Some(4)],
            }
        );
        assert!(
            kb.capabilities()
                .notes
                .iter()
                .any(|n| n.contains("USB cable only"))
        );
    }

    /// A board that answers the matrix question twice, the second time when the next row is
    /// asked already: up to 0.2.0-beta.6 the opening was given up for "another program",
    /// every 15 s for as long as Candela ran.
    #[test]
    fn a_board_that_answers_the_matrix_question_twice_opens() {
        let io = MockIo::new();
        queue_detection(&io, true);
        {
            let mut replies = io.replies.lock().unwrap();
            let rows = [matrix_reply(0, true), matrix_reply(0, true), matrix_reply(1, true), matrix_reply(1, true)];
            let at = replies.iter().position(|r| r[..2] == [VIA_GET_KEYBOARD_VALUE, VIA_SWITCH_MATRIX_STATE]).unwrap();
            replies.drain(at..at + 2);
            for (i, r) in rows.into_iter().enumerate() {
                replies.insert(at + i, r);
            }
            replies.insert(at + 5, matrix_reply(2, false));
        }
        let kb = Keychron::new(Wire::over(&io), meta()).unwrap();
        assert_eq!(kb.total_leds(), 5);
        assert!(matches!(kb.zones()[0].layout, ZoneLayout::Matrix { width: 3, height: 2, .. }));
        assert!(!kb.hid.io.quiet());
    }

    #[test]
    fn the_q6_he_8k_puts_each_led_on_its_key() {
        // Its rows are known: the keyboard isn't asked for them (it would answer twice).
        let io = MockIo::new();
        queue_detection(&io, true);
        io.replies.lock().unwrap().retain(|r| r[..2] != [VIA_GET_KEYBOARD_VALUE, VIA_SWITCH_MATRIX_STATE]);
        let q6 = Meta {
            pid: 0x1060,
            name: "Keychron Q6 HE 8K".into(),
            ..meta()
        };
        let kb = Keychron::new(Wire::over(&io), q6).unwrap();
        assert!(io.writes().iter().all(|w| w[1] != VIA_GET_KEYBOARD_VALUE));
        // Row 0 = LEDs 0 1 2 (Esc, F1, F2), row 1 = LEDs 3 _ 4 (`, 2).
        let zone = &kb.zones()[0];
        assert_eq!(zone.led_names, ["Esc", "F1", "F2", "`", "2"]);
        assert!(matches!(zone.layout, ZoneLayout::Points { .. }));
        assert_eq!(zone.product.as_deref(), Some("keychron.q6_he_8k"));
        let drawing = kb.drawing().unwrap();
        assert_eq!(drawing.leds.len(), 5);
        // F1 is 1.25 key units right of Esc (the gap before the F keys).
        let u = 19.05;
        assert!((drawing.leds[1].x - drawing.leds[0].x - 1.25 * u).abs() < 0.01);
        assert_eq!(kb.info().product.as_deref(), Some("keychron.q6_he_8k"));
        assert!(kb.capabilities().notes.iter().any(|n| n.contains("Caps Lock")));
        // Other boards keep the matrix grid and get a generic drawing.
        let io = MockIo::new();
        queue_detection(&io, true);
        let other = Keychron::new(Wire::over(&io), meta()).unwrap();
        assert!(other.drawing().is_none() && other.info().product.is_none());
    }

    #[test]
    fn without_a_row_count_rows_are_read_until_every_led_is_placed() {
        let io = MockIo::new();
        queue_detection(&io, false);
        let kb = Keychron::new(Wire::over(&io), meta()).unwrap();
        // One VIA probe (unhandled), then exactly two rows: all five LEDs are placed.
        let rows: Vec<_> = io
            .writes()
            .into_iter()
            .filter(|w| w[1..3] == [0xA8, 0x06])
            .collect();
        assert_eq!(rows.len(), 2);
        assert!(matches!(
            kb.zones()[0].layout,
            ZoneLayout::Matrix {
                width: 3,
                height: 2,
                ..
            }
        ));
    }

    #[test]
    fn a_garbage_row_past_the_end_is_dropped() {
        let io = MockIo::new();
        io.push_reply(rep(&[KC_PROTOCOL, 2, 0, 2]));
        io.push_reply(rep(&[KC_FEATURES, 0, FEATURE_KEYCHRON_RGB]));
        io.push_reply(rep(&[KC_FIRMWARE]));
        io.push_reply(rep(&[KC_RGB, RGB_VERSION, 0, 1, 0]));
        io.push_reply(rep(&[KC_RGB, RGB_LED_COUNT, 0, 4])); // LED 3 is a side light
        io.push_reply(rep(&[UNHANDLED, VIA_SWITCH_MATRIX_STATE, 0]));
        io.push_reply(row_reply(&[0, 1]));
        io.push_reply(row_reply(&[2, 0xFF]));
        io.push_reply(row_reply(&[0x20, 0x10, 2])); // past the table: out of range, repeats
        let kb = Keychron::new(Wire::over(&io), meta()).unwrap();
        assert_eq!(
            kb.zones()[0].layout,
            ZoneLayout::Matrix {
                width: 2,
                height: 2,
                map: vec![Some(0), Some(1), Some(2), None],
            }
        );
        assert!(
            !kb.capabilities()
                .notes
                .iter()
                .any(|n| n.contains("USB cable only"))
        );
    }

    #[test]
    fn silence_explains_that_only_the_cable_works() {
        let io = MockIo::new();
        let err = Keychron::new(Wire::over(&io), meta()).err().unwrap().to_string();
        assert!(
            err.contains("USB cable") && err.contains("2.4 GHz"),
            "{err}"
        );
        assert_eq!(io.writes(), vec![req(&[0xA0], 0)]);
    }

    #[test]
    fn rgb_commands_count_even_without_the_feature_bit() {
        // As the Q6 HE 8K answers: no "Keychron RGB" feature bit, but A8 works.
        let io = MockIo::new();
        io.push_reply(rep(&[KC_PROTOCOL, 0x02, 0x00, 0x02]));
        io.push_reply(rep(&[KC_FEATURES, 0x00, 0x01, 0x02]));
        io.push_reply(rep(b"\xA1v1.0.1 Nov 10 2025"));
        io.push_reply(rep(&[KC_RGB, RGB_VERSION, 0, 1, 0]));
        io.push_reply(rep(&[KC_RGB, RGB_LED_COUNT, 0, 5]));
        io.push_reply(matrix_reply(0, true));
        io.push_reply(matrix_reply(1, true));
        io.push_reply(matrix_reply(2, false));
        io.push_reply(row_reply(&[0, 1, 2]));
        io.push_reply(row_reply(&[3, 0xFF, 4]));
        let kb = Keychron::new(Wire::over(&io), meta()).unwrap();
        assert_eq!(kb.led_count, 5);
        assert!(!kb.wireless);
    }

    #[test]
    fn firmware_without_keychron_rgb_is_refused() {
        let io = MockIo::new();
        io.push_reply(rep(&[KC_PROTOCOL, 2, 0, 2]));
        io.push_reply(rep(&[KC_FEATURES, 0, 0x01]));
        let err = Keychron::new(Wire::over(&io), meta()).err().unwrap();
        assert!(without_per_key(&err), "the VIA driver may try it");
        let err = err.to_string();
        assert!(err.contains("per-key RGB"), "{err}");
        // Plain VIA firmware answers A0 with "unhandled".
        let io = MockIo::new();
        io.push_reply(rep(&[UNHANDLED]));
        let err = Keychron::new(Wire::over(&io), meta()).err().unwrap();
        assert!(without_per_key(&err));
        let err = err.to_string();
        assert!(err.contains("Keychron's raw HID protocol"), "{err}");
        // Silence (wireless, or no keyboard): nothing more is sent.
        let err = Keychron::new(Wire::over(&MockIo::new()), meta()).err().unwrap();
        assert!(!without_per_key(&err));
    }

    #[test]
    fn start_saves_the_lighting_and_selects_solid_per_key_mode() {
        let (mut kb, io) = open_kb();
        queue_start(&io);
        kb.start().unwrap();
        assert_eq!(
            io.writes(),
            vec![
                req(&[0x08, 0x03, 0x02], 0),
                req(&[0x08, 0x03, 0x01], 0),
                req(&[0xA8, 0x07], 0),
                req(&[0xA8, 0x09, 0, 5], 0),
                req(&[0x07, 0x03, 0x02, 0xFF], 0),
                req(&[0x08, 0x03, 0x02], 0),
                req(&[0xA8, 0x08, 0], 0),
                req(&[0x07, 0x03, 0x02, 23], 0),
            ]
        );
        let saved = kb.saved.clone().unwrap();
        assert_eq!(
            (saved.effect, saved.brightness, saved.per_key_type),
            (7, 200, 1)
        );
        assert_eq!(saved.colors.unwrap()[4], [40, 255, 255]);
        assert_never_saved(&io);
    }

    #[test]
    fn a_manual_effect_number_skips_detection_and_survives_restarts() {
        let (mut kb, io) = open_kb();
        kb.set_option(OPTION_EFFECT, &json!(19)).unwrap();
        assert_eq!(kb.options()[0].value, json!(19.0));
        assert!(kb.set_option(OPTION_EFFECT, &json!("auto")).is_err());
        assert!(kb.set_option("speed", &json!(1)).is_err());
        io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_EFFECT, 7]));
        io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]));
        io.push_reply(rep(&[KC_RGB, RGB_GET_TYPE, 0, 0]));
        io.push_reply(rep(&[KC_RGB, RGB_GET_COLORS, 0]));
        io.push_reply(rep(&[KC_RGB, RGB_SET_TYPE, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 19]));
        kb.start().unwrap();
        let writes = io.writes();
        assert!(!writes.contains(&req(&[0x07, 0x03, 0x02, 0xFF], 0)));
        assert_eq!(writes.last().unwrap(), &req(&[0x07, 0x03, 0x02, 19], 0));
    }

    #[test]
    fn frames_send_hue_and_saturation_with_the_brightest_key_as_brightness() {
        let (mut kb, io) = open_kb();
        queue_start(&io);
        kb.start().unwrap();
        io.clear();
        let frame = [
            Rgb::new(255, 0, 0),
            Rgb::new(0, 128, 0),
            Rgb::new(0, 0, 0),
            Rgb::new(10, 10, 10),
            Rgb::new(0, 0, 200),
        ];
        io.push_reply(rep(&[0xA3, 0, 1])); // a layer change notification in between
        io.push_reply(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 255]));
        kb.write_frame(&frame).unwrap();
        let mut colors = vec![0xA8, 0x0A, 0, 5];
        colors.extend([0, 255, 255, 85, 255, 128, 0, 0, 0, 0, 0, 10, 170, 255, 200]);
        assert_eq!(
            io.writes(),
            vec![req(&colors, 0), req(&[0x07, 0x03, 0x01, 255], 0)]
        );
        // The same frame again: nothing to send.
        io.clear();
        kb.write_frame(&frame).unwrap();
        assert!(io.writes().is_empty());
        // Dimmer frame: brightness goes down before the colours change.
        let mut dim = frame;
        dim[0] = Rgb::new(100, 0, 0);
        dim[4] = Rgb::new(0, 0, 50);
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 128]));
        io.push_reply(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
        kb.write_frame(&dim).unwrap();
        let writes = io.writes();
        assert_eq!(writes[0], req(&[0x07, 0x03, 0x01, 128], 0));
        assert_eq!(writes[1][1..5], [0xA8, 0x0A, 0, 5]);
        assert_eq!(writes.len(), 2);
        assert_never_saved(&io);
    }

    #[test]
    fn large_keyboards_stream_nine_keys_per_packet_and_only_changed_packets() {
        let io = MockIo::new();
        io.push_reply(rep(&[KC_PROTOCOL, 2, 0, 2]));
        io.push_reply(rep(&[KC_FEATURES, 0, FEATURE_KEYCHRON_RGB]));
        io.push_reply(rep(&[KC_FIRMWARE]));
        io.push_reply(rep(&[KC_RGB, RGB_VERSION, 0, 1, 0]));
        io.push_reply(rep(&[KC_RGB, RGB_LED_COUNT, 0, 20]));
        io.push_reply(matrix_reply(0, true));
        io.push_reply(matrix_reply(1, false));
        io.push_reply(row_reply(&(0..20).collect::<Vec<u8>>()));
        let mut kb = Keychron::new(Wire::over(&io), meta()).unwrap();
        kb.set_option(OPTION_EFFECT, &json!(23)).unwrap();
        io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_EFFECT, 1]));
        io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 255]));
        io.push_reply(rep(&[KC_RGB, RGB_GET_TYPE, 0, 0]));
        for start in [0u8, 9, 18] {
            io.push_reply(rep(&[KC_RGB, RGB_GET_COLORS, 0]));
            let _ = start;
        }
        io.push_reply(rep(&[KC_RGB, RGB_SET_TYPE, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 23]));
        kb.start().unwrap();
        let backups: Vec<_> = io
            .writes()
            .into_iter()
            .filter(|w| w[1..3] == [0xA8, 0x09])
            .collect();
        assert_eq!(
            backups,
            vec![
                req(&[0xA8, 0x09, 0, 9], 0),
                req(&[0xA8, 0x09, 9, 9], 0),
                req(&[0xA8, 0x09, 18, 2], 0)
            ]
        );
        io.clear();
        let mut frame = vec![Rgb::new(0, 255, 0); 20];
        for _ in 0..3 {
            io.push_reply(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
        }
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 255]));
        let begun = Instant::now();
        kb.write_frame(&frame).unwrap();
        assert!(begun.elapsed() >= PACKET_GAP * 2, "spread, not sent in one go");
        let starts: Vec<_> = io
            .writes()
            .iter()
            .filter(|w| w[1] == 0xA8)
            .map(|w| (w[3], w[4]))
            .collect();
        assert_eq!(starts, vec![(0, 9), (9, 9), (18, 2)]);
        io.clear();
        frame[10] = Rgb::new(0, 0, 255);
        io.push_reply(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
        kb.write_frame(&frame).unwrap();
        assert_eq!(io.writes().len(), 1);
        assert_eq!(io.writes()[0][1..5], [0xA8, 0x0A, 9, 9]);
    }

    #[test]
    fn missing_acknowledgements_force_a_full_resend() {
        let (mut kb, io) = open_kb();
        queue_start(&io);
        kb.start().unwrap();
        // Nothing answers at all: an error, and everything is resent next time.
        assert!(matches!(
            kb.write_frame(&[Rgb::WHITE; 5]),
            Err(DeviceError::Timeout)
        ));
        io.clear();
        io.push_reply(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 255]));
        kb.write_frame(&[Rgb::WHITE; 5]).unwrap();
        assert_eq!(io.writes().len(), 2);
        // A rejected packet is reported.
        io.push_reply(rep(&[KC_RGB, RGB_SET_COLORS, 1]));
        assert!(matches!(
            kb.write_frame(&[Rgb::BLACK; 5]),
            Err(DeviceError::Protocol(_))
        ));
        assert!(kb.write_frame(&[Rgb::BLACK; 4]).is_err());
    }

    #[test]
    fn a_resend_sends_every_key_and_the_brightness_again() {
        let (mut kb, io) = open_kb();
        queue_start(&io);
        kb.start().unwrap();
        io.push_reply(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 255]));
        kb.write_frame(&[Rgb::WHITE; 5]).unwrap();
        io.clear();
        kb.write_frame(&[Rgb::WHITE; 5]).unwrap();
        assert!(io.writes().is_empty(), "unchanged: nothing goes out");
        io.push_reply(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 255]));
        kb.forget_shown();
        kb.write_frame(&[Rgb::WHITE; 5]).unwrap();
        let again = io.writes();
        assert_eq!(again.len(), 2, "the colours and the brightness");
        assert!(again.iter().all(|w| w[1] != 0x09 && w[1..3] != [KC_RGB, 0x02]), "never a save");
    }

    #[test]
    fn stop_puts_back_colours_mode_brightness_and_effect() {
        let (mut kb, io) = open_kb();
        queue_start(&io);
        kb.start().unwrap();
        io.clear();
        for r in [
            rep(&[KC_RGB, RGB_SET_COLORS, 0]),
            rep(&[KC_RGB, RGB_SET_TYPE, 0]),
            rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]),
            rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]),
            rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 7]),
        ] {
            io.push_reply(r);
        }
        kb.stop().unwrap();
        let mut colors = vec![0xA8, 0x0A, 0, 5];
        for i in 0..5u8 {
            colors.extend([i * 10, 255, 255]);
        }
        // (Changed in the third round of review: the brightness is read again after it is
        // written, section 4.5's read-back; here it holds at once.)
        assert_eq!(
            io.writes(),
            vec![
                req(&colors, 0),
                req(&[0xA8, 0x08, 1], 0),
                req(&[0x07, 0x03, 0x01, 200], 0),
                req(&[0x08, 0x03, 0x01], 0),
                req(&[0x07, 0x03, 0x02, 7], 0),
            ]
        );
        assert_never_saved(&io);
        // Stopping again has nothing to restore; restarting reuses the detected effect.
        io.clear();
        kb.stop().unwrap();
        assert!(io.writes().is_empty());
        io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_EFFECT, 7]));
        io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]));
        io.push_reply(rep(&[KC_RGB, RGB_GET_TYPE, 0, 1]));
        io.push_reply(rep(&[KC_RGB, RGB_GET_COLORS, 0]));
        io.push_reply(rep(&[KC_RGB, RGB_SET_TYPE, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 23]));
        kb.start().unwrap();
        assert!(!io.writes().contains(&req(&[0x07, 0x03, 0x02, 0xFF], 0)));
    }

    #[test]
    fn its_own_lighting_for_the_sleep_is_put_back_from_memory() {
        let (mut kb, io) = open_kb();
        let ids: Vec<String> = kb.sleep_lighting().effects.into_iter().map(|e| e.id).collect();
        assert_eq!(ids, ["own"]);
        queue_start(&io);
        kb.start().unwrap();
        io.clear();
        for r in [
            rep(&[KC_RGB, RGB_SET_COLORS, 0]),
            rep(&[KC_RGB, RGB_SET_TYPE, 0]),
            rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]),
            rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]),
            rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 7]),
        ] {
            io.push_reply(r);
        }
        kb.show_sleep(&SleepShow::Effect("own")).unwrap();
        assert_eq!(io.writes().last(), Some(&req(&[0x07, 0x03, 0x02, 7], 0)), "its effect again");
        assert_never_saved(&io);
        assert!(kb.saved.is_none(), "waking, stop has nothing left to put back");
        assert!(kb.show_sleep(&SleepShow::Effect("rainbow")).is_err());
    }

    #[test]
    fn after_a_crash_candelas_lighting_is_not_taken_for_the_keyboards_own() {
        let (mut first, io) = open_kb();
        queue_start(&io);
        first.start().unwrap();
        let own = first.saved.clone().unwrap();
        // Killed: no stop, and the next run finds the record. (Changed in the second round
        // of review: a run's own record of a handle opened again is used as it is.)
        let kept = first.kept.restarted();
        drop(first);
        for (effect, candelas) in [(23, true), (9, false)] {
            let (mut kb, io) = open_kb();
            kb.kept = kept.restarted();
            io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_EFFECT, effect]));
            io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 77]));
            io.push_reply(rep(&[KC_RGB, RGB_GET_TYPE, 0, 0]));
            io.push_reply(rep(&[KC_RGB, RGB_GET_COLORS, 0, 1, 2, 3]));
            io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 0xFF]));
            io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_EFFECT, 24]));
            io.push_reply(rep(&[KC_RGB, RGB_SET_TYPE, 0]));
            io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 23]));
            kb.start().unwrap();
            let saved = kb.saved.clone().unwrap();
            assert_eq!(saved == own, candelas);
            assert_eq!((saved.effect, saved.brightness), if candelas { (7, 200) } else { (9, 77) });
        }
        // Only a stop that got through ends it.
        let (mut kb, io) = open_kb();
        let kept = kept.restarted();
        kb.kept = kept.clone();
        kb.saved = Some(own);
        assert!(kb.stop().is_err(), "no replies");
        assert!(kept.kept::<Kept>("keychron_qmk:test").is_some());
        queue_start(&io);
        kb.start().unwrap();
        for r in [
            rep(&[KC_RGB, RGB_SET_COLORS, 0]),
            rep(&[KC_RGB, RGB_SET_TYPE, 0]),
            rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]),
            rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]),
            rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 7]),
        ] {
            io.push_reply(r);
        }
        kb.stop().unwrap();
        assert_eq!(kept.kept::<Kept>("keychron_qmk:test"), None);
    }

    #[test]
    fn a_failed_start_puts_the_lighting_back() {
        let (mut kb, io) = open_kb();
        for r in [
            rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_EFFECT, 7]),
            rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]),
            rep(&[KC_RGB, RGB_GET_TYPE, 0, 1]),
            rep(&[KC_RGB, RGB_GET_COLORS, 0]),
            rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 0xFF]),
            rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_EFFECT, 24]),
            rep(&[KC_RGB, RGB_SET_TYPE, 1]), // rejected
            rep(&[KC_RGB, RGB_SET_COLORS, 0]),
            rep(&[KC_RGB, RGB_SET_TYPE, 0]),
            rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]),
            rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]),
            rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 7]),
        ] {
            io.push_reply(r);
        }
        assert!(matches!(kb.start(), Err(DeviceError::Protocol(_))));
        let writes = io.writes();
        // (Changed in the third round of review: the brightness read back, section 4.5.)
        assert_eq!(
            writes[writes.len() - 4..],
            [
                req(&[0xA8, 0x08, 1], 0),
                req(&[0x07, 0x03, 0x01, 200], 0),
                req(&[0x08, 0x03, 0x01], 0),
                req(&[0x07, 0x03, 0x02, 7], 0),
            ]
        );
        assert!(kb.saved.is_none());
        assert_never_saved(&io);
    }

    #[test]
    fn changing_the_effect_while_running_reselects_it_before_the_next_frame() {
        let (mut kb, io) = open_kb();
        queue_start(&io);
        kb.start().unwrap();
        kb.set_option(OPTION_EFFECT, &json!(21)).unwrap();
        io.clear();
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 21]));
        io.push_reply(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 0]));
        kb.write_frame(&[Rgb::BLACK; 5]).unwrap();
        let writes = io.writes();
        assert_eq!(writes[0], req(&[0x07, 0x03, 0x02, 21], 0));
        // An all-black frame turns the global brightness to 0.
        assert_eq!(writes[2], req(&[0x07, 0x03, 0x01, 0], 0));
    }

    // --- Another program on the interface (crate::qmk_guard) -------------------

    /// Keychron Launcher reading the keys: a reply to none of Candela's requests.
    fn launchers() -> Vec<u8> {
        rep(&[0x12, 0x00, 0x00, 0x1C, 0x00, 0x29, 0x00, 0x3A, 0x00, 0x3B])
    }

    /// The replies to the stop after `queue_start`: the echoes of the colours, the per-key
    /// mode and the brightness, the brightness read back (as written: it holds), the
    /// effect's echo. (Changed in the third round of review: the read-back, section 4.5.)
    fn queue_stop(io: &MockIo) {
        for r in [
            rep(&[KC_RGB, RGB_SET_COLORS, 0]),
            rep(&[KC_RGB, RGB_SET_TYPE, 0]),
            rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]),
            rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]),
            rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 7]),
        ] {
            io.push_reply(r);
        }
    }

    fn left_showing<I: HidIo>(kb: &Keychron<I>) -> bool {
        kb.capabilities().notes.iter().any(|n| n == LEFT_SHOWING)
    }

    #[test]
    fn another_programs_reply_during_frames_holds_everything_for_10_s_then_one_goes_out_whole() {
        let (mut kb, io) = open_kb();
        let clock = manual(&mut kb.hid.io.watch.clock);
        queue_start(&io);
        kb.start().unwrap();
        io.push_reply(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 255]));
        kb.write_frame(&[Rgb::WHITE; 5]).unwrap();
        assert_eq!(kb.warning(), None);
        io.clear();
        // The Launcher's reply is there before the next frame's packet: it doesn't go
        // out, and that is no error.
        kb.hid.io.io.already(launchers());
        kb.write_frame(&[Rgb::new(255, 0, 0); 5]).unwrap();
        assert!(io.writes().is_empty());
        assert_eq!(kb.warning().as_deref(), Some(WARNING));
        advance(&clock, QUIET - Duration::from_secs(1));
        kb.write_frame(&[Rgb::new(0, 255, 0); 5]).unwrap();
        assert!(io.writes().is_empty());
        // 10 s after it the next frame goes out whole, with the per-key mode and the
        // effect first: the Launcher may have changed them.
        advance(&clock, Duration::from_secs(1));
        io.push_reply(rep(&[KC_RGB, RGB_SET_TYPE, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 23]));
        io.push_reply(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 255]));
        kb.write_frame(&[Rgb::new(0, 255, 0); 5]).unwrap();
        let writes = io.writes();
        assert_eq!(writes.len(), 4);
        assert_eq!(writes[..2], [req(&[0xA8, 0x08, 0], 0), req(&[0x07, 0x03, 0x02, 23], 0)]);
        assert_eq!(writes[2][1..5], [0xA8, 0x0A, 0, 5]);
        assert_eq!(writes[3], req(&[0x07, 0x03, 0x01, 255], 0));
        assert_eq!(kb.warning(), None);
        assert_never_saved(&io);
    }

    #[test]
    fn a_quiet_keyboard_and_candelas_own_traffic_never_start_a_pause() {
        // The reports the keyboard sends by itself (a layer change, A7, 16, a receiver's B2),
        // and ones no source lists that start with no command (a magnetic board's A9, 00,
        // 5A), come before and between everything Candela asks, from the opening on.
        let by_itself = [
            rep(&[0xA3, 0, 1]),
            rep(&[0xA7, 0x11]),
            rep(&[0x16, 0x01]),
            rep(&[0xA7, 0x0D, 0x00, 0x02, 0x7F]),
            rep(&[0xB2, 0x01]),
            rep(&[0xA9, 0x01, 0x02, 0x03]),
            rep(&[0x00, 0x00, 0x7F]),
            rep(&[0x5A, 0xA5]),
        ];
        let io = MockIo::new();
        io.push_reply(by_itself[0].clone());
        queue_detection(&io, true);
        let mut kb = Keychron::new(Wire::over(&io), meta()).unwrap();
        io.clear();
        let clock = manual(&mut kb.hid.io.watch.clock);
        let wire = kb.hid.io.io.clone();
        for r in &by_itself {
            wire.already(r.clone());
        }
        queue_start(&io);
        kb.start().unwrap();
        for (i, r) in by_itself.iter().enumerate() {
            let level = 50 + i as u8;
            wire.already(r.clone());
            io.push_reply(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
            io.push_reply(r.clone());
            io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, level]));
            kb.write_frame(&[Rgb::new(level, 0, 0); 5]).unwrap();
        }
        // Echoes that come after the frame gave up on them are Candela's too.
        assert!(matches!(kb.write_frame(&[Rgb::new(90, 0, 0); 5]), Err(DeviceError::Timeout)));
        advance(&clock, Duration::from_millis(300));
        wire.already(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
        wire.already(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 90]));
        kb.write_frame(&[Rgb::new(90, 0, 0); 5]).unwrap();
        io.clear();
        queue_stop(&io);
        kb.stop().unwrap();
        assert_eq!(io.writes().len(), 5, "the whole put-back");
        assert!(!kb.hid.io.quiet());
        assert_eq!(kb.warning(), None);
        assert_eq!(kb.kept.kept::<Kept>("keychron_qmk:test"), None);
    }

    #[test]
    fn the_pause_ends_by_itself_10_s_after_the_last_foreign_report() {
        let (mut kb, io) = open_kb();
        let clock = manual(&mut kb.hid.io.watch.clock);
        queue_start(&io);
        kb.start().unwrap();
        io.clear();
        // The Launcher's reply, and another 6 s later, read while a frame waits.
        kb.hid.io.io.already(launchers());
        kb.write_frame(&[Rgb::WHITE; 5]).unwrap();
        assert_eq!(kb.warning().as_deref(), Some(WARNING));
        advance(&clock, Duration::from_secs(6));
        kb.hid.io.io.already(launchers());
        kb.write_frame(&[Rgb::WHITE; 5]).unwrap();
        assert!(io.writes().is_empty());
        // 10 s after the first it still lasts; 10 s after the last it is over, with
        // nothing done meanwhile: no frame, no call, nothing the user does.
        advance(&clock, Duration::from_secs(4));
        assert_eq!(kb.warning().as_deref(), Some(WARNING));
        advance(&clock, Duration::from_millis(5999));
        assert_eq!(kb.warning().as_deref(), Some(WARNING));
        advance(&clock, Duration::from_millis(1));
        assert_eq!(kb.warning(), None);
        // The next frame goes out, whole.
        io.push_reply(rep(&[KC_RGB, RGB_SET_TYPE, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 23]));
        io.push_reply(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 255]));
        kb.write_frame(&[Rgb::WHITE; 5]).unwrap();
        assert_eq!(io.writes().len(), 4);
        assert_eq!(kb.warning(), None);
    }

    #[test]
    fn a_stop_in_the_pause_waits_for_the_rest_of_it_then_puts_back() {
        let (mut kb, io) = open_kb();
        let clock = manual(&mut kb.hid.io.watch.clock);
        queue_start(&io);
        kb.start().unwrap();
        io.clear();
        // The Launcher's reply 8 s before the stop: it waits the 2 s left, sending
        // nothing meanwhile, then puts the lighting back.
        kb.hid.io.io.already(launchers());
        kb.hid.io.listen();
        advance(&clock, Duration::from_secs(8));
        let asked = kb.hid.io.watch.clock.now();
        queue_stop(&io);
        kb.stop().unwrap();
        assert_eq!(kb.hid.io.watch.clock.now() - asked, Duration::from_secs(2));
        assert_eq!(io.writes().len(), 5);
        assert_eq!(io.writes()[4], req(&[0x07, 0x03, 0x02, 7], 0));
        assert!(kb.saved.is_none() && !left_showing(&kb));
        assert_eq!(kb.kept.kept::<Kept>("keychron_qmk:test"), None);
    }

    #[test]
    fn a_stop_while_another_program_goes_on_sends_nothing_and_leaves_the_put_back_owed() {
        let (mut kb, io) = open_kb();
        let clock = manual(&mut kb.hid.io.watch.clock);
        queue_start(&io);
        kb.start().unwrap();
        let own = kb.saved.clone().unwrap();
        io.clear();
        // The Launcher's reply is waiting when Candela stops: the stop waits 3 s, then
        // gives up, sending nothing. That is no error; the device says what it shows.
        kb.hid.io.io.already(launchers());
        let asked = kb.hid.io.watch.clock.now();
        kb.stop().unwrap();
        assert!(io.writes().is_empty());
        assert_eq!(kb.hid.io.watch.clock.now() - asked, STOP_WAIT);
        assert!(left_showing(&kb));
        // What was read stays, on disk too, with what Candela left showing.
        assert_eq!(kb.saved.as_ref(), Some(&own));
        let kept: Kept = kb.kept.kept("keychron_qmk:test").unwrap();
        // No frame went out: the colours shown are the keyboard's.
        let colors: Vec<_> = own.colors.iter().flatten().map(|&c| Some(c)).collect();
        assert_eq!(kept.shows.colors, colors);
        assert_eq!((kept.own, kept.shows.effect, kept.shows.per_key_type), (own, Some(23), Some(0)));
        // A start meanwhile sends nothing either.
        kb.start().unwrap();
        kb.write_frame(&[Rgb::WHITE; 5]).unwrap();
        assert!(io.writes().is_empty());
        // After the pause the first frame takes the keyboard without reading it again:
        // what shows is Candela's.
        advance(&clock, QUIET);
        io.push_reply(rep(&[KC_RGB, RGB_SET_TYPE, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 23]));
        io.push_reply(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 255]));
        kb.write_frame(&[Rgb::WHITE; 5]).unwrap();
        let writes = io.writes();
        assert_eq!(writes.len(), 4);
        assert_eq!(writes[..2], [req(&[0xA8, 0x08, 0], 0), req(&[0x07, 0x03, 0x02, 23], 0)]);
        assert!(!left_showing(&kb));
        // And the stop puts back what was read at the first start.
        io.clear();
        queue_stop(&io);
        kb.stop().unwrap();
        assert_eq!(io.writes()[4], req(&[0x07, 0x03, 0x02, 7], 0));
        assert_eq!(kb.kept.kept::<Kept>("keychron_qmk:test"), None);
        assert_never_saved(&io);
    }

    /// A record a stop left owed: started, one white frame, then a stop while the
    /// Launcher talks. The records as the next run finds them.
    fn left_owed() -> (OwnLighting, Kept) {
        let (mut first, io) = open_kb();
        let _clock = manual(&mut first.hid.io.watch.clock);
        queue_start(&io);
        first.start().unwrap();
        io.push_reply(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 255]));
        first.write_frame(&[Rgb::WHITE; 5]).unwrap();
        first.hid.io.io.already(launchers());
        first.stop().unwrap();
        let kept = first.kept.restarted();
        let record = kept.kept("keychron_qmk:test").unwrap();
        (kept, record)
    }

    /// The replies to the reads of an opening's put-back: effect, brightness, per-key
    /// mode, then the five colours (`None`: rejected).
    fn queue_now(io: &MockIo, effect: u8, brightness: u8, per_key_type: u8, colours: Option<[u8; 3]>) {
        io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_EFFECT, effect]));
        io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, brightness]));
        io.push_reply(rep(&[KC_RGB, RGB_GET_TYPE, 0, per_key_type]));
        match colours {
            Some(c) => io.push_reply(rep(&[&[KC_RGB, RGB_GET_COLORS, 0][..], &c.repeat(5)].concat())),
            None => io.push_reply(rep(&[KC_RGB, RGB_GET_COLORS, 1])),
        }
    }

    /// The four reads of an opening's put-back.
    fn reads_now() -> Vec<Vec<u8>> {
        vec![
            req(&[0x08, 0x03, 0x02], 0),
            req(&[0x08, 0x03, 0x01], 0),
            req(&[0xA8, 0x07], 0),
            req(&[0xA8, 0x09, 0, 5], 0),
        ]
    }

    #[test]
    fn what_a_stop_left_owed_is_put_back_at_the_next_opening_only_if_it_still_shows() {
        // (Changed in the second round of review: before, Candela's effect alone decided,
        // and an opening wrote the old lighting over per-key colours the user set since in
        // the Launcher.)
        let id = "keychron_qmk:test";
        let (kept, record) = left_owed();
        assert_eq!(record.shows.brightness, Some(255));
        // Opened again, quiet, and still showing exactly what Candela left (the top step:
        // 255 written is kept as 254, section 4.5): the lighting read then goes back, and
        // the record with it. (Changed in the third round of review: the keyboard answers by
        // 4.5's formula with the ceiling 255, so 200 written back reads 199, and 201 is
        // written to keep 200; before, the put-back wrote 200 and the keyboard lost a step.)
        let (mut kb, io) = open_kb();
        kb.kept = kept.restarted();
        queue_now(&io, 23, 254, 0, Some([0, 0, 255]));
        for r in [
            rep(&[KC_RGB, RGB_SET_COLORS, 0]),
            rep(&[KC_RGB, RGB_SET_TYPE, 0]),
            rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]),
            rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 199]),
            rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 201]),
            rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]),
            rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 7]),
        ] {
            io.push_reply(r);
        }
        kb.settle();
        let writes = io.writes();
        assert_eq!(writes[..4], reads_now());
        assert_eq!(
            writes[6..],
            [
                req(&[0x07, 0x03, 0x01, 200], 0),
                req(&[0x08, 0x03, 0x01], 0),
                req(&[0x07, 0x03, 0x01, 201], 0),
                req(&[0x08, 0x03, 0x01], 0),
                req(&[0x07, 0x03, 0x02, 7], 0),
            ]
        );
        assert_eq!(kb.kept.kept::<Kept>(id), None);
        // Its own lighting already: nothing is written, and the record goes.
        let (mut kb, io) = open_kb();
        kb.kept = kept.restarted();
        io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_EFFECT, 7]));
        io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]));
        io.push_reply(rep(&[KC_RGB, RGB_GET_TYPE, 0, 1]));
        let mut colors = vec![KC_RGB, RGB_GET_COLORS, 0];
        for i in 0..5u8 {
            colors.extend([i * 10, 255, 255]);
        }
        io.push_reply(rep(&colors));
        kb.settle();
        assert_eq!(io.writes(), reads_now());
        assert_eq!(kb.kept.kept::<Kept>(id), None);
        // Per-key colours of the user's in the Launcher, on the same effect: the user's
        // lighting, left as it is; the record goes.
        let (mut kb, io) = open_kb();
        kb.kept = kept.restarted();
        queue_now(&io, 23, 255, 0, Some([85, 255, 255]));
        kb.settle();
        assert_eq!(io.writes(), reads_now());
        assert_eq!(kb.kept.kept::<Kept>(id), None);
        // And the brightness changed: the same.
        let (mut kb, io) = open_kb();
        kb.kept = kept.restarted();
        queue_now(&io, 23, 120, 0, Some([0, 0, 255]));
        kb.settle();
        assert_eq!(io.writes(), reads_now());
        // Colours that can't be read: it can't be told, so nothing is written either.
        let (mut kb, io) = open_kb();
        kb.kept = kept.restarted();
        queue_now(&io, 23, 255, 0, None);
        kb.settle();
        assert_eq!(io.writes(), reads_now());
        assert_eq!(kb.kept.kept::<Kept>(id), None);
        // Busy (the Launcher's reply waiting), it sends nothing and keeps the record.
        let (mut kb, io) = open_kb();
        kb.kept = kept.restarted();
        kb.hid.io.io.already(launchers());
        kb.hid.io.listen();
        kb.settle();
        assert!(io.writes().is_empty());
        assert_eq!(kb.kept.kept::<Kept>(id), Some(record));
    }

    #[test]
    fn a_record_of_another_board_or_firmware_is_dropped_and_nothing_written() {
        let id = "keychron_qmk:test";
        let (kept, record) = left_owed();
        for other in [
            Kept { led_count: 4, ..record.clone() },
            Kept { firmware: Some("v1.0.3 Dec 01 2026".into()), ..record.clone() },
        ] {
            kept.keep(id, &other);
            let (mut kb, io) = open_kb();
            kb.kept = kept.restarted();
            kb.settle();
            assert!(io.writes().is_empty());
            assert_eq!(kb.kept.kept::<Kept>(id), None);
        }
        // Never more colours than the keyboard has.
        let (mut kb, io) = open_kb();
        let seven = Saved { colors: Some(vec![[1, 2, 3]; 7]), ..record.own };
        io.push_reply(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
        let _ = kb.put_back(&seven);
        assert_eq!(io.writes()[0][1..5], [0xA8, 0x0A, 0, 5]);
    }

    #[test]
    fn a_handle_opened_again_while_candela_runs_goes_on_with_the_record_of_this_run() {
        // Started, then the device was lost and found (or the user reconnected it) without a
        // stop: the keyboard shows Candela's lighting.
        let (mut first, io) = open_kb();
        queue_start(&io);
        first.start().unwrap();
        let own = first.saved.clone().unwrap();
        let kept = first.kept.clone();
        drop(first);
        // The new handle writes nothing back at its opening, and its start doesn't take
        // Candela's lighting for the keyboard's own.
        let (mut kb, io) = open_kb();
        kb.kept = kept.clone();
        kb.settle();
        assert!(io.writes().is_empty());
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 0xFF]));
        io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_EFFECT, 24]));
        io.push_reply(rep(&[KC_RGB, RGB_SET_TYPE, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 23]));
        kb.start().unwrap();
        assert_eq!(io.writes()[0], req(&[0x07, 0x03, 0x02, 0xFF], 0), "nothing read");
        assert_eq!(kb.saved.as_ref(), Some(&own));
        // Its stop puts that back.
        io.clear();
        queue_stop(&io);
        kb.stop().unwrap();
        assert_eq!(io.writes()[4], req(&[0x07, 0x03, 0x02, 7], 0));
        assert_eq!(kept.kept::<Kept>("keychron_qmk:test"), None);
    }

    #[test]
    fn a_start_cut_short_keeps_what_it_read_and_goes_on_after_the_pause() {
        let (mut kb, io) = open_kb();
        let clock = manual(&mut kb.hid.io.watch.clock);
        // The detection's out-of-range effect goes out, and the Launcher's reply comes
        // before its echo: the read after it is held back.
        io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_EFFECT, 7]));
        io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]));
        io.push_reply(rep(&[KC_RGB, RGB_GET_TYPE, 0, 1]));
        io.push_reply(rep(&[KC_RGB, RGB_GET_COLORS, 0]));
        io.push_reply(launchers());
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 0xFF]));
        kb.start().unwrap();
        assert_eq!(io.writes().last(), Some(&req(&[0x07, 0x03, 0x02, 0xFF], 0)), "nothing after it");
        assert_eq!(io.writes().len(), 5);
        // The keyboard is on its last effect now, Candela's doing: kept without an effect
        // of Candela's, so a later opening can't tell what it shows on another effect.
        let kept: Kept = kb.kept.kept("keychron_qmk:test").unwrap();
        assert_eq!((kept.own.effect, kept.shows.effect), (7, None));
        // After the pause the first frame goes on with the values read before.
        advance(&clock, QUIET);
        io.clear();
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 0xFF]));
        io.push_reply(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_EFFECT, 24]));
        io.push_reply(rep(&[KC_RGB, RGB_SET_TYPE, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 23]));
        io.push_reply(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 255]));
        kb.write_frame(&[Rgb::WHITE; 5]).unwrap();
        let writes = io.writes();
        assert_eq!(writes[0], req(&[0x07, 0x03, 0x02, 0xFF], 0), "not read again");
        assert_eq!(writes.len(), 6);
        let saved = kb.saved.clone().unwrap();
        assert_eq!((saved.effect, saved.brightness, saved.per_key_type), (7, 200, 1));
        let kept: Kept = kb.kept.kept("keychron_qmk:test").unwrap();
        assert_eq!(kept.shows.effect, Some(23));
    }

    #[test]
    fn an_opening_while_another_program_talks_is_given_up_and_tried_later() {
        // The Launcher's reply comes before the answer to Candela's first request:
        // nothing more goes out, and the VIA driver doesn't try it either.
        let io = MockIo::new();
        io.push_reply(launchers());
        queue_detection(&io, true);
        let err = Keychron::new(Wire::over(&io), meta()).err().unwrap();
        assert!(err.to_string().contains(OPENS_LATER), "{err}");
        assert!(!without_per_key(&err));
        assert_eq!(io.writes(), vec![req(&[0xA0], 0)]);
        // Reports queued before the first request are dropped unheard: they may be late
        // replies to the handle before a reconnect.
        let io = MockIo::new();
        queue_detection(&io, true);
        let wire = Wire::over(&io);
        wire.already(launchers());
        wire.already(rep(&[VIA_GET, VIA_RGB_MATRIX, VIA_EFFECT, 23]));
        let kb = Keychron::new(wire, meta()).unwrap();
        assert_eq!(kb.warning(), None);
    }

    #[test]
    fn an_opening_during_a_pause_or_with_another_programs_report_while_it_listens_sends_nothing() {
        // The Launcher's report while the opening listens: given up, nothing sent. It comes
        // after the fourth look, 150 ms in. (Changed in the third round of review: it came at
        // the first look, and the first request's read-ahead would have found it as well,
        // without the listening.)
        let io = MockIo::new();
        queue_detection(&io, true);
        let wire = Wire::over(&io);
        wire.after(5, launchers());
        let err = Keychron::new(wire, meta()).err().unwrap();
        assert!(err.to_string().contains(OPENS_LATER), "{err}");
        assert!(io.writes().is_empty());
        // A pause that the handle before began goes on: a Reconnect sends nothing.
        // (Changed in the third round of review: the service's next try comes after the
        // pause, and only its listening keeps it from sending.)
        let pauses = Pauses::default();
        let io = MockIo::new();
        queue_detection(&io, true);
        let mut kb = Keychron::new(Wire::over(&io), Meta { pauses: pauses.clone(), ..meta() }).unwrap();
        kb.hid.io.io.already(launchers());
        kb.hid.io.listen();
        drop(kb);
        let io = MockIo::new();
        queue_detection(&io, true);
        let err = Keychron::new(Wire::over(&io), Meta { pauses: pauses.clone(), ..meta() }).err().unwrap();
        assert!(err.to_string().contains(OPENS_LATER), "{err}");
        assert!(io.writes().is_empty());
        // Another keyboard isn't held up.
        let other = Meta { pauses, location: "/dev/hidraw-other".into(), ..meta() };
        assert!(Keychron::new(Wire::over(&io), other).is_ok());
    }

    #[test]
    fn a_late_echo_is_candelas_however_long_it_waited() {
        let (mut kb, io) = open_kb();
        let clock = manual(&mut kb.hid.io.watch.clock);
        let wire = kb.hid.io.io.clone();
        queue_start(&io);
        kb.start().unwrap();
        // The lighting stands still. A frame's echoes come after the 50 ms it waits for
        // them, and are read only with the service's resend 5.5 s later: still Candela's,
        // and taken as the resend's.
        assert!(matches!(kb.write_frame(&[Rgb::WHITE; 5]), Err(DeviceError::Timeout)));
        wire.already(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
        wire.already(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 255]));
        advance(&clock, Duration::from_millis(5500));
        io.clear();
        kb.forget_shown();
        kb.write_frame(&[Rgb::WHITE; 5]).unwrap();
        assert_eq!(io.writes().len(), 2);
        assert_eq!(kb.warning(), None);
        // The service's tick, a second without a frame, reads them at once and sends nothing.
        assert_eq!(kb.capabilities().keepalive_ms, Some(2000));
        io.clear();
        kb.forget_shown();
        assert!(kb.write_frame(&[Rgb::WHITE; 5]).is_err());
        wire.already(rep(&[KC_RGB, RGB_SET_COLORS, 0]));
        wire.already(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 255]));
        advance(&clock, Duration::from_secs(1));
        kb.keepalive().unwrap();
        // (Changed in the third round of review: the tick must have read them, which the
        // rest of this test didn't show.)
        let mut buf = [0u8; REPORT_LEN];
        assert!(matches!(wire.clone().read_timeout(&mut buf, 0), Err(DeviceError::Timeout)), "read at the tick");
        advance(&clock, LATE);
        kb.keepalive().unwrap();
        assert_eq!(io.writes().len(), 2, "the frame only");
        assert_eq!(kb.warning(), None);
        // A put-back after a pause whose echoes come late, read when Candela starts again
        // 5.5 s later: Candela's too. The Launcher is heard at a tick.
        wire.already(launchers());
        kb.keepalive().unwrap();
        assert_eq!(kb.warning().as_deref(), Some(WARNING), "heard at the tick");
        advance(&clock, Duration::from_secs(8));
        assert!(kb.stop().is_err(), "no echo in time");
        assert_eq!(io.writes().len(), 6);
        for r in [
            rep(&[KC_RGB, RGB_SET_COLORS, 0]),
            rep(&[KC_RGB, RGB_SET_TYPE, 0]),
            rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 200]),
            rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 7]),
        ] {
            wire.already(r);
        }
        advance(&clock, Duration::from_millis(5500));
        io.clear();
        io.push_reply(rep(&[KC_RGB, RGB_SET_TYPE, 0]));
        io.push_reply(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, 23]));
        kb.start().unwrap();
        assert_eq!(io.writes(), [req(&[0xA8, 0x08, 0], 0), req(&[0x07, 0x03, 0x02, 23], 0)]);
        assert_eq!(kb.warning(), None);
    }

    /// A Q6 HE 8K with only its keys, the way the Keybinds page uses it.
    fn q6_keys(fake: Fake) -> Keychron<Fake> {
        Keychron {
            hid: RawHid {
                io: Watched::new(fake).also_counting(qmk_guard::KEYCHRONS_OWN),
                shows: Shows::default(),
            },
            info: DeviceInfo {
                id: "keychron_qmk:test".into(),
                name: "Keychron Q6 HE 8K".into(),
                vendor: "Keychron".into(),
                kind: DeviceKind::Keyboard,
                driver: DRIVER.into(),
                location: "/dev/hidraw-test".into(),
                serial: None,
                firmware: None,
                product: None,
            },
            zones: Vec::new(),
            built: None,
            keys: KeyStore::of(0x3434, 0x1060),
            led_count: 0,
            wireless: false,
            effect_option: 0,
            detected_effect: None,
            effect_dirty: false,
            saved: None,
            kept: OwnLighting::default(),
            firmware_read: false,
            sent: Vec::new(),
            sent_brightness: None,
            start_owed: false,
            afresh: false,
            left_showing: false,
        }
    }

    /// A copy of the Q6's keys as delivered, and a change of one key (Y to Z).
    fn q6_copy_and_change() -> (KeysSaved, Change) {
        let keys = Fake::q6_he_8k().0.lock().unwrap().map.clone();
        let saved = KeysSaved { vid: 0x3434, pid: 0x1060, protocol: 12, at: 0, map: keys };
        let at = Spot::Key { layer: 2, cell: "2.6".parse().unwrap() };
        (saved, Change { at, was: 0x1C, to: 0x1D })
    }

    #[test]
    fn the_keys_are_held_off_while_another_program_talks_and_read_after() {
        // The version read gets no reply, and while it is asked again the Launcher's reply
        // comes, and Candela's doesn't: that read says why. (Changed in the third round of
        // review: before, Candela's reply came after the Launcher's, and the next request was
        // held back, which said so without the read's own check.)
        let fake = Fake::q6_he_8k().with(|s| {
            s.lost = vec![0x01, 0x01];
            s.later = Some((2, launchers()));
        });
        let mut kb = q6_keys(fake.clone());
        let clock = manual(&mut kb.hid.io.watch.clock);
        let e = kb.keeps_keys().unwrap().read_keys().unwrap_err();
        assert!(e.to_string().contains(HELD), "{e}");
        assert_eq!(fake.sent(), [vec![0x01], vec![0x01]], "nothing after it");
        // Meanwhile the keys are held off: the routes refuse, and nothing goes out.
        let (saved, change) = q6_copy_and_change();
        let mut keys = kb.keeps_keys().unwrap();
        assert_eq!(keys.held_off().as_deref(), Some(KEYS_REFUSED));
        assert!(keys.read_keys().is_err());
        assert!(matches!(keys.write_key(&change, &saved), Err(NotWritten::Refused(_))));
        drop(keys);
        assert!(fake.sent().is_empty());
        assert_eq!(kb.warning().as_deref(), Some(WARNING));
        // 10 s later they are read and changed again.
        advance(&clock, QUIET);
        let mut keys = kb.keeps_keys().unwrap();
        assert_eq!(keys.held_off(), None);
        assert_eq!(keys.read_keys().unwrap().map.layers, 4);
        keys.write_key(&change, &saved).unwrap();
        drop(keys);
        assert_eq!(fake.0.lock().unwrap().map.get(change.at), Some(0x1D));
        assert_eq!(kb.warning(), None);
    }

    #[test]
    fn a_key_written_just_before_the_pause_is_written_and_its_read_back_owed() {
        let fake = Fake::q6_he_8k();
        let mut kb = q6_keys(fake.clone());
        let _clock = manual(&mut kb.hid.io.watch.clock);
        let (saved, change) = q6_copy_and_change();
        kb.keeps_keys().unwrap().read_keys().unwrap();
        fake.sent();
        // The Launcher's reply comes before the write's echo: the write went out, the
        // read-back is held back.
        fake.0.lock().unwrap().unasked.push((0x05, launchers()));
        let mut keys = kb.keeps_keys().unwrap();
        assert!(matches!(keys.write_key(&change, &saved), Err(NotWritten::Unchecked)));
        assert_eq!(keys.held_off().as_deref(), Some(KEYS_REFUSED));
        drop(keys);
        assert_eq!(fake.sent(), [vec![0x04, 0x02, 0x02, 0x06], vec![0x05, 0x02, 0x02, 0x06, 0x00, 0x1D]]);
        assert_eq!(fake.0.lock().unwrap().map.get(change.at), Some(0x1D));
    }

    #[test]
    fn past_its_deadline_a_read_still_takes_what_is_already_there() {
        let wire = Wire::default();
        let mut hid = RawHid { io: Watched::new(wire.clone()), shows: Shows::default() };
        // A late echo, there when the wait for it is over: taken, not left for the next
        // request to find.
        wire.already(rep(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 0x80]));
        let past = Instant::now();
        let read = hid.next(past).unwrap().map(|r| r[..4].to_vec());
        assert_eq!(read, Some(vec![VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 0x80]));
        assert_eq!(hid.next(past).unwrap(), None);
    }

    #[test]
    fn a_try_after_an_opening_given_up_listens_2_s_and_the_mark_goes_once_one_opens() {
        // The opening before on this keyboard was given up: this one listens 2 s, and the
        // Launcher's report 1 s in gives it up too, with nothing sent.
        let pauses = Pauses::default();
        pauses.mark("/dev/hidraw-test", Instant::now());
        let io = MockIo::new();
        queue_detection(&io, true);
        let wire = Wire::over(&io);
        wire.after(21, launchers());
        let err = Keychron::new(wire, Meta { pauses: pauses.clone(), ..meta() }).err().unwrap();
        assert!(err.to_string().contains(OPENS_LATER), "{err}");
        assert!(io.writes().is_empty());
        // A first opening listens 300 ms: the report comes after it has begun.
        let io = MockIo::new();
        queue_detection(&io, true);
        let wire = Wire::over(&io);
        wire.after(21, launchers());
        assert!(Keychron::new(wire, meta()).is_ok());
        assert!(!io.writes().is_empty());
        // The mark goes once an opening has gone through, records and all.
        let pauses = Pauses::default();
        pauses.mark("/dev/hidraw-test", Instant::now());
        let kb = Keychron::new(Lit::new(128), Meta { pauses: pauses.clone(), ..meta() }).unwrap();
        assert!(pauses.marked("/dev/hidraw-test"));
        kb.with_records(OwnLighting::default()).unwrap();
        assert!(!pauses.marked("/dev/hidraw-test"));
    }

    // --- A keyboard that keeps what is written (via.md, section 4.5) -------------------

    /// What [`Lit`] keeps.
    #[derive(Clone, Debug)]
    struct LitState {
        effect: u8,
        brightness: u8,
        per_key_type: u8,
        colours: Vec<[u8; 3]>,
        /// What the firmware version read gets: a version, or FF (`None`).
        firmware: Option<&'static str>,
        /// The next firmware version reads that get no answer.
        firmware_lost: usize,
        /// Another program's report, after the next colour packet's echo.
        after_colours: Option<Vec<u8>>,
        replies: VecDeque<Vec<u8>>,
        /// The requests, without the report number.
        sent: Vec<Vec<u8>>,
    }

    /// A keyboard of five LEDs (the grid of `queue_detection`) that answers as the
    /// descriptions say and keeps what is written: its brightness as section 4.5's matrix
    /// does with the ceiling 255 (a write keeps written × 255 / 256, a read gives what is
    /// kept), an effect past the last as the last (24).
    #[derive(Clone)]
    struct Lit(Arc<Mutex<LitState>>);

    impl Lit {
        /// On its own lighting: effect 7, per-key breathing in the colours i × 10, at
        /// `brightness`.
        fn new(brightness: u8) -> Self {
            Self::of(LitState {
                effect: 7,
                brightness,
                per_key_type: 1,
                colours: (0..5u8).map(|i| [i * 10, 255, 255]).collect(),
                firmware: Some("v1.0.2 Sep 30 2025"),
                firmware_lost: 0,
                after_colours: None,
                replies: VecDeque::new(),
                sent: Vec::new(),
            })
        }

        fn of(state: LitState) -> Self {
            Self(Arc::new(Mutex::new(state)))
        }

        /// The same keyboard as a handle opened later finds it: nothing waiting, nothing
        /// sent yet.
        fn again(&self) -> Self {
            let mut state = self.state();
            state.replies.clear();
            state.sent.clear();
            Self::of(state)
        }

        fn state(&self) -> LitState {
            self.0.lock().unwrap().clone()
        }

        fn set(&self, change: impl FnOnce(&mut LitState)) {
            change(&mut self.0.lock().unwrap());
        }

        /// What it shows, as a start reads it.
        fn shows(&self) -> Saved {
            let s = self.state();
            Saved { effect: s.effect, brightness: s.brightness, per_key_type: s.per_key_type, colors: Some(s.colours) }
        }

        /// Another program's report, there for the next read.
        fn say(&self, report: Vec<u8>) {
            self.0.lock().unwrap().replies.push_back(report);
        }

        /// The requests sent so far whose first bytes are `prefix`.
        fn sent(&self, prefix: &[u8]) -> usize {
            self.state().sent.iter().filter(|r| r.starts_with(prefix)).count()
        }

        /// Opened as the service opens it, with the records `kept`.
        fn open(&self, kept: OwnLighting) -> DeviceResult<Keychron<Lit>> {
            Keychron::new(self.clone(), meta())?.with_records(kept)
        }
    }

    impl LitState {
        fn answer(&mut self, request: &[u8]) -> Option<Vec<u8>> {
            let mut r = request.to_vec();
            let at = |i: u8| usize::from(i);
            match *request {
                [KC_PROTOCOL, ..] => r[1..4].copy_from_slice(&[0x02, 0x00, 0x02]),
                [KC_FEATURES, ..] => r[1..3].copy_from_slice(&[0x00, FEATURE_KEYCHRON_RGB]),
                [KC_FIRMWARE, ..] if self.firmware_lost > 0 => {
                    self.firmware_lost -= 1;
                    return None;
                }
                [KC_FIRMWARE, ..] => match self.firmware {
                    Some(v) => r[1..1 + v.len()].copy_from_slice(v.as_bytes()),
                    None => r[0] = UNHANDLED,
                },
                [KC_RGB, RGB_VERSION, ..] => r[2..5].copy_from_slice(&[0, 1, 0]),
                [KC_RGB, RGB_LED_COUNT, ..] => r[2..4].copy_from_slice(&[0, 5]),
                // Rows 0 and 1 write their keys' states over the filler.
                [VIA_GET_KEYBOARD_VALUE, VIA_SWITCH_MATRIX_STATE, row, ..] if row < 2 => r[3..5].fill(0),
                [VIA_GET_KEYBOARD_VALUE, VIA_SWITCH_MATRIX_STATE, ..] => {}
                [KC_RGB, RGB_LED_INDEX, row, ..] => {
                    let leds: &[u8] = if row == 0 { &[0, 1, 2] } else { &[3, 0xFF, 4] };
                    r[2] = 0;
                    r[3..3 + leds.len()].copy_from_slice(leds);
                }
                [VIA_GET, VIA_RGB_MATRIX, VIA_EFFECT, ..] => r[3] = self.effect,
                [VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, ..] => r[3] = self.brightness,
                [VIA_SET, VIA_RGB_MATRIX, VIA_EFFECT, e, ..] => self.effect = e.min(24),
                [VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, v, ..] => {
                    self.brightness = (u16::from(v) * 255 / 256) as u8;
                }
                [KC_RGB, RGB_GET_TYPE, ..] => r[2..4].copy_from_slice(&[0, self.per_key_type]),
                [KC_RGB, RGB_SET_TYPE, t, ..] => {
                    self.per_key_type = t;
                    r[2] = 0;
                }
                [KC_RGB, RGB_GET_COLORS, start, n, ..] => {
                    r[2] = 0;
                    for i in 0..at(n) {
                        r[3 + 3 * i..6 + 3 * i].copy_from_slice(&self.colours[at(start) + i]);
                    }
                }
                [KC_RGB, RGB_SET_COLORS, start, n, ..] => {
                    for i in 0..at(n) {
                        self.colours[at(start) + i].copy_from_slice(&request[4 + 3 * i..7 + 3 * i]);
                    }
                    r[2] = 0;
                }
                _ => r[0] = UNHANDLED,
            }
            Some(r)
        }
    }

    impl HidIo for Lit {
        fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
            let mut s = self.0.lock().unwrap();
            let request = data[1..].to_vec();
            if let Some(reply) = s.answer(&request) {
                s.replies.push_back(reply);
            }
            if request.starts_with(&[KC_RGB, RGB_SET_COLORS])
                && let Some(report) = s.after_colours.take()
            {
                s.replies.push_back(report);
            }
            s.sent.push(request);
            Ok(data.len())
        }

        fn read_timeout(&mut self, buf: &mut [u8], _timeout_ms: i32) -> DeviceResult<usize> {
            let reply = self.0.lock().unwrap().replies.pop_front().ok_or(DeviceError::Timeout)?;
            let n = reply.len().min(buf.len());
            buf[..n].copy_from_slice(&reply[..n]);
            Ok(n)
        }

        fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
            panic!("no feature reports");
        }

        fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
            panic!("no feature reports");
        }
    }

    /// Started, one white frame, stopped while the Launcher talks: the records as the next
    /// run finds them, and the keyboard as a handle opened then finds it.
    fn left_owed_on(lit: &Lit) -> (OwnLighting, Lit) {
        let mut first = lit.open(OwnLighting::default()).unwrap();
        first.start().unwrap();
        first.write_frame(&[Rgb::WHITE; 5]).unwrap();
        lit.say(launchers());
        first.stop().unwrap();
        assert!(left_showing(&first));
        (first.kept.restarted(), lit.again())
    }

    #[test]
    fn a_stop_puts_the_brightness_back_as_the_keyboard_had_it() {
        // (Its own, written back as it was read, was kept one step lower: each stop dimmed
        // the keyboard, section 4.5.)
        for brightness in [128, 1] {
            let lit = Lit::new(brightness);
            let own = lit.shows();
            let mut kb = lit.open(OwnLighting::default()).unwrap();
            kb.start().unwrap();
            kb.write_frame(&[Rgb::WHITE; 5]).unwrap();
            kb.stop().unwrap();
            assert_eq!(lit.shows(), own, "{brightness}");
            // Ten starts and stops in a row lose nothing.
            for _ in 0..10 {
                kb.start().unwrap();
                kb.write_frame(&[Rgb::new(0, 0, 200); 5]).unwrap();
                kb.stop().unwrap();
            }
            assert_eq!(lit.shows(), own, "{brightness}");
            assert_eq!(kb.kept.kept::<Kept>(ID), None);
        }
        // The top step can't be written (4.5): 255 is written once and kept as 254.
        let lit = Lit::new(255);
        let mut kb = lit.open(OwnLighting::default()).unwrap();
        kb.start().unwrap();
        kb.write_frame(&[Rgb::new(0, 0, 10); 5]).unwrap();
        let (sets, reads) = (lit.sent(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS]), lit.sent(&[VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS]));
        kb.stop().unwrap();
        assert_eq!(lit.sent(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS, 255]), 1);
        assert_eq!(lit.sent(&[VIA_SET, VIA_RGB_MATRIX, VIA_BRIGHTNESS]), sets + 1);
        assert_eq!(lit.sent(&[VIA_GET, VIA_RGB_MATRIX, VIA_BRIGHTNESS]), reads, "nothing read back");
        assert_eq!(lit.state().brightness, 254);
    }

    #[test]
    fn a_put_back_owed_puts_the_brightness_back_as_the_keyboard_had_it() {
        for brightness in [128, 1] {
            let lit = Lit::new(brightness);
            let own = lit.shows();
            let (kept, again) = left_owed_on(&lit);
            assert_ne!(again.shows(), own);
            again.open(kept.clone()).unwrap();
            assert_eq!(again.shows(), own, "{brightness}");
            assert_eq!(kept.kept::<Kept>(ID), None);
        }
    }

    #[test]
    fn a_put_back_at_the_opening_cut_short_is_finished_later_and_never_taken_for_its_own() {
        let lit = Lit::new(128);
        let own = lit.shows();
        let (kept, again) = left_owed_on(&lit);
        let record: Kept = kept.kept(ID).unwrap();
        // Opened again: the put-back goes out, and the Launcher's report comes after its
        // colour packet; the rest is held back. The keyboard shows its own colours on
        // Candela's per-key mode, brightness and effect.
        again.set(|s| s.after_colours = Some(launchers()));
        let mut kb = again.open(kept.clone()).unwrap();
        let mix = again.shows();
        assert_eq!(mix.colors, own.colors);
        assert_eq!((mix.effect, mix.brightness, mix.per_key_type), (23, 254, 0));
        // The record says so from now on, its own values as they were.
        let now: Kept = kept.kept(ID).unwrap();
        assert_eq!(now.own, record.own);
        assert_eq!(now.shows, Shows::read(&mix));
        // The next opening, quiet, finishes the put-back.
        let next = again.again();
        let records = kept.restarted();
        next.open(records.clone()).unwrap();
        assert_eq!(next.shows(), own);
        assert_eq!(records.kept::<Kept>(ID), None);
        // Or Candela goes on after the pause: its start takes the record's own, not the mix,
        // and its stop puts that back.
        let clock = kb.hid.io.watch.clock.0.clone().unwrap();
        advance(&clock, QUIET);
        kb.start().unwrap();
        assert_eq!(kb.saved.as_ref(), Some(&own));
        kb.stop().unwrap();
        assert_eq!(again.shows(), own);
        assert_eq!(kept.kept::<Kept>(ID), None);
    }

    #[test]
    fn the_firmware_version_a_record_is_tied_to_is_read_again_when_it_doesnt_answer() {
        let lit = Lit::new(128);
        let own = lit.shows();
        let (kept, again) = left_owed_on(&lit);
        let record: Kept = kept.kept(ID).unwrap();
        assert_eq!(record.firmware.as_deref(), Some("v1.0.2 Sep 30 2025"));
        // No answer once, then one: the record is used, and the lighting goes back.
        let once = again.again();
        once.set(|s| s.firmware_lost = 1);
        let records = kept.restarted();
        once.open(records.clone()).unwrap();
        assert_eq!(once.sent(&[KC_FIRMWARE]), 2);
        assert_eq!(once.shows(), own);
        assert_eq!(records.kept::<Kept>(ID), None);
        // No answer three times: the opening fails, nothing is written, the record stays.
        let never = again.again();
        never.set(|s| s.firmware_lost = 3);
        let records = kept.restarted();
        let e = never.open(records.clone()).err().unwrap();
        assert!(e.to_string().contains(NO_FIRMWARE), "{e}");
        assert_eq!(never.sent(&[KC_FIRMWARE]), 3);
        assert_eq!(never.sent(&[VIA_SET]) + never.sent(&[KC_RGB, RGB_SET_TYPE]) + never.sent(&[KC_RGB, RGB_SET_COLORS]), 0);
        assert_eq!(never.shows(), again.shows());
        assert_eq!(records.kept::<Kept>(ID), Some(record));
        // Without a record the opening goes on without the version, as before.
        let fresh = Lit::new(128);
        fresh.set(|s| s.firmware_lost = 1);
        let kb = fresh.open(OwnLighting::default()).unwrap();
        assert_eq!(kb.info.firmware, None);
        assert_eq!(fresh.sent(&[KC_FIRMWARE]), 1);
    }

    #[test]
    fn a_keyboard_without_a_firmware_version_matches_its_record() {
        // FF: it has none, at the record's writing and at the opening.
        let lit = Lit::new(128);
        lit.set(|s| s.firmware = None);
        let own = lit.shows();
        let (kept, again) = left_owed_on(&lit);
        assert_eq!(kept.kept::<Kept>(ID).unwrap().firmware, None);
        again.open(kept.clone()).unwrap();
        assert_eq!(again.sent(&[KC_FIRMWARE]), 1, "not asked again");
        assert_eq!(again.shows(), own);
        assert_eq!(kept.kept::<Kept>(ID), None);
    }

    /// QMK's `hsv_to_rgb` (without the CIE curve), to check the conversion against.
    fn qmk_hsv_to_rgb([h, s, v]: [u8; 3]) -> [u8; 3] {
        if s == 0 {
            return [v, v, v];
        }
        let (h, s, v) = (u16::from(h), u16::from(s), u16::from(v));
        let region = h * 6 / 255;
        let remainder = ((h * 2 - region * 85) * 3) as u8 as u16;
        let p = (v * (255 - s)) >> 8;
        let q = (v * (255 - ((s * remainder) >> 8))) >> 8;
        let t = (v * (255 - ((s * (255 - remainder)) >> 8))) >> 8;
        let (r, g, b) = match region {
            0 | 6 => (v, t, p),
            1 => (q, v, p),
            2 => (p, v, t),
            3 => (p, q, v),
            4 => (t, p, v),
            _ => (v, p, q),
        };
        [r as u8, g as u8, b as u8]
    }

    #[test]
    fn hsv_conversion_round_trips_through_qmk() {
        assert_eq!(rgb_to_hsv(Rgb::new(255, 0, 0)), [0, 255, 255]);
        assert_eq!(rgb_to_hsv(Rgb::new(0, 255, 0)), [85, 255, 255]);
        assert_eq!(rgb_to_hsv(Rgb::new(0, 0, 255)), [170, 255, 255]);
        assert_eq!(rgb_to_hsv(Rgb::new(255, 255, 255)), [0, 0, 255]);
        assert_eq!(rgb_to_hsv(Rgb::BLACK), [0, 0, 0]);
        let mut worst = 0;
        for r in (0..=255).step_by(15) {
            for g in (0..=255).step_by(15) {
                for b in (0..=255).step_by(15) {
                    let back = qmk_hsv_to_rgb(rgb_to_hsv(Rgb::new(r, g, b)));
                    for (x, y) in [r, g, b].into_iter().zip(back) {
                        worst = worst.max((i32::from(x) - i32::from(y)).abs());
                    }
                }
            }
        }
        assert!(worst <= 8, "worst channel error {worst}");
    }

    #[test]
    fn disconnects_are_recognised() {
        let gone = if cfg!(windows) {
            "The device is not connected. (os error 1167)"
        } else {
            "No such device (os error 19)"
        };
        assert!(matches!(
            classify(DeviceError::Io(gone.into())),
            DeviceError::Disconnected
        ));
        assert!(matches!(
            classify(DeviceError::Io("Broken pipe (os error 32)".into())),
            DeviceError::Io(_)
        ));
        assert_eq!(ascii(b"v1.2 \0junk"), "v1.2");
    }
}
