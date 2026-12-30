//! Lian Li UNI HUB SL-INF: the wired hub for UNI FAN SL-INF fans (`0cf2:a102`).
//!
//! The hub has four ports ("groups") of up to four daisy-chained fans. Each fan has
//! 20 addressable LEDs: an 8-LED ring under the blade hub and the 12-LED frame
//! strip (the bottom strip shows the top one's colours); port `g` drives the hub
//! rings of its fans on LED port `2g` and the frame strips on `2g + 1`, fan after
//! fan. The hub cannot report how many fans are attached, so the `fans_1` to
//! `fans_4` options set it, and every fan is a zone laid out like the real one
//! (see [`candela_core::products::lianli`]). Every report starts with report id
//! `0xE0`, and the hub never answers.
//!
//! # Live frames
//!
//! The fan count of a port (`[E0 10 60 g+1 n 00]`) goes out once, before the
//! port's first update and again when it changes, as L-Connect does (lian-li-linux
//! and FanControl.LianLi agree), not before every update as OpenRGB does. Then, fan
//! port after fan port, for its LED ports whose bytes changed since the last frame:
//! 1. `[E0 30+p R B G …]`: the changed rings' colours (353-byte output reports),
//! 2. `[E0 10+p 01 02 00 00]`: their static effects, which show them (7-byte feature
//!    reports, as L-Connect sends effects; see `protocol`),
//! 3. one pause (the `packet_gap` option, 15 ms by default: a report 5 to 10 ms
//!    after an effect report is measured to get lost, 15 ms to work), as the hub
//!    has no flow control.
//!
//! This is the sequence SignalRGB's plugin for this hub streams every frame
//! (`LianLi_SL_Infinity_V0.8.js`, WhirlwindFX: inner colours, outer colours, inner
//! apply, outer apply back to back, then `device.pause(12)` per fan port and 7 ms
//! per frame). OpenRGB pauses 5 ms after every packet instead and also resends the
//! fan count each time; lian-li-linux and L-Connect pace their one-off effect
//! uploads 15-20 ms apart, and neither streams live colours.
//!
//! The effect command is needed every frame: it is what makes the hub show a new
//! colour report (OpenRGB and SignalRGB send it with every update). Each ring is its
//! own report, so a fan port's two rings can't share one. Unchanged rings are
//! skipped.
//!
//! What a frame costs on Windows, all four ports changing: per port two colour
//! reports of about 6 ms each (353 bytes at 64 bytes per 1-ms USB frame), two
//! feature reports of about 1 ms and the 15 ms pause, so about 29 ms per port, 116
//! ms per frame: about 9 updates a second (12 ms pauses, SignalRGB's, made it about
//! 10, but lose reports; the old sequence, a 5 ms pause after each of
//! 16 output reports, took about 175 ms: under 6). The driver times its own writes
//! and the device notes give the estimate for this hub.
//!
//! Since a frame takes that long, the hub is slower than the service's render loop:
//! the service shows it the lighting for the moment each write goes out, and this
//! driver takes the lighting afresh before each fan port after the first
//! ([`Device::write_frame_fresh`]), so port 4 doesn't show lighting three ports'
//! time (78 ms) older than port 1 and the fans stay in step with other devices.
//!
//! A ring's effect report never goes out sooner than 35 ms after its last one:
//! OpenRGB merge request 3304 measured that 10 to 20 ms drops the second and 30 ms
//! works (`docs/protocols/lianli-uni-hub-slinf.md`, section 8). With two or more
//! fan ports a frame takes longer than that anyway; one port alone, at the 30
//! frames a second the service allows (33 ms apart), or a lowered packet pause,
//! could come round sooner, and then a dropped effect shows the ring's older
//! colours. The port waits out the rest and takes the lighting as it stands by
//! then. So one fan port tops out at about 28 updates a second.
//!
//! Nothing shorter than the 15 ms pause is known to be safe, and it can't be
//! found by measuring: the hub answers nothing about lighting, so a lost report
//! can't be read back (only seen). The `packet_gap` option stays the user's.
//!
//! Every 10 s while frames come, a debug line says what the updates cost: updates
//! a second that sent something, frames that came, rings sent and left out as
//! unchanged, colour and feature report times, time in pauses and in waits for a
//! ring's 35 ms, and the fan commands sent between updates.
//!
//! # Colour transfer
//!
//! Colour reports go on the hub's interrupt pipe by default, as L-Connect, SignalRGB
//! and OpenRGB send them. The `colour_transfer` option ("Colour transfer", off by
//! default) sends them as SET_REPORT requests on the control pipe instead
//! ([`HidIo::send_output_report`]), which can carry several 64-byte packets per
//! 1-ms USB frame where the full-speed interrupt pipe carries one: in theory about
//! 1-2 ms per report instead of 6. Whether the firmware takes colour reports that
//! way is unknown (nothing known sends them so); if the control pipe fails and the
//! same report then goes through on the interrupt pipe, the driver stays on the
//! interrupt pipe and says so in the device notes. On Windows every output report
//! is the interface's longest, 353 bytes, on either pipe: Windows refuses shorter
//! buffers (hidapi pads them for `WriteFile`; see `hid_util::WithInputReports` for
//! the control pipe). On Linux hidraw sends a report as long as it is given, and
//! lian-li-linux sends this hub only the bytes in use; this driver always sends
//! 353.
//!
//! The hub can't play an animation uploaded from the host (as the wireless fans
//! can, see `lianli_wireless`): it has only its fixed effects with a 4-colour palette
//! (L-Connect uploads those, never frames), so live colours are streamed, unless
//! one of those effects matches the lighting (next section).
//!
//! # Smooth built-in effects
//!
//! At about 7 updates a second (four fan ports) a slow breath shows as steps, and
//! SignalRGB's and OpenRGB's live modes are no faster. The hub's own effects are
//! smooth, as in L-Connect, because the hub animates them after one command. So
//! when the `builtin_effects` option ("Smooth built-in effects", on by default) is
//! on, a ring port whose lighting one of them matches runs it instead of live
//! frames:
//! - The service offers the hub one exact cycle of its lighting whenever that
//!   changes ([`Device::offer_cycle`], the engine's, as for the wireless fans; the
//!   hub says it [plays cycles](Device::plays_cycles) but still takes its live
//!   frames port by port, [`Device::frames_as_they_come`]). `builtin` looks at
//!   each LED port's part of it: one picture breathing is the hub's breathing
//!   (`02`, with the picture at its brightest as the port's colours); one fully
//!   saturated colour going round the wheel on the whole port its rainbow morph
//!   (`04`), colours spread along the port going round together its rainbow
//!   (`05`). No cycle (still lighting, sound, the screen, a flash drawn over it) or
//!   no match: live frames, as before.
//! - A ring that changes over goes out once: its colour report (breathing; empty
//!   for the rainbows, as at the hand-back), its effect report at the nearest of
//!   the hub's five speeds, then, once for all rings set, the frame latch
//!   `[E0 60 00 01]` (OpenRGB merge request 3304 sends it after animated effects).
//!   15 ms after every report; an effect report 35 ms after the ring's last and,
//!   after a static one, 100 ms (description, section 8). A changed colour, speed
//!   or brightness sends only the rings it changed again; an unchanged cycle
//!   offered again (its phase is looked at now and then) sends nothing.
//! - Live frames keep coming and are left out for those rings, but each is held up
//!   against the cycle: three in a row that don't follow it (something the service
//!   hasn't said yet) send every ring back to live frames. A ring back on live
//!   frames gets its colours and static effect with the next frame, so no ring is
//!   left on an effect: none of the effects used ties two rings together or
//!   merges ports (description, section 14, question 5).
//! - The speeds' real periods are unknown: `builtin::BREATH_S`, `RAINBOW_S` and
//!   `MORPH_S` are estimates, and a debug line says which step was chosen for
//!   which period. Lighting more than twice as slow or fast as the nearest step
//!   stays live.
//! - The hub runs the effect on its own clock: it is not in step with the other
//!   devices and drifts against them; the device notes say so. Its rainbows'
//!   brightness is the nearest hub level at or under the frames' and the per-LED
//!   cap (a mix of two full channels is R+G+B 510 at 100 %).
//! - `start` (after a pause, the sleep, a reconnect), a changed fan count, the
//!   Lighting option, the sleep's looks and `stop` all leave every ring on live
//!   frames (or on what they set) until the service offers a cycle again.
//!
//! [`Device::playback`] says what the hub runs by itself (the device page's
//! Update rate), and so does the 10-second debug line.
//!
//! # The hub's own effects
//!
//! The `mode` option ("Lighting") can instead set one of the hub's own effects, as
//! L-Connect does: the hub animates it itself, smoothly, but not in step with the
//! other devices, and live frames are ignored meanwhile. Like every option it only
//! reaches the hub while Candela has it (between `start` and `stop`): options
//! restored before `start` (a hub turned off, or paused for a game) send nothing,
//! and `start` shows the chosen effect, also after a pause handed the hub back to
//! its rainbow. Per LED port the colours
//! (one per LED for static and breathing, else a 4-colour palette per fan), then the
//! effect `[E0 10+p mode speed direction brightness]`, and once for all ports the
//! commit `[E0 60 00 01]`. Mode bytes from lian-li-linux (MIT), which marks the hub
//! as tested on hardware.
//!
//! # While the PC sleeps
//!
//! What the user chooses for the sleep goes out as the `mode` option sends it, so it
//! also works while the hub plays an effect of its own (which ignores frames): off,
//! or one of the hub's effects, from its working memory (the commit writes no
//! flash). Dimmed is the last frame darker, or the hub's own effect at a lower hub
//! brightness. The hub runs on the power supply's SATA power, which most PCs turn
//! off while they sleep or are off: the choice shows until then, and after signing
//! out.
//!
//! # Identity
//!
//! Every UNI hub reports the same USB serial number (FanControl.LianLi), so the
//! device id comes from the USB port (Linux) or the HID path (Windows) instead.
//!
//! # Power
//!
//! The hub dims colours by scaling RGB. OpenRGB caps R+G+B of every LED at 460,
//! probably the hub's power budget; the `led_limit` option sets this cap (460 at
//! most).
//!
//! # Handing back
//!
//! `stop` (and setting a port we drove to 0 fans) puts each of the port's LED ports
//! back on the hub's own rainbow effect, mode `05`, at medium speed and 75 % hub
//! brightness, which keeps every LED under the same power budget. OpenRGB and
//! lian-li-linux agree on the mode, speed and brightness bytes. This uses only the
//! effect command that every frame sends anyway, never the commit.
//!
//! # Motherboard passthrough
//!
//! While the hub's motherboard ARGB passthrough is on, it shows the motherboard
//! header's signal and ignores every lighting command; L-Connect writes its saved
//! switch at its start and after every resume, and other tools turn it on at
//! theirs. So `start` turns it off (`[E0 10 61 00]`, as OpenRGB's tested merge
//! requests do), and so does the first frame after [`Device::forget_shown`]: a
//! still picture sent again also takes the hub back from another program that
//! turned passthrough on meanwhile. Candela never turns it on.
//!
//! # Fan speed
//!
//! Each port with fans is one fan channel (`port1` to `port4`, from the product
//! model: [`UniHubSlInf`]'s `fan_channels`) with one tachometer, however many fans
//! it chains. Nothing about speed is sent for a port until the service sets it
//! ([`Device::set_fan`]), so by default the hub keeps following the motherboard (or
//! whatever it did before). Speed goes out as 7-byte feature reports on the same
//! handle and thread as the lighting, each followed by the pause (see `protocol`):
//! - a duty: motherboard PWM sync off for the port, then its duty (10-100 %; the
//!   firmware runs SL-INF fans at about 210 rpm at 10 % and never stops them), again
//!   when it changes and every 5 s, since the hub is said to revert to PWM control
//!   without a refresh (FanControl.LianLi refreshes every 15 s);
//! - hand back: PWM sync on for the port, once.
//!
//! A port set to 0 fans loses its channel; if it was managed, the service first
//! sends it its exit setting (commands to `port1`..`port4` are always taken).
//! While at least one port is set, the speeds of all four are read about once a
//! second: the request `E0 50 00`, the pause, then input report `E0` on request
//! (GET_REPORT), as lian-li-linux reads them (with 20 ms between); after a failed
//! read, less often (5 s, doubling up to a minute).
//!
//! Fan commands and reads are spread out so they don't make the lighting stutter:
//! `set_fan` notes the speed wanted, and while live frames come, each frame sends
//! one waiting command or the speed read after its fan ports (a packet and a
//! pause, 16 ms on a 116 ms frame), a duty's sync-off and duty on consecutive
//! frames, the ports taking turns. Before, fan control's once-a-second turn sent
//! everything due at once between two frames: four refreshes and a read held the
//! lighting up for 117 ms every 5 s. A duty now goes out within a few frames, the
//! refreshes stay well inside the hub's 15 s, and with no frames (still lighting,
//! the hub's own effect) everything goes out at once as before. Speeds read while
//! frames come are those of the last read (at most about a second old). A frame
//! whose colours fail still sends its fan command. A release first sends what
//! still waits for the port, so its exit setting goes out before it is let go of
//! (and lets go of it even if that fails); a command that failed while waiting is
//! reported by the port's next `set_fan` (the service counts fan failures from
//! those).
//!
//! A speed read waits at most [`RPM_READ_LIMIT`] (50 ms) for the answer on
//! Windows, where the request is cancelled after that (`hid_util`); hidraw on Linux
//! can't cut it short (5 s at worst), but either way a missing answer backs off.
//! Lighting `stop` leaves fan speed alone; the service sends each port's exit
//! setting itself.

mod builtin;
mod layout;
mod protocol;

pub(crate) use protocol::cap;

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo};
use candela_core::products::catalog::UNI_HUB_SL_INF;
use candela_core::products::lianli::UniHubSlInf;
use candela_core::products::{Drawing, Model, ProductModel};
use builtin::Builtin;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    FanChannel, FanReading, FanSet, LightCycle, OPTION_GROUP_LIGHTING, Playback,
    Rgb, ZoneInfo,
};
use candela_core::sleep::{self, SleepLighting, SleepShow};
use hidapi::HidApi;
use layout::LEDS_PER_FAN;
use serde_json::Value;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "lianli_uni_hub_slinf";

/// Devices handled by this driver.
///
/// The hub's lighting interface is interface 1, usage page `0xFF72`, usage `0xA1`
/// (as OpenRGB matches it). hidapi reports all three on Linux (from sysfs and the
/// report descriptor) and on Windows (from the `MI_01` hardware id and the
/// collection's caps), where the usage also picks the right top-level collection.
pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: "Lian Li",
    name: "UNI HUB SL-INF",
    vid: 0x0CF2,
    pid: Some(0xA102),
    interface: Some(1),
    usage_page: Some(0xFF72),
    usage: Some(0xA1),
    collection: None,
    experimental: true,
}];

/// Fan groups ("ports" in L-Connect) on the hub.
const GROUPS: usize = UniHubSlInf::PORTS;
/// LED ports: an inner-ring and an outer-ring port per group.
const PORTS: usize = GROUPS * 2;
/// OpenRGB's per-LED cap on R+G+B, the most this driver allows.
pub(crate) const MAX_LED_LIMIT: u16 = 460;
/// The lowest per-LED cap offered.
const MIN_LED_LIMIT: u16 = 120;
/// Pause after each fan port's live update (both rings' colours and effects): the
/// hub sends no acknowledgements, so this is the only flow control. SignalRGB's
/// plugin pauses 12 ms, but a report sent 5 to 10 ms after an effect report is
/// measured to get lost and 15 ms to work (OpenRGB merge request 3304, see the
/// description's section 8); a lost colour report makes the next effect show the
/// ring's older colours again. One-off commands (the hub's own effects,
/// handing back, fan speed) pause this long after every packet.
const PACKET_GAP: Duration = Duration::from_millis(15);
/// Two effect reports to the same ring at least this far apart: OpenRGB merge
/// request 3304 measured that 10 to 20 ms drops the second and 30 ms works
/// (`docs/protocols/lianli-uni-hub-slinf.md`, sections 7.4 and 8). With two or
/// more fan ports a frame takes longer than this anyway; one port alone, or a
/// short packet pause, could come round sooner.
const EFFECT_SPACING: Duration = Duration::from_millis(35);
/// An animated effect at least this long after a static one on the same ring:
/// OpenRGB merge request 3304 measured that 35 to 45 ms fails and 60 ms works
/// (description, section 8).
const ANIMATED_AFTER_STATIC: Duration = Duration::from_millis(100);
/// Live frames that differ from the cycle a ring's built-in effect was matched to,
/// in a row, before the rings go back to live frames ([`SlInfHub::follows_cycle`]).
const BREAK_STRIKES: u8 = 3;
/// How far (the average of a ring's colour bytes) a live frame may be off the
/// cycle and still follow it.
const MAX_DRIFT: f64 = 12.0;
/// How often the rate line goes to the debug log (see [`Stats`]).
const STATS_EVERY: Duration = Duration::from_secs(10);
/// Expected time to write one 353-byte colour report before any was timed: six
/// 64-byte transactions on the hub's full-speed interrupt endpoint, one per 1-ms
/// USB frame.
const COLOR_WRITE_GUESS: Duration = Duration::from_millis(6);
/// Expected time to send one 7-byte feature report (a control transfer).
const FEATURE_WRITE_GUESS: Duration = Duration::from_millis(1);
/// Frame-rate ceiling.
const MAX_FPS: f32 = 30.0;
/// The longest exact cycle matched to the hub's own effects, in seconds: slower
/// lighting stays live, which shows slow fades well (the service works out cycles
/// of up to a minute for the wireless fans).
const LONGEST_CYCLE: Duration = Duration::from_secs(20);
/// A group's duty is sent again this often while it is unchanged. FanControl.LianLi
/// refreshes every 15 s because "without this the controller reverts to PWM/max
/// after a short time"; 5 s stays well inside that.
const SPEED_KEEPALIVE: Duration = Duration::from_secs(5);
/// After a failed speed read the next waits this long, doubling with every further
/// failure up to [`RPM_RETRY_MAX`]: a request the hub doesn't answer blocks this
/// thread (and so the lighting) until it is cancelled ([`RPM_READ_LIMIT`], Windows)
/// or times out (5 s, Linux).
const RPM_RETRY: Duration = Duration::from_secs(5);
const RPM_RETRY_MAX: Duration = Duration::from_secs(60);
/// The longest a speed read may hold the lighting up where the request can be
/// cancelled (Windows): the hub answers within a millisecond or two.
const RPM_READ_LIMIT: Duration = Duration::from_millis(50);
/// Speeds read longer ago than this aren't shown any more.
const RPM_FRESH: Duration = Duration::from_secs(5);
/// While frames come, fan commands and speed reads go out one per frame, after
/// its fan ports; with no frame for this long, they go out at once.
const FRAMES_IDLE: Duration = Duration::from_millis(250);

const OPT_LED_LIMIT: &str = "led_limit";
const OPT_PACKET_GAP: &str = "packet_gap";
const OPT_TRANSFER: &str = "colour_transfer";
const OPT_SMOOTH: &str = "builtin_effects";
const SMOOTH_HELP: &str = "When a ring's lighting is breathing, a spectrum cycle or a rainbow, \
    the hub runs its own matching effect instead, set once: smooth, where live updates (about \
    7 a second with four ports) show as steps. It runs on the hub's own clock, so it drifts \
    against your other devices, and its speed is the nearest of the hub's five. Off: every \
    ring is sent live, in step with everything else.";
/// [`OPT_TRANSFER`]'s choices.
const INTERRUPT: &str = "Interrupt pipe";
const CONTROL: &str = "Control pipe (SET_REPORT)";
const TRANSFER_HELP: &str = "How colour reports reach the hub. The interrupt pipe (the \
    default; L-Connect, SignalRGB and OpenRGB use it) takes one 64-byte packet per \
    millisecond, so each 353-byte report takes about 6 ms, two per fan port. The control \
    pipe can carry a whole report in a millisecond or two, which would save about 9 ms per \
    fan port and update; whether the hub's firmware takes colours that way is untested. \
    Try it and compare Time per update on the device page; if the fans stop changing, \
    flicker or show stale colours, go back to the interrupt pipe. Candela goes back by \
    itself if the hub refuses.";
