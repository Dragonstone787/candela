//! What Candela shows for the names a game sends through Corsair's game state SDK. Such
//! a game says "it is night", "you were spotted" or "a red pulse" and leaves the
//! lighting to iCUE, which has a file of effects for each game. Candela has none of
//! those: it reads the name and draws a look of its own.
//!
//! The names follow a pattern, so there is no list of games here. Those of Corsair's
//! common set say what to draw (`SDKL_PulseRed`, `SDKL_WaveUpBlue`), a game's own say
//! what happens in it (`FC6_Spotted`, `FC6_MenuMap`). [`Look::of`] takes a name apart
//! into words and finds the first one it knows in [`WORDS`]; colours in a name count.

use candela_core::Rgb;
use std::f32::consts::{PI, TAU};

/// How a look moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// One colour everywhere.
    Still,
    /// Slow patches of two colours: surroundings.
    Drift,
    /// Drops or flakes going down.
    Fall,
    /// Flames from below.
    Flames,
    /// Every key its own shade, changing all the time.
    Noise,
    /// Swells and goes, everywhere at once.
    Pulse,
    /// There at once, then fades.
    Flash,
    /// Stays, a little stronger and weaker in turns.
    Glow,
    /// The two halves take turns in two colours.
    Turns,
    /// From the middle outwards.
    Ring,
    /// Fills from the middle to both sides.
    Bar,
    /// A band that crosses: up, down, left or right.
    Up,
    Down,
    Left,
    Right,
    /// The border swells and goes.
    Edges,
    /// The border, all the time.
    Border,
    /// The left and the right side.
    Sides,
    /// Single keys twinkle.
    Sparkle,
    /// Two beats and a rest.
    Heart,
    /// Goes over to one colour and stays there.
    FadeTo,
}

use Motion::*;

/// What lies over what: the later ones over the earlier ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    /// The time of day or year.
    Time,
    /// Where the player is.
    Place,
    Weather,
    /// What the player does, and signs that something happened.
    Cue,
    /// Something is about to go wrong.
    Alert,
    /// The player is hurt.
    Hurt,
    /// The player is down or dead.
    Down,
    /// Won, lost, done.
    Result,
    /// Menus, loading and cutscenes.
    Screen,
}

/// How one name is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub motion: Motion,
    pub main: Rgb,
    /// The second colour, for the motions that have two.
    pub other: Rgb,
    pub rank: Rank,
    /// How much of what lies beneath it covers where it is strongest, 0 to 1.
    pub cover: f32,
}

const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb { r, g, b }
}

/// Colours by the words games use for them.
const COLORS: &[(&str, Rgb)] = &[
    ("red", rgb(255, 0, 0)),
    ("blue", rgb(0, 50, 255)),
    ("cyan", rgb(0, 210, 255)),
    ("green", rgb(0, 255, 40)),
    ("grey", rgb(110, 112, 120)),
    ("gray", rgb(110, 112, 120)),
    ("lime", rgb(140, 255, 0)),
    ("orange", rgb(255, 95, 0)),
    // As one game writes it.
    ("organge", rgb(255, 95, 0)),
    ("pink", rgb(255, 30, 140)),
    ("purple", rgb(140, 0, 255)),
    ("white", rgb(255, 255, 255)),
    ("yellow", rgb(255, 200, 0)),
    ("black", rgb(0, 0, 0)),
    ("gold", rgb(255, 150, 10)),
    ("tan", rgb(210, 140, 80)),
    ("teal", rgb(0, 160, 130)),
    ("aqua", rgb(0, 220, 190)),
    ("brown", rgb(120, 55, 15)),
];

const RED: Rgb = rgb(255, 0, 0);
const DARK_RED: Rgb = rgb(70, 0, 0);
const ORANGE: Rgb = rgb(255, 95, 0);
const EMBER: Rgb = rgb(255, 30, 0);
const YELLOW: Rgb = rgb(255, 200, 0);
const GOLD: Rgb = rgb(255, 150, 10);
const GREEN: Rgb = rgb(0, 255, 40);
const BLUE: Rgb = rgb(0, 50, 255);
const CYAN: Rgb = rgb(0, 210, 255);
const PURPLE: Rgb = rgb(140, 0, 255);
const WHITE: Rgb = rgb(255, 255, 255);
const GREY: Rgb = rgb(110, 112, 120);
const BLACK: Rgb = rgb(0, 0, 0);
/// A dark room that isn't black: loading screens and cutscenes.
const DIM: Rgb = rgb(14, 16, 28);

