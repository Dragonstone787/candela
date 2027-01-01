//! The L-Wireless SYNC controller's packets.
//!
//! Byte layouts are ported from lian-li-linux (Copyright (c) 2026 sgtaziz, MIT
//! licence, see the module docs of [`super`]): `wireless/mod.rs` (ids, command
//! bytes), `discovery.rs` (the device list and its 42-byte records), `fan_speed.rs`
//! (the speed frame), `controller.rs` (the clock frame, RF chunks, the master
//! query) and `rgb.rs` (the lighting upload). FanControl.LianLi's `docs/wireless.md`
//! (MIT) agrees on every one of them.
//! From the same commit (09b7ffecc8) for the other wireless devices:
//! `fan_speed.rs` (`apply_pwm_constraints`: each type's floor, a water block's
//! pump slot), `aio.rs` (`set_aio_params`: the water block's parameter frame) and
//! `crates/lianli-daemon/src/controllers/aio.rs` (`build_aio_param` with the
//! default `AioConfig` and no sensor readings, `write_argb`).
//!
//! The allow-list ([`gate`]) is Candela's own: every packet the driver sends is
//! built by it, from a message it checked, right before the one write.
//!
//! # USB packets
//!
//! Every packet in both directions is 64 bytes, without a report id. Byte 0 is the
//! command:
//! - to the transmitter, `0x10`: one 60-byte chunk of a 240-byte RF frame, after
//!   `[0x10, chunk 0-3, channel, receiver slot]` (slot `0xFF` broadcasts);
//! - to the transmitter, `0x11`: the master query. Byte 1 is the channel the
//!   transmitter works on. The reply: `0x11`, the master's 6-byte RF address, its
//!   clock (big-endian u32, 0.625 ms ticks), its firmware (big-endian u16);
//! - to the receiver, `0x10`: the device list. Byte 1 is how many pages of ten
//!   records to send. The reply (several packets): `0x10`, how many devices it
//!   hears, two bytes of motherboard-PWM measurement, then 42-byte records.
//!
//! Candela never sends the dongle resets (`0x15`, `0x16`).

use candela_core::Rgb;

/// Transmitter and receiver vendor and product ids, first and second hardware
/// versions [2 src: lian-li-linux `wireless/mod.rs`, FanControl.LianLi].
pub const TX_IDS: [(u16, u16); 2] = [(0x0416, 0x8040), (0x1A86, 0xE304)];
pub const RX_IDS: [(u16, u16); 2] = [(0x0416, 0x8041), (0x1A86, 0xE305)];
/// Endpoints of interface 0 (interrupt on the dongles; bulk works the same way).
pub const EP_OUT: u8 = 0x01;
pub const EP_IN: u8 = 0x81;
pub const PACKET: usize = 64;

/// To the transmitter: an RF chunk; to the receiver: the device list.
pub const USB_SEND_RF: u8 = 0x10;
/// To the transmitter: the master query.
pub const USB_GET_MAC: u8 = 0x11;

/// Byte 0 of every RF frame.
pub const RF_SELECT: u8 = 0x12;
/// RF commands Candela sends: bind-and-speed (it restates the binding as it is),
/// the clock broadcast, lighting data, and a water block's parameters (its pump).
pub const RF_PWM: u8 = 0x10;
pub const RF_CLOCK: u8 = 0x14;
pub const RF_SET_RGB: u8 = 0x20;
pub const RF_AIO_PARAMS: u8 = 0x21;
/// RF commands Candela never sends, kept so the tests can check that: commit
/// binding and effect to flash, motherboard light sync.
#[cfg(test)]
pub const RF_SAVE_CONFIG: u8 = 0x15;
#[cfg(test)]
pub const RF_MB_LIGHT_SYNC: u8 = 0x27;
/// Every RF command the sources know that Candela never sends: 0x15 commit to
/// flash, 0x16 screen reboot, 0x19 switch a water block's screen to its theme,
/// 0x22 screen picture, 0x23 Lancool 217 radio off, 0x24 case motherboard PWM
/// follow, 0x26 lighting off, 0x27 lighting follows the motherboard, 0x28 and
/// 0x29 the screen theme of LCD fans.
#[cfg(test)]
pub const NEVER_SENT: [u8; 10] = [0x15, 0x16, 0x19, 0x22, 0x23, 0x24, 0x26, 0x27, 0x28, 0x29];
pub const RF_DATA: usize = 240;
pub const RF_CHUNK: usize = 60;
/// Receiver slot of a broadcast.
pub const BROADCAST: u8 = 0xFF;

/// The channel L-Connect starts the master on, and lian-li-linux's first try.
pub const DEFAULT_CHANNEL: u8 = 8;

pub const RECORD_LEN: usize = 42;
/// The last byte of every valid record.
pub const RECORD_MARKER: u8 = 0x1C;
/// Record type of a master dongle (another controller, or this one).
pub const TYPE_MASTER: u8 = 0xFF;
/// Record type of a fan group.
pub const TYPE_FANS: u8 = 0;
/// Receiver pages the list request may ask for (lian-li-linux's cap).
pub const MAX_PAGES: u8 = 26;

/// Fan type codes of UNI FAN SL-INF Wireless fans [2 src: lian-li-linux
/// `fan_type.rs`, FanControl.LianLi]; 120 and 140 mm, which code is which is not
/// known. (The driver tells fans apart in `kinds.rs`.)
#[cfg(test)]
pub const SL_INF_TYPES: std::ops::RangeInclusive<u8> = 36..=39;
/// LED addresses per SL-INF Wireless fan.
pub const SL_INF_LEDS: usize = 44;
/// The most LEDs one lighting upload carries (its descriptor counts them in a
/// byte), so the most a whole cluster can have.
pub const MAX_UPLOAD_LEDS: usize = 255;
/// The lowest duty L-Connect sends an SL-INF Wireless group, percent [2 src:
/// FanControl.LianLi's table, lian-li-linux `min_duty_percent`].
pub const SL_INF_MIN_DUTY: u8 = 11;

/// A 6-byte RF address.
pub type Mac = [u8; 6];

/// `aa:bb:cc:dd:ee:ff`.
pub fn mac_text(mac: &Mac) -> String {
    mac.iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// The master query: report your address and work on `channel`.
pub fn master_query(channel: u8) -> [u8; PACKET] {
    let mut p = [0; PACKET];
    p[0] = USB_GET_MAC;
    p[1] = channel;
    p
}

/// What the transmitter answers to the master query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MasterReply {
    pub mac: Mac,
    pub clock: u32,
    pub firmware: u16,
}

/// The master's reply, if it is one: it echoes `0x11`, names an address, and its
/// clock runs (lian-li-linux `valid_master_response`; L-Connect ignores a clock of
/// 0, a transmitter that hasn't started).
pub fn parse_master_reply(reply: &[u8]) -> Option<MasterReply> {
    if reply.len() < 13 || reply[0] != USB_GET_MAC {
        return None;
    }
    let mac: Mac = reply[1..7].try_into().ok()?;
    let clock = u32::from_be_bytes(reply[7..11].try_into().ok()?);
    if mac == [0; 6] || clock <= 1 {
        return None;
    }
    Some(MasterReply {
        mac,
        clock,
        firmware: u16::from_be_bytes([reply[11], reply[12]]),
    })
}

/// The device-list request for `pages` pages.
pub fn list_request(pages: u8) -> [u8; PACKET] {
    let mut p = [0; PACKET];
    p[0] = USB_SEND_RF;
    p[1] = pages.clamp(1, MAX_PAGES);
    p
}

/// One device the receiver hears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub mac: Mac,
    /// The master it is bound to; all zero when unbound.
    pub master: Mac,
    pub channel: u8,
    /// The receiver slot it was bound under.
    pub rx: u8,
    /// 0 for a fan group; 1-9 strips, 10-11 water blocks, 65-66 cases.
    pub kind: u8,
    /// Fans in the group (the raw count less 10 when the receiver is on the right).
    pub fans: u8,
    /// The receiver module is attached on the right of the cluster: the fans run
    /// right to left on the wire.
    pub right: bool,
    /// The identity of the lighting effect it runs.
    pub effect: [u8; 4],
    /// Fan type code per slot.
    pub fan_types: [u8; 4],
    /// Speed per slot, rpm (the high nibbles carry flags and are masked off).
    pub rpm: [u16; 4],
    /// The PWM it runs at per slot, 0-255.
    pub pwm: [u8; 4],
    /// Its lighting follows the motherboard's ARGB header (L-Connect's "sync").
    pub mb_light: bool,
}

impl Record {
    /// A group of one to four fans (of any type).
    pub fn is_fan_group(&self) -> bool {
        self.kind == TYPE_FANS && (1..=4).contains(&self.fans)
    }