const OPT_MODE: &str = "mode";
const OPT_SPEED: &str = "effect_speed";
const OPT_BRIGHTNESS: &str = "effect_brightness";
const OPT_DIRECTION: &str = "effect_direction";
/// The `mode` choice for live frames (the UI recognises it by "Candela").
const CANDELA: &str = "Candela colours";
const OFF: &str = "Off";
/// The hub's own effects: label, mode byte (lian-li-linux's SL-INF table), and
/// whether it takes one colour per LED (static, breathing) instead of a palette.
const EFFECTS: [(&str, u8, bool); 12] = [
    ("Rainbow", 5, false),
    ("Rainbow morph", 4, false),
    ("Static colour", 1, true),
    ("Breathing", 2, true),
    ("Breathing rainbow", 6, false),
    ("Colour cycle", 24, false),
    ("Meteor", 25, false),
    ("Meteor rainbow", 8, false),
    ("Runway", 26, false),
    ("Stack", 44, false),
    ("Tide", 45, false),
    ("Heartbeat", 36, false),
];
/// Effect speeds, slowest to fastest, and their bytes.
const SPEEDS: [(&str, u8); 5] = [("Slowest", 0x02), ("Slow", 0x01), ("Medium", 0x00), ("Fast", 0xFF), ("Fastest", 0xFE)];
/// Hub brightness levels and their bytes.
const LEVELS: [(&str, u8); 5] = [("25 %", 0x03), ("50 %", 0x02), ("75 %", 0x01), ("100 %", 0x00), ("Off", 0x08)];
const DIRECTIONS: [(&str, u8); 2] = [("Forward", 0x00), ("Backward", 0x01)];
/// Fans a colour report always describes (the hub's maximum per port).
const REPORT_FANS: usize = 4;
/// Palette colours per fan for the moving effects.
const PALETTE: usize = 4;
const DEFAULT_COLORS: [Rgb; PALETTE] = [Rgb::new(255, 0, 0), Rgb::new(0, 255, 0), Rgb::new(0, 0, 255), Rgb::new(255, 255, 255)];
const MODE_HELP: &str = "\"Candela colours\" shows Candela's effects, in step with your other \
    devices; the hub takes a moment per update, so fast effects step a little. The hub's own \
    effects run on the hub itself, as in L-Connect: smooth, but not in step with the rest, \
    and they ignore Candela's effects. \"Off\" turns the fan lights off.";
const COLOR_HELP: &str = "Used by the hub's own effects: static and breathing use colour 1, the \
    moving ones up to all four. Sent once when changed.";
/// Packet pauses the user may choose, in milliseconds.
const GAP_RANGE: (f64, f64, f64) = (1.0, 20.0, 1.0);
const PACKET_GAP_HELP: &str = "Pause after each fan port's update (its colours and \
    effect commands) and after each fan-speed command. The hub never acknowledges \
    anything, so this is its only flow control. 15 ms is the shortest pause measured to \
    work after the hub's effect commands (SignalRGB uses 12 ms, L-Connect waits 20 ms after \
    every command). Lower it for smoother animations: each fan port saves this much per \
    update, so with four ports 12 ms makes about 10 updates a second instead of 9, and 6 ms \
    about 13. Try lower values step by step; if fans \
    flicker, skip, show stale colours or stop following their speed, raise it again. The \
    device page shows the updates per second reached and the time each takes.";

const LED_LIMIT_HELP: &str = "Caps red + green + blue of every LED (full white is 765). \
    OpenRGB caps this hub at 460, which is likely its power budget, so that is the most \
    allowed. Lower it to dim the brightest colours further.";

/// What the hub's LEDs show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    /// Candela's live frames.
    Candela,
    /// One of the hub's own effects (an index into [`EFFECTS`]).
    Effect(usize),
    Off,
}

impl Look {
    fn label(self) -> &'static str {
        match self {
            Look::Candela => CANDELA,
            Look::Effect(i) => EFFECTS[i].0,
            Look::Off => OFF,
        }
    }

    fn from_label(label: &str) -> Option<Self> {
        match label {
            CANDELA => Some(Look::Candela),
            OFF => Some(Look::Off),
            _ => EFFECTS.iter().position(|e| e.0 == label).map(Look::Effect),
        }
    }
}

/// Opens the hub's lighting interface. Nothing is sent until the first frame.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let dev = hid_util::open_device(api, info)?;
    let serial = info
        .serial_number()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let device_info = DeviceInfo {
        // All UNI hubs share one serial number: key the id on the USB port.
        id: hid_util::port_id(DRIVER, info),
        name: entry.name.to_string(),
        vendor: entry.vendor.to_string(),
        kind: DeviceKind::Fan,
        driver: DRIVER.to_string(),
        location: info.path().to_string_lossy().into_owned(),
        serial,
        firmware: info.product_string().and_then(firmware_from_product),
        product: Some(UNI_HUB_SL_INF.to_string()),
    };
    // Fan speeds come back as an input report on request, which needs a second
    // handle on Windows.
    let io = hid_util::with_input_reports(dev, info);
    Ok(Box::new(SlInfHub::new(io, device_info, PACKET_GAP)))
}

/// What Candela does with a group's fan speed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Speed {
    /// Not set since the hub was opened, or released: no fan I/O for it.
    Untouched,
    /// Off motherboard sync, at this duty (percent).
    Duty(u8),
    /// Handed back to the motherboard's PWM signal.
    Hardware,
}

/// One fan command or speed read waiting for its turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FanStep {
    /// The group off motherboard PWM sync: the first half of a duty.
    SyncOff(usize),
    Duty(usize, u8),
    /// The group back on motherboard PWM sync.
    SyncOn(usize),
    ReadRpm,
}

impl FanStep {
    fn group(self) -> Option<usize> {
        match self {
            FanStep::SyncOff(g) | FanStep::Duty(g, _) | FanStep::SyncOn(g) => Some(g),
            FanStep::ReadRpm => None,
        }
    }
}

/// A running average of write times: mostly the old value, so one slow write (a
/// busy USB bus) doesn't swing the estimate.
fn average(old: Duration, new: Duration) -> Duration {
    (old * 7 + new) / 8
}

/// The group of fan channel `port1`..`port4`.
fn port_group(channel: &str) -> Option<usize> {
    let n: usize = channel.strip_prefix("port")?.parse().ok()?;
    (1..=GROUPS).contains(&n).then(|| n - 1)
}

/// The duty byte for `percent`: rounded, 10 to 100 (unknown means full speed).
fn duty_byte(percent: f32) -> u8 {
    if percent.is_nan() {
        return 100;
    }
    percent.round().clamp(f32::from(protocol::MIN_DUTY), 100.0) as u8
}

/// The hub brightness level ([`LEVELS`]) nearest to `k` of level `level`, 25 % at
/// least; off stays off.
fn dimmer_level(level: usize, k: f32) -> usize {
    if level >= 4 {
        return level;
    }
    let percent = 25.0 * (level + 1) as f32 * k.clamp(0.0, 1.0);
    ((percent / 25.0).round() as usize).clamp(1, level + 1) - 1
}

/// The firmware version at the end of the hub's product string (OpenRGB reads it
/// from the text after the last `-`), if it looks like one.
fn firmware_from_product(product: &str) -> Option<String> {
    let (_, tail) = product.rsplit_once('-')?;
    let tail = tail.trim();
    (!tail.is_empty() && tail.len() <= 12 && tail.bytes().any(|b| b.is_ascii_digit()))
        .then(|| tail.to_string())
}

/// What the hub's live updates cost, for the debug log every [`STATS_EVERY`]:
/// updates that sent something, frames that came, rings sent and rings left out
/// as unchanged, write times, pauses, and fan commands between the updates.
#[derive(Clone, Debug)]
struct Stats {
    since: Instant,
    frames: u32,
    updates: u32,
    rings: u32,
    unchanged_rings: u32,
    colour_writes: u32,
    colour_time: Duration,
    colour_max: Duration,
    feature_writes: u32,
    feature_time: Duration,
    paused: Duration,
    spaced: Duration,
    fan_steps: u32,
    fan_time: Duration,
    /// Built-in effects set on rings, and frame latches after them.
    builtin_sent: u32,
    latches: u32,
}

impl Stats {
    fn new(now: Instant) -> Self {
        Self {
            since: now,
            frames: 0,
            updates: 0,
            rings: 0,
            unchanged_rings: 0,
            colour_writes: 0,
            colour_time: Duration::ZERO,
            colour_max: Duration::ZERO,
            feature_writes: 0,
            feature_time: Duration::ZERO,
            paused: Duration::ZERO,
            spaced: Duration::ZERO,
            fan_steps: 0,
            fan_time: Duration::ZERO,
            builtin_sent: 0,
            latches: 0,
        }
    }

    /// The live updates a second so far in this window.
    fn rate(&self, now: Instant) -> f32 {
        self.updates as f32 / now.saturating_duration_since(self.since).as_secs_f32().max(1.0)
    }

    /// The line for the log once [`STATS_EVERY`] has passed (and a fresh start),
    /// else `None`. `own`: what the hub runs by itself instead of live frames.
    fn line(&mut self, now: Instant, gap: Duration, own: Option<String>) -> Option<String> {
        let over = now.saturating_duration_since(self.since);
        if over < STATS_EVERY {
            return None;
        }
        let secs = over.as_secs_f64();
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let line = format!(
            "{:.1} updates a second over {secs:.0} s ({} frames came, {} sent nothing new); {} rings sent, \
             {} left out as unchanged; colour reports {:.1} ms on average, {:.1} ms at most; effect and fan \
             reports {:.1} ms on average; {:.0} ms in pauses ({} ms each), {:.0} ms waiting for a ring's \
             {} ms between updates; {} fan commands or speed reads took {:.0} ms{}",
            f64::from(self.updates) / secs,
            self.frames,
            self.frames - self.updates,
            self.rings,
            self.unchanged_rings,
            ms(self.colour_time) / f64::from(self.colour_writes.max(1)),
            ms(self.colour_max),
            ms(self.feature_time) / f64::from(self.feature_writes.max(1)),
            ms(self.paused),
            gap.as_millis(),
            ms(self.spaced),
            EFFECT_SPACING.as_millis(),
            self.fan_steps,
            ms(self.fan_time),
            match own {
                Some(own) => format!(
                    "; the hub runs its own {own} by itself instead of live frames ({} built-in effects and {} \
                     frame latches sent)",
                    self.builtin_sent, self.latches
                ),
                None if self.builtin_sent > 0 => format!("; {} built-in effects sent, none runs now", self.builtin_sent),
                None => String::new(),
            },
        );
        *self = Stats::new(now);
        Some(line)
    }
}

/// The hub under host control.
struct SlInfHub<I> {
    io: I,
    info: DeviceInfo,
    /// Fans on each group, set by the user, and the zones and drawing they make.
    hub: UniHubSlInf,
    model: Model,
    /// Per-LED cap on R+G+B.
    led_limit: u16,
    /// Bytes last sent to each port; `None` when unknown.
    sent: [Option<Vec<u8>>; PORTS],
    /// The fan count each group was last told; `None` when unknown.
    count_sent: [Option<u8>; GROUPS],
    /// Passthrough off is to go out before the next frame (see the module docs).
    passthrough_due: bool,
    /// Groups showing our colours, which must be handed back.
    taken: [bool; GROUPS],
    /// Groups set to 0 fans while taken, with their previous fan count: handed
    /// back before the next frame.
    release: [Option<u8>; GROUPS],
    /// Pause after each fan port's live update and after each one-off packet.
    gap: Duration,
    /// When each LED port last got an effect report, and how far apart two must
    /// be ([`EFFECT_SPACING`]; none in tests, which don't wait).
    effect_at: [Option<Instant>; PORTS],
    effect_spacing: Duration,
    /// What the live updates cost, for the debug log.
    stats: Stats,
    /// How long colour reports and feature reports take to write, averaged.
    color_write: Duration,
    feature_write: Duration,
    /// How the pause is taken (tests count it instead of waiting).
    sleep: fn(Duration),
    /// Each group's fan speed as Candela wants it, as it last went out in full,
    /// and when; the first half of a duty (PWM sync off) went out, the duty is next.
    speed: [Speed; GROUPS],
    on_hub: [Speed; GROUPS],
    speed_sent: [Option<Instant>; GROUPS],
    sync_off_sent: [bool; GROUPS],
    /// A fan command for the group that failed while frames came, reported by its
    /// next `set_fan`.
    fan_error: [Option<DeviceError>; GROUPS],
    /// The group whose fan commands go next when several wait (they take turns).
    fan_turn: usize,
    /// When the last live frame came: while they come, fan commands go out one per
    /// frame (see the module docs).
    frame_at: Option<Instant>,
    /// The speeds should be read with the next fan command's turn.
    rpm_wanted: bool,
    /// The speeds last read, and when.
    rpm: Option<([Option<u16>; GROUPS], Instant)>,
    /// The handle can't ask for input reports: speeds aren't read.
    no_rpm: bool,
    /// Colour reports go on the control pipe (the `colour_transfer` option), unless
    /// the handle or the hub refused it (`control_refused`, why).
    control: bool,
    control_refused: Option<String>,
    /// Live frames, one of the hub's own effects, or off.
    look: Look,
    /// The hub's own effects' colours, speed, brightness and direction (indexes into
    /// [`SPEEDS`], [`LEVELS`] and [`DIRECTIONS`]).
    colors: [Rgb; PALETTE],
    speed_level: usize,
    brightness_level: usize,
    direction: usize,
    /// Failed speed reads in a row, and when the next may be tried.
    rpm_failures: u32,
    rpm_retry_at: Option<Instant>,
    /// Candela has the lighting (between `start` and `stop`): options only reach
    /// the hub then.
    started: bool,
    /// The `builtin_effects` option: rings whose lighting one of the hub's own
    /// effects matches run that effect instead of live frames.
    smooth: bool,
    /// The last exact cycle of the lighting the service offered, while some ring's
    /// part of it matched an effect of the hub's: live frames are held up against
    /// it ([`Self::follows_cycle`]).
    cycle: Option<LightCycle>,
    /// What each LED port's part of that cycle matches, and what each runs on the
    /// hub now (`None`: live frames, shown by static effects).
    wanted: [Option<Builtin>; PORTS],
    running: [Option<Builtin>; PORTS],
    /// The last effect each LED port got was static (an animated one then waits
    /// [`ANIMATED_AFTER_STATIC`]; none in tests, which don't wait).
    last_static: [bool; PORTS],
    animated_spacing: Duration,
    /// Live frames in a row that didn't follow the cycle.
    strikes: u8,
}

impl<I: HidIo> SlInfHub<I> {
    fn new(io: I, info: DeviceInfo, gap: Duration) -> Self {
        let hub = UniHubSlInf::default();
        Self {
            io,
            info,
            model: hub.model(),
            hub,
            led_limit: MAX_LED_LIMIT,
            sent: Default::default(),
            count_sent: [None; GROUPS],
            passthrough_due: false,
            taken: [false; GROUPS],
            release: [None; GROUPS],
            gap,
            effect_at: [None; PORTS],
            effect_spacing: if cfg!(test) { Duration::ZERO } else { EFFECT_SPACING },
            animated_spacing: if cfg!(test) { Duration::ZERO } else { ANIMATED_AFTER_STATIC },
            stats: Stats::new(Instant::now()),
            color_write: COLOR_WRITE_GUESS,
            feature_write: FEATURE_WRITE_GUESS,
            sleep: std::thread::sleep,
            speed: [Speed::Untouched; GROUPS],
            on_hub: [Speed::Untouched; GROUPS],
            speed_sent: [None; GROUPS],
            sync_off_sent: [false; GROUPS],
            fan_error: Default::default(),
            fan_turn: 0,
            frame_at: None,
            rpm_wanted: false,
            rpm: None,
            no_rpm: false,
            control: false,
            control_refused: None,
            rpm_failures: 0,
            rpm_retry_at: None,
            started: false,
            look: Look::Candela,
            colors: DEFAULT_COLORS,
            speed_level: 2,
            brightness_level: 2,
            direction: 0,
            smooth: true,
            cycle: None,
            wanted: Default::default(),
            running: Default::default(),
            last_static: [false; PORTS],
            strikes: 0,
        }
    }

    /// Shows the chosen effect of the hub's own (or off) on every port with fans:
    /// colours and effect per LED port, then the commit. Nothing while Candela
    /// doesn't have the hub (`start` shows it).
    fn show_own_effect(&mut self) -> DeviceResult<()> {
        if !self.started {
            return Ok(());
        }
        let (mode, per_led, colors) = match self.look {
            Look::Candela => return Ok(()),
            Look::Effect(i) => (EFFECTS[i].1, EFFECTS[i].2, self.colors),
            Look::Off => (protocol::MODE_STATIC, true, [Rgb::BLACK; PALETTE]),
        };
        self.release_pending()?;
        let ports: Vec<(usize, usize, u8)> = (0..GROUPS)
            .filter(|&g| self.fans(g) > 0)
            .flat_map(|g| [(g, 2 * g), (g, 2 * g + 1)].map(|(g, p)| (g, p, self.fans(g))))
            .collect();
        for &(group, port, fans) in &ports {
            self.taken[group] = true;
            // The next live frame sends every port again, also one that ran an
            // effect of the hub's matched to the lighting.
            self.sent[port] = None;
            self.running[port] = None;
            self.send_count(group, fans)?;
            let ring = if port % 2 == 0 { layout::INNER_LEDS } else { LEDS_PER_FAN - layout::INNER_LEDS };
            let leds: Vec<Rgb> = if per_led {
                vec![colors[0]; REPORT_FANS * ring]
            } else {
                (0..REPORT_FANS).flat_map(|_| colors).collect()
            };
            self.send(&protocol::colors(port as u8, &protocol::payload(&leds, self.led_limit)))?;
        }
        let brightness = if self.look == Look::Off { 0x08 } else { LEVELS[self.brightness_level].1 };
        for &(_, port, _) in &ports {
            self.wait_for_effect(port, mode != protocol::MODE_STATIC);
            self.send_feature(&protocol::effect(port as u8, mode, SPEEDS[self.speed_level].1, DIRECTIONS[self.direction].1, brightness))?;
            self.effect_at[port] = Some(Instant::now());
            self.last_static[port] = mode == protocol::MODE_STATIC;
        }
        if !ports.is_empty() {
            self.send_feature(&protocol::frame_latch())?;
        }
        Ok(())
    }

    /// Fans on `group`.
    fn fans(&self, group: usize) -> u8 {
        self.hub.fans[group]
    }

    /// Sends one feature report, then pauses (one-off commands).
    fn send_feature(&mut self, report: &[u8]) -> DeviceResult<()> {
        self.write_feature(report)?;
        self.pause();
        Ok(())
    }

    /// Sends one feature report without a pause, timing it.
    fn write_feature(&mut self, report: &[u8]) -> DeviceResult<()> {
        let t = Instant::now();
        self.io.send_feature_report(report)?;
        let took = t.elapsed();
        self.feature_write = average(self.feature_write, took);
        self.stats.feature_writes += 1;
        self.stats.feature_time += took;
        Ok(())
    }

    /// Writes one colour report without a pause, timing it: on the interrupt pipe,
    /// or on the control pipe when chosen. If the control pipe fails and the same
    /// report then goes through the interrupt pipe, the hub (or the handle) refuses
    /// the control pipe: colours go on the interrupt pipe from then on.
    fn write_colors(&mut self, report: &[u8]) -> DeviceResult<()> {
        let t = Instant::now();
        let r = self.write_colors_on_a_pipe(report, t);
        if r.is_ok() {
            let took = t.elapsed();
            self.stats.colour_writes += 1;
            self.stats.colour_time += took;
            self.stats.colour_max = self.stats.colour_max.max(took);
        }
        r
    }

    /// [`Self::write_colors`]'s write, started at `t`.
    fn write_colors_on_a_pipe(&mut self, report: &[u8], t: Instant) -> DeviceResult<()> {
        if self.control && self.control_refused.is_none() {
            match self.io.send_output_report(report) {
                Ok(()) => {
                    self.color_write = average(self.color_write, t.elapsed());
                    return Ok(());
                }
                Err(e @ (DeviceError::Disconnected | DeviceError::Timeout)) => return Err(e),
                Err(e) => {
                    self.io.write(report)?;
                    tracing::warn!(
                        "{}: colour reports on the control pipe failed ({e}); back on the interrupt pipe",
                        self.info.name
                    );
                    self.control_refused = Some(e.to_string());
                    self.color_write = COLOR_WRITE_GUESS;
                    return Ok(());
                }
            }
        }
        self.io.write(report)?;
        self.color_write = average(self.color_write, t.elapsed());
        Ok(())
    }