type Word = (&'static str, Motion, Rgb, Rgb, Rank);

/// The words Candela knows, those that say more first: a name shows as the first word
/// in this list that it has.
const WORDS: &[Word] = &[
    // Screens that hide the game.
    ("cutscene", Still, DIM, BLACK, Rank::Screen),
    ("loading", Right, rgb(60, 90, 160), DIM, Rank::Screen),
    ("benchmark", Drift, rgb(0, 90, 120), rgb(40, 0, 90), Rank::Screen),
    ("credits", Drift, rgb(90, 60, 20), DIM, Rank::Screen),
    ("map", Drift, rgb(0, 110, 90), rgb(120, 90, 30), Rank::Screen),
    ("menu", Drift, rgb(0, 90, 150), rgb(70, 20, 140), Rank::Screen),
    ("inventory", Drift, rgb(0, 90, 150), rgb(70, 20, 140), Rank::Screen),
    ("lobby", Drift, rgb(0, 90, 150), rgb(70, 20, 140), Rank::Screen),
    ("logo", Glow, WHITE, GREY, Rank::Screen),
    ("fade", FadeTo, BLACK, BLACK, Rank::Screen),
    ("blackout", FadeTo, BLACK, BLACK, Rank::Screen),
    ("redout", FadeTo, RED, RED, Rank::Down),
    ("wipe", Bar, WHITE, WHITE, Rank::Screen),
    // How something moves, by Corsair's own words for it.
    ("fireworks", Sparkle, GOLD, WHITE, Rank::Result),
    ("wave", Up, WHITE, WHITE, Rank::Cue),
    ("flying", Up, rgb(120, 190, 255), WHITE, Rank::Cue),
    ("alarm", Pulse, RED, DARK_RED, Rank::Alert),
    ("alert", Edges, RED, RED, Rank::Alert),
    ("police", Turns, RED, BLUE, Rank::Alert),
    ("splatter", Ring, rgb(210, 0, 0), rgb(130, 0, 0), Rank::Hurt),
    ("splash", Ring, WHITE, WHITE, Rank::Cue),
    ("sonar", Ring, CYAN, CYAN, Rank::Cue),
    ("pillars", Up, WHITE, WHITE, Rank::Cue),
    ("spin", Ring, WHITE, WHITE, Rank::Cue),
    ("sparks", Sparkle, YELLOW, WHITE, Rank::Cue),
    ("whirlwind", Ring, WHITE, WHITE, Rank::Cue),
    ("rockets", Up, ORANGE, YELLOW, Rank::Cue),
    ("highlight", Border, WHITE, WHITE, Rank::Cue),
    // Won, lost, done.
    ("won", Sparkle, GOLD, WHITE, Rank::Result),
    ("win", Sparkle, GOLD, WHITE, Rank::Result),
    ("victory", Sparkle, GOLD, WHITE, Rank::Result),
    ("lost", FadeTo, rgb(60, 0, 20), BLACK, Rank::Result),
    ("loss", FadeTo, rgb(60, 0, 20), BLACK, Rank::Result),
    ("over", FadeTo, rgb(60, 0, 20), BLACK, Rank::Result),
    ("liberated", Up, GREEN, GOLD, Rank::Result),
    ("liberty", Up, RED, BLUE, Rank::Result),
    ("restored", Up, GREEN, GOLD, Rank::Result),
    ("mission", Pulse, GOLD, GOLD, Rank::Result),
    ("level", Up, GOLD, WHITE, Rank::Result),
    ("legend", Sparkle, ORANGE, GOLD, Rank::Result),
    ("legendary", Sparkle, ORANGE, GOLD, Rank::Result),
    ("epic", Sparkle, PURPLE, WHITE, Rank::Result),
    ("rare", Sparkle, BLUE, WHITE, Rank::Result),
    ("crown", Sparkle, GOLD, WHITE, Rank::Result),
    // Down.
    ("revive", Up, GREEN, WHITE, Rank::Down),
    ("reviving", Up, GREEN, WHITE, Rank::Down),
    ("resurrect", Up, GREEN, WHITE, Rank::Down),
    ("death", FadeTo, rgb(150, 0, 0), DARK_RED, Rank::Down),
    ("downed", Heart, RED, DARK_RED, Rank::Down),
    ("down", Heart, RED, DARK_RED, Rank::Down),
    ("ffyl", Heart, RED, DARK_RED, Rank::Down),
    ("ghost", Drift, rgb(90, 110, 140), DIM, Rank::Down),
    ("spirit", Drift, rgb(90, 110, 140), DIM, Rank::Down),
    // Hurt.
    ("takedown", Ring, WHITE, RED, Rank::Cue),
    ("knockout", Ring, WHITE, RED, Rank::Cue),
    ("kill", Ring, WHITE, RED, Rank::Cue),
    ("cloud", Ring, ORANGE, RED, Rank::Hurt),
    ("explosion", Ring, ORANGE, YELLOW, Rank::Hurt),
    ("sides", Sides, RED, RED, Rank::Hurt),
    ("claws", Sides, RED, RED, Rank::Hurt),
    ("damage", Flash, RED, RED, Rank::Hurt),
    ("attack", Flash, RED, RED, Rank::Hurt),
    ("melee", Flash, RED, RED, Rank::Hurt),
    ("hit", Flash, RED, RED, Rank::Hurt),
    ("injured", Heart, RED, DARK_RED, Rank::Hurt),
    ("bleeding", Heart, RED, DARK_RED, Rank::Hurt),
    ("bleed", Heart, RED, DARK_RED, Rank::Hurt),
    ("suffocate", Heart, rgb(0, 60, 160), DIM, Rank::Hurt),
    ("shock", Noise, rgb(120, 190, 255), BLUE, Rank::Hurt),
    ("disrupt", Noise, rgb(120, 190, 255), BLUE, Rank::Hurt),
    ("emp", Noise, rgb(120, 190, 255), BLUE, Rank::Hurt),
    ("confuse", Noise, PURPLE, GREEN, Rank::Hurt),
    ("blind", Flash, WHITE, WHITE, Rank::Hurt),
    ("ensnare", Edges, ORANGE, ORANGE, Rank::Hurt),
    ("bees", Noise, YELLOW, rgb(40, 20, 0), Rank::Hurt),
    ("skunk", Drift, rgb(120, 160, 0), rgb(40, 60, 0), Rank::Hurt),
    // About to go wrong.
    ("spotted", Edges, RED, RED, Rank::Alert),
    ("detected", Edges, RED, RED, Rank::Alert),
    ("danger", Edges, RED, RED, Rank::Alert),
    ("zone", Edges, ORANGE, ORANGE, Rank::Alert),
    ("overheat", Glow, ORANGE, RED, Rank::Alert),
    ("overload", Glow, ORANGE, RED, Rank::Alert),
    ("rogue", Edges, RED, RED, Rank::Alert),
    ("encounter", Edges, RED, RED, Rank::Alert),
    ("traitor", Glow, RED, DARK_RED, Rank::Alert),
    ("boss", Glow, RED, DARK_RED, Rank::Alert),
    ("purge", Edges, RED, RED, Rank::Alert),
    ("reactor", Glow, ORANGE, RED, Rank::Alert),
    ("combat", Glow, ORANGE, RED, Rank::Alert),
    ("qte", Edges, YELLOW, YELLOW, Rank::Alert),
    ("heart", Heart, RED, DARK_RED, Rank::Alert),
    // What the player does, and signs.
    ("healing", Up, GREEN, WHITE, Rank::Cue),
    ("heal", Up, GREEN, WHITE, Rank::Cue),
    ("loot", Sparkle, GOLD, WHITE, Rank::Cue),
    ("salvage", Sparkle, GOLD, WHITE, Rank::Cue),
    ("pickup", Sparkle, GOLD, WHITE, Rank::Cue),
    ("coin", Sparkle, GOLD, WHITE, Rank::Cue),
    ("craft", Sparkle, GOLD, ORANGE, Rank::Cue),
    ("build", Sparkle, GOLD, ORANGE, Rank::Cue),
    ("construction", Sparkle, GOLD, ORANGE, Rank::Cue),
    ("phone", Border, CYAN, CYAN, Rank::Cue),
    ("radio", Border, CYAN, CYAN, Rank::Cue),
    ("notification", Pulse, CYAN, CYAN, Rank::Cue),
    ("horn", Sides, YELLOW, YELLOW, Rank::Cue),
    ("checkpoint", Bar, GREEN, GREEN, Rank::Cue),
    ("hint", Border, WHITE, WHITE, Rank::Cue),
    ("glow", Glow, WHITE, GREY, Rank::Cue),
    ("pulse", Pulse, WHITE, WHITE, Rank::Cue),
    ("flash", Flash, WHITE, WHITE, Rank::Cue),
    ("flashlight", Glow, rgb(255, 235, 190), GREY, Rank::Cue),
    ("lighter", Flames, ORANGE, YELLOW, Rank::Cue),
    ("lightning", Flash, rgb(200, 220, 255), WHITE, Rank::Weather),
    ("shoot", Flash, rgb(255, 210, 140), WHITE, Rank::Cue),
    ("scanned", Ring, ORANGE, ORANGE, Rank::Cue),
    ("scan", Ring, ORANGE, ORANGE, Rank::Cue),
    ("sense", Ring, CYAN, WHITE, Rank::Cue),
    ("sensory", Ring, CYAN, WHITE, Rank::Cue),
    ("blink", Right, CYAN, WHITE, Rank::Cue),
    ("dash", Right, CYAN, WHITE, Rank::Cue),
    ("lines", Right, CYAN, WHITE, Rank::Cue),
    ("zipline", Right, CYAN, WHITE, Rank::Cue),
    ("jump", Up, CYAN, WHITE, Rank::Cue),
    ("slam", Ring, ORANGE, YELLOW, Rank::Cue),
    ("shockwave", Ring, ORANGE, YELLOW, Rank::Cue),
    ("reveal", Ring, ORANGE, ORANGE, Rank::Cue),
    ("revealed", Edges, ORANGE, ORANGE, Rank::Alert),
    ("flare", Flash, RED, ORANGE, Rank::Cue),
    ("zoom", Ring, WHITE, WHITE, Rank::Cue),
    ("teleport", Ring, PURPLE, CYAN, Rank::Cue),
    ("power", Bar, CYAN, WHITE, Rank::Cue),
    ("invisible", Glow, rgb(60, 90, 160), DIM, Rank::Cue),
    ("invisibility", Glow, rgb(60, 90, 160), DIM, Rank::Cue),
    ("stealth", Glow, rgb(20, 50, 120), DIM, Rank::Cue),
    ("rage", Flames, RED, ORANGE, Rank::Cue),
    ("drunk", Drift, rgb(180, 90, 0), rgb(90, 0, 120), Rank::Cue),
    ("drug", Drift, PURPLE, GREEN, Rank::Cue),
    ("bliss", Drift, rgb(0, 200, 160), rgb(200, 80, 220), Rank::Cue),
    ("psychedelic", Drift, rgb(255, 0, 160), rgb(0, 200, 255), Rank::Cue),
    ("audio", Up, GOLD, ORANGE, Rank::Cue),
    ("bonfire", Flames, ORANGE, YELLOW, Rank::Cue),
    ("furnace", Flames, ORANGE, YELLOW, Rank::Cue),
    ("firewall", Flames, ORANGE, YELLOW, Rank::Cue),
    ("flames", Flames, ORANGE, YELLOW, Rank::Cue),
    ("fire", Flames, ORANGE, YELLOW, Rank::Hurt),
    ("static", Still, WHITE, WHITE, Rank::Cue),
    ("noise", Noise, rgb(150, 155, 165), BLACK, Rank::Cue),
    // The weather.
    ("rain", Fall, rgb(60, 120, 255), BLUE, Rank::Weather),
    ("drizzle", Fall, rgb(60, 120, 255), BLUE, Rank::Weather),
    ("storm", Fall, rgb(120, 150, 255), BLUE, Rank::Weather),
    ("snow", Fall, WHITE, CYAN, Rank::Weather),
    ("sandstorm", Drift, rgb(200, 120, 40), rgb(100, 55, 15), Rank::Weather),
    ("fog", Drift, rgb(80, 90, 100), rgb(35, 42, 52), Rank::Weather),
    ("smoke", Drift, rgb(75, 75, 80), rgb(20, 20, 22), Rank::Weather),
    ("dust", Drift, rgb(130, 95, 60), rgb(50, 35, 20), Rank::Weather),
    ("gas", Drift, rgb(110, 170, 0), rgb(30, 70, 0), Rank::Weather),
    // Places.
    ("underground", Drift, rgb(120, 65, 20), rgb(50, 30, 18), Rank::Place),
    ("underwater", Drift, rgb(0, 60, 200), rgb(0, 20, 80), Rank::Place),
    ("seabed", Drift, rgb(0, 60, 200), rgb(0, 20, 80), Rank::Place),
    ("shallows", Drift, rgb(0, 160, 200), rgb(0, 60, 130), Rank::Place),
    ("water", Drift, rgb(0, 130, 220), rgb(0, 40, 150), Rank::Place),
    ("fish", Drift, rgb(0, 130, 220), rgb(0, 40, 150), Rank::Place),
    ("flight", Drift, rgb(90, 170, 255), rgb(200, 225, 255), Rank::Place),
    ("fly", Drift, rgb(90, 170, 255), rgb(200, 225, 255), Rank::Place),
    ("space", Drift, rgb(30, 0, 90), rgb(0, 10, 40), Rank::Place),
    ("void", Drift, rgb(30, 0, 90), rgb(0, 60, 120), Rank::Place),
    ("abyss", Drift, rgb(30, 0, 90), rgb(0, 10, 40), Rank::Place),
    ("village", Drift, rgb(200, 110, 40), rgb(60, 90, 20), Rank::Place),
    ("town", Drift, rgb(200, 110, 40), rgb(110, 70, 90), Rank::Place),
    ("hubtown", Drift, rgb(200, 110, 40), rgb(110, 70, 90), Rank::Place),
    ("city", Drift, rgb(220, 130, 60), rgb(90, 60, 150), Rank::Place),
    ("base", Drift, rgb(180, 110, 50), rgb(60, 60, 70), Rank::Place),
    ("safe", Drift, rgb(0, 130, 70), rgb(0, 70, 90), Rank::Place),
    ("indoors", Drift, rgb(190, 120, 60), rgb(70, 45, 25), Rank::Place),
    ("interior", Drift, rgb(190, 120, 60), rgb(70, 45, 25), Rank::Place),
    // As one game writes it.
    ("intertior", Drift, rgb(190, 120, 60), rgb(70, 45, 25), Rank::Place),
    ("industry", Drift, rgb(150, 80, 30), rgb(40, 45, 55), Rank::Place),
    ("tower", Drift, rgb(70, 80, 110), rgb(25, 28, 40), Rank::Place),
    ("fortress", Drift, rgb(70, 80, 110), rgb(25, 28, 40), Rank::Place),
    ("outside", Drift, rgb(40, 160, 60), rgb(130, 150, 30), Rank::Place),
    ("exterior", Drift, rgb(40, 160, 60), rgb(130, 150, 30), Rank::Place),
    ("grasslands", Drift, rgb(40, 160, 40), rgb(130, 150, 30), Rank::Place),
    ("garden", Drift, rgb(20, 130, 40), rgb(140, 30, 80), Rank::Place),
    ("trees", Drift, rgb(10, 100, 40), rgb(0, 50, 40), Rank::Place),
    ("beanstalk", Drift, rgb(30, 170, 40), rgb(0, 80, 30), Rank::Place),
    ("mushroom", Drift, rgb(130, 30, 170), rgb(0, 110, 110), Rank::Place),
    ("mold", Drift, rgb(110, 40, 130), rgb(60, 80, 20), Rank::Place),
    ("coral", Drift, rgb(255, 80, 60), rgb(0, 110, 140), Rank::Place),
    ("oasis", Drift, rgb(0, 150, 120), rgb(190, 130, 40), Rank::Place),
    ("desert", Drift, rgb(220, 130, 40), rgb(130, 70, 20), Rank::Place),
    ("sand", Drift, rgb(220, 140, 60), rgb(130, 80, 30), Rank::Place),
    ("mud", Drift, rgb(90, 50, 20), rgb(40, 25, 10), Rank::Place),
    ("alpine", Drift, rgb(120, 170, 200), rgb(20, 90, 60), Rank::Place),
    ("tech", Drift, rgb(0, 140, 200), rgb(30, 40, 90), Rank::Place),
    ("sickly", Drift, rgb(100, 120, 10), rgb(40, 50, 20), Rank::Place),
    ("blossom", Drift, rgb(255, 90, 150), rgb(110, 160, 60), Rank::Place),
    ("dream", Drift, rgb(140, 60, 220), rgb(0, 120, 180), Rank::Place),
    ("faction", Drift, rgb(120, 120, 130), rgb(40, 40, 45), Rank::Place),
    ("arcade", Drift, rgb(255, 0, 160), rgb(0, 190, 255), Rank::Place),
    ("earth", Drift, rgb(0, 90, 220), rgb(20, 130, 50), Rank::Place),
    ("overworld", Drift, rgb(40, 160, 60), rgb(130, 150, 30), Rank::Place),
    ("world", Drift, rgb(120, 120, 130), rgb(40, 40, 45), Rank::Place),
    ("north", Drift, rgb(20, 110, 80), rgb(90, 120, 40), Rank::Place),
    // Corsair's materials.
    ("brimstone", Flames, rgb(200, 40, 0), rgb(255, 120, 0), Rank::Place),
    ("lava", Flames, EMBER, ORANGE, Rank::Place),
    ("cobalt", Drift, rgb(0, 50, 190), rgb(0, 20, 80), Rank::Place),
    ("corrosive", Drift, rgb(130, 220, 0), rgb(40, 90, 0), Rank::Place),
    ("crimson", Drift, rgb(190, 0, 20), rgb(70, 0, 10), Rank::Place),
    ("ice", Drift, rgb(130, 220, 255), rgb(0, 90, 170), Rank::Place),
    ("neon", Drift, rgb(255, 0, 160), rgb(0, 190, 255), Rank::Place),
    ("nuclear", Drift, rgb(170, 230, 0), rgb(50, 80, 0), Rank::Place),
    ("radioactive", Drift, rgb(110, 240, 0), rgb(30, 90, 0), Rank::Place),
    ("poison", Drift, rgb(120, 0, 180), rgb(30, 110, 0), Rank::Place),
    ("shadow", Drift, rgb(35, 25, 60), rgb(8, 8, 14), Rank::Place),
    ("shadows", Drift, rgb(35, 25, 60), rgb(8, 8, 14), Rank::Place),
    ("titanium", Drift, rgb(130, 140, 155), rgb(45, 50, 60), Rank::Place),
    // The time of day and year.
    ("dawn", Drift, rgb(255, 120, 60), rgb(170, 50, 130), Rank::Time),
    ("sunrise", Drift, rgb(255, 120, 60), rgb(170, 50, 130), Rank::Time),
    ("morning", Drift, rgb(255, 190, 110), rgb(255, 130, 70), Rank::Time),
    ("dusk", Drift, rgb(230, 70, 30), rgb(90, 20, 110), Rank::Time),
    ("sunset", Drift, rgb(255, 80, 10), rgb(130, 20, 90), Rank::Time),
    ("midnight", Drift, rgb(10, 15, 80), rgb(4, 4, 25), Rank::Time),
    ("night", Drift, rgb(15, 30, 120), rgb(5, 8, 40), Rank::Time),
    ("day", Drift, rgb(255, 215, 130), rgb(255, 160, 40), Rank::Time),
    ("summer", Drift, rgb(255, 190, 40), rgb(50, 170, 40), Rank::Time),
    ("autumn", Drift, rgb(230, 90, 0), rgb(130, 40, 0), Rank::Time),
    ("winter", Drift, rgb(170, 215, 255), rgb(60, 110, 190), Rank::Time),
    ("default", Drift, rgb(90, 90, 110), rgb(35, 35, 50), Rank::Time),
    // Corsair's word for any surroundings, with a colour behind it.
    ("env", Drift, rgb(90, 90, 100), rgb(30, 30, 36), Rank::Place),
];

/// A name's words in lower case, without the letters in front that say whose name it is:
/// `FC6_TimeDusk` gives `time` and `dusk`.
fn words(name: &str) -> Vec<String> {
    let name = name.trim();
    let own = name.split_once('_').filter(|(before, after)| {
        !after.is_empty() && before.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    });
    let chars: Vec<char> = own.map_or(name, |(_, after)| after).chars().collect();
    let mut out: Vec<String> = Vec::new();
    let mut fresh = true;
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            fresh = true;
            continue;
        }
        let before = if i > 0 { chars[i - 1] } else { ' ' };
        let lower_next = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
        // A capital after a small letter, the last capital of several ("TVNoise"), and
        // where numbers begin and end.
        let begins = (c.is_uppercase() && (!before.is_uppercase() || lower_next))
            || (before.is_alphanumeric() && c.is_ascii_digit() != before.is_ascii_digit());
        if fresh || begins {
            out.push(String::new());
        }
        fresh = false;
        if let Some(word) = out.last_mut() {
            word.extend(c.to_lowercase());
        }
    }
    out
}

