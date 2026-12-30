//! What each zone shows: Candela's colours, or one of the board's own effects,
//! with the names section 9 gives where it gives them.
//!
//! Without the board's definition the effect numbers have no names (9.2): the
//! board numbers the effects its build includes, skipping the others. Two lists
//! are known: the Sharkoon boards' 44 RGB matrix effects, built from the sources
//! the description read (9.2, used only when the board counts 44), and VialRGB's
//! ids, which are the same on every board (9.3). Everything else is "Effect n".

/// The label of Candela's own colours: the board's one-colour effect (one
/// brightness on the LED matrix, the static light on the RGB light) in the
/// colour and brightness of Candela's frames, or VialRGB's direct effect.
pub(super) const CANDELA: &str = "Candela's colours";

/// What a zone shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Choice {
    /// Candela's colours.
    #[default]
    Candela,
    /// The board's own effect: its number (4.2, 4.3) or VialRGB id (4.4).
    Board(u16),
}

const LETTERS: &str = "Letters and modifiers in two colours";
const GRADIENT_DOWN: &str = "Gradient, top to bottom";
const GRADIENT_ACROSS: &str = "Gradient, left to right";
const BREATHING: &str = "Breathing";
const SATURATION_BAND: &str = "Saturation band";
const BRIGHTNESS_BAND: &str = "Brightness band";
const SATURATION_PINWHEEL: &str = "Saturation pinwheel";
const BRIGHTNESS_PINWHEEL: &str = "Brightness pinwheel";
const SATURATION_SPIRAL: &str = "Saturation spiral";
const BRIGHTNESS_SPIRAL: &str = "Brightness spiral";
const HUE_CYCLE: &str = "Hue cycle, whole board";
const HUE_ACROSS: &str = "Hue cycle, left to right";
const HUE_DOWN: &str = "Hue cycle, top to bottom";
const CHEVRON: &str = "Rainbow chevron";
const HUE_INWARDS: &str = "Hue cycle, edges inwards";
const HUE_INWARDS_MIRRORED: &str = "Hue cycle, edges inwards, mirrored";
const HUE_PINWHEEL: &str = "Hue pinwheel";
const HUE_SPIRAL: &str = "Hue spiral";
const BEACON: &str = "Beacon in two colours";
const RAINBOW_BEACON: &str = "Rainbow beacon";
const RAINBOW_PINWHEELS: &str = "Rainbow pinwheels";
const RAINDROPS: &str = "Raindrops";
const RAINDROPS_RANDOM: &str = "Raindrops in random colours";
const BREATHING_HUES: &str = "Breathing through the hues";
const HUE_SWING: &str = "Hue swinging";
const HUE_WAVE: &str = "Hue wave";
const RANDOM_PIXELS: &str = "Pixels at random";
const FLOWING_PIXELS: &str = "Flowing pixels";
const PIXEL_FRACTAL: &str = "Pixel fractal";
const HEAT_MAP: &str = "Typing heat map";
const FALLING_CODE: &str = "Falling code";
const KEY_COLOUR_SIMPLE: &str = "Pressed key changes colour, simple";
const KEY_COLOUR: &str = "Pressed key changes colour";
const GLOW: &str = "Glow around the pressed key";
const GLOW_SEVERAL: &str = "Glow around several pressed keys";
const CROSS: &str = "Cross through the pressed key";
const CROSS_SEVERAL: &str = "Cross through several pressed keys";
const RINGS: &str = "Rings from the pressed key";
const RINGS_SEVERAL: &str = "Rings from several pressed keys";
const SPLASH: &str = "Colourful splash";
const SPLASH_SEVERAL: &str = "Colourful splashes from several keys";
const SPLASH_ONE_COLOUR: &str = "Splash in one colour";
const SPLASH_ONE_COLOUR_SEVERAL: &str = "Splashes in one colour from several keys";