    /// The hub's flow control: waits [`Self::gap`].
    fn pause(&mut self) {
        if !self.gap.is_zero() {
            (self.sleep)(self.gap);
            self.stats.paused += self.gap;
        }
    }

    /// How long to wait at `now` before `group`'s rings may get their next effect
    /// reports ([`EFFECT_SPACING`] after their last).
    fn spacing_wait(&self, group: usize, now: Instant) -> Duration {
        [2 * group, 2 * group + 1]
            .iter()
            .filter_map(|&p| self.effect_at[p])
            .map(|t| (t + self.effect_spacing).saturating_duration_since(now))
            .max()
            .unwrap_or_default()
    }

    /// The rings of `group` (with `fans` fans) whose colours in `zone` differ from
    /// what the hub shows: (group, LED port, fans, payload).
    fn changed_rings(&self, group: usize, fans: u8, zone: &[Rgb]) -> Vec<(usize, usize, u8, Vec<u8>)> {
        let (inner, outer) = layout::split_rings(zone);
        [(2 * group, inner), (2 * group + 1, outer)]
            .into_iter()
            .filter(|(port, _)| self.running[*port].is_none())
            .filter_map(|(port, ring)| {
                let payload = protocol::payload(&ring, self.led_limit);
                (self.sent[port].as_ref() != Some(&payload)).then_some((group, port, fans, payload))
            })
            .collect()
    }

    /// The next fan command `group` waits for at `now`, if any: PWM sync off then
    /// the duty when the duty changed or its refresh is due, or PWM sync on once.
    fn fan_step(&self, group: usize, now: Instant) -> Option<FanStep> {
        match self.speed[group] {
            Speed::Untouched => None,
            Speed::Hardware => (self.on_hub[group] != Speed::Hardware).then_some(FanStep::SyncOn(group)),
            Speed::Duty(duty) => {
                let due = self.on_hub[group] != Speed::Duty(duty)
                    || self.speed_sent[group].is_none_or(|t| now.saturating_duration_since(t) >= SPEED_KEEPALIVE);
                due.then_some(if self.sync_off_sent[group] {
                    FanStep::Duty(group, duty)
                } else {
                    FanStep::SyncOff(group)
                })
            }
        }
    }

    /// The next fan command or speed read: a duty whose sync-off went out first,
    /// then the groups in turn, then the speed read.
    fn next_fan_step(&self, now: Instant) -> Option<FanStep> {
        let half_done = (0..GROUPS).filter(|&g| self.sync_off_sent[g]).find_map(|g| self.fan_step(g, now));
        half_done
            .or_else(|| (0..GROUPS).map(|i| (self.fan_turn + i) % GROUPS).find_map(|g| self.fan_step(g, now)))
            .or(self.rpm_wanted.then_some(FanStep::ReadRpm))
    }

    /// Sends one fan command (and pauses) or reads the speeds.
    fn do_fan_step(&mut self, step: FanStep) -> DeviceResult<()> {
        if let Some(g) = step.group() {
            // Whatever comes of it: the hub may have got it although it failed, and a
            // port without its sync isn't the motherboard's any more.
            self.on_hub[g] = Speed::Untouched;
        }
        match step {
            FanStep::SyncOff(g) => {
                // FanControl.LianLi asserts sync off before every speed write.
                self.send_feature(&protocol::pwm_sync(g as u8, false))?;
                self.sync_off_sent[g] = true;
            }
            FanStep::Duty(g, duty) => {
                self.send_feature(&protocol::speed(g as u8, duty))?;
                self.sync_off_sent[g] = false;
                self.on_hub[g] = Speed::Duty(duty);
                self.speed_sent[g] = Some(Instant::now());
                self.fan_turn = (g + 1) % GROUPS;
            }
            FanStep::SyncOn(g) => {
                self.send_feature(&protocol::pwm_sync(g as u8, true))?;
                self.on_hub[g] = Speed::Hardware;
                self.speed_sent[g] = Some(Instant::now());
                self.fan_turn = (g + 1) % GROUPS;
            }
            FanStep::ReadRpm => self.read_rpm(),
        }
        Ok(())
    }

    /// Sends up to `most` waiting fan commands and speed reads. A failed command
    /// stays waiting, and its error is kept for the group's next `set_fan`.
    fn fan_steps(&mut self, most: usize) {
        for _ in 0..most {
            let Some(step) = self.next_fan_step(Instant::now()) else {
                return;
            };
            let t = Instant::now();
            let done = self.do_fan_step(step);
            self.stats.fan_steps += 1;
            self.stats.fan_time += t.elapsed();
            if let Err(e) = done {
                tracing::debug!("{}: fan command failed: {e}", self.info.name);
                if let Some(g) = step.group() {
                    self.fan_error[g] = Some(e);
                }
                return;
            }
        }
    }

    /// Whether live frames come (see [`FRAMES_IDLE`]).
    fn streaming(&self) -> bool {
        self.frame_at.is_some_and(|t| t.elapsed() < FRAMES_IDLE)
    }

    /// Reads the four groups' speeds: the request, the pause, then the input
    /// report, waiting at most [`RPM_READ_LIMIT`] where that can be cut short.
    fn read_rpm(&mut self) {
        self.rpm_wanted = false;
        let mut buf = [0u8; protocol::INPUT_LEN];
        buf[0] = protocol::REPORT_ID;
        let read = self
            .send_feature(&protocol::rpm_request())
            .and_then(|()| self.io.get_input_report_within(&mut buf, RPM_READ_LIMIT));
        match read {
            Ok(n) => {
                self.rpm_failures = 0;
                self.rpm_retry_at = None;
                self.rpm = protocol::parse_rpm(&buf[..n.min(buf.len())]).map(|r| (r, Instant::now()));
            }
            Err(DeviceError::Unsupported(e)) => {
                tracing::info!("{}: fan speeds can't be read here: {e}", self.info.name);
                self.no_rpm = true;
                self.rpm = None;
            }
            Err(e) => {
                tracing::debug!("{}: speed read failed: {e}", self.info.name);
                let wait = RPM_RETRY.saturating_mul(1 << self.rpm_failures.min(4));
                self.rpm_failures += 1;
                self.rpm_retry_at = Some(Instant::now() + wait.min(RPM_RETRY_MAX));
                self.rpm = None;
            }
        }
    }

    /// Applies a changed fan count of `group` (already set in `hub`, which had
    /// `before` fans there).
    fn fans_changed(&mut self, group: usize, before: u8) {
        let fans = self.fans(group);
        if before == fans {
            return;
        }
        if fans == 0 && self.taken[group] {
            self.release[group] = Some(before);
        } else if fans > 0 {
            self.release[group] = None;
        }
        // The frames change shape: live until the service offers the new cycle.
        self.go_live();
        self.model = self.hub.model();
    }

    /// Tells `group` it has `fans` fans, unless it was last told so.
    fn send_count(&mut self, group: usize, fans: u8) -> DeviceResult<()> {
        if self.count_sent[group] == Some(fans) {
            return Ok(());
        }
        self.count_sent[group] = None;
        self.send_feature(&protocol::fan_count(group as u8, fans))?;
        self.count_sent[group] = Some(fans);
        Ok(())
    }

    /// Writes one colour report, then pauses (one-off commands).
    fn send(&mut self, report: &[u8]) -> DeviceResult<()> {
        self.write_colors(report)?;
        self.pause();
        Ok(())
    }

    /// Shows new colours on the LED ports `changed` (group, port, fans on the group,
    /// payload; in port order), fan port by fan port as SignalRGB does: the changed
    /// rings' colour reports, then their static effects (which show them), back to
    /// back, then one pause. Both rings of a fan port change together.
    /// A frame's lighting, fan port after fan port (see `write_frame_fresh`).
    fn send_frame(&mut self, colors: &[Rgb], fresher: &mut dyn FnMut() -> Option<Vec<Rgb>>) -> DeviceResult<()> {
        self.release_pending()?;
        if self.passthrough_due {
            self.send_feature(&protocol::passthrough_off())?;
            self.passthrough_due = false;
        }
        let total = colors.len();
        let mut newer: Option<Vec<Rgb>> = None;
        let (mut offset, mut sent) = (0, false);
        self.stats.frames += 1;
        for group in 0..GROUPS {
            let fans = self.fans(group);
            if fans == 0 {
                continue;
            }
            if sent && let Some(f) = fresher().filter(|f| f.len() == total) {
                newer = Some(f);
            }
            let len = usize::from(fans) * LEDS_PER_FAN;
            let at = offset..offset + len;
            offset += len;
            let mut changed = self.changed_rings(group, fans, &newer.as_deref().unwrap_or(colors)[at.clone()]);
            // The hub drops a ring's effect report that comes too soon after its
            // last: wait for that, then take the lighting as it stands by then.
            let wait = if changed.is_empty() { Duration::ZERO } else { self.spacing_wait(group, Instant::now()) };
            if !wait.is_zero() {
                (self.sleep)(wait);
                self.stats.spaced += wait;
                if let Some(f) = fresher().filter(|f| f.len() == total) {
                    newer = Some(f);
                    changed = self.changed_rings(group, fans, &newer.as_deref().unwrap_or(colors)[at]);
                }
            }
            let own = [2 * group, 2 * group + 1].iter().filter(|&&p| self.running[p].is_some()).count() as u32;
            self.stats.unchanged_rings += 2 - own - changed.len() as u32;
            if !changed.is_empty() {
                self.stats.rings += changed.len() as u32;
                self.send_ports(changed)?;
                sent = true;
            }
        }
        if sent {
            self.stats.updates += 1;
        }
        Ok(())
    }

    fn send_ports(&mut self, changed: Vec<(usize, usize, u8, Vec<u8>)>) -> DeviceResult<()> {
        let mut rest = changed.as_slice();
        while let Some(&(group, ..)) = rest.first() {
            let n = rest.iter().take_while(|c| c.0 == group).count();
            let (block, tail) = rest.split_at(n);
            rest = tail;
            self.taken[group] = true;
            self.send_count(group, block[0].2)?;
            for (_, port, _, payload) in block {
                self.sent[*port] = None;
                self.write_colors(&protocol::colors(*port as u8, payload))?;
            }
            for (_, port, _, payload) in block {
                self.write_feature(&protocol::effect(
                    *port as u8,
                    protocol::MODE_STATIC,
                    protocol::SPEED_SLOWEST,
                    protocol::DIRECTION_FORWARD,
                    protocol::BRIGHTNESS_FULL,
                ))?;
                self.effect_at[*port] = Some(Instant::now());
                self.last_static[*port] = true;
                self.sent[*port] = Some(payload.clone());
            }
            self.pause();
        }
        Ok(())
    }

    /// Puts both ports of `group` back on the hub's rainbow (see the module docs).
    fn hand_back(&mut self, group: usize, fans: u8) -> DeviceResult<()> {
        for port in [2 * group, 2 * group + 1] {
            self.sent[port] = None;
            self.send_count(group, fans)?;
            self.running[port] = None;
            self.send(&protocol::colors(port as u8, &[]))?;
            self.wait_for_effect(port, true);
            self.send_feature(&protocol::effect(
                port as u8,
                protocol::MODE_RAINBOW,
                protocol::SPEED_NORMAL,
                protocol::DIRECTION_FORWARD,
                protocol::BRIGHTNESS_75,
            ))?;
            self.effect_at[port] = Some(Instant::now());
            self.last_static[port] = false;
        }
        self.taken[group] = false;
        Ok(())
    }

    /// Hands back the groups set to 0 fans since the last frame.
    fn release_pending(&mut self) -> DeviceResult<()> {
        for group in 0..GROUPS {
            if let Some(fans) = self.release[group] {
                self.hand_back(group, fans)?;
                self.release[group] = None;
            }
        }
        Ok(())
    }

    /// Waits until LED port `port` may take its next effect report: [`EFFECT_SPACING`]
    /// after its last, and an `animated` one [`ANIMATED_AFTER_STATIC`] after a static
    /// one (description, section 8).
    fn wait_for_effect(&mut self, port: usize, animated: bool) {
        let need = if animated && self.last_static[port] {
            self.animated_spacing.max(self.effect_spacing)
        } else {
            self.effect_spacing
        };
        if let Some(at) = self.effect_at[port] {
            let wait = (at + need).saturating_duration_since(Instant::now());
            if !wait.is_zero() {
                (self.sleep)(wait);
                self.stats.spaced += wait;
            }
        }
    }

    /// Where each group's LEDs sit in a frame (groups without fans have none).
    fn group_ranges(&self) -> [Option<std::ops::Range<usize>>; GROUPS] {
        let mut offset = 0;
        std::array::from_fn(|g| {
            let len = usize::from(self.fans(g)) * LEDS_PER_FAN;
            let range = (len > 0).then(|| offset..offset + len);
            offset += len;
            range
        })
    }

    /// LED port `port`'s LEDs in `frame` (its group's at `range`).
    fn ring(frame: &[Rgb], range: &std::ops::Range<usize>, port: usize) -> Vec<Rgb> {
        let (inner, outer) = layout::split_rings(&frame[range.clone()]);
        if port.is_multiple_of(2) { inner } else { outer }
    }

    /// What each LED port's part of `cycle` matches of the hub's own effects.
    fn plan(&self, cycle: &LightCycle) -> [Option<Builtin>; PORTS] {
        let ranges = self.group_ranges();
        let period = cycle.period.as_secs_f64();
        std::array::from_fn(|port| {
            let range = ranges[port / 2].as_ref()?;
            let frames: Vec<Vec<Rgb>> = cycle.frames.iter().map(|f| Self::ring(f, range, port)).collect();
            builtin::recognise(&frames, period, self.led_limit)
        })
    }

    /// Forgets the cycle and its matches: every ring goes back to live frames with
    /// the next frame, which shows them with static effects again. Sends nothing.
    fn go_live(&mut self) {
        self.cycle = None;
        self.wanted = Default::default();
        self.strikes = 0;
        for port in 0..PORTS {
            if self.running[port].take().is_some() {
                self.sent[port] = None;
            }
        }
    }

    /// Sets the hub's own effects the lighting matches on the rings that don't run
    /// them yet, or run them differently (another colour, speed or brightness),
    /// inner ring before outer, port by port, then the frame latch, as OpenRGB merge
    /// request 3304 sends it after animated effects. Rings that no longer match go
    /// back to live frames with the next frame. Only while Candela has the hub and
    /// shows its own colours.
    fn apply_builtin(&mut self) -> DeviceResult<()> {
        if !self.started || self.look != Look::Candela {
            return Ok(());
        }
        self.release_pending()?;
        let mut set = false;
        for group in 0..GROUPS {
            let fans = self.fans(group);
            for port in [2 * group, 2 * group + 1] {
                let want = if self.smooth && fans > 0 { self.wanted[port].clone() } else { None };
                match (want, &self.running[port]) {
                    (Some(w), Some(r)) if w.same(r) => {}
                    (Some(w), _) => {
                        self.send_builtin(group, port, fans, w)?;
                        set = true;
                    }
                    (None, Some(_)) => {
                        self.running[port] = None;
                        self.sent[port] = None;
                    }
                    (None, None) => {}
                }
            }
        }
        if set {
            self.send_feature(&protocol::frame_latch())?;
            self.stats.latches += 1;
        }
        Ok(())
    }

    /// Sets one ring's built-in effect: its colours (breathing; the rainbows take
    /// none, so the report is empty, as at the hand-back), then its effect when the
    /// spacing allows, each followed by the pause.
    fn send_builtin(&mut self, group: usize, port: usize, fans: u8, b: Builtin) -> DeviceResult<()> {
        self.taken[group] = true;
        self.send_count(group, fans)?;
        // Unknown until both reports went out.
        self.running[port] = None;
        self.sent[port] = None;
        self.send(&protocol::colors(port as u8, &protocol::payload(&b.colors, self.led_limit)))?;
        self.wait_for_effect(port, true);
        self.send_feature(&protocol::effect(port as u8, b.kind.mode(), SPEEDS[b.speed].1, b.direction, b.brightness))?;
        self.effect_at[port] = Some(Instant::now());
        self.last_static[port] = false;
        self.stats.builtin_sent += 1;
        tracing::debug!(
            "{}: port {} {}: the hub's own {} at speed {} (estimated {:.1} s {}) for {:.2} s {} in Candela's lighting",
            self.info.name,
            group + 1,
            if port.is_multiple_of(2) { "hub rings" } else { "frame strips" },
            b.kind.name(),
            SPEEDS[b.speed].0,
            b.kind.steps()[b.speed],
            b.kind.per(),
            b.period,
            b.kind.per(),
        );
        self.running[port] = Some(b);
        Ok(())
    }

    /// Whether the live frame `colors`, shown at `at`, still follows the cycle the
    /// running built-in effects were matched to, on their rings (within a frame
    /// either side, for timing). A few in a row that don't (another effect, a
    /// game's flash, the lights going off before the service says so) send every
    /// ring back to live frames.
    fn follows_cycle(&mut self, colors: &[Rgb], at: Instant) -> bool {
        let Some(cycle) = &self.cycle else {
            return true;
        };
        let n = cycle.frames.len();
        let period = cycle.period.as_secs_f64();
        if n == 0 || period <= 0.0 {
            return true;
        }
        let since = if at >= cycle.start {
            (at - cycle.start).as_secs_f64()
        } else {
            -(cycle.start - at).as_secs_f64()
        };
        let index = ((since / period).rem_euclid(1.0) * n as f64).round() as usize % n;
        let ranges = self.group_ranges();
        let distance = |a: &[Rgb], b: &[Rgb]| {
            let sum: u32 = a
                .iter()
                .zip(b)
                .map(|(x, y)| u32::from(x.r.abs_diff(y.r)) + u32::from(x.g.abs_diff(y.g)) + u32::from(x.b.abs_diff(y.b)))
                .sum();
            f64::from(sum) / (3 * a.len().max(1)) as f64
        };
        let off = (0..PORTS).filter(|&p| self.running[p].is_some()).any(|port| {
            let Some(range) = ranges[port / 2].as_ref() else { return false };
            let live = Self::ring(colors, range, port);
            [n - 1, 0, 1]
                .iter()
                .map(|d| distance(&live, &Self::ring(&cycle.frames[(index + d) % n], range, port)))
                .fold(f64::INFINITY, f64::min)
                > MAX_DRIFT
        });
        self.strikes = if off { self.strikes + 1 } else { 0 };
        self.strikes < BREAK_STRIKES
    }

    /// What runs on the hub by itself, in a few words ("breathing on port 1,
    /// rainbow on port 2's frame strips"), or `None` when every ring is live.
    fn running_text(&self) -> Option<String> {
        let mut parts = Vec::new();
        for group in 0..GROUPS {
            match (&self.running[2 * group], &self.running[2 * group + 1]) {
                (Some(a), Some(b)) if a.kind == b.kind => parts.push(format!("{} on port {}", a.kind.name(), group + 1)),
                (a, b) => {
                    if let Some(a) = a {
                        parts.push(format!("{} on port {}'s hub rings", a.kind.name(), group + 1));
                    }
                    if let Some(b) = b {
                        parts.push(format!("{} on port {}'s frame strips", b.kind.name(), group + 1));
                    }
                }
            }
        }
        (!parts.is_empty()).then(|| parts.join(", "))
    }

    /// Time a full update takes (every ring changed) with the configured groups:
    /// per fan port two colour reports and two effect commands at the write times
    /// measured so far (or expected), and the pause; never under a ring's
    /// [`EFFECT_SPACING`].
    fn frame_time(&self) -> Duration {
        let groups = self.hub.fans.iter().filter(|&&n| n > 0).count() as u32;
        let frame = (self.color_write * 2 + self.feature_write * 2 + self.gap) * groups;
        if groups == 0 { frame } else { frame.max(self.effect_spacing) }
    }

    /// Full updates per second with the configured groups (see [`Self::frame_time`]).
    fn estimated_fps(&self) -> f32 {
        let frame = self.frame_time().as_secs_f32();
        if frame > 0.0 { (1.0 / frame).min(MAX_FPS) } else { MAX_FPS }
    }
}