impl Look {
    /// The look of a name a game sends. `None` for a state Candela can't make sense of:
    /// better the lighting beneath than a guess that stays. An event always shows
    /// something, if only a soft pulse, since it is over in a moment.
    pub fn of(name: &str, event: bool) -> Option<Look> {
        let words = words(name);
        let has = |w: &str| words.iter().any(|x| x == w);
        let mut named = words.iter().filter_map(|w| Some(COLORS.iter().find(|(c, _)| c == w)?.1));
        let (color, second) = (named.next(), named.next());
        let mut known = WORDS.iter().filter(|(w, ..)| has(w));
        let Some(&(word, motion, main, other, rank)) = known.next() else {
            if color.is_none() && !event {
                return None;
            }
            let main = color.unwrap_or(GREY);
            return Some(Look { motion: Pulse, main, other: main, rank: Rank::Cue, cover: 0.8 });
        };
        let mut look = Look { motion, main, other, rank, cover: 1.0 };
        match word {
            "wave" | "flying" => {
                let ways = [("down", Down), ("left", Left), ("right", Right)];
                look.motion = ways.into_iter().find(|(w, _)| has(w)).map_or(Up, |(_, m)| m);
            }
            "pulse" if has("bar") => look.motion = Bar,
            "pulse" if has("star") => look.motion = Ring,
            "static" if has("edge") => look.motion = Border,
            "static" => {
                // How much it darkens or colours, in hundredths.
                let part = words.iter().find_map(|w| w.parse::<f32>().ok()).filter(|p| (1.0..100.0).contains(p));
                look.cover = part.map_or(1.0, |p| p / 100.0);
                if part.is_none() && matches!(color, None | Some(BLACK | WHITE)) {
                    look.rank = Rank::Screen;
                }
            }
            "world" => {
                if let Some(n) = words.iter().find_map(|w| w.parse::<f32>().ok()) {
                    look.main = hue(n * 47.0);
                    look.other = scaled(look.main, 0.35);
                }
            }
            // How something hurts gives its colour: death by water is blue.
            _ if matches!(rank, Rank::Hurt | Rank::Down) && color.is_none() => {
                if let Some(&(_, _, tint, tint_other, _)) = known.next() {
                    (look.main, look.other) = (tint, tint_other);
                }
            }
            _ => {}
        }
        if let Some(c) = color {
            look.main = c;
            look.other = second.unwrap_or(match look.motion {
                Drift | Noise | Glow | Heart | Turns | Fall => scaled(c, 0.35),
                Flames => blend(c, WHITE, 0.45),
                _ => c,
            });
        }
        if has("env") {
            look.rank = Rank::Place;
        }
        // Night flights, and crouching in the day.
        if has("dark") || has("crouch") || (has("night") && word != "night") {
            (look.main, look.other) = (scaled(look.main, 0.4), scaled(look.other, 0.4));
        }
        if word == "menu" && has("light") {
            (look.main, look.other) = (blend(look.main, WHITE, 0.35), blend(look.other, WHITE, 0.35));
        }
        // Where the player is and what the weather is like lets the time shine through.
        if look.motion == Drift && matches!(look.rank, Rank::Place | Rank::Weather) {
            look.cover = 0.85;
        }
        Some(look)
    }

