//! Sony's PlayStation pads: the DualShock 4 (both versions, and through Sony's
//! USB wireless adapter), the DualSense and the DualSense Edge, on a cable or over
//! Bluetooth. The light bar shows Candela's colours, the DualSense's player
//! lights and mute light can be set too, and the battery is read from the pads'
//! own reports.
//!
//! **Experimental**, untested on real hardware. The reports, the Bluetooth
//! handling and the ids are ported from SDL, the Simple DirectMedia Layer
//! (<https://github.com/libsdl-org/SDL>, commit
//! b08d543fe2fc7995e51dceb481cbc71fc7ad609c), whose PlayStation drivers Valve
//! contributed: `src/joystick/hidapi/SDL_hidapi_ps4.c` and `SDL_hidapi_ps5.c`,
//! `src/stdlib/SDL_crc32.c`, the ids in `src/joystick/usb_ids.h` and
//! `src/joystick/controller_list.h`, and what `include/SDL3/SDL_hints.h` says
//! about their report modes. The code is altered: rewritten in Rust, cut down to
//! the lights and the battery, with Candela's own allow-list, options and device
//! model. `protocol.rs` and `gate.rs` say what each took. SDL's licence:
//!
//! ```text
//! Simple DirectMedia Layer
//! Copyright (C) 1997-2026 Sam Lantinga <slouken@libsdl.org>
//!
//! This software is provided 'as-is', without any express or implied
//! warranty.  In no event will the authors be held liable for any damages
//! arising from the use of this software.
//!
//! Permission is granted to anyone to use this software for any purpose,
//! including commercial applications, and to alter it and redistribute it
//! freely, subject to the following restrictions:
//!
//! 1. The origin of this software must not be misrepresented; you must not
//!    claim that you wrote the original software. If you use this software
//!    in a product, an acknowledgment in the product documentation would be
//!    appreciated but is not required.
//! 2. Altered source versions must be plainly marked as such, and must not be
//!    misrepresented as being the original software.
//! 3. This notice may not be removed or altered from any source distribution.
//! ```
//!
//! `controller_list.h` carries the same terms under "Copyright (C) Valve
//! Corporation".
//!
//! # The pads
//!
//! Sony's ids, as SDL lists them: the DualShock 4 (`054c:05c4`), its second
//! version (`09cc`), Sony's USB wireless adapter for it (`0ba0`), the STRIKEPAD
//! PS4 grip add-on (`05c5`, under Sony's id, which SDL drives as Sony's own pad),
//! the DualSense (`0ce6`) and the DualSense Edge (`0df2`). Other makers' pads are
//! left out, also when a device rule names them like one of these: SDL lights
//! them differently, after asking the pad what it has (feature report `0x03`),
//! and a PS4-style one with its rumble in every report.
//!
//! # What Candela does
//!
//! It opens every pad, reads its input reports (the first one waiting as long as
//! SDL waits, 16 ms) and takes the battery from them: at the start, and again
//! when the battery is asked for ([`Device::refresh`]). It sends a pad nothing
//! until the user chooses Candela's colours for it (the "Lighting" option, off by
//! default: the website's Built-in leaves it to games, Steam Input and the pad).
//! Then the light bar shows Candela's frames, and on the DualSense the player
//! lights and mute light the user chose ("as they are" by default, never sent);
//! only changes go out, and the service's resends. Choosing "Games and Steam"
//! again stops every write: the allow-list shuts (`gate.rs`). Nothing is saved on
//! a pad, and when Candela stops it sends nothing, as SDL sends nothing when it
//! closes a pad: the pad keeps the last colour until a game, Steam or the pad
//! itself sets another, or it is turned off.
//!
//! # Bluetooth
//!
//! Over Bluetooth a pad starts out sending a short input report (sticks and
//! buttons, what DirectInput reads). The first output report it gets switches it
//! to its full reports until it is turned off: SDL calls this "a one-way ticket".
//! SDL's hint documentation says what that means for others: the full reports
//! "break Windows DirectInput for other applications that don't use SDL", and
//! "can't be disabled on PlayStation controllers without power cycling the
//! controller". So games that use SDL or Steam Input keep reading the pad, while a
//! game that reads it through DirectInput without them gets no input from it until
//! the pad is turned off and on again. Candela says so in the pad's notes, and
//! sends nothing before the user chooses its colours.
//!
//! Candela switches the pad the way SDL does (`SetEnhancedMode`): unless the pad's
//! reports show it switched already, the first report is one that sets nothing
//! (the DualShock 4's effects with an empty mask, the DualSense's without enable
//! bits); then, 10 ms later (SDL waits 10 ms after its switch before more effects
//! go out), the lights. Byte 1 of the DualShock 4's Bluetooth reports also sets
//! its input report interval: Candela sends SDL's default, 4 ms.
//!
//! A DualSense plays a light animation as it connects over Bluetooth. Once it
//! sends full reports, SDL holds a light change back until the sensor clock in
//! them shows the animation is over (its `connection_complete`, 10,200,000 ticks
//! of a third of a microsecond: 3.4 s after the pad connected), then sends a
//! report that only resets the light state, then the lights
//! (`CheckPendingLEDReset`). Candela does the same, once each time it starts:
//! until then the frame waits, and is tried again within a fifth of a second
//! ([`Device::resend`]).
//!
//! # Sharing the pad
//!
//! Games and Steam Input set the light bar too. While Candela lights a pad, whoever
//! sends last wins, until Candela's next change or resend. On the DualShock 4 the
//! mask keeps the rumble apart: Sony's pads take a colour without touching the
//! rumble ("we will only send them separately to official Sony gamepads"). Every
//! DualSense report carries the rumble switches, which Candela's leave off as
//! SDL's do while nothing rumbles; by SDL's notes that gives the pad back its
//! sound-driven haptics, so a game's rumble may stop early while Candela changes
//! the colours. The capability notes say so.
//!
//! # What it never sends
//!
//! No feature reports at all: SDL reads the calibration (`0x02`, `0x05`; on
//! Bluetooth `0x02` also switches the DualShock 4's reports), other makers'
//! capabilities (`0x03`), the serial number and Bluetooth address (`0x12`, `0x09`,
//! which "will also enable enhanced reports over Bluetooth") and the DualSense's
//! firmware version (`0x20`). Candela needs none of them: the id comes from hidapi.
//! Nothing that rumbles (SDL's `RumbleJoystick`, the rumble bits and bytes), no
//! trigger effects, no speaker, headset or microphone settings, no raw effects
//! from applications (SDL's `SendJoystickEffect`), no blink, and not SDL's
//! Bluetooth "tickle" (a report without a CRC it sends to notice a silent
//! disconnect). SDL has no firmware update, calibration write, pairing or factory
//! reset for these pads, and neither has Candela: the allow-list holds the light
//! reports only, and the driver has no way to send a feature report. SDL's light
//! bar colours for each player number aren't used: SDL notes they are the same as
//! Linux's hid-sony.c (GPL).

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::hid_util::{self, HidIo, classify};
use candela_core::device::{Battery, OPTION_GROUP_OUTPUT};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_LIGHTING, Resend, Rgb, ZoneInfo, ZoneLayout,
};
use hidapi::HidApi;
use std::time::Duration;

