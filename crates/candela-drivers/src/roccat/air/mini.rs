//! The Vulcan II Mini Air (sections 3 to 9): six messages, all of 64 bytes.
//!
//! | Message (rest 00) | Where | What |
//! |---|---|---|
//! | `07 03 33 01`, `07 03 33 02` | command | live colours for the main and the second LEDs |
//! | `07 04 88 00 01`, `07 04 88 00 00` | command | software is active, is gone |
//! | `07 31 33 01 PP` + 15 colours | colour | part PP (0 to 4) of the main LEDs |
//! | `07 31 33 02 PP` + 15 colours | colour | part PP (0 or 1) of the second LEDs |
//!
//! Commands are feature reports on interface 2 and are answered on interface 1, which
//! takes the colours; colours get no answer. So a keyboard that falls asleep while it
//! is lit isn't noticed (section 14), only one that sleeps at a Start.
//!
//! The second LEDs, under some of the keys, stay dark: not all of their places are
//! known. Green and blue go out dimmed as section 9 says, so that white looks white:
//! Candela has no place for a calibration a driver brings along, and the user's own
//! comes on top. The keyboard doesn't tell its layout: the user chooses it, ISO to
//! begin with.

use super::super::OPT_LAYOUT;
use super::super::layout::{self, Key};
use super::super::models::Family;
use super::{LEN, Talk};
use crate::device_nodes;
use crate::hid_lamparray::descriptor::{Field, Kind};
use crate::hid_util::{HidHandle, HidIo, classify};
use crate::read_only::{answer, drain};
use candela_core::{DeviceError, DeviceOption, DeviceResult, OPTION_GROUP_LAYOUT, Rgb, ZoneInfo};
use hidapi::HidApi;
use std::sync::atomic::AtomicBool;
use std::thread::sleep;
use std::time::Duration;

/// Whether Candela lights one of these keyboards on its cable.
pub(super) static CABLED: AtomicBool = AtomicBool::new(false);

/// Section 3: where the commands go. The collection's usage isn't known.
const COMMANDS: i32 = 2;
const COMMAND_PAGE: u32 = 0xFF00;

/// The first byte of every message: on interface 2 it is the report id.
const ID: u8 = 0x07;
/// Byte 4 of an answer: refused.
const REFUSED: u8 = 0xE0;
const MAIN: u8 = 1;
const SECOND: u8 = 2;
/// Parts of each layer's frame.
const MAIN_PARTS: usize = 5;
const SECOND_PARTS: usize = 2;
/// LEDs of a part.
const EACH: usize = 15;

/// Section 5: 50 looks, 5 ms apart.
const ANSWER: Duration = Duration::from_millis(250);
/// Section 7: after each live-colours command.
const AFTER_LIVE: Duration = Duration::from_millis(50);
/// Section 8.
const AFTER_PART: Duration = Duration::from_millis(10);

type Message = [u8; LEN];

const fn command(start: [u8; 5]) -> Message {
    let mut m = [0; LEN];
    let mut i = 0;
    while i < start.len() {
        m[i] = start[i];
        i += 1;
    }
    m
}

const LIVE_MAIN: Message = command([ID, 0x03, 0x33, MAIN, 0]);
const LIVE_SECOND: Message = command([ID, 0x03, 0x33, SECOND, 0]);
const ACTIVE: Message = command([ID, 0x04, 0x88, 0x00, 0x01]);
const GONE: Message = command([ID, 0x04, 0x88, 0x00, 0x00]);

/// One part of a layer's frame, with the 00 hidapi wants in front.
pub(super) fn part(layer: u8, number: usize, colours: &[Rgb]) -> [u8; LEN + 1] {
    let mut m = [0; LEN + 1];
    m[1..6].copy_from_slice(&[ID, 0x31, 0x33, layer, number as u8]);
    for (at, c) in m[6..].chunks_exact_mut(3).zip(colours) {
        at.copy_from_slice(&[c.r, c.g, c.b]);
    }
    m
}