    /// The type code of the group's first fan, which decides what all its fans
    /// are, as L-Connect decides.
    pub fn fan_type(&self) -> u8 {
        self.fan_types[0]
    }

    /// The type codes of the slots in use, when they differ (fans of different
    /// types on one receiver): `None` when they are all alike.
    pub fn mixed_types(&self) -> Option<Vec<u8>> {
        let used = &self.fan_types[..usize::from(self.fans.min(4))];
        used.iter()
            .any(|&t| t != self.fan_type())
            .then(|| used.to_vec())
    }

    /// A fan group of UNI FAN SL-INF Wireless fans (its first fan's type decides,
    /// as L-Connect decides).
    #[cfg(test)]
    pub fn is_sl_inf(&self) -> bool {
        self.is_fan_group() && SL_INF_TYPES.contains(&self.fan_type())
    }

    /// Bound to `master`.
    pub fn bound_to(&self, master: &Mac) -> bool {
        self.master == *master && *master != [0; 6]
    }

    /// Its channel and receiver slot are ones L-Connect hands out: channels 1-39,
    /// slots 1-13 (lian-li-linux `is_valid_address`). Devices that latched other
    /// bytes as their address need L-Connect to bind them again.
    pub fn valid_address(&self) -> bool {
        valid_channel(self.channel) && valid_slot(self.rx)
    }

    /// The slowest of the fans fitted, rpm, so that one that stands still shows:
    /// a group's slots in use, a water block's first three (its fourth is the
    /// pump). The first slot's when it says no fan is fitted.
    pub fn slowest_fan(&self) -> u16 {
        let slots = if matches!(self.kind, 10 | 11) { 3 } else { 4 };
        let used = usize::from(self.fans).min(slots);
        self.rpm[..used].iter().copied().min().unwrap_or(self.rpm[0])
    }

    /// A water block's coolant temperature, °C, when it reports one: its fourth
    /// fan-type byte (lian-li-linux `parse_device_record`).
    pub fn coolant(&self) -> Option<u8> {
        (matches!(self.kind, 10 | 11) && self.fan_types[3] > 0).then_some(self.fan_types[3])
    }
}

/// A channel L-Connect works on: 1-39.
pub fn valid_channel(channel: u8) -> bool {
    (1..=39).contains(&channel)
}

/// A receiver slot L-Connect hands out: 1-13.
pub fn valid_slot(rx: u8) -> bool {
    (1..14).contains(&rx)
}

/// One 42-byte record (lian-li-linux `parse_device_record`): `None` without the
/// marker or with an all-zero address. Masters come back with `kind` 0xFF.
pub fn parse_record(r: &[u8]) -> Option<Record> {
    if r.len() < RECORD_LEN || r[41] != RECORD_MARKER {
        return None;
    }
    let mac: Mac = r[0..6].try_into().ok()?;
    if mac == [0; 6] {
        return None;
    }
    let raw_fans = r[19];
    let (fans, right) = if raw_fans >= 10 {
        ((raw_fans - 10).min(4), true)
    } else {
        (raw_fans.min(4), false)
    };
    let rpm = |i: usize| u16::from_be_bytes([r[28 + 2 * i] & 0x0F, r[29 + 2 * i]]);
    Some(Record {
        mac,
        master: r[6..12].try_into().ok()?,
        channel: r[12],
        rx: r[13],
        kind: r[18],
        fans,
        right,
        effect: r[20..24].try_into().ok()?,
        fan_types: r[24..28].try_into().ok()?,
        rpm: [rpm(0), rpm(1), rpm(2), rpm(3)],
        pwm: r[36..40].try_into().ok()?,
        mb_light: r[28] & 0x40 != 0,
    })
}

/// A device-list reply.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List {
    /// How many devices the receiver hears (may be more than the pages carried).
    pub total: u8,
    /// Devices, in the receiver's order.
    pub records: Vec<Record>,
    /// Master dongles heard: address and channel.
    pub masters: Vec<(Mac, u8)>,
}

impl List {
    /// Pages to ask for next: one per ten devices heard.
    pub fn pages(&self) -> u8 {
        self.total.div_ceil(10).clamp(1, MAX_PAGES)
    }
}

/// Parses the reply to a request for `pages` pages (lian-li-linux
/// `poll_and_discover`): records follow the 4-byte header back to back.
pub fn parse_list(reply: &[u8], pages: u8) -> Result<List, String> {
    if reply.len() < 4 || reply[0] != USB_SEND_RF {
        return Err("no device list in the receiver's reply".into());
    }
    let total = reply[1];
    let count = usize::from(total).min(usize::from(pages) * 10);
    if reply.len() < 4 + count * RECORD_LEN {
        return Err(format!(
            "the receiver's device list is cut short ({} bytes for {count} devices)",
            reply.len()
        ));
    }
    let mut list = List {
        total,
        ..Default::default()
    };
    for r in reply[4..4 + count * RECORD_LEN].chunks_exact(RECORD_LEN) {
        match parse_record(r) {
            Some(rec) if rec.kind == TYPE_MASTER => list.masters.push((rec.mac, rec.channel)),
            Some(rec) => list.records.push(rec),
            None => {}
        }
    }
    Ok(list)
}

/// The four USB packets of an RF frame, for `channel` and receiver slot `rx`.
pub fn rf_packets(frame: &[u8; RF_DATA], channel: u8, rx: u8) -> [[u8; PACKET]; 4] {
    std::array::from_fn(|chunk| {
        let mut p = [0; PACKET];
        p[..4].copy_from_slice(&[USB_SEND_RF, chunk as u8, channel, rx]);
        p[4..].copy_from_slice(&frame[chunk * RF_CHUNK..(chunk + 1) * RF_CHUNK]);
        p
    })
}

/// The bind-and-speed frame (lian-li-linux `build_pwm_packet`, L-Connect
/// `MasterDevice.SyncPwm`): the device's address, the master's, the receiver slot
/// and channel it is bound under, its 1-based position among the devices bound to
/// the master (`index`; 0 would unbind it, so there is no frame for it), four
/// slot PWMs. Sent to the device's slot it restates its binding (a speed frame);
/// broadcast with another slot or channel it moves the device there (a rebind,
/// lian-li-linux `build_bind_packet`, the same bytes; see [`Outgoing::Rebind`]).
pub fn speed_frame(
    device: &Mac,
    master: &Mac,
    rx: u8,
    channel: u8,
    index: u8,
    pwm: [u8; 4],
) -> Option<[u8; RF_DATA]> {
    if index == 0 {
        return None;
    }
    let mut f = [0; RF_DATA];
    f[0] = RF_SELECT;
    f[1] = RF_PWM;
    f[2..8].copy_from_slice(device);
    f[8..14].copy_from_slice(master);
    f[14] = rx;
    f[15] = channel;
    f[16] = index;
    f[17..21].copy_from_slice(&pwm);
    Some(f)
}

/// The PWM a fan runs at that takes the clock broadcast's bytes for a speed: half
/// speed, above every fan's floor, and what a water block's pump slot always
/// carries ([`PUMP_SLOT_PWM`]).
pub const CLOCK_PWM: u8 = 128;

/// The clock broadcast on `channel` (lian-li-linux `master_clock_rf_data`,
/// unchanged up to its commit 2765632b26, but for five bytes): the master's
/// address, then 0x14, L-Connect's "unset" value, in the PC-figures block (14-63).
/// L-Connect sends that block three times at its start, then the PC's figures
/// (date, time, temperatures).
///
/// Fans sometimes take the bytes of a frame they hear for a speed frame's: 14 as
/// their receiver slot, 15 as their channel, 17-20 as their PWMs. lian-li-linux
/// found fans that took live figures there dropping off the receiver until
/// power-cycled (its commit 00fa91c9e9, issue 237; the PWMs in issue 247). 0x14
/// throughout put the owner's SL-INF fans on channel 20, slot 20, twice, and as a
/// PWM it is 8 %, below their floor of 11 %: they read 0 rpm until put back. No
/// value is known that a fan can't take, so those bytes are ones that do no harm
/// when it does: the slot stays 0x14, which L-Connect never hands out, so the
/// driver notices ([`Outgoing::Rebind`]); the channel is the controller's own, so
/// the fan still hears it; the PWMs are [`CLOCK_PWM`], so it keeps turning.
/// L-Connect puts figures of any value in the same bytes.
///
/// The LCD-screen table after it (64-233) is all zero: no SL-INF Wireless fan has
/// a screen.
pub fn clock_frame(master: &Mac, channel: u8) -> [u8; RF_DATA] {
    let mut f = [0; RF_DATA];
    f[0] = RF_SELECT;
    f[1] = RF_CLOCK;
    f[8..14].copy_from_slice(master);
    f[14..64].fill(0x14);
    f[15] = channel;
    f[17..21].fill(CLOCK_PWM);
    f
}