mod gate;
mod protocol;
#[cfg(test)]
mod tests;

use gate::Gate;
use protocol::{CrcCount, Family, Heard, Lights, Link, READ_LEN, SONY};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "sony_playstation";

/// One of the pads this driver knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Model {
    pid: u16,
    name: &'static str,
    family: Family,
    /// The DualShock 4's USB wireless adapter: the pad connected to it.
    adapter: bool,
}

const fn model(pid: u16, name: &'static str, family: Family, adapter: bool) -> Model {
    Model {
        pid,
        name,
        family,
        adapter,
    }
}

/// SDL's `USB_PRODUCT_SONY_*` ids of the pads its PS4 and PS5 drivers light as
/// Sony's own.
const MODELS: [Model; 6] = [
    model(0x05C4, "DualShock 4", Family::DualShock4, false),
    model(
        0x09CC,
        "DualShock 4 (second version)",
        Family::DualShock4,
        false,
    ),
    model(
        0x0BA0,
        "DualShock 4 USB Wireless Adaptor",
        Family::DualShock4,
        true,
    ),
    model(
        0x05C5,
        "STRIKEPAD PS4 Grip Add-on",
        Family::DualShock4,
        false,
    ),
    model(0x0CE6, "DualSense", Family::DualSense, false),
    model(0x0DF2, "DualSense Edge", Family::DualSense, false),
];