    /// Whether the name has a word or a colour Candela can show.
    pub fn knows(name: &str) -> bool {
        Self::of(name, false).is_some()
    }

    /// How bright the world is at this time of day, 0 to 1: a place is darker at night.
    /// `None` for a look that isn't a time.
    pub fn daylight(&self) -> Option<f32> {
        let Rgb { r, g, b } = self.main;
        (self.rank == Rank::Time).then(|| (f32::from(r.max(g).max(b)) / 255.0).max(0.6))
    }

    /// Whether it shows light at all.
    pub fn is_dark(&self) -> bool {
        self.main == BLACK && self.other == BLACK
    }

    /// Whether it covers all of a device all the time: what lies at the very bottom then
    /// shows in full.
    pub fn fills(&self) -> bool {
        matches!(self.motion, Still | Drift | Noise | FadeTo)
    }

    /// How long an event of it takes, in seconds.
    pub fn seconds(&self) -> f32 {
        match self.motion {
            Flash => 0.7,
            Ring | Up | Down | Left | Right => 0.9,
            Bar | Pulse => 1.1,
            Sides => 0.9,
            Edges | Sparkle | Heart => 1.8,
            Border | Glow | Flames | Noise | Turns => 2.0,
            Still | Drift | Fall | FadeTo => 3.0,
        }
    }