/// The PWM byte for a duty of `percent` on fans whose floor is `floor` percent
/// (11 for an SL-INF Wireless group): L-Connect's `Map(duty, 0, 100, 0, 255)`,
/// truncated, after the floor, as lian-li-linux truncates its floors. L-Connect
/// itself sends a duty of 0 as 5 % (PWM 12), and lian-li-linux sends 0, both
/// below the floor; Candela raises everything below the floor, 0 included, to the
/// floor (PWM 28 for 11 %), since whether those stop the fans is not known. Never
/// 0, and never 6 (L-Connect's "follow the motherboard"): every floor is 10 % or
/// more. Not-a-number counts as full speed.
pub fn pwm_for(percent: f32, floor: u8) -> u8 {
    if percent.is_nan() {
        return 255;
    }
    let duty = percent.clamp(f32::from(floor.max(LOWEST_FLOOR)), 100.0);
    (duty * 255.0 / 100.0) as u8
}

/// The lowest floor of any fans Candela sets, percent: PWM 25.
pub const LOWEST_FLOOR: u8 = 10;
/// The lowest PWM byte Candela sends a fan: [`LOWEST_FLOOR`]'s.
pub const LOWEST_PWM: u8 = 25;

/// The four slot PWMs for a group of `fans` fans all at `pwm`: empty slots get 0,
/// as lian-li-linux sends them (`apply_pwm_constraints`). With one speed for the
/// whole group, the right-attached group's reversed slot order changes nothing.
pub fn slot_pwms(pwm: u8, fans: u8) -> [u8; 4] {
    std::array::from_fn(|i| if (i as u8) < fans { pwm } else { 0 })
}

/// What a water block's fourth slot, its pump's, carries in a speed frame:
/// lian-li-linux's held value (`WirelessAioState`), which it never changes for
/// a wireless pump (the pump's speed goes in the parameter frame).
pub const PUMP_SLOT_PWM: u8 = 128;

/// The four slot PWMs for a water block with `fans` fans at `pwm`: empty fan
/// slots get 0, the pump's slot (the fourth) [`PUMP_SLOT_PWM`] unless a fourth
/// fan reports there (lian-li-linux `apply_pwm_constraints` and `control_wireless`).
pub fn water_block_pwms(pwm: u8, fans: u8) -> [u8; 4] {
    std::array::from_fn(|i| match i {
        i if (i as u8) < fans => pwm,
        3 => PUMP_SLOT_PWM,
        _ => 0,
    })
}

/// Bytes of a water block's parameter block.
pub const AIO_PARAMS_LEN: usize = 32;
/// Where it sits in the RF frame.
pub const AIO_PARAMS_AT: usize = 18;

/// A water block's parameter block with the pump timer `timer` (lian-li-linux
/// `build_aio_param` with its default `AioConfig` and no sensor readings): no CPU
/// or GPU figures, each marked as not read (bytes 0-3 and 8-11); the screen's
/// loop interval 3 (6); byte 7 and 26 set as lian-li-linux sets them; the title,
/// value and unit colours white, alpha first (13-24); brightness 80 (25); theme
/// 0 (27); the pump timer, big-endian (28-29); no rotation (30). L-Connect sends
/// the same block every second; none of it is a save.
pub fn aio_params(timer: u16) -> [u8; AIO_PARAMS_LEN] {
    let mut p = [0; AIO_PARAMS_LEN];
    p[6] = 3;
    p[7] = 1;
    p[13..25].fill(0xFF);
    p[25] = 80;
    p[26] = 1;
    p[28..30].copy_from_slice(&timer.to_be_bytes());
    p
}

/// A water block's parameter frame (lian-li-linux `set_aio_params`): its address,
/// the master's, its receiver slot, the master's channel, its position among the
/// devices bound to the master (`index`, as in the speed frame; none for 0), and
/// the parameter block for the pump timer `timer`.
pub fn pump_frame(
    device: &Mac,
    master: &Mac,
    rx: u8,
    channel: u8,
    index: u8,
    timer: u16,
) -> Option<[u8; RF_DATA]> {
    if index == 0 {
        return None;
    }
    let mut f = [0; RF_DATA];
    f[0] = RF_SELECT;
    f[1] = RF_AIO_PARAMS;
    f[2..8].copy_from_slice(device);
    f[8..14].copy_from_slice(master);
    f[14] = rx;
    f[15] = channel;
    f[16] = index;
    f[AIO_PARAMS_AT..AIO_PARAMS_AT + AIO_PARAMS_LEN].copy_from_slice(&aio_params(timer));
    Some(f)
}

/// Bytes of compressed lighting per data chunk.
pub const UPLOAD_CHUNK: usize = 220;
/// The largest compressed animation one upload may have.
pub const MAX_COMPRESSED: usize = 12_288;
/// The interval of an uploaded frame, ms: lian-li-linux's live frames use 50 ms
/// (`FRAME_INTERVAL_MS`); with one frame the device shows it until the next upload.
pub const FRAME_INTERVAL_MS: u32 = 50;
/// The descriptor chunk goes out this often, 20 ms apart, as L-Connect sends it
/// (lian-li-linux uploads with `header_repeats` 4).
pub const HEADER_REPEATS: usize = 4;

/// The colours of one frame, fans of `per_fan` LEDs each in Candela's order (left
/// to right), as the wire wants them: R, G, B per LED, the fans reversed when the
/// receiver is on the right (lian-li-linux `prepare_rgb_animation`; the LEDs
/// within a fan keep their order). `per_fan` is the fan type's LED count, 44 for
/// an SL-INF Wireless fan.
pub fn frame_bytes(colors: &[Rgb], per_fan: usize, right: bool) -> Vec<u8> {
    let fans: Vec<&[Rgb]> = colors.chunks(per_fan.max(1)).collect();
    let order: Box<dyn Iterator<Item = &&[Rgb]>> = if right {
        Box::new(fans.iter().rev())
    } else {
        Box::new(fans.iter())
    };
    order
        .flat_map(|fan| fan.iter())
        .flat_map(|c| [c.r, c.g, c.b])
        .collect()
}

/// LEDs an SL FLEX fan counts for in an upload, and the colours it takes: an
/// inner row of 13, then an outer one.
pub const SL_FLEX_COUNT: usize = 52;
pub const SL_FLEX_LEDS: usize = 26;
/// The most red, green and blue together an SL FLEX LED gets; brighter ones are
/// scaled down, to limit the current.
pub const SL_FLEX_BRIGHTEST: u32 = 600;

/// The colours of one frame for SL FLEX fans, `per_fan` LEDs each in Candela's
/// order, of which the first [`SL_FLEX_LEDS`] count, as the wire wants them
/// (`docs/protocols/lianli-flex.md`, section 9): fan k's rows from LED 26 × k,
/// the last fan's once more behind them, black up to 52 LEDs a fan. Whether the
/// fans take 26 colours or 52 is an open question there; the count sent is the
/// same either way.
pub fn sl_flex_bytes(colors: &[Rgb], per_fan: usize) -> Vec<u8> {
    let fans: Vec<&[Rgb]> = colors.chunks(per_fan.max(1)).collect();
    let mut out = vec![0; fans.len() * SL_FLEX_COUNT * 3];
    for k in 0..=fans.len() {
        let Some(fan) = fans.get(k).or(fans.last()) else {
            break;
        };
        let at = k * SL_FLEX_LEDS * 3;
        for (o, c) in out[at..at + SL_FLEX_LEDS * 3].chunks_exact_mut(3).zip(fan.iter()) {
            let sum = u32::from(c.r) + u32::from(c.g) + u32::from(c.b);
            let scaled = |v: u8| match sum {
                s if s > SL_FLEX_BRIGHTEST => (u32::from(v) * SL_FLEX_BRIGHTEST / s) as u8,
                _ => v,
            };
            o.copy_from_slice(&[scaled(c.r), scaled(c.g), scaled(c.b)]);
        }
    }
    out
}

/// A one-frame lighting upload: RF command 0x20, a descriptor chunk, then the
/// compressed frame 220 bytes per chunk (lian-li-linux `WirelessRgbUpload`).
/// It only changes what the device shows until the next upload: L-Connect commits
/// a look to flash with a separate command (0x15, ten seconds after its last
/// upload), which Candela never sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upload {
    pub compressed: Vec<u8>,
    pub led_count: u8,
    pub effect: [u8; 4],
    interval_ticks: u16,
    interval_fraction: u8,
    /// Frames in the animation, played one after another and again.
    pub frame_count: u16,
}

/// The most frames one animation may have (lian-li-linux `MAX_RGB_ANIMATION_FRAMES`).
pub const MAX_FRAMES: usize = 4096;

impl Upload {
    /// One frame of `raw` bytes (R, G, B per LED, wire order).
    pub fn new(raw: &[u8]) -> Result<Self, String> {
        Self::animation(&[raw], FRAME_INTERVAL_MS * 160)
    }