const fn entry(m: Model) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "Sony",
        name: m.name,
        vid: SONY,
        pid: Some(m.pid),
        interface: None,
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

const SUPPORTED_ALL: [SupportedDevice; 6] = [
    entry(MODELS[0]),
    entry(MODELS[1]),
    entry(MODELS[2]),
    entry(MODELS[3]),
    entry(MODELS[4]),
    entry(MODELS[5]),
];

/// Devices handled by this driver: every interface with these ids, on a cable or
/// over Bluetooth.
pub const SUPPORTED: &[SupportedDevice] = &SUPPORTED_ALL;

/// Frames a second: Candela's choice (SDL sends whenever an application asks).
const MAX_FPS_USB: f32 = 30.0;
const MAX_FPS_BLUETOOTH: f32 = 20.0;
/// How long SDL waits for a pad's first report, and Candela for a fresh one.
const FIRST_REPORT_MS: i32 = 16;
/// The most waiting reports read at once: more than the system keeps.
const DRAIN: usize = 128;
/// SDL's wait after its switch to the full reports, before more effects.
const SWITCH_SETTLE: Duration = Duration::from_millis(10);
/// Resends while a DualSense's connection animation plays.
const RESEND_SOON: Resend = Resend {
    first: Some(Duration::from_millis(200)),
    every: Some(Duration::from_millis(200)),
};
/// Resends while the adapter has no pad.
const RESEND_NO_PAD: Resend = Resend {
    first: Some(Duration::from_secs(2)),
    every: Some(Duration::from_secs(2)),
};

/// The "Lighting" option: who lights the pad.
const OPT_MODE: &str = "mode";
const MODE_OWN: &str = "Games and Steam";
const MODE_CANDELA: &str = "Candela's colours";
const MODE_HELP: &str = "Games and Steam (the default): Candela sends the pad nothing, and games, Steam \
    Input and the pad itself light it. Candela's colours: the light bar shows Candela's lighting. Over \
    Bluetooth that switches the pad to its full reports until it is turned off, and games that read it \
    through DirectInput (without SDL or Steam Input) can't read it meanwhile.";

/// The DualSense's player lights.
const OPT_PLAYERS: &str = "player_lights";
const PLAYERS_AS_THEY_ARE: &str = "As they are";
const PLAYERS_OFF: &str = "Off";
const PLAYER_CHOICES: [&str; 9] = [
    PLAYERS_AS_THEY_ARE,
    PLAYERS_OFF,
    "Player 1",
    "Player 2",
    "Player 3",
    "Player 4",
    "Player 5",
    "Player 6",
    "Player 7",
];
const PLAYERS_HELP: &str = "The five small lights below the touchpad, set while Candela lights the pad: \
    off, or a player number's pattern as SDL shows it. \"As they are\" leaves them to the pad and games.";

/// The DualSense's mute light.
const OPT_MUTE: &str = "mute_light";
const MUTE_AS_IT_IS: &str = "As it is";
const MUTE_CHOICES: [&str; 4] = [MUTE_AS_IT_IS, "Off", "On", "Pulsing"];
const MUTE_HELP: &str = "The light in the microphone's mute button, set while Candela lights the pad. \
    \"As it is\" leaves it to the pad and games.";

const NOTE_OFF: &str = "Candela sends this pad nothing until you choose Candela's colours under \
    Lighting; until then games, Steam Input and the pad light it. Nothing is saved on the pad: when \
    Candela stops, the pad keeps the last colour until something else sets one.";
const NOTE_BLUETOOTH: &str = "Over Bluetooth, Candela's first colours switch the pad to its full reports, \
    as SDL and Steam Input do. Until the pad is turned off, games that read it through DirectInput \
    (without SDL or Steam Input) get no input from it.";
const NOTE_SHARED: &str = "Games and Steam Input set the light bar too: while Candela lights the pad, \
    whoever sends last wins until Candela sends again.";
const NOTE_RUMBLE: &str = "Every DualSense report carries its rumble switches, and Candela's leave them \
    off: a game's rumble may stop early while Candela changes the colours.";