/// A message on its way out.
#[derive(Clone, Copy, Debug)]
pub(super) enum Out<'a> {
    /// To the command collection.
    Command(&'a [u8]),
    /// To the colour collection.
    Colours(&'a [u8]),
}

/// The allow-list, asked right before the only write: section 6's four commands to the
/// letter, and the parts of the two layers. All of section 11 is refused with
/// everything else.
pub(super) fn allowed(out: Out<'_>) -> Result<(), String> {
    let refused = |m: &[u8]| {
        Err(format!(
            "not one of its messages: {:02X?}",
            &m[..m.len().min(7)]
        ))
    };
    match out {
        Out::Command(m)
            if [LIVE_MAIN, LIVE_SECOND, ACTIVE, GONE]
                .iter()
                .any(|c| c == m) =>
        {
            Ok(())
        }
        Out::Command(m) => refused(m),
        Out::Colours(m) => {
            let parts = match m {
                [0, ID, 0x31, 0x33, MAIN, ..] => MAIN_PARTS,
                [0, ID, 0x31, 0x33, SECOND, ..] => SECOND_PARTS,
                _ => 0,
            };
            let whole = m.len() == LEN + 1
                && usize::from(m[5]) < parts
                && m[6 + 3 * EACH..].iter().all(|&b| b == 0);
            if whole { Ok(()) } else { refused(m) }
        }
    }
}

/// Section 9's white balance, which the maker's program applies too.
pub(super) fn balanced(c: Rgb) -> Rgb {
    let dim = |v: u8, by: f32| (f32::from(v) * by).round() as u8;
    Rgb::new(c.r, dim(c.g, 0.35), dim(c.b, 0.25))
}

/// Section 9's keys, row by row: LED n is in row n / 15, column n % 15. Where a name is
/// missing is a key only a Japanese board has.
const ROWS: [&str; 5] = [
    "Esc|1|2|3|4|5|6|7|8|9|0|-|=|Backspace|Del",
    "Tab|Q|W|E|R|T|Y|U|I|O|P|[|]|\\|Home",
    "Caps Lock|A|S|D|F|G|H|J|K|L|;|'|#|Enter|PgUp",
    "Left Shift|\\ (ISO)|Z|X|C|V|B|N|M|,|.|/|Right Shift|Up|PgDn",
    "Left Ctrl|Left Win|Left Alt||||Space|||Right Alt|Fn|Right Ctrl|Left|Down|Right",
];
/// The arrangements, the one Candela takes until the user chooses first, each with
/// the keys it lacks.
pub(super) const LAYOUTS: [(Family, &[&str]); 2] =
    [(Family::Iso, &["\\"]), (Family::Ansi, &["#", "\\ (ISO)"])];

/// The keys of an arrangement, with their LED numbers and places.
pub(super) fn keys(lacks: &[&str]) -> Vec<Key> {
    let mut keys = Vec::new();
    for (row, names) in (0u8..).zip(ROWS) {
        for (col, name) in (0u8..).zip(names.split('|')) {
            if !name.is_empty() && !lacks.contains(&name) {
                let led = u16::from(row) * EACH as u16 + u16::from(col);
                keys.push(Key {
                    name,
                    led,
                    row,
                    col,
                });
            }
        }
    }
    keys
}

pub(super) struct Mini<I> {
    commands: I,
    colours: I,
    /// A Start went out: a stop has to say that Candela is gone.
    told: bool,
    /// Which of [`LAYOUTS`].
    layout: usize,
    zones: Vec<ZoneInfo>,
    keys: Vec<Key>,
}

impl<I: HidIo> Mini<I> {
    pub(super) fn new(commands: I, colours: I) -> Self {
        let mut keyboard = Self {
            commands,
            colours,
            told: false,
            layout: 0,
            zones: Vec::new(),
            keys: Vec::new(),
        };
        keyboard.lay_out(0);
        keyboard
    }

    fn lay_out(&mut self, which: usize) {
        self.layout = which;
        self.keys = keys(LAYOUTS[which].1);
        let (width, height) = (EACH as u8, ROWS.len() as u8);
        let keys = layout::grid_zone("Keys", width, height, &self.keys, |k| k.name.to_string());
        self.zones = vec![keys];
    }

    /// The only write.
    fn send(&mut self, out: Out<'_>) -> DeviceResult<()> {
        allowed(out).map_err(DeviceError::Protocol)?;
        match out {
            Out::Command(m) => self.commands.send_feature_report(m),
            Out::Colours(m) => self.colours.write(m).map(drop),
        }
        .map_err(classify)
    }

    /// Sends a command, up to `tries` times, until it is answered (section 5).
    /// `false`: no answer, or a refusal, after which it isn't sent again.
    fn ask(&mut self, command: &Message, tries: usize) -> DeviceResult<bool> {
        for _ in 0..tries {
            drain(&mut self.colours)?;
            self.send(Out::Command(command))?;
            let said = answer(&mut self.colours, ANSWER, |r| match r {
                [ID, _, a, b, state, ..] if [*a, *b] == command[2..4] => Some(*state != REFUSED),
                _ => None,
            });
            match said {
                Err(DeviceError::Timeout) => {}
                said => return said,
            }
        }
        Ok(false)
    }

    /// A layer's parts in order, each with its pause.
    fn show(&mut self, layer: u8, parts: usize, colours: &[Rgb]) -> DeviceResult<()> {
        for (number, leds) in colours.chunks(EACH).enumerate().take(parts) {
            self.send(Out::Colours(&part(layer, number, leds)))?;
            sleep(AFTER_PART);
        }
        Ok(())
    }
}

impl<I: HidIo> Talk for Mini<I> {
    /// Five parts take 50 ms (section 8).
    const FPS: f32 = 20.0;
    const NOTES: &'static [&'static str] = &[
        "Untested. Candela saves nothing on the keyboard. Close ROCCAT Swarm first.",
        "The second lights under some keys stay dark.",
        "If it shows its own lighting after it slept, use Reconnect.",
    ];

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    /// Section 7.
    fn start(&mut self, tries: usize) -> DeviceResult<bool> {
        self.told = true;
        for live in [LIVE_MAIN, LIVE_SECOND] {
            if !self.ask(&live, tries)? {
                return Ok(false);
            }
            sleep(AFTER_LIVE);
        }
        for (layer, parts) in [(MAIN, MAIN_PARTS), (SECOND, SECOND_PARTS)] {
            self.show(layer, parts, &vec![Rgb::BLACK; parts * EACH])?;
        }
        self.ask(&ACTIVE, tries)
    }

    fn frame(&mut self, colours: &[Rgb]) -> DeviceResult<bool> {
        let mut leds = [Rgb::BLACK; MAIN_PARTS * EACH];
        for (key, &c) in self.keys.iter().zip(colours) {
            leds[usize::from(key.led)] = balanced(c);
        }
        self.show(MAIN, MAIN_PARTS, &leds)?;
        Ok(true)
    }

    fn stop(&mut self, tries: usize) -> DeviceResult<()> {
        if std::mem::take(&mut self.told) {
            self.ask(&GONE, tries)?;
        }
        Ok(())
    }

    fn options(&self) -> Vec<DeviceOption> {
        let names = LAYOUTS.map(|(family, _)| family.label());
        vec![
            DeviceOption::choice(
                OPT_LAYOUT,
                "Key layout",
                "Which keys the keyboard has. It doesn't tell Candela.",
                &names,
                names[self.layout],
                names[0],
            )
            .in_group(OPTION_GROUP_LAYOUT),
        ]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let option = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = option.check(value)?;
        let which = LAYOUTS
            .iter()
            .position(|(f, _)| value.as_str() == Some(f.label()));
        self.lay_out(which.unwrap_or(0));
        Ok(())
    }
}

/// The collection of `info`'s keyboard that takes the commands.
pub(super) fn command_collection(api: &HidApi, info: &hidapi::DeviceInfo) -> Option<HidHandle> {
    device_nodes::nodes(api, info, Some(COMMANDS))
        .into_iter()
        .find(|node| takes_commands(&node.fields))
        .map(|node| node.io)
}

/// Whether a collection takes the commands: feature report 07 of 64 bytes with it, on
/// the page section 3 names.
pub(super) fn takes_commands(fields: &[Field]) -> bool {
    let there = fields.iter().any(|f| {
        let page = f.collections.first().map(|c| c.usage >> 16);
        f.kind == Kind::Feature && f.report == ID && page == Some(COMMAND_PAGE)
    });
    there && device_nodes::report_len(fields, Kind::Feature, ID) == Some(LEN - 1)
}