    /// An animation of `frames` (each R, G, B per LED, wire order, all as long),
    /// shown `interval_hundredths` hundredths of a 0.625 ms RF tick apart, which
    /// the device plays in a loop on its master's clock (lian-li-linux
    /// `WirelessRgbUpload::with_timing`, without an inner layer).
    pub fn animation(frames: &[&[u8]], interval_hundredths: u32) -> Result<Self, String> {
        let Some(first) = frames.first() else {
            return Err("an animation needs at least one frame".into());
        };
        if frames.len() > MAX_FRAMES {
            return Err(format!("an animation takes at most {MAX_FRAMES} frames, not {}", frames.len()));
        }
        let leds = first.len() / 3;
        if leds == 0 || leds > MAX_UPLOAD_LEDS || !first.len().is_multiple_of(3) {
            return Err(format!(
                "a lighting upload takes 1-{MAX_UPLOAD_LEDS} LEDs, not {} bytes",
                first.len()
            ));
        }
        if frames.iter().any(|f| f.len() != first.len()) {
            return Err("an animation's frames must all have the same LEDs".into());
        }
        if !(100..=6_553_599).contains(&interval_hundredths) {
            return Err(format!("an animation's interval must be 1 to 65535.99 RF ticks, not {interval_hundredths} hundredths"));
        }
        let raw: Vec<u8> = frames.iter().flat_map(|f| f.iter().copied()).collect();
        let compressed = super::tinyuz::compress(&raw);
        if compressed.len() > MAX_COMPRESSED {
            return Err(format!(
                "the lighting compresses to {} bytes, over {MAX_COMPRESSED}",
                compressed.len()
            ));
        }
        let interval_ticks = (interval_hundredths / 100) as u16;
        let interval_fraction = (interval_hundredths % 100) as u8;
        let led_count = leds as u8;
        let frame_count = frames.len() as u16;
        let mut up = Self {
            compressed,
            led_count,
            effect: [0; 4],
            interval_ticks,
            interval_fraction,
            frame_count,
        };
        up.effect = up.identity(0);
        Ok(up)
    }

    /// The same lighting under another identity, `salt` mixed in (0: its own,
    /// [`Upload::new`]'s): the radio sends a still frame again this way, so a
    /// device that runs it by its identity already (one whose data was partly
    /// lost on the air) takes it as new. The identity is only a tag the sender
    /// picks; the device reports it back while it runs it.
    pub fn salted(&self, salt: u8) -> Self {
        Self { effect: self.identity(salt), ..self.clone() }
    }

    /// The effect's identity, which the device reports back while it runs it:
    /// FNV-1a over everything the descriptor and data say (then `salt`, unless
    /// 0), the high bit set so a device that latches it as an address reads an
    /// invalid receiver slot (lian-li-linux). A salted one never equals the
    /// unsalted one.
    fn identity(&self, salt: u8) -> [u8; 4] {
        let fnv = |bytes: &mut dyn Iterator<Item = u8>| {
            let mut hash = 0x811c_9dc5u32;
            for byte in bytes {
                hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
            }
            let mut effect = hash.to_be_bytes();
            effect[0] |= 0x80;
            effect
        };
        let content = || {
            self.compressed
                .iter()
                .copied()
                .chain(self.interval_ticks.to_be_bytes())
                .chain([self.interval_fraction])
                .chain(self.frame_count.to_be_bytes())
                .chain([self.led_count])
                .chain([0, 0, 0, 0, 0])
        };
        let own = fnv(&mut content());
        if salt == 0 {
            return own;
        }
        let mut salted = fnv(&mut content().chain([salt]));
        if salted == own {
            salted[3] ^= 1;
        }
        salted
    }

    /// Chunks in all, the descriptor included.
    pub fn chunks(&self) -> usize {
        self.compressed.len().div_ceil(UPLOAD_CHUNK) + 1
    }

    /// RF frame `index` (0: the descriptor) for `device` of `master`.
    pub fn frame(&self, device: &Mac, master: &Mac, index: usize) -> [u8; RF_DATA] {
        let mut f = [0; RF_DATA];
        f[0] = RF_SELECT;
        f[1] = RF_SET_RGB;
        f[2..8].copy_from_slice(device);
        f[8..14].copy_from_slice(master);
        f[14..18].copy_from_slice(&self.effect);
        f[18] = index as u8;
        f[19] = self.chunks() as u8;
        if index == 0 {
            f[20..24].copy_from_slice(&(self.compressed.len() as u32).to_be_bytes());
            f[25..27].copy_from_slice(&self.frame_count.to_be_bytes());
            f[27] = self.led_count;
            f[32..34].copy_from_slice(&self.interval_ticks.to_be_bytes());
            f[34] = self.interval_fraction;
            // 35-39: no inner layer (sub-frame interval, matching flag, sub-frames).
        } else {
            let start = (index - 1) * UPLOAD_CHUNK;
            let data = &self.compressed[start..self.compressed.len().min(start + UPLOAD_CHUNK)];
            f[20..20 + data.len()].copy_from_slice(data);
        }
        f
    }
}

/// Which dongle a packet goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dongle {
    Tx,
    Rx,
}

/// A message the driver may send; [`gate`] checks it and makes its packets.
#[derive(Clone, Copy, Debug)]
pub enum Outgoing<'a> {
    /// To the transmitter: the master query, working on `channel`.
    MasterQuery { channel: u8 },
    /// To the receiver: the device list, `pages` pages of it.
    List { pages: u8 },
    /// To the transmitter: one RF frame, to the device at receiver slot `rx` on
    /// `channel` ([`BROADCAST`] for the clock).
    Rf {
        frame: &'a [u8; RF_DATA],
        channel: u8,
        rx: u8,
    },
    /// To the transmitter: lian-li-linux's bind frame for a device bound to this
    /// master that reports another channel or a slot L-Connect never hands out,
    /// broadcast on `channel` (the one it reports, then the controller's):
    /// a speed frame ([`speed_frame`]) naming the slot and channel it goes back
    /// to. The only frame Candela sends that moves a device; nothing is saved.
    Rebind { frame: &'a [u8; RF_DATA], channel: u8 },
}

/// The most chunks one lighting upload has, its descriptor included.
const MAX_CHUNKS: usize = MAX_COMPRESSED.div_ceil(UPLOAD_CHUNK) + 1;
/// The slowest pump timer either water block's table gives (the LCD-S at
/// 1600 rpm): a larger one would run the pump below its floor.
pub const SLOWEST_PUMP_TIMER: u16 = 1590;

/// The allow-list, checked right before the driver's one write: the dongle and
/// the USB packets of `out` when it is one of the messages Candela sends, as it
/// builds them; otherwise why not. It lets through:
/// - the master query, on a channel L-Connect works on (1-39);
/// - the device-list request, for 1 to [`MAX_PAGES`] pages;
/// - RF frames on such a channel: the clock broadcast exactly as
///   [`clock_frame`] makes it; and, to a device at a receiver slot L-Connect hands
///   out (1-13), the speed frame restating the device's binding exactly (its
///   slot and channel, a bind index other than 0) with PWMs of 0 or at least
///   [`LOWEST_PWM`], lighting uploads as [`Upload`] makes them, and a water
///   block's parameter frame with Candela's parameter block ([`aio_params`]) and
///   a pump timer no slower than [`SLOWEST_PUMP_TIMER`].
///
/// - the rebind ([`Outgoing::Rebind`]): broadcast on such a channel, a speed frame
///   to a device of this master (both addresses set) naming a slot L-Connect
///   hands out and a channel it works on, a bind index other than 0, PWMs as
///   above.
///
/// Nothing else: no other RF command (flash commits, unbinding, other binding
/// changes, motherboard sync, screen commands: [`NEVER_SENT`] in the tests), no
/// dongle reset, no other USB command to either dongle.
pub fn gate(out: &Outgoing) -> Result<(Dongle, Vec<[u8; PACKET]>), String> {
    match *out {
        Outgoing::MasterQuery { channel } => {
            if !valid_channel(channel) {
                return Err(format!("a master query for channel {channel}"));
            }
            Ok((Dongle::Tx, vec![master_query(channel)]))
        }
        Outgoing::List { pages } => {
            if !(1..=MAX_PAGES).contains(&pages) {
                return Err(format!("a device-list request for {pages} pages"));
            }
            Ok((Dongle::Rx, vec![list_request(pages)]))
        }
        Outgoing::Rf { frame, channel, rx } => {
            check_rf(frame, channel, rx)?;
            Ok((Dongle::Tx, rf_packets(frame, channel, rx).to_vec()))
        }
        Outgoing::Rebind { frame, channel } => {
            check_rebind(frame, channel)?;
            Ok((Dongle::Tx, rf_packets(frame, channel, BROADCAST).to_vec()))
        }
    }
}

