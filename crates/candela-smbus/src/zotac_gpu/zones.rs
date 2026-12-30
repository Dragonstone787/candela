//! What Zotac's RTX 30 and 40 controllers (Z2, [`super::packets`]) keep for each zone,
//! and how Candela tells them: the card's zones together, as OpenRGB does (the third
//! check, item 62). Zones by themselves (sync 0x00) and the number for all of them with
//! the strip (sync 0x02) are FireStorm's and SignalRGB's, and no longer go out.

use crate::card_light::{level, own, speed};
use candela_core::{DeviceResult, OwnEffect, OwnKind, OwnPlay, Rgb};

/// A card has one lighting for an idle GPU and one for a busy one, and shows the one
/// Zotac's program asked for last. Nothing says which that is, so both get the same.
const SETS: [u8; 2] = [0x00, 0x01];

/// The modes Candela uses, in Z2's numbers.
const STILL: u8 = 0x00;
const BREATHING: u8 = 0x01;
const CYCLE: u8 = 0x02;
const TWINKLE: u8 = 0x06;
const METEOR: u8 = 0x07;
const RAINBOW: u8 = 0x08;

/// Full brightness, and the highest speed.
const FULL: u8 = 0x64;
/// The maker's default. A higher speed is a faster one.
const USUAL: u8 = 0x14;

/// How a zone is lit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setting {
    pub mode: u8,
    pub colour: Rgb,
    pub speed: u8,
    pub bright: u8,
    /// The direction, 0 or 1.
    pub way: u8,
}

impl Setting {
    fn still(colour: Rgb) -> Self {
        Self {
            mode: STILL,
            colour,
            speed: USUAL,
            bright: FULL,
            way: 0x00,
        }
    }

    /// The setting with the usual values wherever its mode makes nothing of them: two
    /// that look the same are the same. The hue effects count as always bright, as no
    /// source shows them dimmed. `None` for one that Candela never gives.
    pub fn as_seen(self) -> Option<Self> {
        let usual = Self {
            mode: self.mode,
            ..Self::still(Rgb::BLACK)
        };
        let Self {
            colour,
            speed,
            bright,
            way,
            ..
        } = self;
        let seen = match self.mode {
            STILL => Self {
                colour,
                bright,
                ..usual
            },
            BREATHING | TWINKLE => Self {
                colour,
                speed,
                bright,
                ..usual
            },
            METEOR => self,
            CYCLE => Self { speed, ..usual },
            RAINBOW => Self {
                speed,
                way,
                ..usual
            },
            _ => return None,
        };
        let fits = seen.speed <= FULL && (1..=FULL).contains(&seen.bright) && seen.way <= 1;
        fits.then_some(seen)
    }

    /// The "circuit" byte: off for the rainbow, which has it. Zotac's program swaps its
    /// two values on some versions, another source never does (question 42).
    pub fn circuit(&self) -> u8 {
        u8::from(self.mode == RAINBOW)
    }
}

/// The sync for the card's zones together, the only one that Candela sends.
pub const TOGETHER: u8 = 0x01;

/// A setting and where it goes: the number for a set's zones together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub set: u8,
    pub zone: u8,
    /// [`TOGETHER`].
    pub sync: u8,
    pub setting: Setting,
}

impl Part {
    /// Whether Candela sends such a one.
    pub fn is_known(&self) -> bool {
        SETS.contains(&self.set)
            && self.zone <= 6
            && self.sync == TOGETHER
            && self.setting.as_seen() == Some(self.setting)
    }
}

/// What a card says it has for one zone of a set.
pub struct Found {
    /// Whether the lighting is switched on at all.
    pub on: bool,
    pub sync: u8,
    /// `None` for a setting that Candela never gives.
    pub setting: Option<Setting>,
}

/// The zones of a controller's version (section 9). They all get the same: one packet
/// for each set, to the number that stands for the card's zones together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// Those on the card itself, numbered from 0.
    pub zones: u8,
    /// Whether an external strip comes after them. It isn't among the card's zones
    /// together, and so gets nothing.
    strip: bool,
}

impl Layout {
    pub const fn of(zones: u8) -> Self {
        Self {
            zones,
            strip: false,
        }
    }

    pub const fn with_strip(zones: u8) -> Self {
        Self { zones, strip: true }
    }

    /// The number for the card's zones together: the one after the last zone, the
    /// strip's included.
    pub fn together(&self) -> u8 {
        self.zones + u8::from(self.strip)
    }

    /// Both sets in this setting.
    fn parts(&self, setting: Setting) -> Vec<Part> {
        SETS.map(|set| Part {
            set,
            zone: self.together(),
            sync: TOGETHER,
            setting,
        })
        .into()
    }

    pub fn show(&self, colours: &[Rgb]) -> Vec<Part> {
        let c = colours.first().copied().unwrap_or(Rgb::BLACK);
        self.parts(Setting::still(c))
    }

    /// Whether anything can be seen moving over a card with one zone isn't known
    /// (question 41): that gets no such effect.
    pub fn own_effects(&self) -> Vec<OwnEffect> {
        let mut effects = vec![
            own(OwnKind::Breathing, 1),
            own(OwnKind::Cycle, 0).always_bright(),
            own(OwnKind::Twinkle, 1),
        ];
        if self.zones > 1 {
            effects.push(own(OwnKind::RainbowWave, 0).always_bright());
            effects.push(own(OwnKind::Chase, 1));
        }
        effects
    }

    pub fn play(&self, kind: OwnKind, play: &OwnPlay) -> Vec<Part> {
        let setting = Setting {
            mode: match kind {
                OwnKind::Breathing => BREATHING,
                OwnKind::Cycle => CYCLE,
                OwnKind::RainbowWave => RAINBOW,
                OwnKind::Chase => METEOR,
                OwnKind::Twinkle => TWINKLE,
                OwnKind::Flashing | OwnKind::Wave | OwnKind::Fire => return Vec::new(),
            },
            colour: play.colours.first().copied().unwrap_or(Rgb::BLACK),
            speed: speed(kind, play.round, [0x00, USUAL, FULL]),
            bright: level(play.brightness, FULL),
            way: u8::from(play.reverse),
        };
        let Some(setting) = setting.as_seen() else {
            return Vec::new();
        };
        self.parts(setting)
    }

    /// What the card has, as `read` tells of a zone of a set: only what Candela would
    /// send itself counts. `None` when its lighting is switched off.
    pub fn look(
        &self,
        read: impl Fn(u8, u8) -> DeviceResult<Found>,
    ) -> DeviceResult<Option<Vec<Part>>> {
        let mut parts = Vec::new();
        for set in SETS {
            let first = read(set, 0)?;
            if !first.on {
                return Ok(None);
            }
            // The sync is the whole set's, whichever zone tells it. Zones that go
            // together have their setting under the number for all, or, if that tells
            // nothing, each for itself (question 48).
            if first.sync != TOGETHER {
                continue;
            }
            let told = read(set, self.together())?;
            let found = if told.sync == TOGETHER && told.setting.is_some() {
                told
            } else {
                first
            };
            if let Some(setting) = found.setting.filter(|_| found.sync == TOGETHER) {
                parts.push(Part {
                    set,
                    zone: self.together(),
                    sync: TOGETHER,
                    setting,
                });
            }
        }
        Ok(Some(parts))
    }
}