    /// The colour and how much it covers (0 to 1) `t` seconds after it began, at a cell.
    /// An event runs once, a state over and over.
    pub fn at(&self, cell: Cell, t: f32, event: bool) -> (Rgb, f32) {
        // How far along it is, 0 to 1. States rest between two rounds, so that none
        // blinks faster than once a second.
        let once = self.seconds();
        let u = (if event { t / once } else { (t % (once + 0.5)) / once }).min(1.0);
        let whole = if cell.alone { self.whole(t, u, event) } else { None };
        let (color, cover) = whole.unwrap_or_else(|| self.draw(cell, t, u, event));
        (color, (cover * self.cover).clamp(0.0, 1.0))
    }

    /// The same for a light with no others around it that could show a shape: what
    /// crosses a keyboard or runs around its border comes and goes there. `None` for
    /// what looks the same either way.
    fn whole(&self, t: f32, u: f32, event: bool) -> Option<(Rgb, f32)> {
        let swell = (PI * u).sin();
        Some(match self.motion {
            // Mostly the first colour: half of each is often a dull one.
            Drift => (blend(self.other, self.main, 0.85 + 0.15 * (TAU * t * 0.05).sin()), 1.0),
            Ring => (blend(self.other, self.main, u), (1.0 - u).powi(2)),
            Up | Down | Left | Right | Bar => (self.main, swell),
            Edges => (self.main, (TAU * u).sin().powi(2)),
            Border => (self.main, 0.6),
            Sides => (self.main, (1.0 - u).powi(2)),
            Sparkle => (self.main, if event { swell } else { 0.3 + 0.2 * (TAU * t * 0.4).sin() }),
            Fall => (self.main, 0.3),
            Noise => (blend(self.other, self.main, 0.5), 1.0),
            _ => return None,
        })
    }