/// Where a pad is, and its id and serial number.
struct Meta {
    id: String,
    location: String,
    serial: Option<String>,
}

/// The pad's handle: [`Port::send`] is the only way out, through the gate.
struct Port {
    io: Box<dyn HidIo>,
    gate: Gate,
}

impl Port {
    /// Sends one output report, if the allow-list has it.
    fn send(&mut self, report: &[u8]) -> DeviceResult<()> {
        self.gate.check(report).map_err(DeviceError::Protocol)?;
        self.io.write(report).map_err(classify)?;
        Ok(())
    }

    /// Reads one input report, waiting at most `timeout_ms`; `None`: none came.
    fn read(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<Option<usize>> {
        match self.io.read_timeout(buf, timeout_ms) {
            Ok(n) => Ok(Some(n)),
            Err(DeviceError::Timeout) => Ok(None),
            Err(e) => Err(classify(e)),
        }
    }
}

/// What the pad's input reports said.
#[derive(Clone, Copy, Debug, Default)]
struct Ears {
    /// A full report came: over Bluetooth, the pad has been switched to them (by
    /// anyone). SDL's `enhanced_reports`.
    full: bool,
    /// The DualSense's sensor clock in its last full report.
    clock: Option<u32>,
    battery: Option<Battery>,
    /// The adapter's last report said no pad is connected to it.
    no_pad: bool,
    crc: CrcCount,
}

/// Why a frame waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wait {
    /// The DualSense's connection animation plays.
    Animation,
    /// The adapter has no pad.
    NoPad,
}

/// One pad (or the adapter, as the pad connected to it).
pub struct Pad {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    family: Family,
    link: Link,
    adapter: bool,
    port: Port,
    /// The user chose Candela's colours.
    lit: bool,
    /// The player lights' choice: an index into [`PLAYER_CHOICES`].
    players: usize,
    /// The mute light's choice: an index into [`MUTE_CHOICES`].
    mute: usize,
    ears: Ears,
    /// What the pad was last sent since Candela started (`None`: nothing yet, or
    /// forgotten).
    shown: Option<Lights>,
    /// SDL's switch to the full reports went out since Candela started.
    switched: bool,
    /// The DualSense's light state was reset over Bluetooth since Candela started.
    reset: bool,
    waiting: Option<Wait>,
}

impl Pad {
    fn new(io: Box<dyn HidIo>, meta: Meta, model: Model, link: Link) -> DeviceResult<Self> {
        let mut pad = Pad {
            info: DeviceInfo {
                id: meta.id,
                name: model.name.to_string(),
                vendor: "Sony".into(),
                kind: DeviceKind::Controller,
                driver: DRIVER.into(),
                location: meta.location,
                serial: meta.serial,
                firmware: None,
                product: None,
            },
            zones: vec![ZoneInfo::new("Light bar", 1, ZoneLayout::Single)],
            family: model.family,
            link,
            adapter: model.adapter,
            port: Port {
                io,
                gate: Gate::new(model.family, link),
            },
            lit: false,
            players: 0,
            mute: 0,
            ears: Ears::default(),
            shown: None,
            switched: false,
            reset: false,
            waiting: None,
        };
        // SDL reads the first report to see the pad's mode; Candela also takes the
        // battery from it.
        pad.listen()?;
        Ok(pad)
    }

    /// Reads the reports waiting (oldest first: Linux keeps the oldest when its
    /// buffer is full), then waits as long as SDL does for a fresh one.
    fn listen(&mut self) -> DeviceResult<()> {
        let mut buf = [0; READ_LEN];
        for _ in 0..DRAIN {
            match self.port.read(&mut buf, 0)? {
                Some(n) => self.hear(&buf[..n]),
                None => break,
            }
        }
        if let Some(n) = self.port.read(&mut buf, FIRST_REPORT_MS)? {
            self.hear(&buf[..n]);
        }
        Ok(())
    }