/// [`gate`]'s rules for a rebind.
fn check_rebind(f: &[u8; RF_DATA], channel: u8) -> Result<(), String> {
    let zero = |at: std::ops::Range<usize>| f[at].iter().all(|&b| b == 0);
    if !valid_channel(channel) {
        return Err(format!("a rebind on channel {channel}"));
    }
    if f[..2] != [RF_SELECT, RF_PWM] {
        return Err("a rebind other than a speed frame".into());
    }
    if zero(2..8) || zero(8..14) {
        return Err("a rebind without both addresses".into());
    }
    if !valid_slot(f[14]) || !valid_channel(f[15]) || f[16] == 0 {
        return Err(format!(
            "a rebind to slot {}, channel {}, bind index {} (0 unbinds)",
            f[14], f[15], f[16]
        ));
    }
    if f[17..21].iter().any(|&p| p != 0 && p < LOWEST_PWM) {
        return Err(format!("a rebind with PWMs {:?}, below every floor", &f[17..21]));
    }
    if !zero(21..RF_DATA) {
        return Err("a rebind with more than four PWMs".into());
    }
    Ok(())
}

/// [`gate`]'s rules for an RF frame.
fn check_rf(f: &[u8; RF_DATA], channel: u8, rx: u8) -> Result<(), String> {
    let cmd = f[1];
    if !valid_channel(channel) {
        return Err(format!("RF command {cmd:#04x} on channel {channel}"));
    }
    if f[0] != RF_SELECT {
        return Err(format!("an RF frame starting {:#04x}", f[0]));
    }
    let zero = |at: std::ops::Range<usize>| f[at].iter().all(|&b| b == 0);
    if zero(8..14) {
        return Err(format!("RF command {cmd:#04x} without the master's address"));
    }
    if cmd == RF_CLOCK {
        let master: Mac = f[8..14].try_into().unwrap_or_default();
        return if rx == BROADCAST && *f == clock_frame(&master, channel) {
            Ok(())
        } else {
            Err("a clock frame other than the clock broadcast".into())
        };
    }
    if !valid_slot(rx) || zero(2..8) {
        return Err(format!("RF command {cmd:#04x} to receiver slot {rx}, or to no device"));
    }
    // A speed or parameter frame names the device's slot and channel: the ones
    // it reports, which the packets go out on, so it never moves.
    let restates = (f[14], f[15]) == (rx, channel) && f[16] != 0;
    match cmd {
        RF_PWM => {
            if !restates {
                return Err("a speed frame that would move or unbind its device".into());
            }
            if f[17..21].iter().any(|&p| p != 0 && p < LOWEST_PWM) {
                return Err(format!(
                    "a speed frame with PWMs {:?}, below every floor (6 hands the fans to the motherboard)",
                    &f[17..21]
                ));
            }
            if !zero(21..RF_DATA) {
                return Err("a speed frame with more than four PWMs".into());
            }
        }
        RF_SET_RGB => {
            let (index, chunks) = (usize::from(f[18]), usize::from(f[19]));
            if f[14] & 0x80 == 0 || !(2..=MAX_CHUNKS).contains(&chunks) || index >= chunks {
                return Err("a lighting chunk other than an upload's".into());
            }
            if index == 0 {
                let len = u32::from_be_bytes([f[20], f[21], f[22], f[23]]) as usize;
                let frames = usize::from(u16::from_be_bytes([f[25], f[26]]));
                let made = (1..=MAX_COMPRESSED).contains(&len)
                    && len.div_ceil(UPLOAD_CHUNK) + 1 == chunks
                    && (1..=MAX_FRAMES).contains(&frames)
                    && f[24] == 0
                    && f[27] > 0
                    && zero(28..32)
                    && zero(35..RF_DATA);
                if !made {
                    return Err("a lighting descriptor other than an upload's".into());
                }
            }
        }
        RF_AIO_PARAMS => {
            let at = AIO_PARAMS_AT;
            let timer = u16::from_be_bytes([f[at + 28], f[at + 29]]);
            if !restates || f[17] != 0 {
                return Err("a parameter frame that would move its device".into());
            }
            if f[at..at + AIO_PARAMS_LEN] != aio_params(timer) || !zero(at + AIO_PARAMS_LEN..RF_DATA) {
                return Err("a parameter block other than Candela's".into());
            }
            if timer > SLOWEST_PUMP_TIMER {
                return Err(format!("a pump timer of {timer}, below the pump's floor"));
            }
        }
        _ => return Err(format!("RF command {cmd:#04x} is not one Candela sends")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A record as the receiver sends it.
    pub(crate) fn record_bytes(
        mac: Mac,
        master: Mac,
        channel: u8,
        rx: u8,
        fans_raw: u8,
        types: [u8; 4],
    ) -> [u8; RECORD_LEN] {
        let mut r = [0; RECORD_LEN];
        r[..6].copy_from_slice(&mac);
        r[6..12].copy_from_slice(&master);
        r[12] = channel;
        r[13] = rx;
        r[19] = fans_raw;
        r[24..28].copy_from_slice(&types);
        r[41] = RECORD_MARKER;
        r
    }

    #[test]
    fn records_parse_like_lian_li_linux() {
        // lian-li-linux `fan_speed.rs` test device: ch 8, rx 2, 3 fans.
        let mut r = record_bytes([1, 2, 3, 4, 5, 6], [9; 6], 8, 2, 3, [36, 36, 36, 0]);
        r[20..24].copy_from_slice(&[0x81, 2, 3, 4]);
        // RPM high nibbles carry flags (bit 6 of slot 0: motherboard light sync).
        r[28..36].copy_from_slice(&[0x44, 0xB0, 0x14, 0xB0, 0xF4, 0xA6, 0, 0]);
        r[36..40].copy_from_slice(&[76, 76, 76, 0]);
        let rec = parse_record(&r).unwrap();
        assert_eq!((rec.channel, rec.rx, rec.fans, rec.right), (8, 2, 3, false));
        assert_eq!(rec.rpm, [0x4B0, 0x4B0, 0x4A6, 0]);
        assert_eq!(rec.pwm, [76, 76, 76, 0]);
        assert!(rec.mb_light && rec.is_sl_inf() && rec.bound_to(&[9; 6]) && rec.valid_address());
        assert_eq!(rec.effect, [0x81, 2, 3, 4]);
        // 10 and more: the receiver is on the right.
        let right = parse_record(&record_bytes([1; 6], [9; 6], 8, 2, 13, [37; 4])).unwrap();
        assert_eq!((right.fans, right.right), (3, true));
        // No marker, a zero address: not records.
        let mut bad = r;
        bad[41] = 0;
        assert!(parse_record(&bad).is_none());
        assert!(parse_record(&record_bytes([0; 6], [9; 6], 8, 2, 3, [36; 4])).is_none());
        // Other families and odd addresses.
        assert!(
            !parse_record(&record_bytes([1; 6], [9; 6], 8, 2, 3, [20; 4]))
                .unwrap()
                .is_sl_inf()
        );
        assert!(
            !parse_record(&record_bytes([1; 6], [9; 6], 0x52, 0x48, 3, [36; 4]))
                .unwrap()
                .valid_address()
        );
        assert!(
            !parse_record(&record_bytes([1; 6], [0; 6], 8, 2, 3, [36; 4]))
                .unwrap()
                .bound_to(&[0; 6])
        );
    }

    #[test]
    fn a_stopped_fan_in_a_group_shows_as_its_speed() {
        let mut r = record_bytes([1; 6], [9; 6], 8, 2, 3, [36, 36, 36, 0]);
        // Three fans, the second at 0; the empty fourth slot doesn't count.
        r[28..36].copy_from_slice(&[0x04, 0xB0, 0, 0, 0x04, 0xA6, 0, 0]);
        assert_eq!(parse_record(&r).unwrap().slowest_fan(), 0);
        r[30..32].copy_from_slice(&[0x04, 0x9C]);
        assert_eq!(parse_record(&r).unwrap().slowest_fan(), 0x49C, "all turn: no false alarm");
        // A water block: three fans and the pump in slot 3, which is left out.
        let mut wb = record_bytes([1; 6], [9; 6], 8, 2, 3, [0; 4]);
        wb[18] = 10;
        wb[28..36].copy_from_slice(&[0x04, 0xB0, 0x04, 0xB0, 0, 0, 0x0B, 0xB8]);
        assert_eq!(parse_record(&wb).unwrap().slowest_fan(), 0);
        wb[32..34].copy_from_slice(&[0x04, 0x9C]);
        wb[34..36].copy_from_slice(&[0, 0]);
        assert_eq!(parse_record(&wb).unwrap().slowest_fan(), 0x49C, "a still pump isn't a fan");
    }

    #[test]
    fn the_list_carries_devices_and_masters() {
        let mut reply = vec![USB_SEND_RF, 3, 0x80, 0x12];
        reply.extend(record_bytes([1; 6], [9; 6], 8, 1, 3, [36; 4]));
        let mut master = record_bytes([9; 6], [0; 6], 8, 0, 0, [0; 4]);
        master[18] = TYPE_MASTER;
        reply.extend(master);
        reply.extend(record_bytes([2; 6], [7; 6], 12, 1, 2, [28; 4]));
        let list = parse_list(&reply, 1).unwrap();
        assert_eq!(list.total, 3);
        assert_eq!(
            list.records.iter().map(|r| r.mac).collect::<Vec<_>>(),
            [[1; 6], [2; 6]]
        );
        assert_eq!(list.masters, [([9; 6], 8)]);
        assert_eq!(list.pages(), 1);
        assert!(parse_list(&reply[..50], 1).is_err(), "cut short");
        assert!(parse_list(&[0x11, 0, 0, 0], 1).is_err(), "wrong echo");
        // More devices than the pages asked for: only those pages are read.
        let mut many = vec![USB_SEND_RF, 25, 0, 0];
        for i in 0..10u8 {
            many.extend(record_bytes([i + 1; 6], [9; 6], 8, 1, 1, [36; 4]));
        }
        let list = parse_list(&many, 1).unwrap();
        assert_eq!((list.records.len(), list.pages()), (10, 3));
    }

    #[test]
    fn list_replies_are_checked_like_lian_li_linux() {
        // lian-li-linux `receiver_total_bootstraps_followup_pages_without_known_devices`.
        let mut first = vec![0u8; 4 + 10 * RECORD_LEN];
        first[0] = USB_SEND_RF;
        first[1] = 23;
        let list = parse_list(&first, 1).unwrap();
        assert_eq!(list.pages(), 3);
        assert!(
            parse_list(&first, 3).is_err(),
            "three pages need 23 records"
        );
        first.resize(4 + 23 * RECORD_LEN, 0);
        assert!(parse_list(&first, 3).is_ok());
        let pages = |total: u8| {
            List {
                total,
                ..Default::default()
            }
            .pages()
        };
        assert_eq!((pages(0), pages(255)), (1, 26));
        // `empty_scan_is_healthy_but_silence_wrong_echo_and_truncation_are_errors`.
        assert!(
            parse_list(&[0x10, 0, 0x80, 0], 1)
                .unwrap()
                .records
                .is_empty()
        );
        assert!(parse_list(&[], 1).is_err());
        assert!(parse_list(&[0x10, 0, 0], 1).is_err());
        assert!(parse_list(&[0x11, 0, 0, 0], 1).is_err());
        assert!(parse_list(&[0x10, 1, 0, 0], 1).is_err());
    }

    #[test]
    fn latched_receiver_slots_are_not_valid_addresses() {
        // lian-li-linux `out_of_range_rx_is_not_adopted`: slots 1-13 only; the values
        // seen on hardware (CPU temperatures latched from a clock broadcast) are not.
        let with_rx =
            |rx: u8| parse_record(&record_bytes([1; 6], [9; 6], 8, rx, 1, [36; 4])).unwrap();
        assert!(with_rx(1).valid_address() && with_rx(13).valid_address());
        assert!(!with_rx(0).valid_address() && !with_rx(14).valid_address());
        for observed in [40u8, 41, 42, 44, 49, 61, 62, 64, 67, 71] {
            assert!(!with_rx(observed).valid_address(), "rx={observed}");
        }
        // `parse_rejects_only_zero_mac`: an odd slot still parses (it proves the
        // device is alive), only a zero address doesn't.
        let mut buf = [0u8; RECORD_LEN];
        buf[41] = RECORD_MARKER;
        assert!(parse_record(&buf).is_none());
        buf[0..6].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
        buf[13] = 15;
        assert!(parse_record(&buf).is_some());
    }

    #[test]
    fn master_replies_are_checked() {
        let mut reply = [0u8; PACKET];
        reply[..13].copy_from_slice(&[0x11, 1, 2, 3, 4, 5, 6, 0x12, 0x34, 0x56, 0x78, 0x01, 0x07]);
        let m = parse_master_reply(&reply).unwrap();
        assert_eq!(
            (m.mac, m.clock, m.firmware),
            ([1, 2, 3, 4, 5, 6], 0x1234_5678, 0x107)
        );
        // lian-li-linux's rejections: no clock, a zero address, short, wrong echo.
        let mut stopped = reply;
        stopped[7..11].fill(0);
        assert!(parse_master_reply(&stopped).is_none());
        let mut zero = reply;
        zero[1..7].fill(0);
        assert!(parse_master_reply(&zero).is_none());
        assert!(parse_master_reply(&reply[..12]).is_none());
        let mut echo = reply;
        echo[0] = 0x10;
        assert!(parse_master_reply(&echo).is_none());
        assert_eq!(&master_query(8)[..2], &[0x11, 8]);
        assert!(master_query(8)[2..].iter().all(|&b| b == 0));
        assert_eq!(&list_request(0)[..2], &[0x10, 1]);
    }

    #[test]
    fn speed_frames_match_lian_li_linux() {
        // lian-li-linux `hardware_sync_packet_preserves_all_four_sentinels` with
        // ordinary PWMs: device 01..06, master 09.., rx 2, channel 8, index 3.
        let f = speed_frame(&[1, 2, 3, 4, 5, 6], &[9; 6], 2, 8, 3, [100, 100, 100, 0]).unwrap();
        assert_eq!(
            &f[..21],
            &[
                0x12, 0x10, 1, 2, 3, 4, 5, 6, 9, 9, 9, 9, 9, 9, 2, 8, 3, 100, 100, 100, 0
            ]
        );
        assert!(f[21..].iter().all(|&b| b == 0));
        let packets = rf_packets(&f, 8, 2);
        assert_eq!(&packets[0][..4], &[0x10, 0, 8, 2]);
        assert_eq!(&packets[3][..4], &[0x10, 3, 8, 2]);
        assert_eq!(&packets[0][4..25], &f[..21]);
        assert_eq!(&packets[3][4..], &f[180..]);
    }

    #[test]
    fn a_bind_index_of_zero_has_no_frame() {
        // 0 unbinds the device.
        assert!(speed_frame(&[1; 6], &[9; 6], 2, 8, 0, [100; 4]).is_none());
    }

    #[test]
    fn the_clock_never_carries_figures_in_addressing_bytes() {
        // lian-li-linux `master_clock_never_puts_sensor_data_in_addressing_bytes`.
        let f = clock_frame(&[1, 2, 3, 4, 5, 6], 8);
        assert_eq!(&f[..14], &[0x12, 0x14, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(&f[14..21], &[0x14, 8, 0x14, 128, 128, 128, 128]);
        assert!(f[21..64].iter().all(|&b| b == 0x14));
        assert!(f[64..].iter().all(|&b| b == 0));
        assert_eq!(&rf_packets(&f, 8, BROADCAST)[2][..4], &[0x10, 2, 8, 0xFF]);
    }

    /// The owner's fans, twice: a group that takes the clock broadcast's bytes
    /// for a speed frame's. It stays on the controller's channel, at a slot the
    /// driver knows for wrong, and its fans keep turning.
    #[test]
    fn a_fan_that_takes_the_clocks_bytes_for_its_own_stays_in_reach_and_turns() {
        for channel in 1..=39 {
            let f = clock_frame(&[9; 6], channel);
            assert_eq!(f[15], channel, "still on the controller's channel");
            assert!(!valid_slot(f[14]), "noticed, and put back");
            assert_ne!(f[16], 0, "not unbound");
            // Far above the highest floor (SL V3: 14 %).
            assert!(f[17..21].iter().all(|&p| p >= pwm_for(50.0, 14)), "{:?}", &f[17..21]);
        }
    }

    #[test]
    fn duties_follow_l_connects_floor_and_never_reach_zero() {
        // L-Connect's Map(duty, 0, 100, 0, 255), truncated, floor 11 %.
        let sl_inf = |d: f32| pwm_for(d, SL_INF_MIN_DUTY);
        assert_eq!(sl_inf(100.0), 255);
        assert_eq!(sl_inf(50.0), 127);
        assert_eq!(sl_inf(11.0), 28);
        assert_eq!(sl_inf(30.0), 76);
        // Below the floor, 0 included: the floor, never 0 or the motherboard's 6.
        for d in [0.0, -5.0, 1.0, 5.0, 10.9] {
            assert_eq!(sl_inf(d), 28, "{d} %");
        }
        assert_eq!(sl_inf(250.0), 255);
        assert_eq!(sl_inf(f32::NAN), 255, "unknown means full speed");
        assert!((0..=1000).map(|d| sl_inf(d as f32 / 10.0)).all(|p| p >= 28));
        assert_eq!(slot_pwms(76, 3), [76, 76, 76, 0]);
        assert_eq!(slot_pwms(200, 4), [200; 4]);
        // The other floors, truncated as lian-li-linux truncates them: SL V3 14 %
        // is 35 (`normal_pwm_retains_stop_floors_filters_and_slot_order` raises
        // its 1 to 35), 10 % is 25. No floor goes below 10 %.
        assert_eq!((pwm_for(0.0, 14), pwm_for(1.0, 14), pwm_for(100.0, 14)), (35, 35, 255));
        assert_eq!((pwm_for(0.0, 10), pwm_for(10.0, 10)), (25, LOWEST_PWM));
        assert_eq!(pwm_for(0.0, 0), LOWEST_PWM);
        assert!((0..=1000).all(|d| pwm_for(d as f32 / 10.0, 0) >= LOWEST_PWM));
    }

    #[test]
    fn a_water_blocks_fourth_slot_is_its_pumps() {
        // lian-li-linux: fans 0-2 get the duty, the pump slot keeps 128.
        assert_eq!(water_block_pwms(76, 3), [76, 76, 76, PUMP_SLOT_PWM]);
        assert_eq!(water_block_pwms(76, 2), [76, 76, 0, 128]);
        assert_eq!(water_block_pwms(76, 0), [0, 0, 0, 128]);
        // A fourth fan reporting there takes the slot, as in lian-li-linux.
        assert_eq!(water_block_pwms(255, 4), [255; 4]);
    }

    #[test]
    fn the_pump_frame_is_lian_li_linuxs_with_its_default_screen_settings() {
        // lian-li-linux `set_aio_params` and `build_aio_param` (default `AioConfig`,
        // no sensors): device 01..06, master 09.., rx 2, channel 8, index 3.
        let timer = 840;
        let f = pump_frame(&[1, 2, 3, 4, 5, 6], &[9; 6], 2, 8, 3, timer).unwrap();
        assert_eq!(&f[..18], &[0x12, 0x21, 1, 2, 3, 4, 5, 6, 9, 9, 9, 9, 9, 9, 2, 8, 3, 0]);
        let p = &f[18..50];
        assert_eq!(&p[..13], &[0, 0, 0, 0, 0, 0, 3, 1, 0, 0, 0, 0, 0]);
        assert_eq!(&p[13..25], &[0xFF; 12], "white, alpha first, three times");
        assert_eq!(&p[25..32], &[80, 1, 0, 0x03, 0x48, 0, 0]);
        assert!(f[50..].iter().all(|&b| b == 0));
        assert_eq!(aio_params(timer), *<&[u8; 32]>::try_from(p).unwrap());
        assert!(pump_frame(&[1; 6], &[9; 6], 2, 8, 0, timer).is_none(), "index 0");
    }

    #[test]
    fn coolant_comes_from_water_blocks_only() {
        let mut r = record_bytes([1; 6], [9; 6], 8, 2, 2, [41, 41, 0, 31]);
        assert_eq!(parse_record(&r).unwrap().coolant(), None, "a fan group");
        r[18] = 10;
        assert_eq!(parse_record(&r).unwrap().coolant(), Some(31));
        r[18] = 11;
        r[27] = 0;
        assert_eq!(parse_record(&r).unwrap().coolant(), None, "none reported");
    }

    /// An upload's frames as Candela sends them.
    fn upload_frames() -> Vec<[u8; RF_DATA]> {
        let raw: Vec<u8> = (0..300u32).map(|i| (i * 7) as u8).collect();
        let up = Upload::new(&raw).unwrap();
        (0..up.chunks()).map(|i| up.frame(&[1; 6], &[9; 6], i)).collect()
    }

    /// Every message the driver builds goes through, as exactly its packets.
    #[test]
    fn the_gate_lets_candelas_messages_through() {
        let rf = |frame: &[u8; RF_DATA], rx| gate(&Outgoing::Rf { frame, channel: 8, rx });
        let (to, packets) = gate(&Outgoing::MasterQuery { channel: 8 }).unwrap();
        assert_eq!((to, packets), (Dongle::Tx, vec![master_query(8)]));
        let (to, packets) = gate(&Outgoing::List { pages: 3 }).unwrap();
        assert_eq!((to, packets), (Dongle::Rx, vec![list_request(3)]));
        let clock = clock_frame(&[9; 6], 8);
        assert_eq!(rf(&clock, BROADCAST).unwrap(), (Dongle::Tx, rf_packets(&clock, 8, BROADCAST).to_vec()));
        for pwm in [[28, 28, 28, 0], [35; 4], [25, 25, 0, 128], [152, 152, 0, 0]] {
            let f = speed_frame(&[1; 6], &[9; 6], 2, 8, 1, pwm).unwrap();
            assert_eq!(rf(&f, 2).unwrap().1, rf_packets(&f, 8, 2).to_vec());
        }
        for f in upload_frames() {
            assert!(rf(&f, 2).is_ok());
        }
        for timer in [0, 10, 840, 1500, SLOWEST_PUMP_TIMER] {
            assert!(rf(&pump_frame(&[1; 6], &[9; 6], 2, 8, 4, timer).unwrap(), 2).is_ok());
        }
    }

    /// The rebind: lian-li-linux's bind frame (`build_bind_packet`, its test
    /// `bind_packet_preserves_separate_rx_and_sensor_group_index`), byte for byte,
    /// broadcast on the channel the device reports; never an unbind, a slot or
    /// channel L-Connect doesn't use, a frame without both addresses, another
    /// command, or the flash commit.
    #[test]
    fn a_rebind_is_lian_li_linuxs_bind_frame_broadcast() {
        let f = speed_frame(&[1, 2, 3, 4, 5, 6], &[9; 6], 7, 8, 2, [100, 150, 200, 0]).unwrap();
        assert_eq!(&f[..21], &[0x12, 0x10, 1, 2, 3, 4, 5, 6, 9, 9, 9, 9, 9, 9, 7, 8, 2, 100, 150, 200, 0]);
        let (to, packets) = gate(&Outgoing::Rebind { frame: &f, channel: 20 }).unwrap();
        assert_eq!(to, Dongle::Tx);
        assert_eq!(packets, rf_packets(&f, 20, BROADCAST).to_vec());
        assert!(packets.iter().all(|p| p[2..4] == [20, BROADCAST]), "on the channel it reports, to everyone");
        let rebind = |f: &[u8; RF_DATA], channel| gate(&Outgoing::Rebind { frame: f, channel }).is_err();
        let changed = |at: usize, v: u8| {
            let mut g = f;
            g[at] = v;
            g
        };
        // Unbinding (index 0, or slot 0 and no master), odd slots and channels.
        assert!(rebind(&changed(16, 0), 20));
        assert!(rebind(&changed(14, 0), 20) && rebind(&changed(14, 14), 20) && rebind(&changed(14, 0x14), 20));
        assert!(rebind(&changed(15, 0), 20) && rebind(&changed(15, 40), 20));
        let mut unbind = f;
        unbind[8..14].fill(0);
        unbind[14] = 0;
        unbind[16] = 0;
        assert!(rebind(&unbind, 20));
        let mut nobody = f;
        nobody[2..8].fill(0);
        assert!(rebind(&nobody, 20));
        // On a channel no dongle works on, PWMs below every floor, a fifth slot.
        assert!(rebind(&f, 0) && rebind(&f, 200));
        assert!(rebind(&changed(17, 6), 20) && rebind(&changed(21, 1), 20));
        // Any other command, the flash commit above all.
        for cmd in (0..=255u8).filter(|&c| c != RF_PWM) {
            assert!(rebind(&changed(1, cmd), 20), "{cmd:#04x}");
        }
        assert!(rebind(&changed(1, RF_SAVE_CONFIG), 8));
        // And never as an addressed frame: that one only restates a binding.
        assert!(gate(&Outgoing::Rf { frame: &f, channel: 8, rx: 2 }).is_err());
    }

    /// Nothing else gets out: every other RF command, every changed byte that
    /// would move, unbind, hand over or slow down a device, other addresses.
    #[test]
    fn the_gate_stops_everything_else() {
        let rf = |frame: &[u8; RF_DATA], channel, rx| gate(&Outgoing::Rf { frame, channel, rx }).is_err();
        // Every command but the four, even with a well-formed rest.
        let speed = speed_frame(&[1; 6], &[9; 6], 2, 8, 1, [100; 4]).unwrap();
        for cmd in 0..=255u8 {
            if [RF_PWM, RF_CLOCK, RF_SET_RGB, RF_AIO_PARAMS].contains(&cmd) {
                continue;
            }
            let mut f = speed;
            f[1] = cmd;
            assert!(rf(&f, 8, 2), "{cmd:#04x}");
        }
        for cmd in NEVER_SENT {
            assert!(![RF_PWM, RF_CLOCK, RF_SET_RGB, RF_AIO_PARAMS].contains(&cmd));
        }
        // Speeds: bind index 0 (unbinds), another slot or channel (moves), the
        // motherboard's 6 and anything else below the lowest floor, a fifth slot.
        let changed = |at: usize, v: u8| {
            let mut f = speed;
            f[at] = v;
            f
        };
        assert!(rf(&changed(16, 0), 8, 2));
        assert!(rf(&changed(14, 3), 8, 2) && rf(&changed(15, 9), 8, 2));
        for p in [1, 6, 12, 24] {
            assert!(rf(&changed(17, p), 8, 2), "PWM {p}");
        }
        assert!(rf(&changed(21, 100), 8, 2));
        // Addressed frames to a broadcast, an odd slot or channel, or no device.
        assert!(rf(&speed, 8, BROADCAST) && rf(&speed, 8, 0) && rf(&speed, 8, 14));
        assert!(rf(&speed, 40, 2) && rf(&speed, 0, 2));
        let mut nobody = speed;
        nobody[2..8].fill(0);
        assert!(rf(&nobody, 8, 2));
        let mut no_master = speed;
        no_master[8..14].fill(0);
        assert!(rf(&no_master, 8, 2));
        // The clock: only to everyone, only as made.
        let clock = clock_frame(&[9; 6], 8);
        assert!(rf(&clock, 8, 2));
        assert!(rf(&clock, 9, BROADCAST), "naming another channel than it goes out on");
        let mut figures = clock;
        figures[20] = 55;
        assert!(rf(&figures, 8, BROADCAST));
        // Lighting: an effect identity a device could take for a slot, odd chunks.
        let frames = upload_frames();
        let mut low = frames[1];
        low[14] &= 0x7F;
        assert!(rf(&low, 8, 2));
        let mut past = frames[1];
        past[18] = past[19];
        assert!(rf(&past, 8, 2));
        let mut extra = frames[0];
        extra[40] = 1;
        assert!(rf(&extra, 8, 2));
        // The pump: another parameter block (a theme, brightness), a timer below
        // the floor, a move.
        let pump = pump_frame(&[1; 6], &[9; 6], 2, 8, 4, 840).unwrap();
        for (at, v) in [(18 + 27, 3), (18 + 25, 100), (18 + 30, 1), (18, 50), (17, 7), (16, 0), (14, 5)] {
            let mut f = pump;
            f[at] = v;
            assert!(rf(&f, 8, 2), "byte {at} = {v}");
        }
        let slow = pump_frame(&[1; 6], &[9; 6], 2, 8, 4, SLOWEST_PUMP_TIMER + 1).unwrap();
        assert!(rf(&slow, 8, 2));
        // USB: queries on odd channels, list requests past the cap.
        assert!(gate(&Outgoing::MasterQuery { channel: 0 }).is_err());
        assert!(gate(&Outgoing::MasterQuery { channel: 40 }).is_err());
        assert!(gate(&Outgoing::List { pages: 0 }).is_err());
        assert!(gate(&Outgoing::List { pages: MAX_PAGES + 1 }).is_err());
    }

    #[test]
    fn frames_go_out_rgb_with_right_attached_fans_reversed() {
        let colors: Vec<Rgb> = (0..88).map(|i| Rgb::new(i as u8, 100, 200)).collect();
        let left = frame_bytes(&colors, SL_INF_LEDS, false);
        assert_eq!(left.len(), 264);
        assert_eq!(&left[..6], &[0, 100, 200, 1, 100, 200]);
        // lian-li-linux `reverses_fans_within_each_frame_without_reversing_time`:
        // the fans swap, each fan's LEDs keep their order.
        let right = frame_bytes(&colors, SL_INF_LEDS, true);
        assert_eq!(&right[..3], &[44, 100, 200]);
        assert_eq!(&right[132..135], &[0, 100, 200]);
        assert_eq!(&right[129..132], &[87, 100, 200]);
        // Another fan type: its own LEDs per fan, three fans of 26.
        let colors: Vec<Rgb> = (0..78).map(|i| Rgb::new(i as u8, 0, 0)).collect();
        let right = frame_bytes(&colors, 26, true);
        assert_eq!(right.len(), 78 * 3);
        let reds: Vec<u8> = right.iter().step_by(3).copied().collect();
        assert_eq!(
            (reds[0], reds[25], reds[26], reds[52], reds[77]),
            (52, 77, 26, 0, 25)
        );
        assert_eq!(
            frame_bytes(&colors, 26, false),
            colors
                .iter()
                .flat_map(|c| [c.r, c.g, c.b])
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn fan_groups_are_told_by_their_first_fan() {
        let rec = |fans: u8, types: [u8; 4]| {
            parse_record(&record_bytes([1; 6], [9; 6], 8, 2, fans, types)).unwrap()
        };
        let cl = rec(3, [42, 42, 42, 0]);
        assert!(cl.is_fan_group() && !cl.is_sl_inf());
        assert_eq!((cl.fan_type(), cl.mixed_types()), (42, None));
        // The first fan decides; the slots in use say whether they differ.
        let mixed = rec(3, [36, 42, 36, 0]);
        assert!(mixed.is_sl_inf());
        assert_eq!(mixed.mixed_types(), Some(vec![36, 42, 36]));
        assert_eq!(
            rec(2, [36, 36, 42, 42]).mixed_types(),
            None,
            "unused slots don't count"
        );
        assert_eq!(
            rec(12, [37, 36, 0, 0]).mixed_types(),
            Some(vec![37, 36]),
            "receiver on the right"
        );
        // No fans, or not a fan group: neither.
        assert!(!rec(0, [36; 4]).is_fan_group());
        let mut strip = record_bytes([1; 6], [9; 6], 8, 2, 1, [36; 4]);
        strip[18] = 3;
        assert!(!parse_record(&strip).unwrap().is_fan_group());
    }

    #[test]
    fn uploads_describe_their_payload_exactly() {
        // lian-li-linux `header_and_chunks_describe_exact_payload`, one frame.
        let raw: Vec<u8> = (0..176u32)
            .flat_map(|i| [(i * 7) as u8, (i * 3) as u8, 200])
            .collect();
        let up = Upload::new(&raw).unwrap();
        let header = up.frame(&[1; 6], &[2; 6], 0);
        assert_eq!(
            &header[..14],
            &[0x12, 0x20, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2]
        );
        assert_eq!(&header[14..18], &up.effect);
        assert_eq!(header[18], 0);
        assert_eq!(usize::from(header[19]), up.chunks());
        assert_eq!(
            u32::from_be_bytes(header[20..24].try_into().unwrap()) as usize,
            up.compressed.len()
        );
        // One frame of 176 LEDs, 50 ms = 80 RF ticks.
        assert_eq!(&header[24..28], &[0, 0, 1, 176]);
        assert_eq!(&header[32..35], &[0, 80, 0]);
        assert!(header[28..32].iter().chain(&header[35..]).all(|&b| b == 0));
        let mut joined = Vec::new();
        for index in 1..up.chunks() {
            let f = up.frame(&[1; 6], &[2; 6], index);
            assert_eq!(usize::from(f[18]), index);
            joined.extend_from_slice(&f[20..]);
        }
        joined.truncate(up.compressed.len());
        assert_eq!(joined, up.compressed);
        assert_eq!(
            super::super::tinyuz::decompress(&joined, raw.len()).unwrap(),
            raw
        );
        // The identity follows the content, with the high bit set.
        assert!(up.effect[0] & 0x80 != 0);
        assert_eq!(Upload::new(&raw).unwrap().effect, up.effect);
        let mut other = raw.clone();
        other[0] ^= 1;
        assert_ne!(Upload::new(&other).unwrap().effect, up.effect);
        // Salted: the same lighting under other identities, each its own.
        let salted: Vec<[u8; 4]> = (0..=255).map(|s| up.salted(s).effect).collect();
        assert_eq!(salted[0], up.effect);
        assert!(salted.iter().all(|e| e[0] & 0x80 != 0));
        assert!(salted[1..].iter().all(|e| *e != up.effect));
        assert_eq!(up.salted(7), Upload { effect: up.salted(7).effect, ..up.clone() });
        assert_eq!(up.salted(7).effect, up.salted(3).salted(7).effect);
        assert_ne!(up.salted(7).effect, up.salted(8).effect);
        assert!(
            Upload::new(&[]).is_err()
                && Upload::new(&[0; 256 * 3]).is_err()
                && Upload::new(&[0; 4]).is_err()
        );
    }

    #[test]
    fn effect_identities_never_form_a_valid_receiver_slot() {
        // lian-li-linux `leaked_effect_index_never_forms_a_valid_rx_slot`.
        for red in 0..=255u8 {
            let up = Upload::new(&[red, 0, 0].repeat(9)).unwrap();
            assert!(up.effect[0] >= 0x80);
        }
    }
}