    fn draw(&self, cell: Cell, t: f32, u: f32, event: bool) -> (Rgb, f32) {
        let Cell { x, y, edge, seed, .. } = cell;
        let fill = |k: f32| blend(self.other, self.main, k);
        let crossing = |at: f32| (1.0 - (at - (u * 1.6 - 0.3)).abs() / 0.35).max(0.0);
        match self.motion {
            Still => (self.main, 1.0),
            FadeTo => (self.main, (t / 0.8).min(1.0)),
            Drift => {
                let a = (TAU * (x * 1.1 + t * 0.06) + 1.8 * (TAU * (y * 0.7 - t * 0.045)).sin()).sin();
                let b = (TAU * (x * 0.45 - y * 0.6 - t * 0.035)).sin();
                (fill(0.5 + 0.3 * a + 0.2 * b), 1.0)
            }
            Fall => {
                // One drop to a column at a time, each column at its own moment.
                let column = noise(seed % 97);
                let at = (t * (0.7 + 0.5 * column) + column * 7.0).fract() * 1.5 - 0.25;
                (fill(column), (1.0 - (y - at).abs() / 0.28).max(0.0) * 0.85)
            }
            Flames => {
                let flicker = (TAU * (t * 1.3 + noise(seed))).sin() * 0.5 + (TAU * (t * 0.7 + noise(seed + 31))).sin() * 0.5;
                let heat = (y * 0.8 + 0.35 + flicker * 0.25).clamp(0.0, 1.0);
                (blend(self.main, self.other, heat * heat * 0.6), heat)
            }
            Noise => {
                let step = (t * 7.0) as u32;
                (fill(noise(seed.wrapping_add(step.wrapping_mul(131)))), 1.0)
            }
            Pulse => (self.main, (PI * u).sin().powi(2)),
            Flash => (self.main, (1.0 - u).powi(2)),
            Glow => (fill(0.65 + 0.35 * (TAU * t / 2.6).sin()), 0.8),
            Turns => {
                let left = (x < 0.5) == (t % 1.2 < 0.6);
                (if left { self.main } else { self.other }, 1.0)
            }
            Ring => {
                let d = ((x - 0.5).powi(2) + ((y - 0.5) * 0.6).powi(2)).sqrt();
                let cover = (1.0 - (d - u * 0.75).abs() / 0.2).max(0.0) * (1.0 - u * u);
                (blend(self.other, self.main, u), cover)
            }
            Bar => {
                let there = (x - 0.5).abs() < u;
                (self.main, if there { ((1.0 - u) * 2.0).min(1.0) } else { 0.0 })
            }
            Up => (blend(self.main, self.other, 1.0 - y), crossing(1.0 - y)),
            Down => (blend(self.main, self.other, y), crossing(y)),
            Left => (self.main, crossing(1.0 - x)),
            Right => (self.main, crossing(x)),
            Edges => (self.main, if edge { (TAU * u).sin().powi(2) } else { 0.0 }),
            Border => (self.main, if edge { 1.0 } else { 0.0 }),
            Sides => (self.main, ((x - 0.5).abs() * 4.0 - 0.8).clamp(0.0, 1.0) * (1.0 - u).powi(2)),
            Sparkle => {
                let own = noise(seed);
                let twinkle = (TAU * (t * 0.9 + own)).sin().max(0.0).powi(3);
                let left = if event { (1.0 - u) * 2.0 } else { 1.0 };
                (if noise(seed + 7) > 0.7 { self.other } else { self.main }, twinkle * left.min(1.0))
            }
            Heart => {
                let beat = |at: f32| (1.0 - ((t % 1.2) - at).abs() / 0.14).max(0.0);
                (fill(beat(0.15).max(0.7 * beat(0.45))), 0.85)
            }
        }
    }
}

/// Where a light is on its device.
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    /// From the left, 0 to 1.
    pub x: f32,
    /// From the top, 0 to 1.
    pub y: f32,
    /// On the border of a device with more than one row; every light of the others.
    pub edge: bool,
    /// Too few lights around it to show a shape: a mouse, a headset, a fan.
    pub alone: bool,
    /// The light's own number, for what looks like chance.
    pub seed: u32,
}

/// A number from 0 to 1 that looks like chance and is always the same for `n`.
fn noise(n: u32) -> f32 {
    let mut h = n.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    h ^= h >> 15;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    (h & 0xffff) as f32 / 65535.0
}

/// `a` to `b`, `k` of the way.
pub fn blend(a: Rgb, b: Rgb, k: f32) -> Rgb {
    let k = k.clamp(0.0, 1.0);
    let m = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * k).round() as u8;
    rgb(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b))
}

pub fn scaled(c: Rgb, k: f32) -> Rgb {
    blend(BLACK, c, k)
}

fn hue(degrees: f32) -> Rgb {
    candela_core::Color::from_hsv(degrees % 360.0, 0.85, 0.85).to_rgb8()
}