    /// Takes in one input report.
    fn hear(&mut self, report: &[u8]) {
        let heard = match self.family {
            Family::DualShock4 => protocol::ds4_heard(report, self.link, &mut self.ears.crc),
            Family::DualSense => protocol::ds5_heard(report),
        };
        match heard {
            Some(Heard::Full { battery, clock }) => {
                self.ears.full = true;
                self.ears.no_pad = false;
                self.ears.battery = battery;
                if clock.is_some() {
                    self.ears.clock = clock;
                }
            }
            Some(Heard::Simple) => self.ears.no_pad = false,
            // Only the adapter has no pad; on a pad SDL drops the report.
            Some(Heard::NoPad) if self.adapter => {
                self.ears.no_pad = true;
                self.ears.battery = None;
            }
            Some(Heard::NoPad) | None => {}
        }
    }

    /// What the pad should show for `colour`, with the user's choices.
    fn lights(&self, colour: Rgb) -> Lights {
        let dualsense = self.family == Family::DualSense;
        Lights {
            colour: [colour.r, colour.g, colour.b],
            players: match self.players {
                _ if !dualsense => None,
                0 => None,
                1 => Some(0),
                n => Some(protocol::DS5_PLAYERS[n - 2] | protocol::DS5_INSTANT),
            },
            mute: match self.mute {
                _ if !dualsense => None,
                0 => None,
                1 => Some(protocol::DS5_MIC_OFF),
                2 => Some(protocol::DS5_MIC_ON),
                _ => Some(protocol::DS5_MIC_PULSE),
            },
        }
    }

    /// Sends `want`, as SDL would: through the adapter only to a pad, over
    /// Bluetooth after its switch to the full reports and, on a DualSense, after
    /// its connection animation.
    fn show(&mut self, want: Lights) -> DeviceResult<()> {
        let bluetooth = self.link == Link::Bluetooth;
        let dualsense = self.family == Family::DualSense;
        // What the pad says now matters: its mode until it is switched, the
        // DualSense's clock until its light state is reset, the adapter's pad.
        if self.adapter
            || (bluetooth && ((!self.switched && !self.ears.full) || (dualsense && !self.reset)))
        {
            self.listen()?;
        }
        self.waiting = None;
        if self.adapter && self.ears.no_pad {
            // SDL lights a pad through the adapter only while one is connected.
            self.waiting = Some(Wait::NoPad);
            return Ok(());
        }
        if bluetooth && !self.switched && !self.ears.full {
            let switch = match self.family {
                Family::DualShock4 => protocol::ds4_switch(),
                Family::DualSense => protocol::ds5_switch(),
            };
            self.port.send(&switch)?;
            self.switched = true;
            std::thread::sleep(SWITCH_SETTLE);
        }
        // SDL holds the lights back only once the pad sends full reports: right
        // after its switch they go out at once.
        if bluetooth && dualsense && self.ears.full && !self.reset {
            if !self
                .ears
                .clock
                .is_some_and(|t| t >= protocol::DS5_CONNECTION_DONE)
            {
                self.waiting = Some(Wait::Animation);
                return Ok(());
            }
            self.port.send(&protocol::ds5_reset())?;
            self.reset = true;
        }
        let report = match self.family {
            Family::DualShock4 => protocol::ds4_lights(self.link, want.colour),
            Family::DualSense => protocol::ds5_lights(self.link, want),
        };
        self.port.send(&report)?;
        self.shown = Some(want);
        Ok(())
    }

    /// Forgets the session: what was sent and what waits.
    fn forget_session(&mut self) {
        self.shown = None;
        self.switched = false;
        self.reset = false;
        self.waiting = None;
    }

    fn mode_option(&self) -> DeviceOption {
        DeviceOption::choice(
            OPT_MODE,
            "Lighting",
            MODE_HELP,
            &[MODE_OWN, MODE_CANDELA],
            if self.lit { MODE_CANDELA } else { MODE_OWN },
            MODE_OWN,
        )
        .in_group(OPTION_GROUP_LIGHTING)
    }

    fn players_option(&self) -> DeviceOption {
        DeviceOption::choice(
            OPT_PLAYERS,
            "Player lights",
            PLAYERS_HELP,
            &PLAYER_CHOICES,
            PLAYER_CHOICES[self.players],
            PLAYERS_AS_THEY_ARE,
        )
        .in_group(OPTION_GROUP_OUTPUT)
    }