/// The Sharkoon SGK50 S2, S3 and S4 RGB matrix effects by number (9.2); 0 is off,
/// 1 one colour.
const SHARKOON: [&str; 45] = [
    "Off",
    "One colour",
    LETTERS,
    GRADIENT_DOWN,
    GRADIENT_ACROSS,
    BREATHING,
    SATURATION_BAND,
    BRIGHTNESS_BAND,
    SATURATION_PINWHEEL,
    BRIGHTNESS_PINWHEEL,
    SATURATION_SPIRAL,
    BRIGHTNESS_SPIRAL,
    HUE_CYCLE,
    HUE_ACROSS,
    HUE_DOWN,
    CHEVRON,
    HUE_INWARDS,
    HUE_INWARDS_MIRRORED,
    HUE_PINWHEEL,
    HUE_SPIRAL,
    BEACON,
    RAINBOW_BEACON,
    RAINBOW_PINWHEELS,
    RAINDROPS,
    RAINDROPS_RANDOM,
    BREATHING_HUES,
    HUE_SWING,
    HUE_WAVE,
    RANDOM_PIXELS,
    FLOWING_PIXELS,
    PIXEL_FRACTAL,
    HEAT_MAP,
    FALLING_CODE,
    KEY_COLOUR_SIMPLE,
    KEY_COLOUR,
    GLOW,
    GLOW_SEVERAL,
    CROSS,
    CROSS_SEVERAL,
    RINGS,
    RINGS_SEVERAL,
    SPLASH,
    SPLASH_SEVERAL,
    SPLASH_ONE_COLOUR,
    SPLASH_ONE_COLOUR_SEVERAL,
];

/// The number of effects the Sharkoon list is for.
pub(super) const SHARKOON_COUNT: u8 = 44;

/// VialRGB's effects by id (9.3); 0 is off, 1 direct.
const VIALRGB: [&str; 45] = [
    "Off",
    "Direct",
    "One colour",
    LETTERS,
    GRADIENT_DOWN,
    GRADIENT_ACROSS,
    BREATHING,
    SATURATION_BAND,
    BRIGHTNESS_BAND,
    SATURATION_PINWHEEL,
    BRIGHTNESS_PINWHEEL,
    SATURATION_SPIRAL,
    BRIGHTNESS_SPIRAL,
    HUE_CYCLE,
    HUE_ACROSS,
    HUE_DOWN,
    CHEVRON,
    HUE_INWARDS,
    HUE_INWARDS_MIRRORED,
    HUE_PINWHEEL,
    HUE_SPIRAL,
    BEACON,
    RAINBOW_BEACON,
    RAINBOW_PINWHEELS,
    RAINDROPS,
    RAINDROPS_RANDOM,
    BREATHING_HUES,
    HUE_SWING,
    HUE_WAVE,
    HEAT_MAP,
    FALLING_CODE,
    KEY_COLOUR_SIMPLE,
    KEY_COLOUR,
    GLOW,
    GLOW_SEVERAL,
    CROSS,
    CROSS_SEVERAL,
    RINGS,
    RINGS_SEVERAL,
    SPLASH,
    SPLASH_SEVERAL,
    SPLASH_ONE_COLOUR,
    SPLASH_ONE_COLOUR_SEVERAL,
    RANDOM_PIXELS,
    PIXEL_FRACTAL,
];

/// Which names a zone's effects have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Names {
    /// None known: "Effect n".
    Numbered,
    /// The Sharkoon boards' RGB matrix (9.2).
    Sharkoon,
    /// VialRGB's ids (9.3).
    VialRgb,
}

impl Names {
    fn table(self) -> &'static [&'static str] {
        match self {
            Names::Numbered => &[],
            Names::Sharkoon => &SHARKOON,
            Names::VialRgb => &VIALRGB,
        }
    }

    /// The label of effect `n`.
    pub(super) fn label(self, n: u16) -> String {
        match self.table().get(usize::from(n)) {
            Some(name) => (*name).to_string(),
            None => format!("Effect {n}"),
        }
    }

    /// The choice a label stands for (also "Effect n" where the effect has a name,
    /// as saved before the names were known).
    pub(super) fn parse(self, label: &str) -> Option<Choice> {
        let label = label.trim();
        if label == CANDELA {
            return Some(Choice::Candela);
        }
        if let Some(n) = label
            .strip_prefix("Effect ")
            .and_then(|n| n.trim().parse::<u16>().ok())
        {
            return Some(Choice::Board(n));
        }
        self.table()
            .iter()
            .position(|name| *name == label)
            .and_then(|n| u16::try_from(n).ok())
            .map(Choice::Board)
    }
}