impl<I: HidIo> Device for SlInfHub<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.model.zones
    }

    fn drawing(&self) -> Option<Drawing> {
        Some(self.model.drawing.clone())
    }

    fn capabilities(&self) -> Capabilities {
        // The frame-rate ceiling is the target; the pauses decide what is reached.
        let caps = Capabilities::live(MAX_FPS)
            .with_note(format!(
                "This hub can't show fast motion. A per-LED effect sent from the PC (watercolour, \
                 plasma, a quick gauge) reaches about {} updates a second and will look stepped — \
                 this is the hub's own limit, not Candela's, and it's the same in every program. \
                 For smooth motion use an effect the hub animates itself (breathing, a spectrum \
                 cycle or a rainbow) with Smooth built-in effects on.",
                self.estimated_fps().round()
            ))
            .with_note(format!(
                "Each LED is capped at red + green + blue = {} (full white is 765) to stay within \
                 the hub's power budget.",
                self.led_limit
            ))
            .with_note(
                "Set how many fans are on each port in LED layout: the hub cannot detect \
                 them. Ports set to 0 keep the hub's own effect.",
            )
            .with_note(format!(
                "What to expect: about {} updates a second with these ports while every fan \
                 changes, more when only some do. This hub is slow by design: each fan port's \
                 two rings go out as separate USB reports (about {:.0} ms each {}), then a pause \
                 ({} ms, the Packet pause option; the hub has no other flow control), and a \
                 ring takes a new colour at most every {} ms (sooner gets lost). Rings whose \
                 colours didn't change aren't sent. Lower the pause for a little more; the hub \
                 can't play animations sent from the PC, only its own effects. Candela shows \
                 each fan port the lighting for the moment it goes out, so the motion stays \
                 even and in step with your other devices, a step at a time.",
                self.estimated_fps().round(),
                self.color_write.as_secs_f32() * 1000.0,
                if self.control && self.control_refused.is_none() { "on the control pipe" } else { "here" },
                self.gap.as_millis(),
                EFFECT_SPACING.as_millis(),
            ))
            .with_note(
                "Fan speed: each port with fans is a fan-control channel (Port 1 to 4). \
                 Nothing is sent to a port's speed until you choose a mode for it in Fan \
                 control; the fans never stop (about 210 rpm at the 10 % minimum). While the \
                 lighting moves, speed commands and readings go out one per update, between \
                 updates, so they never hold the lighting up for long.",
            );
        let caps = caps.with_note(if self.smooth {
            "Smooth built-in effects is on: when a ring's lighting is breathing, a spectrum cycle or \
             a rainbow, the hub runs its own matching effect, set once, and animates it smoothly. \
             It runs on the hub's own clock, so it drifts against your other devices, and its speed \
             is the nearest of the hub's five (their real speeds are estimates). Everything else is \
             sent live. Update rate says what the hub runs now."
        } else {
            "Smooth built-in effects is off: every ring is sent live, in step with your other devices."
        });
        match &self.control_refused {
            Some(e) => caps.with_note(format!(
                "Colour transfer: the control pipe failed here ({e}), so colours go on the \
                 interrupt pipe."
            )),
            None => caps,
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.sent = Default::default();
        self.count_sent = [None; GROUPS];
        self.started = true;
        self.passthrough_due = false;
        // What the hub runs is unknown (a pause handed it back, a reconnect may have
        // reset it): live frames until the service offers the cycle again.
        self.go_live();
        self.running = Default::default();
        self.last_static = [false; PORTS];
        self.send_feature(&protocol::passthrough_off())?;
        // The hub's own effect, when one is chosen: restoring the options sent
        // nothing, and a pause left the hub on its rainbow.
        self.show_own_effect()
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        self.write_frame_fresh(colors, &mut || None)
    }

    /// Fan port after fan port; once one went out, each next port takes the
    /// lighting as it stands by then (`fresher`), so the last port isn't three
    /// ports' time behind the first. Then one waiting fan command or speed read,
    /// even when the lighting failed: fan commands don't wait for the lighting
    /// to work, and their own failures show with the next fan call.
    fn write_frame_fresh(
        &mut self,
        colors: &[Rgb],
        fresher: &mut dyn FnMut() -> Option<Vec<Rgb>>,
    ) -> DeviceResult<()> {
        let total = self.total_leds();
        if colors.len() != total {
            return Err(DeviceError::Protocol(format!(
                "expected {total} colours, got {}",
                colors.len()
            )));
        }
        if self.look != Look::Candela {
            return self.release_pending();
        }
        if self.running.iter().any(Option::is_some) && !self.follows_cycle(colors, Instant::now()) {
            tracing::debug!(
                "{}: the lighting no longer follows the cycle the hub's own effects were matched to; live frames again",
                self.info.name
            );
            self.go_live();
        }
        self.frame_at = Some(Instant::now());
        let lit = self.send_frame(colors, fresher);
        self.fan_steps(1);
        let own = self.running_text();
        if let Some(line) = self.stats.line(Instant::now(), self.gap, own) {
            tracing::debug!("{}: {line}", self.info.name);
        }
        lit
    }

    /// The hub never answers and has no flow control, so a report it dropped
    /// would stay dropped while the lighting stands still: the next frame sends
    /// every port's colours and static effect again (the fan counts stay).
    fn forget_shown(&mut self) {
        self.sent = Default::default();
        self.passthrough_due = true;
    }

    /// The service offers it a cycle of its lighting whenever that changes, to
    /// match the hub's own effects to (see `builtin`).
    fn plays_cycles(&self) -> bool {
        true
    }

    /// Live frames still go out fan port by fan port, each with the lighting for
    /// its moment ([`Device::write_frame_fresh`]).
    fn frames_as_they_come(&self) -> bool {
        false
    }

    /// Rings whose part of an exact cycle one of the hub's own effects matches run
    /// that effect (when the `builtin_effects` option is on); the rest, and every
    /// ring when there is no exact cycle (the lighting stands still, follows sound
    /// or the screen, a flash draws over it) or it is longer than [`LONGEST_CYCLE`],
    /// go out live.
    fn offer_cycle(&mut self, cycle: Result<LightCycle, String>) -> DeviceResult<()> {
        let total = self.total_leds();
        match cycle {
            Ok(c) if c.exact && c.period <= LONGEST_CYCLE && !c.frames.is_empty() && c.frames.iter().all(|f| f.len() == total) => {
                self.wanted = self.plan(&c);
                self.cycle = Some(c);
            }
            _ => {
                self.cycle = None;
                self.wanted = Default::default();
            }
        }
        self.strikes = 0;
        self.apply_builtin()
    }

    /// What the hub runs by itself now, while it runs anything; `None` while every
    /// ring is live.
    fn playback(&self) -> Option<Playback> {
        let what = self.running_text()?;
        Some(Playback::Builtin { what, fps: self.stats.rate(Instant::now()) })
    }

    fn options(&self) -> Vec<DeviceOption> {
        let lighting = |o: DeviceOption| o.in_group(OPTION_GROUP_LIGHTING);
        let mut modes = vec![CANDELA];
        modes.extend(EFFECTS.iter().map(|e| e.0));
        modes.push(OFF);
        let mut options = vec![lighting(DeviceOption::choice(OPT_MODE, "Lighting", MODE_HELP, &modes, self.look.label(), CANDELA))];
        for (i, (c, d)) in self.colors.iter().zip(DEFAULT_COLORS).enumerate() {
            options.push(lighting(DeviceOption::color(format!("color_{}", i + 1), format!("Effect colour {}", i + 1), COLOR_HELP, *c, d)));
        }
        let labels = |all: &[(&'static str, u8)]| all.iter().map(|e| e.0).collect::<Vec<_>>();
        options.push(lighting(DeviceOption::choice(OPT_SPEED, "Effect speed", "Speed of the hub's own effects.", &labels(&SPEEDS), SPEEDS[self.speed_level].0, SPEEDS[2].0)));
        options.push(lighting(DeviceOption::choice(
            OPT_BRIGHTNESS,
            "Effect brightness",
            "Brightness of the hub's own effects. 75 % keeps the rainbows within the power budget Candela keeps for its own colours; 100 % is L-Connect's brightest.",
            &labels(&LEVELS[..4]),
            LEVELS[self.brightness_level].0,
            LEVELS[2].0,
        )));
        options.push(lighting(DeviceOption::choice(OPT_DIRECTION, "Effect direction", "Direction of the hub's moving effects.", &labels(&DIRECTIONS), DIRECTIONS[self.direction].0, DIRECTIONS[0].0)));
        options.extend(self.hub.options());
        options.push(
            DeviceOption::boolean(OPT_SMOOTH, "Smooth built-in effects", SMOOTH_HELP, self.smooth, true)
                .in_group(candela_core::device::OPTION_GROUP_OUTPUT),
        );
        options.push(DeviceOption::number(
            OPT_PACKET_GAP,
            "Packet pause",
            PACKET_GAP_HELP,
            GAP_RANGE,
            "ms",
            self.gap.as_secs_f64() * 1000.0,
            PACKET_GAP.as_secs_f64() * 1000.0,
        ));
        options.push(DeviceOption::choice(
            OPT_TRANSFER,
            "Colour transfer",
            TRANSFER_HELP,
            &[INTERRUPT, CONTROL],
            if self.control { CONTROL } else { INTERRUPT },
            INTERRUPT,
        ));
        options.push(DeviceOption::number(
            OPT_LED_LIMIT,
            "Per-LED limit",
            LED_LIMIT_HELP,
            (f64::from(MIN_LED_LIMIT), f64::from(MAX_LED_LIMIT), 10.0),
            "",
            f64::from(self.led_limit),
            f64::from(MAX_LED_LIMIT),
        ));
        options
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        if let Some(group) = (0..GROUPS).find(|&g| UniHubSlInf::fans_key(g) == key) {
            let before = self.fans(group);
            self.hub.set_option(key, value)?;
            self.fans_changed(group, before);
            // A port that gained fans gets the hub's own effect too.
            return self.show_own_effect();
        }
        let own = [OPT_MODE, OPT_SPEED, OPT_BRIGHTNESS, OPT_DIRECTION, "color_1", "color_2", "color_3", "color_4"];
        if own.contains(&key) {
            let option = self
                .options()
                .into_iter()
                .find(|o| o.key == key)
                .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
            let v = option.check(value)?;
            let text = v.as_str().unwrap_or_default();
            let index = |all: &[(&str, u8)]| all.iter().position(|e| e.0 == text);
            match key {
                OPT_MODE => {
                    let next = Look::from_label(text).ok_or_else(|| DeviceError::Unsupported(format!("no lighting {text:?}")))?;
                    if next == Look::Candela && self.look != Look::Candela {
                        // Every port is sent again with the next frame, static once more.
                        self.sent = Default::default();
                    }
                    self.look = next;
                }
                OPT_SPEED => self.speed_level = index(&SPEEDS).unwrap_or(2),
                OPT_BRIGHTNESS => self.brightness_level = index(&LEVELS).unwrap_or(2),
                OPT_DIRECTION => self.direction = index(&DIRECTIONS).unwrap_or(0),
                _ => {
                    let i = usize::from(key.as_bytes()[key.len() - 1] - b'1');
                    self.colors[i] = Rgb::from_hex(text).unwrap_or(DEFAULT_COLORS[i]);
                }
            }
            self.show_own_effect()?;
            // Back to Candela's colours: the hub's own effects the lighting matches.
            return self.apply_builtin();
        }
        if key == OPT_SMOOTH {
            let option = self.options().into_iter().find(|o| o.key == key);
            let v = option
                .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?
                .check(value)?;
            self.smooth = v.as_bool().unwrap_or(true);
            return self.apply_builtin();
        }
        if key == OPT_PACKET_GAP {
            let option = self.options().into_iter().find(|o| o.key == key);
            let ms = option
                .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?
                .check(value)?
                .as_f64()
                .unwrap_or(PACKET_GAP.as_secs_f64() * 1000.0)
                .round();
            self.gap = Duration::from_millis(ms as u64);
            return Ok(());
        }
        if key == OPT_TRANSFER {
            let option = self.options().into_iter().find(|o| o.key == key);
            let v = option
                .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?
                .check(value)?;
            let control = v.as_str() == Some(CONTROL);
            if control != self.control {
                // A fresh try (also after a refusal), timed afresh.
                self.control = control;
                self.control_refused = None;
                self.color_write = COLOR_WRITE_GUESS;
            }
            return Ok(());
        }
        let option = self
            .options()
            .into_iter()
            .find(|o| o.key == key && o.key == OPT_LED_LIMIT)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        // `check` clamps numbers into the option's range, so the cast cannot wrap.
        self.led_limit = option.check(value)?.as_f64().unwrap_or_default().round() as u16;
        // The hub's own effects are capped by it too.
        if let Some(cycle) = self.cycle.take() {
            self.wanted = self.plan(&cycle);
            self.cycle = Some(cycle);
            return self.apply_builtin();
        }
        Ok(())
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        // Opened only, the hub takes a duty or the hand-back at once, and a release
        // sends nothing after it: the emergency service rescues the ports with one
        // set (`the_emergency_service_rescues_ports_with_one_set`).
        self.hub.fan_channels().into_iter().map(FanChannel::rescued_by_one_set).collect()
    }

    /// Notes the speed Candela wants for the group: while live frames come it goes
    /// out with them, one command per frame (see the module docs), else at once.
    /// A release first sends what still waits (the exit setting the service set
    /// just before), then stops refreshes and reads for the group.
    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let group = port_group(channel)
            .ok_or_else(|| DeviceError::Unsupported(format!("no fan channel {channel}")))?;
        let speed = match set {
            FanSet::Duty(d) => Speed::Duty(duty_byte(d)),
            FanSet::Hardware => Speed::Hardware,
            FanSet::Release => {
                let mut flushed = Ok(());
                while let Some(step) = self.fan_step(group, Instant::now()) {
                    if let Err(e) = self.do_fan_step(step) {
                        flushed = Err(e);
                        break;
                    }
                }
                // No more refreshes or speed reads for it, even if that failed.
                self.speed[group] = Speed::Untouched;
                self.on_hub[group] = Speed::Untouched;
                self.speed_sent[group] = None;
                self.sync_off_sent[group] = false;
                self.fan_error[group] = None;
                return flushed;
            }
        };
        if speed != self.speed[group] && !matches!(speed, Speed::Duty(_)) {
            self.sync_off_sent[group] = false;
        }
        self.speed[group] = speed;
        if !self.streaming() {
            self.fan_steps(usize::MAX);
        }
        match self.fan_error[group].take() {
            // Failed while waiting: retried with the next frame, or now.
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        // The hub is only asked while Candela drives at least one group.
        let engaged = self.speed.iter().any(|s| *s != Speed::Untouched);
        let now = Instant::now();
        self.rpm_wanted = engaged && !self.no_rpm && self.rpm_retry_at.is_none_or(|t| now >= t);
        if !engaged {
            self.rpm = None;
        } else if !self.streaming() {
            self.fan_steps(usize::MAX);
        }
        let rpm = self.rpm.filter(|(_, at)| at.elapsed() <= RPM_FRESH).map(|(r, _)| r);
        (0..GROUPS)
            .filter(|&g| self.fans(g) > 0)
            .map(|g| {
                let duty = match self.speed[g] {
                    Speed::Duty(d) => Some(f32::from(d)),
                    Speed::Untouched | Speed::Hardware => None,
                };
                let rpm = rpm.and_then(|r| r[g]).map(u32::from);
                FanReading::new(UniHubSlInf::fan_channel_id(g), rpm, duty)
            })
            .collect()
    }

    fn sleep_lighting(&self) -> SleepLighting {
        EFFECTS
            .iter()
            .fold(SleepLighting::off_and_dim(), |s, e| s.with_effect(sleep::effect_id(e.0), e.0))
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        // Sent as the `mode` option sends it (see the module docs), then the
        // settings are put back for the wake.
        let (look, level) = match *show {
            SleepShow::Off => (Look::Off, self.brightness_level),
            SleepShow::Effect(id) => match EFFECTS.iter().position(|e| sleep::effect_id(e.0) == id) {
                Some(i) => (Look::Effect(i), self.brightness_level),
                None => return Err(DeviceError::Unsupported(format!("no effect {id} of its own"))),
            },
            SleepShow::Dim { .. } if self.look == Look::Candela => {
                // As frames: rings on the hub's own effects take them again.
                self.go_live();
                return sleep::show_as_frames(self, show);
            }
            SleepShow::Dim { level, .. } => (self.look, dimmer_level(self.brightness_level, level)),
        };
        let look = std::mem::replace(&mut self.look, look);
        let level = std::mem::replace(&mut self.brightness_level, level);
        let shown = self.show_own_effect();
        self.look = look;
        self.brightness_level = level;
        shown
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.started = false;
        self.release_pending()?;
        for group in 0..GROUPS {
            if self.taken[group] {
                self.hand_back(group, self.fans(group).max(1))?;
            }
        }
        self.sent = Default::default();
        self.go_live();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use serde_json::json;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn test_info() -> DeviceInfo {
        DeviceInfo {
            id: "lianli_uni_hub_slinf:test".into(),
            name: "UNI HUB SL-INF".into(),
            vendor: "Lian Li".into(),
            kind: DeviceKind::Fan,
            driver: DRIVER.into(),
            location: "mock".into(),
            serial: None,
            firmware: None,
            product: Some(UNI_HUB_SL_INF.into()),
        }
    }

    fn hub() -> (SlInfHub<MockIo>, MockIo) {
        let mock = MockIo::new();
        (
            SlInfHub::new(mock.clone(), test_info(), Duration::ZERO),
            mock,
        )
    }

    /// A 7-byte feature report starting with `bytes`.
    fn cmd(bytes: &[u8]) -> Vec<u8> {
        let mut v = vec![0u8; protocol::FEATURE_LEN];
        v[..bytes.len()].copy_from_slice(bytes);
        v
    }

    /// Every report sent, output and feature, in order, but passthrough off (which
    /// `start` and the first frame after a resend send; see
    /// `passthrough_goes_off_at_start_and_with_a_resend`).
    fn wire(mock: &MockIo) -> Vec<Vec<u8>> {
        mock.sequence().into_iter().map(|(_, r)| r).filter(|r| *r != passthrough_off()).collect()
    }

    fn passthrough_off() -> Vec<u8> {
        cmd(&[0xE0, 0x10, 0x61, 0x00])
    }

    #[test]
    fn passthrough_goes_off_at_start_and_with_a_resend() {
        let (mut hub, mock) = hub();
        hub.start().unwrap();
        let all = |m: &MockIo| m.sequence().into_iter().map(|(_, r)| r).collect::<Vec<_>>();
        assert_eq!(all(&mock), [passthrough_off()], "before anything else");
        hub.write_frame(&[Rgb::new(9, 9, 9); 60]).unwrap();
        hub.write_frame(&[Rgb::new(8, 9, 9); 60]).unwrap();
        assert_eq!(all(&mock).iter().filter(|r| **r == passthrough_off()).count(), 1, "not with every frame");
        // A still picture sent again: passthrough off first, in case another
        // program turned it on meanwhile.
        hub.forget_shown();
        hub.write_frame(&[Rgb::new(8, 9, 9); 60]).unwrap();
        let sent = all(&mock);
        assert_eq!(sent.iter().filter(|r| **r == passthrough_off()).count(), 2);
        let at = sent.iter().rposition(|r| *r == passthrough_off()).unwrap();
        assert_eq!(sent[at + 1][1], 0x30, "then the frame (the fan counts stay)");
        assert!(sent.iter().all(|r| r[..3] != [0xE0, 0x10, 0x61] || r[3] == 0), "never on");
    }

    /// The first two bytes of every write (report id and command), and its length.
    fn heads(writes: &[Vec<u8>]) -> Vec<(u8, usize)> {
        writes.iter().map(|w| (w[1], w.len())).collect()
    }

    /// One LED port update: colours, static effect.
    fn port_update(port: u8) -> Vec<(u8, usize)> {
        vec![(0x30 + port, 353), (0x10 + port, 7)]
    }

    /// The fan count of a port, both its LED ports' colours, then both effects.
    fn first_update(group: u8) -> Vec<(u8, usize)> {
        let (inner, outer) = (2 * group, 2 * group + 1);
        vec![(0x10, 7), (0x30 + inner, 353), (0x30 + outer, 353), (0x10 + inner, 7), (0x10 + outer, 7)]
    }

    #[test]
    fn supported_entry_matches_openrgbs_interface() {
        let [entry] = SUPPORTED else {
            panic!("one entry")
        };
        assert_eq!((entry.vid, entry.pid), (0x0CF2, Some(0xA102)));
        assert_eq!(entry.interface, Some(1));
        assert_eq!(entry.usage_page, Some(0xFF72));
        assert_eq!(entry.usage, Some(0xA1));
        assert!(entry.experimental);
        assert_eq!(entry.driver, DRIVER);
    }

    #[test]
    fn default_is_three_fans_on_port_one() {
        let (hub, _) = hub();
        let zones = hub.zones();
        let names: Vec<&str> = zones.iter().map(|z| z.name.as_str()).collect();
        assert_eq!(names, ["Port 1 · Fan 1", "Port 1 · Fan 2", "Port 1 · Fan 3"]);
        assert!(zones.iter().all(|z| z.led_count == 20));
        assert!(zones.iter().all(|z| z.product.as_deref() == Some("lianli.sl_inf_120")));
        assert_eq!(hub.total_leds(), 60);
        let drawing = hub.drawing().unwrap();
        assert_eq!(drawing.product.id, "lianli.uni_hub_sl_inf");
        assert_eq!(drawing.leds.len(), 60);
        assert_eq!(hub.info().product.as_deref(), Some("lianli.uni_hub_sl_inf"));
    }

    #[test]
    fn first_frame_sends_openrgbs_sequence_per_port() {
        let (mut hub, mock) = hub();
        hub.start().unwrap();
        let mut frame = vec![Rgb::BLACK; 60];
        for (i, c) in frame.iter_mut().enumerate() {
            *c = Rgb::new(i as u8, 100, 200);
        }
        hub.write_frame(&frame).unwrap();
        let writes = wire(&mock);
        assert_eq!(heads(&writes), first_update(0));

        assert_eq!(writes[0], cmd(&[0xE0, 0x10, 0x60, 0x01, 0x03, 0x00]));
        // Both ports' colours, then both static effects: the ports change together.
        assert_eq!(writes[3], cmd(&[0xE0, 0x10, 0x01, 0x02, 0x00, 0x00]));
        assert_eq!(writes[4], cmd(&[0xE0, 0x11, 0x01, 0x02, 0x00, 0x00]));
        // Inner port: the 8 inner LEDs of fan 1, then of fan 2 (LEDs 20..28), in R B G.
        let inner = &writes[1];
        assert_eq!(&inner[..2], &[0xE0, 0x30]);
        assert_eq!(&inner[2..5], &[0, 200, 100]);
        assert_eq!(inner[2 + 7 * 3], 7);
        assert_eq!(inner[2 + 8 * 3], 20);
        assert_eq!(inner[2 + 23 * 3], 47);
        assert!(inner[2 + 24 * 3..].iter().all(|&b| b == 0));
        // Outer port: LEDs 8..20 of fan 1 first.
        let outer = &writes[2];
        assert_eq!(&outer[..2], &[0xE0, 0x31]);
        assert_eq!(outer[2], 8);
        assert_eq!(outer[2 + 12 * 3], 28);
        assert!(outer[2 + 36 * 3..].iter().all(|&b| b == 0));
    }

    #[test]
    fn fan_ports_go_one_after_another_with_one_pause_each() {
        let (mut hub, mock) = hub();
        hub.sleep = record_sleep;
        hub.gap = Duration::from_millis(12);
        hub.set_option("fans_2", &json!(2)).unwrap();
        hub.start().unwrap();
        take_sleeps();
        hub.write_frame(&[Rgb::new(9, 9, 9); 100]).unwrap();
        // SignalRGB's order per fan port: both rings' colours, both effects. The fan
        // count goes first, the first time only.
        let mut expected = first_update(0);
        expected.extend(first_update(1));
        assert_eq!(heads(&wire(&mock)), expected);
        let kinds: Vec<bool> = mock.sequence().iter().filter(|(_, r)| *r != passthrough_off()).map(|(f, _)| *f).collect();
        assert_eq!(kinds, [true, false, false, true, true].repeat(2), "only colours are output reports");
        // A pause after each fan count (a one-off) and after each fan port.
        assert_eq!(take_sleeps(), vec![Duration::from_millis(12); 4]);
        mock.clear();
        hub.write_frame(&[Rgb::new(8, 8, 8); 100]).unwrap();
        let mut expected = port_update(0);
        expected.insert(1, (0x31, 353));
        expected.push((0x11, 7));
        assert_eq!(&heads(&wire(&mock))[..4], expected);
        assert_eq!(wire(&mock).len(), 8);
        assert_eq!(take_sleeps().len(), 2, "one pause per fan port, none between its packets");
    }

    #[test]
    fn the_hubs_own_effects_are_set_once_and_frames_wait_meanwhile() {
        let (mut hub, mock) = hub();
        hub.start().unwrap();
        hub.write_frame(&[Rgb::new(1, 2, 3); 60]).unwrap();
        mock.clear();

        hub.set_option("mode", &json!("Rainbow")).unwrap();
        let writes = wire(&mock);
        // Both ring ports' palettes (4 fans × 4 colours), then their rainbow effects.
        assert_eq!(heads(&writes), [(0x30, 353), (0x31, 353), (0x10, 7), (0x11, 7), (0x60, 7)]);
        assert_eq!(writes[0][2..5], [255, 0, 0], "palette colour 1, red, in R B G");
        assert_eq!(writes[0][5..8], [0, 0, 255], "colour 2, green");
        assert_eq!(writes[2], cmd(&[0xE0, 0x10, 0x05, 0x00, 0x00, 0x01]), "rainbow, medium, forward, 75 %");
        assert_eq!(writes[4], feature(&[0xE0, 0x60, 0x00, 0x01]), "then the commit");
        assert_eq!(mock.writes().len(), 2, "only the colours are output reports");
        mock.clear();

        // Candela's frames are ignored while the hub runs its own effect.
        hub.write_frame(&[Rgb::new(9, 9, 9); 60]).unwrap();
        assert!(wire(&mock).is_empty());

        // Static colour: one colour per LED; a changed setting goes out at once.
        hub.set_option("color_1", &json!("#00ff00")).unwrap();
        mock.clear();
        hub.set_option("mode", &json!("Static colour")).unwrap();
        let writes = wire(&mock);
        assert_eq!(writes[0][2..2 + 24 * 3].chunks(3).collect::<Vec<_>>(), vec![&[0, 0, 255][..]; 24], "green in every LED (R B G)");
        assert_eq!(writes[2][2], 0x01, "static");
        mock.clear();

        // Back to Candela: the next frame sends every port again.
        hub.set_option("mode", &json!("Candela colours")).unwrap();
        assert!(wire(&mock).is_empty());
        hub.write_frame(&[Rgb::new(9, 9, 9); 60]).unwrap();
        assert_eq!(heads(&wire(&mock)), [(0x30, 353), (0x31, 353), (0x10, 7), (0x11, 7)]);
        assert!(hub.set_option("mode", &json!("Disco")).is_err());
    }

    #[test]
    fn its_sleep_lighting_is_off_dimmed_or_one_of_its_own_effects() {
        let (mut hub, mock) = hub();
        let choices = hub.sleep_lighting();
        assert!(choices.off_and_dim && choices.effects.len() == EFFECTS.len());
        assert!(choices.effects.iter().all(|e| !e.stored), "all from its working memory");
        hub.start().unwrap();
        hub.write_frame(&[Rgb::new(200, 100, 40); 60]).unwrap();
        mock.clear();

        // One of its effects, as the Lighting option sends it; Candela's colours come
        // back with the next start.
        hub.show_sleep(&SleepShow::Effect("meteor")).unwrap();
        let writes = wire(&mock);
        assert_eq!(heads(&writes), [(0x30, 353), (0x31, 353), (0x10, 7), (0x11, 7), (0x60, 7)]);
        assert_eq!(writes[2], cmd(&[0xE0, 0x10, 25, 0x00, 0x00, 0x01]), "meteor, medium, forward, 75 %");
        assert_eq!(hub.look, Look::Candela, "the setting is kept for the wake");
        assert!(hub.show_sleep(&SleepShow::Effect("disco")).is_err());
        mock.clear();

        // Dimmed: the last frame, darker.
        let last = vec![Rgb::new(200, 100, 40); 60];
        hub.show_sleep(&SleepShow::Dim { level: 0.5, last: &last }).unwrap();
        let writes = wire(&mock);
        assert_eq!(writes[0][2..5], [100, 20, 50], "half as bright, in R B G");
        mock.clear();

        // Over an effect of its own, which ignores frames: off is its own off, and
        // dimmed a lower hub brightness.
        hub.set_option("mode", &json!("Rainbow")).unwrap();
        mock.clear();
        hub.show_sleep(&SleepShow::Off).unwrap();
        let writes = wire(&mock);
        assert_eq!(writes[2], cmd(&[0xE0, 0x10, 0x01, 0x00, 0x00, 0x08]), "static, hub brightness off");
        assert!(writes[0][2..].iter().all(|&b| b == 0), "black");
        mock.clear();
        hub.show_sleep(&SleepShow::Dim { level: 0.3, last: &last }).unwrap();
        assert_eq!(wire(&mock)[2], cmd(&[0xE0, 0x10, 0x05, 0x00, 0x00, 0x03]), "rainbow at 25 %");
        assert_eq!((hub.look, hub.brightness_level), (Look::Effect(0), 2));
        assert!(hub.store_sleep_effect("rainbow").is_err(), "nothing is stored");
    }

    #[test]
    fn dimming_picks_the_nearest_hub_brightness() {
        // 25, 50, 75, 100 %, then off.
        assert_eq!(dimmer_level(2, 0.2), 0);
        assert_eq!(dimmer_level(3, 0.5), 1);
        assert_eq!(dimmer_level(3, 1.0), 3);
        assert_eq!(dimmer_level(0, 0.9), 0);
        assert_eq!(dimmer_level(4, 0.5), 4);
    }

    #[test]
    fn options_reach_the_hub_only_while_candela_has_it_and_its_effect_survives_a_pause() {
        let (mut hub, mock) = hub();
        let effects = |mock: &MockIo| -> Vec<u8> {
            wire(mock).iter().filter(|w| (0x10..0x18).contains(&w[1]) && w[2] != 0x60).map(|w| w[2]).collect()
        };
        // Restoring the saved options of a hub that is turned off or paused for a
        // game: nothing goes out.
        hub.set_option("fans_2", &json!(2)).unwrap();
        hub.set_option("color_1", &json!("#00ff00")).unwrap();
        hub.set_option("mode", &json!("Static colour")).unwrap();
        assert!(wire(&mock).is_empty() && mock.features().is_empty());
        // Started: the chosen effect on every port with fans, then the commit.
        hub.start().unwrap();
        assert_eq!(effects(&mock), [0x01; 4], "static on both ring ports of ports 1 and 2");
        assert_eq!(mock.features().last(), Some(&feature(&[0xE0, 0x60, 0x00, 0x01])), "then the commit");
        // Paused for a game: handed back to the hub's rainbow...
        mock.clear();
        hub.stop().unwrap();
        assert_eq!(effects(&mock), [protocol::MODE_RAINBOW; 4]);
        // ...and nothing while paused, not even a changed option.
        mock.clear();
        hub.set_option("mode", &json!("Breathing")).unwrap();
        hub.set_option("fans_3", &json!(1)).unwrap();
        assert!(wire(&mock).is_empty() && mock.features().is_empty());
        // Resumed: the chosen effect again, not the rainbow, on all three ports.
        hub.start().unwrap();
        assert_eq!(effects(&mock), [0x02; 6], "breathing");
        // Candela's own colours chosen while stopped: start leaves the next frame to it.
        hub.stop().unwrap();
        hub.set_option("mode", &json!("Candela colours")).unwrap();
        mock.clear();
        hub.start().unwrap();
        assert!(wire(&mock).is_empty());
    }

    #[test]
    fn unchanged_ports_are_skipped() {
        let (mut hub, mock) = hub();
        hub.start().unwrap();
        let mut frame = vec![Rgb::new(10, 20, 30); 60];
        hub.write_frame(&frame).unwrap();
        mock.clear();

        hub.write_frame(&frame).unwrap();
        assert!(wire(&mock).is_empty());

        frame[50] = Rgb::new(1, 2, 3); // fan 3 (LEDs 40..60), outer ring LED 3
        hub.write_frame(&frame).unwrap();
        assert_eq!(heads(&wire(&mock)), port_update(1));
        mock.clear();

        frame[45] = Rgb::new(1, 2, 3); // fan 3, inner ring LED 6
        hub.write_frame(&frame).unwrap();
        assert_eq!(heads(&wire(&mock)), port_update(0));
    }

    #[test]
    fn a_resend_sends_every_port_again_with_its_static_effect() {
        let (mut hub, mock) = hub();
        hub.start().unwrap();
        let frame = vec![Rgb::new(10, 20, 30); 60];
        hub.write_frame(&frame).unwrap();
        mock.clear();
        hub.forget_shown();
        hub.write_frame(&frame).unwrap();
        // Both rings' colours and effects, as the first time; the fan count stays.
        assert_eq!(heads(&wire(&mock)), first_update(0)[1..].to_vec());
    }

    #[test]
    fn every_led_is_capped() {
        let (mut hub, mock) = hub();
        hub.start().unwrap();
        hub.write_frame(&[Rgb::WHITE; 60]).unwrap();
        let inner = &wire(&mock)[1];
        assert!(inner[2..2 + 24 * 3].iter().all(|&b| b == 153));

        hub.set_option(OPT_LED_LIMIT, &json!(120)).unwrap();
        mock.clear();
        hub.write_frame(&[Rgb::WHITE; 60]).unwrap();
        let writes = wire(&mock);
        assert_eq!(writes.len(), 4, "a lower cap changes every port; the count is known");
        assert!(writes[0][2..2 + 24 * 3].iter().all(|&b| b == 40));
    }

    #[test]
    fn fan_options_shape_the_zones() {
        let (mut hub, mock) = hub();
        let all = hub.options();
        // The lighting choice and the hub's own effects' settings come first.
        let lighting: Vec<&str> = all.iter().take_while(|o| o.group.as_deref() == Some("lighting")).map(|o| o.key.as_str()).collect();
        assert_eq!(lighting, ["mode", "color_1", "color_2", "color_3", "color_4", "effect_speed", "effect_brightness", "effect_direction"]);
        let options = &all[lighting.len()..];
        let keys: Vec<&str> = options.iter().map(|o| o.key.as_str()).collect();
        assert_eq!(keys, ["fans_1", "fans_2", "fans_3", "fans_4", "builtin_effects", "packet_gap", "colour_transfer", "led_limit"]);
        assert_eq!(options[0].value, json!(3.0));
        assert_eq!(options[1].default, json!(0.0));
        assert_eq!((&options[4].value, &options[4].default), (&json!(true), &json!(true)), "smooth built-in effects, on");
        assert_eq!(options[4].group.as_deref(), Some("output"), "with how Candela sends its colours");
        assert_eq!(options[5].default, json!(15.0), "the shortest pause measured to work after effect reports");
        assert_eq!(options[6].value, json!(INTERRUPT));
        assert_eq!(options[7].value, json!(460.0));
        assert!(options[..4].iter().all(|o| o.group.as_deref() == Some("layout")));
        assert!(options[5..].iter().all(|o| o.group.is_none()), "with the driver's settings");

        hub.set_option("fans_3", &json!(2)).unwrap();
        hub.set_option("fans_1", &json!(9)).unwrap();
        let zones = hub.zones();
        assert_eq!(zones.len(), 6);
        assert_eq!(zones[3].name, "Port 1 · Fan 4");
        assert_eq!(zones[5].name, "Port 3 · Fan 2");
        assert_eq!(hub.total_leds(), 120);
        assert_eq!(hub.options().iter().find(|o| o.key == "fans_1").unwrap().value, json!(4.0), "clamped to 4");
        assert_eq!(hub.drawing().unwrap().leds.len(), 120);

        hub.start().unwrap();
        hub.write_frame(&vec![Rgb::new(1, 1, 1); 120]).unwrap();
        let writes = wire(&mock);
        assert_eq!(writes.len(), 10);
        assert_eq!(writes[0], cmd(&[0xE0, 0x10, 0x60, 0x01, 0x04]));
        assert_eq!(writes[5], cmd(&[0xE0, 0x10, 0x60, 0x03, 0x02]));
        let mut expected = first_update(0);
        expected.extend(first_update(2));
        assert_eq!(heads(&writes), expected);
        mock.clear();

        // A changed count goes out once, before the port's next update.
        hub.set_option("fans_3", &json!(1)).unwrap();
        hub.write_frame(&vec![Rgb::new(1, 1, 1); 100]).unwrap();
        let writes = wire(&mock);
        assert_eq!(writes[0], cmd(&[0xE0, 0x10, 0x60, 0x03, 0x01]));
        assert_eq!(heads(&writes), first_update(2), "port 3's rings got shorter");
    }

    #[test]
    fn invalid_options_are_rejected() {
        let (mut hub, _) = hub();
        assert!(hub.set_option("fans_5", &json!(1)).is_err());
        assert!(hub.set_option("fans_1", &json!("three")).is_err());
        assert!(hub.set_option("power_limit", &json!(0.5)).is_err());
        hub.set_option("fans_2", &json!(-3)).unwrap();
        assert_eq!(hub.fans(1), 0);
        hub.set_option(OPT_LED_LIMIT, &json!(50)).unwrap();
        assert_eq!(hub.led_limit, 120);
        hub.set_option(OPT_LED_LIMIT, &json!(999)).unwrap();
        assert_eq!(hub.led_limit, 460);
        hub.set_option("fans_1", &json!(2.4)).unwrap();
        assert_eq!(hub.fans(0), 2);
    }

    #[test]
    fn a_group_set_to_zero_is_handed_back() {
        let (mut hub, mock) = hub();
        hub.set_option("fans_2", &json!(1)).unwrap();
        hub.start().unwrap();
        hub.write_frame(&vec![Rgb::new(9, 9, 9); 80]).unwrap();
        mock.clear();

        hub.set_option("fans_1", &json!(0)).unwrap();
        assert_eq!(hub.total_leds(), 20);
        hub.write_frame(&[Rgb::new(9, 9, 9); 20]).unwrap();
        let writes = wire(&mock);
        assert_eq!(writes.len(), 4, "only the hand-back (its count is known); port 2 is unchanged");
        assert_eq!(writes[0][1], 0x30);
        assert!(writes[0][2..].iter().all(|&b| b == 0));
        assert_eq!(writes[1], cmd(&[0xE0, 0x10, 0x05, 0x00, 0x00, 0x01]));
        assert_eq!(writes[3], cmd(&[0xE0, 0x11, 0x05, 0x00, 0x00, 0x01]));
        mock.clear();

        // Untouched groups are never handed back.
        hub.set_option("fans_4", &json!(2)).unwrap();
        hub.set_option("fans_4", &json!(0)).unwrap();
        hub.write_frame(&[Rgb::new(9, 9, 9); 20]).unwrap();
        assert!(wire(&mock).is_empty());
    }

    #[test]
    fn stop_hands_back_what_was_taken() {
        let (mut hub, mock) = hub();
        hub.set_option("fans_2", &json!(2)).unwrap();
        hub.start().unwrap();
        hub.stop().unwrap();
        assert!(wire(&mock).is_empty(), "nothing taken yet");

        hub.start().unwrap();
        hub.write_frame(&vec![Rgb::new(5, 6, 7); 100]).unwrap();
        mock.clear();
        hub.stop().unwrap();
        let writes = wire(&mock);
        assert_eq!(writes.len(), 8, "both ports' LED ports; the counts are known");
        assert_eq!(writes[0][1], 0x30);
        assert_eq!(writes[4][1], 0x32);
        assert_eq!(writes[6][1], 0x33);
        assert_eq!(writes[7], cmd(&[0xE0, 0x13, 0x05, 0x00, 0x00, 0x01]));
        assert!(writes.iter().all(|w| w[1] != 0x60), "never the commit");
        mock.clear();

        // Resumed by the service: everything is sent again, counts included.
        hub.start().unwrap();
        hub.write_frame(&vec![Rgb::new(5, 6, 7); 100]).unwrap();
        assert_eq!(wire(&mock).len(), 10);
    }

    #[test]
    fn capabilities_reflect_the_groups() {
        let (mut hub, _) = hub();
        hub.gap = PACKET_GAP;
        hub.effect_spacing = EFFECT_SPACING;
        let caps = hub.capabilities();
        assert_eq!(caps.keepalive_ms, None);
        assert_eq!(caps.output.max_fps(), Some(30.0));
        assert!(caps.notes.iter().any(|n| n.contains("460")));
        // The plain disclaimer that fast motion steps, with the way to get it smooth.
        assert!(caps.notes.iter().any(|n| n.contains("can't show fast motion") && n.contains("Smooth built-in effects on")), "{:?}", caps.notes);
        for g in 1..=4 {
            hub.set_option(&format!("fans_{g}"), &json!(4)).unwrap();
        }
        // The ceiling stays; the pauses decide the rate, which the notes estimate.
        // 4 × (2 × 6 + 2 × 1 + 15) ms = 116 ms by default.
        assert!((8.5..8.7).contains(&hub.estimated_fps()), "{}", hub.estimated_fps());
        assert!(hub.capabilities().notes.iter().any(|n| n.contains("15 ms") && n.contains("about 9 updates")), "{:?}", hub.capabilities().notes);
        hub.set_option(OPT_PACKET_GAP, &json!(5)).unwrap();
        assert_eq!(hub.capabilities().output.max_fps(), Some(30.0));
        assert!((13.0..13.3).contains(&hub.estimated_fps()), "{}", hub.estimated_fps());
        assert!(hub.capabilities().notes.iter().any(|n| n.contains("5 ms") && n.contains("about 13") && n.contains("6 ms each")));
        hub.set_option("fans_2", &json!(0)).unwrap();
        hub.set_option("fans_3", &json!(0)).unwrap();
        hub.set_option("fans_4", &json!(0)).unwrap();
        hub.set_option(OPT_PACKET_GAP, &json!(1)).unwrap();
        // One port at 1 ms: a ring takes a new colour every 35 ms at most.
        assert!((28.0..29.0).contains(&hub.estimated_fps()), "{}", hub.estimated_fps());
        assert!(hub.capabilities().notes.iter().any(|n| n.contains("about 29 updates") && n.contains("every 35 ms")));
        assert!(hub.set_option(OPT_PACKET_GAP, &json!("fast")).is_err());
        for g in 1..=4 {
            hub.set_option(&format!("fans_{g}"), &json!(0)).unwrap();
        }
        assert_eq!(hub.total_leds(), 0);
        hub.write_frame(&[]).unwrap();
    }

    /// The hub drops a ring's effect report that comes less than 35 ms after its
    /// last: one port updated quickly waits for that, then takes the lighting as
    /// it stands by then; a port that waited long enough doesn't wait.
    #[test]
    fn a_ring_gets_its_next_update_35_ms_after_its_last() {
        let (mut hub, mock) = hub();
        hub.sleep = record_sleep;
        hub.effect_spacing = EFFECT_SPACING;
        hub.start().unwrap();
        take_sleeps();
        hub.write_frame(&[Rgb::new(1, 1, 1); 60]).unwrap();
        assert!(take_sleeps().is_empty(), "the first update waits for nothing");
        mock.clear();
        let total = hub.total_leds();
        let mut fresher = || Some(vec![Rgb::new(7, 0, 0); total]);
        hub.write_frame_fresh(&[Rgb::new(2, 2, 2); 60], &mut fresher).unwrap();
        let slept = take_sleeps();
        assert_eq!(slept.len(), 1, "{slept:?}");
        assert!(slept[0] > Duration::from_millis(30) && slept[0] <= EFFECT_SPACING, "{slept:?}");
        let reds: Vec<u8> = mock.writes().iter().map(|w| w[2]).collect();
        assert_eq!(reds, [7, 7], "the lighting as it stood after the wait");
        // Long enough ago: no wait.
        hub.effect_at = [Some(Instant::now() - EFFECT_SPACING); PORTS];
        hub.write_frame(&[Rgb::new(3, 3, 3); 60]).unwrap();
        assert!(take_sleeps().is_empty());
        // The hand-back's effects count too.
        hub.set_option("fans_1", &json!(0)).unwrap();
        assert!(hub.effect_at[0].is_some_and(|t| t.elapsed() < Duration::from_secs(1)));
    }

    /// The debug line every 10 s: updates a second, frames that came, rings sent
    /// and left out, write times, pauses and fan commands.
    #[test]
    fn the_rate_line_counts_updates_rings_writes_and_pauses() {
        let (mut hub, _mock) = hub();
        hub.sleep = record_sleep;
        hub.gap = Duration::from_millis(15);
        hub.set_option("fans_2", &json!(1)).unwrap();
        hub.start().unwrap();
        hub.stats = Stats::new(Instant::now());
        let total = hub.total_leds();
        hub.write_frame(&vec![Rgb::new(1, 1, 1); total]).unwrap();
        hub.write_frame(&vec![Rgb::new(1, 1, 1); total]).unwrap();
        let mut second = vec![Rgb::new(1, 1, 1); total];
        second[0] = Rgb::new(9, 9, 9);
        hub.write_frame(&second).unwrap();
        take_sleeps();
        let start = hub.stats.since;
        assert_eq!(hub.stats.line(start + Duration::from_secs(9), hub.gap, None), None, "not yet");
        let line = hub.stats.line(start + STATS_EVERY, hub.gap, None).expect("after 10 s");
        assert!(line.starts_with("0.2 updates a second over 10 s (3 frames came, 1 sent nothing new); 5 rings sent, 7 left out as unchanged; colour reports"), "{line}");
        // Two fan counts, two full updates and one of port 1: five pauses.
        assert!(line.contains("75 ms in pauses (15 ms each), 0 ms waiting for a ring's 35 ms"), "{line}");
        assert!(line.ends_with("0 fan commands or speed reads took 0 ms"), "{line}");
        assert_eq!(hub.stats.frames, 0, "counting starts afresh");
    }

    #[test]
    fn wrong_frame_length_is_rejected() {
        let (mut hub, mock) = hub();
        hub.start().unwrap();
        assert!(matches!(
            hub.write_frame(&[Rgb::BLACK; 59]),
            Err(DeviceError::Protocol(_))
        ));
        assert!(wire(&mock).is_empty());
    }

    /// Writes fail while `fail` is set.
    struct Flaky {
        inner: MockIo,
        fail: Arc<AtomicBool>,
    }

    impl HidIo for Flaky {
        fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
            if self.fail.load(Ordering::SeqCst) {
                return Err(DeviceError::Io("unplugged".into()));
            }
            self.inner.write(data)
        }
        fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
            self.inner.read_timeout(buf, timeout_ms)
        }
        fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
            self.inner.send_feature_report(data)
        }
        fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
            self.inner.get_feature_report(buf)
        }
    }

    #[test]
    fn a_failed_port_is_resent() {
        let mock = MockIo::new();
        let fail = Arc::new(AtomicBool::new(false));
        let io = Flaky {
            inner: mock.clone(),
            fail: Arc::clone(&fail),
        };
        let mut hub = SlInfHub::new(io, test_info(), Duration::ZERO);
        hub.start().unwrap();
        let frame = vec![Rgb::new(1, 2, 3); 60];
        fail.store(true, Ordering::SeqCst);
        assert!(hub.write_frame(&frame).is_err());
        fail.store(false, Ordering::SeqCst);
        hub.write_frame(&frame).unwrap();
        assert_eq!(heads(&wire(&mock)), first_update(0), "the count is resent too");

        // A failed hand-back stays pending and is retried by the next stop.
        fail.store(true, Ordering::SeqCst);
        assert!(hub.stop().is_err());
        fail.store(false, Ordering::SeqCst);
        mock.clear();
        hub.stop().unwrap();
        assert_eq!(wire(&mock).len(), 4);
    }

    #[test]
    fn firmware_comes_from_the_product_string() {
        assert_eq!(
            firmware_from_product("LianLi-UNI FAN-SL-Infinity-v1.4").as_deref(),
            Some("v1.4")
        );
        assert_eq!(firmware_from_product("UNI HUB"), None);
        assert_eq!(firmware_from_product("LianLi-Infinity"), None);
        assert_eq!(firmware_from_product("x-"), None);
    }

    /// A 7-byte feature report starting with `bytes`.
    fn feature(bytes: &[u8]) -> Vec<u8> {
        let mut v = vec![0u8; protocol::FEATURE_LEN];
        v[..bytes.len()].copy_from_slice(bytes);
        v
    }

    /// The speed report the hub answers with: four big-endian speeds.
    fn rpm_report(rpm: [u16; 4]) -> Vec<u8> {
        let mut v = vec![0u8; protocol::INPUT_LEN];
        v[0] = 0xE0;
        for (g, r) in rpm.iter().enumerate() {
            v[1 + 2 * g..3 + 2 * g].copy_from_slice(&r.to_be_bytes());
        }
        v
    }

    #[test]
    fn each_port_with_fans_is_a_fan_channel() {
        let (mut hub, mock) = hub();
        hub.set_option("fans_4", &json!(2)).unwrap();
        let channels = hub.fan_channels();
        let ids: Vec<&str> = channels.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["port1", "port4"], "ports set to 0 fans have none");
        assert_eq!(channels[0].name, "Port 1");
        assert_eq!((channels[0].fans, channels[1].fans), (3, 2));
        let c = &channels[0];
        assert_eq!((c.min_duty, c.max_duty, c.floor, c.can_stop, c.has_rpm), (10.0, 100.0, None, false, true));
        assert_eq!(c.min_duty, f32::from(protocol::MIN_DUTY), "the model and the wire agree");
        assert!(hub.set_fan("port5", FanSet::Duty(50.0)).is_err());
        assert!(hub.set_fan("fan", FanSet::Hardware).is_err());
        // A port that lost its fans still takes its exit setting and release.
        hub.set_fan("port4", FanSet::Duty(50.0)).unwrap();
        hub.set_option("fans_4", &json!(0)).unwrap();
        assert_eq!(hub.fan_channels().len(), 1);
        mock.clear();
        hub.set_fan("port4", FanSet::Hardware).unwrap();
        hub.set_fan("port4", FanSet::Release).unwrap();
        assert_eq!(mock.features(), vec![feature(&[0xE0, 0x10, 0x62, 0x88])]);
        assert_eq!(hub.speed[3], Speed::Untouched);
    }

    #[test]
    fn unmanaged_groups_get_no_fan_io() {
        let (mut hub, mock) = hub();
        hub.start().unwrap();
        hub.write_frame(&[Rgb::new(1, 2, 3); 60]).unwrap();
        for _ in 0..3 {
            let readings = hub.fan_readings();
            assert_eq!(readings.len(), 1, "port 1, the only one with fans");
            assert!(readings.iter().all(|r| r.rpm.is_none() && r.duty.is_none()));
        }
        hub.stop().unwrap();
        assert_eq!(speed_io(&mock), 0, "no fan report at all");
        assert_eq!(mock.input_requests(), 0);
    }

    #[test]
    fn a_duty_goes_out_as_sync_off_then_speed_and_is_refreshed() {
        let (mut hub, mock) = hub();
        hub.set_fan("port1", FanSet::Duty(46.6)).unwrap();
        assert_eq!(
            mock.features(),
            vec![
                feature(&[0xE0, 0x10, 0x62, 0x10]),
                feature(&[0xE0, 0x20, 0x00, 47]),
            ]
        );
        assert!(mock.writes().is_empty(), "feature reports, not output reports");
        mock.clear();
        hub.set_fan("port1", FanSet::Duty(47.2)).unwrap();
        assert!(mock.features().is_empty(), "the same byte isn't sent again at once");
        // The keepalive is due after 5 s.
        hub.speed_sent[0] = Some(Instant::now() - SPEED_KEEPALIVE);
        hub.set_fan("port1", FanSet::Duty(47.0)).unwrap();
        assert_eq!(mock.features().len(), 2);
        mock.clear();
        // A new duty goes out at once; below 10 % is raised to the firmware's minimum.
        hub.set_fan("port4", FanSet::Duty(3.0)).unwrap();
        assert_eq!(
            mock.features(),
            vec![feature(&[0xE0, 0x10, 0x62, 0x80]), feature(&[0xE0, 0x23, 0x00, 10])]
        );
        mock.clear();
        hub.set_fan("port4", FanSet::Duty(f32::NAN)).unwrap();
        assert_eq!(mock.features()[1], feature(&[0xE0, 0x23, 0x00, 100]), "unknown means full");
    }

    /// What the emergency service does with a hub it opened afresh (never started):
    /// one port at full speed and one handed back, then the release. Each goes out
    /// at once, the speeds are read, and the release sends nothing more.
    #[test]
    fn the_emergency_service_rescues_ports_with_one_set() {
        let (mut hub, mock) = hub();
        hub.set_option("fans_2", &json!(2)).unwrap();
        assert!(hub.fan_channels().iter().all(|c| c.rescued_by == candela_core::RescueBy::OneSet));
        mock.push_input_reply(rpm_report([1900, 800, 0, 0]));
        let sets = [("port1".to_string(), FanSet::Duty(100.0)), ("port2".to_string(), FanSet::Hardware)];
        let done = hub.rescue_fans(&sets);
        assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
        assert_eq!(
            mock.features(),
            vec![
                feature(&[0xE0, 0x10, 0x62, 0x10]),
                feature(&[0xE0, 0x20, 0x00, 100]),
                feature(&[0xE0, 0x10, 0x62, 0x22]),
                feature(&[0xE0, 0x50, 0x00]),
            ],
            "port 1 off sync and at 100 %, port 2 back on sync, the speed request"
        );
        assert!(mock.writes().is_empty());
        assert_eq!((hub.speed[0], hub.speed[1]), (Speed::Untouched, Speed::Untouched), "let go of");
    }

    #[test]
    fn hardware_hands_the_group_back_to_the_motherboard_once() {
        let (mut hub, mock) = hub();
        hub.set_fan("port2", FanSet::Duty(60.0)).unwrap();
        mock.clear();
        hub.set_fan("port2", FanSet::Hardware).unwrap();
        assert_eq!(mock.features(), vec![feature(&[0xE0, 0x10, 0x62, 0x22])]);
        hub.speed_sent[1] = Some(Instant::now() - SPEED_KEEPALIVE * 10);
        hub.set_fan("port2", FanSet::Hardware).unwrap();
        assert_eq!(mock.features().len(), 1, "sent once, not refreshed");
        hub.set_option("fans_2", &json!(1)).unwrap();
        assert_eq!(hub.fan_readings()[1], FanReading::new("port2", None, None));
    }

    #[test]
    fn speeds_are_read_while_a_group_is_driven() {
        let (mut hub, mock) = hub();
        for port in 2..=4 {
            hub.set_option(&format!("fans_{port}"), &json!(1)).unwrap();
        }
        hub.set_fan("port1", FanSet::Duty(50.0)).unwrap();
        hub.set_fan("port3", FanSet::Hardware).unwrap();
        mock.clear();
        mock.push_input_reply(rpm_report([1180, 0, 950, 0xC350]));
        let r = hub.fan_readings();
        assert_eq!(mock.features(), vec![feature(&[0xE0, 0x50, 0x00])], "the speed request");
        assert_eq!(mock.input_requests(), 1);
        assert_eq!((r[0].rpm, r[0].duty), (Some(1180), Some(50.0)));
        assert_eq!((r[1].rpm, r[1].duty), (Some(0), None), "an untouched group still shows its speed");
        assert_eq!((r[2].rpm, r[2].duty), (Some(950), None));
        assert_eq!(r[3].rpm, None, "50000 rpm is the idle buffer, not a speed");
        // No reply: no speeds, no error, and no new request for a while (it may
        // have blocked the lighting until the USB timeout).
        assert!(hub.fan_readings().iter().all(|r| r.rpm.is_none()));
        mock.clear();
        mock.push_input_reply(rpm_report([900, 0, 0, 0]));
        assert!(hub.fan_readings().iter().all(|r| r.rpm.is_none()));
        assert_eq!(mock.input_requests(), 0, "backing off");
        let first_wait = hub.rpm_retry_at.unwrap() - Instant::now();
        assert!(first_wait <= RPM_RETRY && first_wait > RPM_RETRY / 2);
        hub.rpm_retry_at = Some(Instant::now());
        assert_eq!(hub.fan_readings()[0].rpm, Some(900), "tried again later");
        assert_eq!((hub.rpm_failures, hub.rpm_retry_at), (0, None));

        // Released groups are left alone: no refresh, no more reads once all are.
        hub.set_fan("port1", FanSet::Release).unwrap();
        hub.set_fan("port3", FanSet::Release).unwrap();
        mock.clear();
        hub.fan_readings();
        assert!(mock.features().is_empty());
        assert_eq!(mock.input_requests(), 0);
    }

    #[test]
    fn fan_speed_and_lighting_share_the_handle() {
        let (mut hub, mock) = hub();
        hub.start().unwrap();
        let frame = vec![Rgb::new(10, 20, 30); 60];
        hub.write_frame(&frame).unwrap();
        // Frames come: the duty goes out with them, one command per frame.
        hub.set_fan("port1", FanSet::Duty(30.0)).unwrap();
        assert_eq!(speed_io(&mock), 0, "waits for the next frame");
        hub.write_frame(&frame).unwrap();
        hub.write_frame(&frame).unwrap();
        let writes = wire(&mock);
        assert_eq!(writes.len(), 7, "the unchanged frames after the speed are skipped as before");
        assert_eq!(speed_io(&mock), 2);
        // A fan count change is lighting's business; the speed stays.
        hub.set_option("fans_1", &json!(2)).unwrap();
        hub.write_frame(&[Rgb::new(1, 1, 1); 40]).unwrap();
        assert_eq!(speed_io(&mock), 2, "no speed traffic from lighting");
        // A lighting stop hands the colours back but leaves the speed alone.
        mock.clear();
        hub.stop().unwrap();
        assert_eq!(speed_io(&mock), 0);
        assert_eq!(wire(&mock).len(), 4);
        assert_eq!(hub.speed[0], Speed::Duty(30));
    }

    /// A duty that failed half-way took the port off the motherboard's signal all the
    /// same: giving it back isn't skipped as if the motherboard still had it.
    #[test]
    fn a_port_goes_back_to_the_motherboard_after_a_duty_that_failed() {
        for fails in [&[true][..], &[false, true]] {
            let (mut hub, mock) = hub();
            hub.set_fan("port1", FanSet::Hardware).unwrap();
            // Sync off, then the duty.
            mock.fail_features(fails);
            assert!(hub.set_fan("port1", FanSet::Duty(50.0)).is_err());
            mock.clear();
            hub.set_fan("port1", FanSet::Hardware).unwrap();
            hub.set_fan("port1", FanSet::Release).unwrap();
            assert_eq!(mock.features(), [protocol::pwm_sync(0, true).to_vec()], "once");
        }
    }

    /// The other way round: the duty from before goes out again.
    #[test]
    fn a_port_is_taken_again_after_a_hand_back_that_failed() {
        let (mut hub, mock) = hub();
        hub.set_fan("port1", FanSet::Duty(50.0)).unwrap();
        mock.fail_features(&[true]);
        assert!(hub.set_fan("port1", FanSet::Hardware).is_err());
        mock.clear();
        hub.set_fan("port1", FanSet::Duty(50.0)).unwrap();
        assert_eq!(mock.features().len(), 2, "sync off and the duty");
    }

    #[test]
    fn a_failed_speed_write_is_retried() {
        struct NoFeatures(MockIo);
        impl HidIo for NoFeatures {
            fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
                self.0.write(data)
            }
            fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
                self.0.read_timeout(buf, timeout_ms)
            }
            fn send_feature_report(&mut self, _data: &[u8]) -> DeviceResult<()> {
                Err(DeviceError::Io("pipe".into()))
            }
            fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
                self.0.get_feature_report(buf)
            }
        }
        let mut hub = SlInfHub::new(NoFeatures(MockIo::new()), test_info(), Duration::ZERO);
        assert!(hub.set_fan("port1", FanSet::Duty(40.0)).is_err());
        assert_eq!(hub.on_hub[0], Speed::Untouched, "not noted as sent, so the next call retries");
        assert!(hub.set_fan("port1", FanSet::Duty(40.0)).is_err(), "tried again");
        // While frames come, the failure shows up with the group's next call.
        hub.frame_at = Some(Instant::now());
        hub.fan_steps(1);
        assert!(hub.set_fan("port1", FanSet::Duty(40.0)).is_err());
        assert!(hub.set_fan("port1", FanSet::Duty(40.0)).is_ok(), "nothing new failed since");
        // A release whose exit setting can't go out still lets the port go.
        assert!(hub.set_fan("port1", FanSet::Release).is_err());
        assert_eq!(hub.speed[0], Speed::Untouched, "no more refreshes for it");
        assert!(hub.set_fan("port1", FanSet::Release).is_ok());
        // Without input reports on request the speeds are simply unknown.
        hub.speed[0] = Speed::Duty(40);
        assert!(hub.fan_readings().iter().all(|r| r.rpm.is_none()));
    }

    #[test]
    fn writes_are_paced() {
        let mock = MockIo::new();
        let mut hub = SlInfHub::new(mock.clone(), test_info(), Duration::from_millis(2));
        hub.start().unwrap();
        let started = std::time::Instant::now();
        hub.write_frame(&[Rgb::new(1, 2, 3); 60]).unwrap();
        assert_eq!(wire(&mock).len(), 5);
        // The fan count's pause and the fan port's.
        assert!(started.elapsed() >= Duration::from_millis(4));
    }

    // Pauses taken on this thread (tests set `hub.sleep = record_sleep`).
    thread_local! {
        static SLEPT: std::cell::RefCell<Vec<Duration>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    fn record_sleep(d: Duration) {
        SLEPT.with(|s| s.borrow_mut().push(d));
    }

    fn take_sleeps() -> Vec<Duration> {
        SLEPT.with(|s| std::mem::take(&mut *s.borrow_mut()))
    }

    /// Fan-speed reports sent: duties, PWM sync and speed requests.
    fn speed_io(mock: &MockIo) -> usize {
        mock.features().iter().filter(|f| (0x20..0x24).contains(&f[1]) || f[1..3] == [0x10, 0x62] || f[1] == 0x50).count()
    }

    /// Windows-like time on the wire, in ms: hidapi pads every output report to the
    /// interface's longest (353 bytes), which goes over a full-speed interrupt
    /// endpoint 64 bytes per 1-ms frame; a feature report is a control transfer of
    /// about a millisecond.
    fn wire_ms(mock: &MockIo) -> u64 {
        mock.sequence().iter().map(|(feature, _)| if *feature { 1 } else { 353u64.div_ceil(64) }).sum()
    }

    #[test]
    fn a_full_frame_with_four_ports_takes_about_a_tenth_of_a_second() {
        let (mut hub, mock) = hub();
        hub.sleep = record_sleep;
        hub.gap = PACKET_GAP;
        for g in 1..=4 {
            hub.set_option(&format!("fans_{g}"), &json!(4)).unwrap();
        }
        let estimate = hub.frame_time();
        hub.start().unwrap();
        hub.write_frame(&[Rgb::new(1, 1, 1); 320]).unwrap();
        mock.clear();
        take_sleeps();
        // Every ring changes: 8 colour reports, 8 effects, 4 pauses.
        hub.write_frame(&[Rgb::new(2, 2, 2); 320]).unwrap();
        assert_eq!((mock.writes().len(), mock.features().len()), (8, 8));
        let paused: Duration = take_sleeps().iter().sum();
        assert_eq!(paused, PACKET_GAP * 4);
        let frame = Duration::from_millis(wire_ms(&mock)) + paused;
        assert_eq!(frame, Duration::from_millis(116), "4 × (2 × 6 + 2 × 1 + 15) ms");
        assert_eq!(estimate, frame, "the estimate before any write was timed");
        // The sequence this replaced: 16 output reports (OpenRGB's 65-byte effect
        // padded to 353 on Windows), 5 ms after each: under 6 updates a second, the
        // "about 5" seen on the hub.
        let old = Duration::from_millis(16 * (353u64.div_ceil(64) + 5));
        assert!(1.0 / old.as_secs_f32() < 6.0);
        assert!(1.0 / frame.as_secs_f32() > 8.5);
        // Only one fan port changed: a quarter of it.
        mock.clear();
        let mut frame = vec![Rgb::new(2, 2, 2); 320];
        frame[100] = Rgb::new(200, 0, 0);
        hub.write_frame(&frame).unwrap();
        let paused: Duration = take_sleeps().iter().sum();
        assert_eq!(Duration::from_millis(wire_ms(&mock)) + paused, Duration::from_millis(15 + 6 + 1));
        // The lowest pause the option allows: about 16 updates a second.
        hub.set_option(OPT_PACKET_GAP, &json!(1)).unwrap();
        hub.color_write = COLOR_WRITE_GUESS;
        hub.feature_write = FEATURE_WRITE_GUESS;
        assert!((16.0..17.0).contains(&hub.estimated_fps()), "{}", hub.estimated_fps());
    }

    /// What one frame cost on the wire (see [`wire_ms`]) with its pauses, in ms.
    fn frame_ms(hub: &mut SlInfHub<MockIo>, mock: &MockIo, frame: &[Rgb]) -> u64 {
        mock.clear();
        take_sleeps();
        hub.write_frame(frame).unwrap();
        wire_ms(mock) + take_sleeps().iter().map(|d| d.as_millis() as u64).sum::<u64>()
    }

    /// Fan control sets every port at once and the refreshes all fall due
    /// together: each frame still carries at most one fan command or the speed
    /// read (one packet and one pause, 13 ms on 104), instead of all of them
    /// going out between two frames (a 117 ms hitch).
    #[test]
    fn fan_commands_go_out_one_per_frame_while_frames_come() {
        let (mut hub, mock) = hub();
        hub.sleep = record_sleep;
        hub.gap = PACKET_GAP;
        for g in 1..=4 {
            hub.set_option(&format!("fans_{g}"), &json!(4)).unwrap();
        }
        hub.start().unwrap();
        let frame = |k: u8| vec![Rgb::new(k, k, k); 320];
        hub.write_frame(&frame(1)).unwrap();
        mock.clear();
        for g in 1..=4 {
            hub.set_fan(&format!("port{g}"), FanSet::Duty(40.0)).unwrap();
        }
        mock.push_input_reply(rpm_report([900, 910, 920, 930]));
        assert!(hub.fan_readings().iter().all(|r| r.rpm.is_none() && r.duty == Some(40.0)), "the read waits for a frame");
        assert_eq!(speed_io(&mock), 0, "nothing between frames");
        let mut fan_io = Vec::new();
        let mut costs = Vec::new();
        for k in 2..=11 {
            costs.push(frame_ms(&mut hub, &mock, &frame(k)));
            let fan = |f: &Vec<u8>| (0x20..0x24).contains(&f[1]) || f[1..3] == [0x10, 0x62] || f[1] == 0x50;
            fan_io.extend(mock.features().into_iter().filter(fan).map(|f| f[1..4].to_vec()));
            assert!(speed_io(&mock) <= 1, "frame {k}: one fan command at most");
        }
        // Each port's sync off then its duty, port after port, then the read.
        let mut expected = Vec::new();
        for g in 0..4u8 {
            expected.push(vec![0x10, 0x62, 0x10 << g]);
            expected.push(vec![0x20 + g, 0x00, 40]);
        }
        expected.push(vec![0x50, 0x00, 0x00]);
        assert_eq!(fan_io, expected);
        assert_eq!(hub.on_hub, [Speed::Duty(40); 4]);
        assert_eq!(hub.fan_readings()[2].rpm, Some(920));
        assert!(costs[..9].iter().all(|&c| c == 116 + 16), "{costs:?}");
        assert_eq!(costs[9], 116, "nothing waits any more");

        // Every refresh due at once: spread over the next frames too.
        hub.speed_sent = [Some(Instant::now() - SPEED_KEEPALIVE); GROUPS];
        let costs: Vec<u64> = (12..=21).map(|k| frame_ms(&mut hub, &mock, &frame(k))).collect();
        assert!(costs.iter().all(|&c| c <= 116 + 16), "{costs:?}");
        assert!(hub.speed_sent.iter().all(|t| t.is_some_and(|t| t.elapsed() < SPEED_KEEPALIVE)), "all refreshed");
        // The old way, for comparison: all eight commands and the read between
        // two frames, each with its pause.
        assert_eq!(9 * (1 + 12), 117);
    }

    /// Fan commands don't wait for the lighting to work: a frame whose colours
    /// fail still sends its fan command.
    #[test]
    fn fan_commands_go_out_while_the_lighting_fails() {
        struct NoOutput(MockIo);
        impl HidIo for NoOutput {
            fn write(&mut self, _data: &[u8]) -> DeviceResult<usize> {
                Err(DeviceError::Io("pipe".into()))
            }
            fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
                self.0.read_timeout(buf, timeout_ms)
            }
            fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
                self.0.send_feature_report(data)
            }
            fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
                self.0.get_feature_report(buf)
            }
        }
        let mock = MockIo::new();
        let mut hub = SlInfHub::new(NoOutput(mock.clone()), test_info(), Duration::ZERO);
        hub.start().unwrap();
        let frame = vec![Rgb::new(9, 9, 9); hub.total_leds()];
        assert!(hub.write_frame(&frame).is_err(), "the colours don't get through");
        hub.set_fan("port1", FanSet::Duty(40.0)).unwrap();
        assert_eq!(speed_io(&mock), 0, "frames come: it waits for one");
        assert!(hub.write_frame(&frame).is_err());
        assert_eq!(speed_io(&mock), 1, "the sync off went out all the same");
        assert!(hub.write_frame(&frame).is_err());
        assert_eq!(speed_io(&mock), 2, "and the duty");
        assert_eq!(hub.on_hub[0], Speed::Duty(40));
    }

    #[test]
    fn with_no_frames_fan_commands_go_out_at_once_and_a_release_sends_what_waits() {
        let (mut hub, mock) = hub();
        hub.set_fan("port1", FanSet::Duty(50.0)).unwrap();
        assert_eq!(speed_io(&mock), 2, "no frames: at once");
        mock.push_input_reply(rpm_report([1200, 0, 0, 0]));
        assert_eq!(hub.fan_readings()[0].rpm, Some(1200), "read at once too");
        hub.start().unwrap();
        hub.write_frame(&[Rgb::new(1, 2, 3); 60]).unwrap();
        mock.clear();
        // Frames come: the exit setting waits for one, but a release sends it
        // first, so the port is handed back before it is let go of.
        hub.set_fan("port1", FanSet::Hardware).unwrap();
        assert_eq!(speed_io(&mock), 0);
        hub.set_fan("port1", FanSet::Release).unwrap();
        assert_eq!(mock.features(), vec![feature(&[0xE0, 0x10, 0x62, 0x11])]);
        assert_eq!((hub.speed[0], hub.on_hub[0]), (Speed::Untouched, Speed::Untouched));
        // Frames stopped a while ago: at once again.
        hub.frame_at = Some(Instant::now() - FRAMES_IDLE);
        mock.clear();
        hub.set_fan("port1", FanSet::Duty(60.0)).unwrap();
        assert_eq!(speed_io(&mock), 2);
    }

    /// A speed read asks to be cut short after [`RPM_READ_LIMIT`] (where the
    /// system can, Windows), and a read that runs out backs off as before.
    #[test]
    fn a_speed_read_holds_the_lighting_up_for_at_most_its_limit() {
        struct Silent {
            inner: MockIo,
            asked: Arc<std::sync::Mutex<Vec<Duration>>>,
        }
        impl HidIo for Silent {
            fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
                self.inner.write(data)
            }
            fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
                self.inner.read_timeout(buf, timeout_ms)
            }
            fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
                self.inner.send_feature_report(data)
            }
            fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
                self.inner.get_feature_report(buf)
            }
            fn get_input_report_within(&mut self, _buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
                self.asked.lock().unwrap().push(timeout);
                Err(DeviceError::Timeout)
            }
        }
        let asked = Arc::default();
        let io = Silent { inner: MockIo::new(), asked: Arc::clone(&asked) };
        let mut hub = SlInfHub::new(io, test_info(), Duration::ZERO);
        hub.set_fan("port1", FanSet::Duty(50.0)).unwrap();
        assert!(hub.fan_readings().iter().all(|r| r.rpm.is_none()));
        assert_eq!(*asked.lock().unwrap(), [RPM_READ_LIMIT]);
        assert!(RPM_READ_LIMIT <= Duration::from_millis(50));
        assert!(hub.rpm_retry_at.is_some(), "backing off");
        hub.fan_readings();
        assert_eq!(asked.lock().unwrap().len(), 1, "not asked again meanwhile");
    }

    #[test]
    fn each_fan_port_after_the_first_takes_fresher_lighting() {
        let (mut hub, mock) = hub();
        hub.set_option("fans_2", &json!(1)).unwrap();
        hub.set_option("fans_3", &json!(1)).unwrap();
        hub.start().unwrap();
        let total = hub.total_leds();
        let mut k = 10u8;
        let mut fresher = || {
            k += 10;
            Some(vec![Rgb::new(k, 0, 0); total])
        };
        hub.write_frame_fresh(&vec![Rgb::new(10, 0, 0); total], &mut fresher).unwrap();
        // Each colour report's first LED (red first): port 1 from the frame, ports 2
        // and 3 from what the lighting had become by their turn.
        let reds: Vec<u8> = mock.writes().iter().map(|w| w[2]).collect();
        assert_eq!(reds, [10, 10, 20, 20, 30, 30]);
        // A frame of the wrong length is ignored; nothing newer keeps the one taken.
        mock.clear();
        let mut odd = || Some(vec![Rgb::new(99, 0, 0); 3]);
        hub.write_frame_fresh(&vec![Rgb::new(50, 0, 0); total], &mut odd).unwrap();
        let reds: Vec<u8> = mock.writes().iter().map(|w| w[2]).collect();
        assert_eq!(reds, [50; 6]);
    }

    #[test]
    fn colour_reports_can_go_on_the_control_pipe() {
        let (mut hub, mock) = hub();
        let option = |hub: &SlInfHub<MockIo>| hub.options().into_iter().find(|o| o.key == OPT_TRANSFER).unwrap();
        assert_eq!((option(&hub).value, option(&hub).default), (json!(INTERRUPT), json!(INTERRUPT)), "off by default");
        assert_eq!(option(&hub).group, None, "with the driver's settings");
        hub.set_option(OPT_TRANSFER, &json!(CONTROL)).unwrap();
        hub.start().unwrap();
        hub.write_frame(&[Rgb::new(1, 2, 3); 60]).unwrap();
        // The same 353-byte colour reports (Windows pads every output report to
        // this length on either pipe), the effects and count still features.
        assert!(mock.writes().is_empty());
        assert_eq!(heads(&wire(&mock)), first_update(0));
        assert!(mock.control_outputs().iter().all(|r| r.len() == protocol::COLOR_LEN));
        assert_eq!(mock.control_outputs().len(), 2);
        assert!(hub.capabilities().notes.iter().any(|n| n.contains("on the control pipe")));
        assert!(hub.set_option(OPT_TRANSFER, &json!("bulk")).is_err());
    }

    #[test]
    fn a_hub_that_refuses_the_control_pipe_gets_its_colours_on_the_interrupt_pipe() {
        struct Refusing {
            inner: MockIo,
            tries: Arc<std::sync::atomic::AtomicUsize>,
        }
        impl HidIo for Refusing {
            fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
                self.inner.write(data)
            }
            fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
                self.inner.read_timeout(buf, timeout_ms)
            }
            fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
                self.inner.send_feature_report(data)
            }
            fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
                self.inner.get_feature_report(buf)
            }
            fn send_output_report(&mut self, _data: &[u8]) -> DeviceResult<()> {
                self.tries.fetch_add(1, Ordering::SeqCst);
                Err(DeviceError::Io("Broken pipe (os error 32)".into()))
            }
        }
        let mock = MockIo::new();
        let tries = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let io = Refusing { inner: mock.clone(), tries: Arc::clone(&tries) };
        let mut hub = SlInfHub::new(io, test_info(), Duration::ZERO);
        hub.set_option(OPT_TRANSFER, &json!(CONTROL)).unwrap();
        hub.start().unwrap();
        hub.write_frame(&[Rgb::new(1, 2, 3); 60]).unwrap();
        assert_eq!(mock.writes().len(), 2, "both rings went out after all");
        hub.write_frame(&[Rgb::new(4, 5, 6); 60]).unwrap();
        assert_eq!(tries.load(Ordering::SeqCst), 1, "not tried again");
        assert_eq!(mock.writes().len(), 4);
        assert!(hub.capabilities().notes.iter().any(|n| n.contains("control pipe failed here")));
        // Chosen again: tried afresh.
        hub.set_option(OPT_TRANSFER, &json!(INTERRUPT)).unwrap();
        hub.set_option(OPT_TRANSFER, &json!(CONTROL)).unwrap();
        hub.write_frame(&[Rgb::new(7, 8, 9); 60]).unwrap();
        assert_eq!(tries.load(Ordering::SeqCst), 2);
    }

    // --- The hub's own effects matched to the lighting -------------------------

    use super::builtin::tests::{breath, wheel};

    /// Whole frames from each group's rings (groups with fans, in order): its hub
    /// rings' LEDs and its frame strips' LEDs per frame, fan after fan.
    type Rings<'a> = (&'a [Vec<Rgb>], &'a [Vec<Rgb>]);

    fn whole(groups: &[Rings<'_>]) -> Vec<Vec<Rgb>> {
        let n = groups[0].0.len();
        (0..n)
            .map(|t| {
                let mut f = Vec::new();
                for (inner, outer) in groups {
                    let fans = inner[t].len() / layout::INNER_LEDS;
                    for fan in 0..fans {
                        f.extend_from_slice(&inner[t][fan * 8..fan * 8 + 8]);
                        f.extend_from_slice(&outer[t][fan * 12..fan * 12 + 12]);
                    }
                }
                f
            })
            .collect()
    }

    fn exact(frames: Vec<Vec<Rgb>>, period_s: f64) -> LightCycle {
        LightCycle { frames, period: Duration::from_secs_f64(period_s), start: Instant::now(), exact: true, lap: None, unfaded: Vec::new(), shortest: Vec::new() }
    }

    /// A breath of `color` on both rings of port 1 (3 fans), 120 frames.
    fn breathing(color: Rgb, period_s: f64) -> LightCycle {
        exact(whole(&[(&breath(color, 24, 120, 1, 0.0), &breath(color, 36, 120, 1, 0.0))]), period_s)
    }

    /// A started hub that showed one live frame.
    fn live_hub() -> (SlInfHub<MockIo>, MockIo) {
        let (mut hub, mock) = hub();
        hub.start().unwrap();
        hub.write_frame(&[Rgb::new(1, 2, 3); 60]).unwrap();
        mock.clear();
        (hub, mock)
    }

    /// A colour report of `port` with `rbg` (already in the hub's order) in `leds` LEDs.
    fn colour_report(port: u8, rbg: [u8; 3], leds: usize) -> Vec<u8> {
        protocol::colors(port, &rbg.repeat(leds)).to_vec()
    }

    #[test]
    fn breathing_is_set_once_with_its_colours_then_the_latch() {
        let (mut hub, mock) = live_hub();
        assert!(hub.plays_cycles() && !hub.frames_as_they_come(), "fan port by fan port, as before");
        let cycle = breathing(Rgb::new(0, 160, 255), 4.0);
        hub.offer_cycle(Ok(cycle.clone())).unwrap();
        let writes = wire(&mock);
        // Per ring, hub rings first: its colours at their brightest, then breathing.
        assert_eq!(heads(&writes), [(0x30, 353), (0x10, 7), (0x31, 353), (0x11, 7), (0x60, 7)]);
        assert_eq!(writes[0], colour_report(0, [0, 255, 160], 24), "R B G");
        assert_eq!(writes[1], cmd(&[0xE0, 0x10, 0x02, 0x00, 0x00, 0x00]), "breathing, normal speed (4 s), 100 %");
        assert_eq!(writes[2], colour_report(1, [0, 255, 160], 36));
        assert_eq!(writes[3], cmd(&[0xE0, 0x11, 0x02, 0x00, 0x00, 0x00]));
        assert_eq!(writes[4], feature(&[0xE0, 0x60, 0x00, 0x01]), "the frame latch after animated effects");
        assert_eq!(
            hub.playback(),
            Some(Playback::Builtin { what: "breathing on port 1".into(), fps: hub.stats.rate(Instant::now()) })
        );
        mock.clear();
        // Live frames that follow the cycle aren't sent: the hub breathes by itself.
        hub.write_frame(&cycle.frames[0]).unwrap();
        hub.write_frame(&cycle.frames[0]).unwrap();
        assert!(wire(&mock).is_empty());
        // The same cycle again (the service looks at its phase now and then): nothing.
        hub.offer_cycle(Ok(LightCycle { start: Instant::now(), ..cycle })).unwrap();
        assert!(wire(&mock).is_empty());
        let line = hub.stats.line(hub.stats.since + STATS_EVERY, hub.gap, hub.running_text()).unwrap();
        assert!(
            line.ends_with("the hub runs its own breathing on port 1 by itself instead of live frames (2 built-in effects and 1 frame latches sent)"),
            "{line}"
        );
        assert!(line.contains("(3 frames came, 2 sent nothing new); 2 rings sent"), "{line}");
    }

    #[test]
    fn a_rainbow_and_a_rainbow_morph_take_no_colours() {
        let (mut hub, mock) = live_hub();
        // A rainbow along the hub rings and one colour all along the frame strips,
        // once round the wheel in 8 s, at full brightness (held to 75 % by the cap).
        let frames = whole(&[(&wheel(24, 240, 1.0, 360.0, 1.0), &wheel(36, 240, 1.0, 0.0, 1.0))]);
        hub.offer_cycle(Ok(exact(frames, 8.0))).unwrap();
        let writes = wire(&mock);
        assert_eq!(heads(&writes), [(0x30, 353), (0x10, 7), (0x31, 353), (0x11, 7), (0x60, 7)]);
        assert_eq!(writes[0], protocol::colors(0, &[]).to_vec(), "empty, as at the hand-back");
        assert_eq!(writes[1], cmd(&[0xE0, 0x10, 0x05, 0x00, 0x00, 0x01]), "rainbow, normal, forward, 75 %");
        assert_eq!(writes[3], cmd(&[0xE0, 0x11, 0x04, 0x00, 0x00, 0x01]), "rainbow morph");
        assert_eq!(hub.running_text().unwrap(), "rainbow on port 1's hub rings, rainbow morph on port 1's frame strips");
        // The other way round the wheel: the other direction.
        mock.clear();
        let frames = whole(&[(&wheel(24, 240, -1.0, 360.0, 1.0), &wheel(36, 240, -1.0, 0.0, 1.0))]);
        hub.offer_cycle(Ok(exact(frames, 8.0))).unwrap();
        let writes = wire(&mock);
        assert_eq!(writes[1], cmd(&[0xE0, 0x10, 0x05, 0x00, 0x01, 0x01]));
    }

    #[test]
    fn live_then_built_in_then_live_again() {
        let (mut hub, mock) = live_hub();
        hub.offer_cycle(Ok(breathing(Rgb::new(255, 0, 0), 4.0))).unwrap();
        mock.clear();
        // The lights go off: the service has no cycle (the lighting stands still).
        // Nothing at once; the next frame shows black on both rings, static again.
        hub.offer_cycle(Err("the lighting stands still, so there is nothing to loop".into())).unwrap();
        assert!(wire(&mock).is_empty());
        assert_eq!(hub.playback(), None);
        hub.write_frame(&[Rgb::BLACK; 60]).unwrap();
        let writes = wire(&mock);
        assert_eq!(heads(&writes), [(0x30, 353), (0x31, 353), (0x10, 7), (0x11, 7)]);
        assert_eq!(writes[0], protocol::colors(0, &[0; 72]).to_vec());
        assert_eq!(writes[2], cmd(&[0xE0, 0x10, 0x01, 0x02, 0x00, 0x00]), "static");

        // Built in again; then frames stop following the cycle (a game's flash
        // before the service says so): three in a row send the rings back live.
        let cycle = breathing(Rgb::new(255, 0, 0), 4.0);
        hub.offer_cycle(Ok(cycle.clone())).unwrap();
        mock.clear();
        let flash = [Rgb::WHITE; 60];
        hub.write_frame(&flash).unwrap();
        hub.write_frame(&flash).unwrap();
        assert!(wire(&mock).is_empty(), "two could be a hiccup");
        hub.write_frame(&cycle.frames[0]).unwrap();
        hub.write_frame(&flash).unwrap();
        hub.write_frame(&flash).unwrap();
        assert!(wire(&mock).is_empty(), "the count starts again after a frame that follows");
        hub.write_frame(&flash).unwrap();
        assert_eq!(heads(&wire(&mock)), [(0x30, 353), (0x31, 353), (0x10, 7), (0x11, 7)]);
        assert_eq!(hub.playback(), None);
        // A seamless loop (fire) isn't matched either.
        hub.offer_cycle(Ok(LightCycle { exact: false, ..cycle })).unwrap();
        assert_eq!(hub.playback(), None);
    }

    #[test]
    fn a_changed_colour_or_speed_sends_only_the_rings_it_changed() {
        let (mut hub, mock) = live_hub();
        hub.offer_cycle(Ok(breathing(Rgb::new(255, 0, 0), 4.0))).unwrap();
        mock.clear();
        // The frame strips turn green.
        let frames = whole(&[(&breath(Rgb::new(255, 0, 0), 24, 120, 1, 0.0), &breath(Rgb::new(0, 255, 0), 36, 120, 1, 0.0))]);
        hub.offer_cycle(Ok(exact(frames, 4.0))).unwrap();
        let writes = wire(&mock);
        assert_eq!(heads(&writes), [(0x31, 353), (0x11, 7), (0x60, 7)]);
        assert_eq!(writes[0], colour_report(1, [0, 0, 255], 36));
        mock.clear();
        // Twice as fast: both rings, at the fastest speed.
        let frames = whole(&[(&breath(Rgb::new(255, 0, 0), 24, 120, 2, 0.0), &breath(Rgb::new(0, 255, 0), 36, 120, 2, 0.0))]);
        hub.offer_cycle(Ok(exact(frames, 4.0))).unwrap();
        let writes = wire(&mock);
        assert_eq!(heads(&writes), [(0x30, 353), (0x10, 7), (0x31, 353), (0x11, 7), (0x60, 7)]);
        assert_eq!(writes[1], cmd(&[0xE0, 0x10, 0x02, 0xFE, 0x00, 0x00]));
        mock.clear();
        // The device's brightness halved: new colours.
        let frames = whole(&[(&breath(Rgb::new(128, 0, 0), 24, 120, 2, 0.0), &breath(Rgb::new(0, 255, 0), 36, 120, 2, 0.0))]);
        hub.offer_cycle(Ok(exact(frames, 4.0))).unwrap();
        let writes = wire(&mock);
        assert_eq!(heads(&writes), [(0x30, 353), (0x10, 7), (0x60, 7)]);
        assert_eq!(writes[0], colour_report(0, [128, 0, 0], 24));
    }

    #[test]
    fn only_rings_that_match_run_the_hubs_effect() {
        let (mut hub, mock) = hub();
        hub.set_option("fans_2", &json!(1)).unwrap();
        hub.start().unwrap();
        // Port 1 breathes; port 2 shows a still colour, which live frames show anyway.
        let still = vec![vec![Rgb::new(0, 0, 90); 8]; 120];
        let still_outer = vec![vec![Rgb::new(0, 0, 90); 12]; 120];
        let cycle = exact(
            whole(&[
                (&breath(Rgb::new(255, 0, 0), 24, 120, 1, 0.0), &breath(Rgb::new(255, 0, 0), 36, 120, 1, 0.0)),
                (&still, &still_outer),
            ]),
            4.0,
        );
        hub.write_frame(&cycle.frames[0]).unwrap();
        mock.clear();
        hub.offer_cycle(Ok(cycle.clone())).unwrap();
        assert_eq!(heads(&wire(&mock)), [(0x30, 353), (0x10, 7), (0x31, 353), (0x11, 7), (0x60, 7)]);
        mock.clear();
        // A frame where port 2 changed: only port 2 goes out live.
        let mut frame = cycle.frames[0].clone();
        frame[60] = Rgb::new(9, 9, 9);
        hub.write_frame(&frame).unwrap();
        assert_eq!(heads(&wire(&mock)), [(0x32, 353), (0x12, 7)]);
        assert_eq!(hub.stats.unchanged_rings, 1, "port 2's frame strips; port 1's rings aren't counted");
    }

    #[test]
    fn with_the_option_off_every_ring_is_live() {
        let (mut hub, mock) = live_hub();
        let cycle = breathing(Rgb::new(255, 0, 0), 4.0);
        hub.offer_cycle(Ok(cycle.clone())).unwrap();
        mock.clear();
        hub.set_option(OPT_SMOOTH, &json!(false)).unwrap();
        assert!(wire(&mock).is_empty());
        assert_eq!(hub.playback(), None);
        hub.write_frame(&cycle.frames[0]).unwrap();
        assert_eq!(heads(&wire(&mock)), [(0x30, 353), (0x31, 353), (0x10, 7), (0x11, 7)]);
        mock.clear();
        hub.offer_cycle(Ok(cycle.clone())).unwrap();
        assert!(wire(&mock).is_empty(), "offers change nothing while it is off");
        assert!(hub.capabilities().notes.iter().any(|n| n.starts_with("Smooth built-in effects is off")));
        // On again: at once, from the cycle it has.
        hub.set_option(OPT_SMOOTH, &json!(true)).unwrap();
        assert_eq!(heads(&wire(&mock)), [(0x30, 353), (0x10, 7), (0x31, 353), (0x11, 7), (0x60, 7)]);
        assert!(hub.capabilities().notes.iter().any(|n| n.contains("drifts against your other devices")));
        mock.clear();
        // The Lighting option's own effect replaces it; back to Candela's colours,
        // the matched effect comes back.
        hub.set_option("mode", &json!("Rainbow")).unwrap();
        assert_eq!(hub.playback(), None);
        mock.clear();
        hub.set_option("mode", &json!("Candela colours")).unwrap();
        assert_eq!(heads(&wire(&mock)), [(0x30, 353), (0x10, 7), (0x31, 353), (0x11, 7), (0x60, 7)]);
    }

    /// Each wait is what is left of the spacing, so a busy PC that holds the test up
    /// between two steps shortens it: one undisturbed run is what counts.
    #[test]
    fn built_in_effects_keep_the_descriptions_spacing() {
        assert!((0..50).any(|_| spacing_kept_undisturbed()), "disturbed every time");
    }

    /// `false`: the PC held it up, so its waits say nothing.
    fn spacing_kept_undisturbed() -> bool {
        let started = Instant::now();
        let (mut hub, mock) = hub();
        hub.sleep = record_sleep;
        hub.gap = PACKET_GAP;
        hub.effect_spacing = EFFECT_SPACING;
        hub.animated_spacing = ANIMATED_AFTER_STATIC;
        hub.start().unwrap();
        hub.write_frame(&[Rgb::new(1, 2, 3); 60]).unwrap();
        mock.clear();
        take_sleeps();
        // Right after the rings' static effects (the pauses are only counted here,
        // so no time passes): 100 ms before each ring's breathing, 15 ms after every
        // report.
        hub.offer_cycle(Ok(breathing(Rgb::new(255, 0, 0), 4.0))).unwrap();
        let first = take_sleeps();
        // A new speed right after: 35 ms since the ring's last effect.
        hub.offer_cycle(Ok(breathing(Rgb::new(255, 0, 0), 2.0))).unwrap();
        let second = take_sleeps();
        // Back to live: static needs only the 35 ms.
        hub.offer_cycle(Err("the effect reacts to sound".into())).unwrap();
        hub.write_frame(&[Rgb::new(1, 2, 3); 60]).unwrap();
        let third = take_sleeps();
        if started.elapsed() > Duration::from_millis(8) {
            return false;
        }
        let whole = |waits: &[Duration]| waits.iter().map(Duration::as_millis).collect::<Vec<_>>();
        let ms = whole(&first);
        let gap = PACKET_GAP.as_millis();
        assert_eq!(ms.len(), 7, "{ms:?}");
        assert!((90..=100).contains(&ms[1]) && (90..=100).contains(&ms[4]), "{ms:?}");
        assert_eq!([ms[0], ms[2], ms[3], ms[5], ms[6]], [gap; 5], "colours, effect, colours, effect, latch: {ms:?}");
        let ms = whole(&second);
        assert!((25..=35).contains(&ms[1]) && (25..=35).contains(&ms[4]), "{ms:?}");
        let ms = whole(&third);
        assert_eq!(ms.len(), 2, "the wait, then the fan port's pause: {ms:?}");
        assert!((5..=35).contains(&ms[0]) && ms[1] == gap, "{ms:?}");
        assert_eq!(mock.features().iter().filter(|f| (0x10..0x12).contains(&f[1]) && f[2] == 0x01).count(), 2, "static again");
        true
    }

    #[test]
    fn sleep_restart_and_new_fans_leave_no_ring_on_the_hubs_effect() {
        let (mut hub, mock) = live_hub();
        let cycle = breathing(Rgb::new(255, 0, 0), 4.0);
        hub.offer_cycle(Ok(cycle.clone())).unwrap();
        mock.clear();
        // Dimmed for the sleep: as frames, on every ring, with static effects.
        hub.show_sleep(&SleepShow::Dim { level: 0.5, last: &cycle.frames[60] }).unwrap();
        let writes = wire(&mock);
        assert_eq!(heads(&writes), [(0x30, 353), (0x31, 353), (0x10, 7), (0x11, 7)]);
        assert_eq!(writes[0][2..5], [128, 0, 0], "half as bright");
        assert_eq!(hub.playback(), None);
        // Off for the sleep, over a running effect: static black on every ring.
        hub.offer_cycle(Ok(cycle.clone())).unwrap();
        mock.clear();
        hub.show_sleep(&SleepShow::Off).unwrap();
        let writes = wire(&mock);
        assert_eq!(writes[2], cmd(&[0xE0, 0x10, 0x01, 0x00, 0x00, 0x08]));
        assert_eq!(hub.playback(), None);

        // Paused or woken: handed back to the rainbow, then live until a new offer.
        hub.offer_cycle(Ok(cycle.clone())).unwrap();
        mock.clear();
        hub.stop().unwrap();
        let effects: Vec<u8> = wire(&mock).iter().filter(|w| w[1] == 0x10 || w[1] == 0x11).map(|w| w[2]).collect();
        assert_eq!(effects, [protocol::MODE_RAINBOW; 2]);
        hub.offer_cycle(Ok(cycle.clone())).unwrap();
        hub.start().unwrap();
        mock.clear();
        hub.write_frame(&cycle.frames[0]).unwrap();
        assert_eq!(heads(&wire(&mock)), first_update(0), "every ring again, fan count first");
        mock.clear();
        hub.offer_cycle(Ok(cycle.clone())).unwrap();
        assert_eq!(heads(&wire(&mock)), [(0x30, 353), (0x10, 7), (0x31, 353), (0x11, 7), (0x60, 7)]);

        // A fan added: the frames change shape, live until the service offers again;
        // an offer of the old shape is ignored.
        mock.clear();
        hub.set_option("fans_1", &json!(4)).unwrap();
        assert_eq!(hub.playback(), None);
        hub.offer_cycle(Ok(cycle)).unwrap();
        assert!(wire(&mock).is_empty());
        hub.write_frame(&[Rgb::new(255, 0, 0); 80]).unwrap();
        assert_eq!(heads(&wire(&mock)), first_update(0));
        // A reconnect is a new handle: it starts live.
        let (fresh, _) = hub_started();
        assert_eq!(fresh.playback(), None);
    }

    fn hub_started() -> (SlInfHub<MockIo>, MockIo) {
        let (mut hub, mock) = hub();
        hub.start().unwrap();
        (hub, mock)
    }

    /// One exact cycle of `effect` on the hub's fans, as the service's engine works
    /// it out (default placement, 30 frames a second).
    fn engine_cycle(hub: &SlInfHub<MockIo>, effect: candela_core::effects::EffectSpec) -> LightCycle {
        engine_cycle_up_to(hub, effect, 20.0)
    }

    /// [`engine_cycle`] of up to `longest` seconds.
    fn engine_cycle_up_to(hub: &SlInfHub<MockIo>, effect: candela_core::effects::EffectSpec, longest: f64) -> LightCycle {
        use candela_core::{Calibration, Engine, EngineDevice, LayerSpec, Placement, SceneSpec, SignalBus};
        let mut e = Engine::new();
        e.set_devices(vec![EngineDevice {
            id: "hub".into(),
            kind: DeviceKind::Fan,
            zones: hub.zones().to_vec(),
            placement: Placement::default(),
            parts: Vec::new(),
            output: candela_core::OutputMode::Live { max_fps: MAX_FPS },
            calibration: Calibration::default(),
            reactions: true,
        }]);
        e.set_scene(SceneSpec { layers: vec![LayerSpec::new("l", effect)], ..Default::default() }).unwrap();
        let signals = SignalBus::default();
        for _ in 0..17 {
            e.render(0.0, 0.033, &signals);
        }
        let c = e.device_cycle(0, MAX_FPS, longest, &signals).unwrap();
        assert!(c.exact);
        LightCycle { frames: c.frames, period: Duration::from_secs_f64(c.period), start: Instant::now(), exact: true, lap: None, unfaded: Vec::new(), shortest: Vec::new() }
    }

    #[test]
    fn candelas_own_effects_are_recognised_from_the_engines_cycle() {
        use candela_core::Param;
        use candela_core::effects::EffectSpec;
        let (mut hub, mock) = live_hub();
        // Breathing as it comes: one colour, 4 s a breath, down to dark.
        let breathe = EffectSpec::Breathing { colors: vec![Rgb::new(0, 160, 255)], period: Param::Const(4.0), min: 0.0 };
        hub.offer_cycle(Ok(engine_cycle(&hub, breathe))).unwrap();
        let writes = wire(&mock);
        assert_eq!(heads(&writes), [(0x30, 353), (0x10, 7), (0x31, 353), (0x11, 7), (0x60, 7)]);
        assert_eq!(writes[1], cmd(&[0xE0, 0x10, 0x02, 0x00, 0x00, 0x00]));
        assert_eq!(writes[0][2..5], [0, 255, 160], "at its brightest, R B G");
        // A breath that never goes dark, or two colours taking turns: live.
        let shallow = EffectSpec::Breathing { colors: vec![Rgb::new(0, 160, 255)], period: Param::Const(4.0), min: 0.7 };
        hub.offer_cycle(Ok(engine_cycle(&hub, shallow))).unwrap();
        assert_eq!(hub.playback(), None);
        let turns = EffectSpec::Breathing { colors: vec![Rgb::new(255, 0, 0), Rgb::new(0, 0, 255)], period: Param::Const(3.0), min: 0.0 };
        hub.offer_cycle(Ok(engine_cycle(&hub, turns))).unwrap();
        assert_eq!(hub.playback(), None);
        // The spectrum cycle: every LED the same colour round the wheel, 10 s a round.
        mock.clear();
        let spectrum = EffectSpec::SpectrumCycle { speed: Param::Const(0.1), saturation: 1.0 };
        hub.offer_cycle(Ok(engine_cycle(&hub, spectrum))).unwrap();
        let writes = wire(&mock);
        assert_eq!(writes[1], cmd(&[0xE0, 0x10, 0x04, 0x01, 0x00, 0x01]), "rainbow morph, slow (12 s), forward, 75 %");
        // The rainbow wave across the canvas.
        mock.clear();
        hub.offer_cycle(Ok(engine_cycle(&hub, EffectSpec::rainbow_wave(Param::Const(0.25))))).unwrap();
        let writes = wire(&mock);
        assert_eq!(writes.last(), Some(&feature(&[0xE0, 0x60, 0x00, 0x01])), "{:?}", hub.running_text());
        // Colours spread along each ring, 4 s a round: the hub's rainbow, fast (5 s).
        assert_eq!(hub.running_text().as_deref(), Some("rainbow on port 1"));
        assert_eq!(writes[1], cmd(&[0xE0, 0x10, 0x05, 0xFF, 0x01, 0x01]));
        // A spectrum cycle of 25 s a round stays live, as before cycles that long were
        // worked out, though it is near the slowest morph's 20 s.
        let slow = EffectSpec::SpectrumCycle { speed: Param::Const(0.04), saturation: 1.0 };
        hub.offer_cycle(Ok(engine_cycle_up_to(&hub, slow, 60.0))).unwrap();
        assert_eq!(hub.playback(), None);
    }
}