    fn mute_option(&self) -> DeviceOption {
        DeviceOption::choice(
            OPT_MUTE,
            "Mute light",
            MUTE_HELP,
            &MUTE_CHOICES,
            MUTE_CHOICES[self.mute],
            MUTE_AS_IT_IS,
        )
        .in_group(OPTION_GROUP_OUTPUT)
    }
}

impl Device for Pad {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let fps = match self.link {
            Link::Usb => MAX_FPS_USB,
            Link::Bluetooth => MAX_FPS_BLUETOOTH,
        };
        let mut caps = Capabilities::live(fps).with_note(NOTE_OFF);
        if self.link == Link::Bluetooth {
            caps = caps.with_note(NOTE_BLUETOOTH);
        }
        caps = caps.with_note(NOTE_SHARED);
        if self.family == Family::DualSense {
            caps = caps.with_note(NOTE_RUMBLE);
        }
        caps
    }

    fn start(&mut self) -> DeviceResult<()> {
        // Nothing to send: the first frame takes the pad, if the user lets Candela.
        self.forget_session();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if !self.lit {
            return Ok(());
        }
        let want = self.lights(colors.first().copied().unwrap_or_default());
        if self.waiting.is_none() && self.shown == Some(want) {
            return Ok(());
        }
        self.show(want)
    }

    fn resend(&self) -> Resend {
        match self.waiting {
            Some(Wait::Animation) => RESEND_SOON,
            Some(Wait::NoPad) => RESEND_NO_PAD,
            None => Resend::DEFAULT,
        }
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    fn options(&self) -> Vec<DeviceOption> {
        let mut options = vec![self.mode_option()];
        if self.family == Family::DualSense {
            options.push(self.players_option());
            options.push(self.mute_option());
        }
        options
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let option = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = option.check(value)?;
        let chosen = value.as_str().unwrap_or_default();
        match key {
            OPT_MODE => {
                let lit = chosen == MODE_CANDELA;
                if lit != self.lit {
                    self.lit = lit;
                    if lit {
                        self.port.gate.arm();
                    } else {
                        // Left to games and Steam: not one more report.
                        self.port.gate.disarm();
                        self.shown = None;
                        self.waiting = None;
                    }
                }
            }
            OPT_PLAYERS => {
                self.players = PLAYER_CHOICES
                    .iter()
                    .position(|&c| c == chosen)
                    .unwrap_or(0);
            }
            _ => self.mute = MUTE_CHOICES.iter().position(|&c| c == chosen).unwrap_or(0),
        }
        Ok(())
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        self.listen()
    }

    fn battery(&self) -> Option<Battery> {
        if self.adapter && self.ears.no_pad {
            return None;
        }
        self.ears.battery
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // As SDL closes a pad: nothing is sent, it keeps what it shows.
        self.forget_session();
        Ok(())
    }
}

/// The pad this driver knows by `pid`.
fn model_of(pid: u16) -> Option<Model> {
    MODELS.iter().copied().find(|m| m.pid == pid)
}

/// The pad to open as `pid`, when the device's own vendor id is `vid`: Sony's
/// pads only, also when a device rule names another maker's pad like one of them.
fn sony_model(vid: u16, pid: u16) -> Result<Model, String> {
    if vid != SONY {
        return Err(format!(
            "vendor {vid:04x} isn't Sony: SDL lights other makers' pads differently, which Candela \
             doesn't"
        ));
    }
    model_of(pid).ok_or_else(|| format!("no Sony pad with id 054c:{pid:04x}"))
}

/// Opens one matched HID interface.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (
        open_pad(api, info, entry).map(|pad| Box::new(pad) as Box<dyn Device>),
        Vec::new(),
    )
}

fn open_pad(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Pad, String> {
    // By the real vendor id; the entry's product id decides the model, so a
    // device rule opens a new id as the pad it names.
    let model = sony_model(info.vendor_id(), entry.pid.unwrap_or(info.product_id()))?;
    let link = match info.bus_type() {
        hidapi::BusType::Bluetooth => Link::Bluetooth,
        _ => Link::Usb,
    };
    let io = hid_util::open_device(api, info)?;
    let meta = Meta {
        id: hid_util::device_id(DRIVER, info),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
    };
    Pad::new(Box::new(io), meta, model, link).map_err(|e| format!("{}: {e}", model.name))
}
