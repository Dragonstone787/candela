//! A device's own effects, for one that only takes lighting that stands still
//! ([`OutputMode::Still`]): while an effect of Candela's moves on it, it may play the one
//! of its own that comes closest. That costs it one write when the lighting changes for
//! good, as a still colour does.
//!
//! [`OutputMode::Still`]: crate::OutputMode::Still

use crate::color::Rgb;
use serde::{Deserialize, Serialize};

/// What an effect looks like, whatever the device's maker calls it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnKind {
    /// All LEDs together fade in and out, or from one colour into the next.
    Breathing,
    /// All LEDs together go on and off, or jump from one colour to the next.
    Flashing,
    /// All LEDs together go through the hues.
    Cycle,
    /// The hues move over the LEDs.
    RainbowWave,
    /// The colours it is given move over the LEDs.
    Wave,
    /// One lit stretch runs over the LEDs.
    Chase,
    /// Single LEDs light up and fade.
    Twinkle,
    /// Flames, or a flicker like theirs.
    Fire,
}

/// One of a device's own effects ([`Device::own_effects`](crate::Device::own_effects)).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnEffect {
    /// Stable: the driver knows it by this.
    pub id: String,
    /// In English, near the maker's name for it: "Breathing".
    pub label: String,
    pub kind: OwnKind,
    /// How many colours it takes at most; 0 when it only has its own (a rainbow).
    pub colours: usize,
    /// Whether it can be played darker. One that can't isn't played for lighting under
    /// half its brightness: the device then shows one colour.
    pub dims: bool,
}

impl OwnEffect {
    /// Its id is made from the label, as for the effects of the sleep
    /// ([`crate::sleep::effect_id`]).
    pub fn new(label: impl Into<String>, kind: OwnKind, colours: usize) -> Self {
        let label = label.into();
        Self {
            id: crate::sleep::effect_id(&label),
            label,
            kind,
            colours,
            dims: true,
        }
    }

    /// It is always as bright: neither the device nor its colours can be dimmed for it.
    pub fn always_bright(mut self) -> Self {
        self.dims = false;
        self
    }
}

/// One of its own effects as a device is to play it
/// ([`Device::play_own`](crate::Device::play_own)).
#[derive(Clone, Debug, PartialEq)]
pub struct OwnPlay {
    /// [`OwnEffect::id`].
    pub id: String,
    /// One to [`OwnEffect::colours`] colours, none for an effect that only has its own;
    /// with the device's calibration, at full brightness. Black may be among them.
    pub colours: Vec<Rgb>,
    /// The seconds of one round, 0.05 to 3600: a breath, once through the hues, once over
    /// the LEDs, a sparkle until it is out. The driver takes the nearest its device can do.
    pub round: f32,
    /// The other way round, for effects that move over the LEDs.
    pub reverse: bool,
    /// Above 0, at most 1, as a factor on the colours' 8-bit values: a device that is dark
    /// gets a black frame instead. A driver whose device has no brightness of its own dims
    /// the colours by it ([`Rgb::scaled`]); an effect that can't be dimmed
    /// ([`OwnEffect::dims`]) is played as it is.
    pub brightness: f32,
}
