//! What Candela shows for the names a game sends through Corsair's game state SDK. Such
//! a game says "it is night", "you were spotted" or "a red pulse" and leaves the
//! lighting to iCUE, which has a file of effects for each game. Candela has none of
//! those: it reads the name and draws a look of its own, near in colour, shape and time
//! to what iCUE sends to a keyboard and to fans for such a name.
//!
//! Most names follow a pattern. Those of Corsair's common set say what to draw
//! (`SDKL_PulseRed`, `SDKL_WaveUpBlue`), a game's own say what happens in it
//! (`FC6_Spotted`, `FC6_MenuMap`). [`Look::of`] takes a name apart into words and finds
//! the first one it knows in [`WORDS`]; colours in a name count. A game nobody has tried
//! lights up that way too. Names whose words don't say enough stand in [`OWN`].

use super::own::OWN;
use candela_core::Rgb;
use candela_core::animation::{Animation, Colors, MAX_DURATION_MS, MIN_DURATION_MS, Pen, Shape, Track};
pub use candela_core::animation::paint::{blend, scaled};
pub use candela_core::animation::{Cell, Motion, Place};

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
    /// What they are for is the motion's: from top to bottom, from dark to bright, or a
    /// main colour and others.
    pub colors: [Rgb; 4],
    pub rank: Rank,
    /// How much of what lies beneath it covers where it is strongest, 0 to 1.
    pub cover: f32,
    /// How fast it runs, 1 as its motion is described.
    pub pace: f32,
}

pub(crate) const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb { r, g, b }
}

/// Colours by the words games use for them.
const COLORS: &[(&str, Rgb)] = &[
    ("red", RED),
    ("blue", BLUE),
    ("cyan", CYAN),
    ("green", GREEN),
    ("grey", GREY),
    ("gray", GREY),
    ("lime", rgb(140, 255, 0)),
    ("orange", ORANGE),
    // As one game writes it.
    ("organge", ORANGE),
    ("pink", rgb(255, 36, 100)),
    ("purple", PURPLE),
    ("white", WHITE),
    ("yellow", YELLOW),
    ("black", BLACK),
    ("gold", rgb(200, 130, 35)),
    ("tan", rgb(210, 140, 80)),
    ("teal", rgb(0, 255, 110)),
    ("aqua", rgb(0, 220, 190)),
    ("brown", rgb(120, 55, 15)),
];

const RED: Rgb = rgb(255, 0, 0);
const DARK_RED: Rgb = rgb(80, 0, 0);
const ORANGE: Rgb = rgb(255, 65, 0);
const YELLOW: Rgb = rgb(255, 180, 0);
const GOLD: Rgb = rgb(255, 150, 10);
const GREEN: Rgb = rgb(0, 255, 0);
const BLUE: Rgb = rgb(0, 110, 255);
const CYAN: Rgb = rgb(0, 255, 255);
const PURPLE: Rgb = rgb(100, 20, 255);
const WHITE: Rgb = rgb(255, 255, 255);
const GREY: Rgb = rgb(110, 110, 112);
const BLACK: Rgb = rgb(0, 0, 0);
/// A dark room that isn't black: loading screens and cutscenes.
const DIM: Rgb = rgb(26, 26, 28);

/// Explosions and fires, from the hottest down, and from dark to bright.
const HOT: &[Rgb] = &[WHITE, rgb(255, 205, 30), rgb(235, 80, 0), rgb(130, 12, 0)];
const BURNT: &[Rgb] = &[rgb(255, 215, 150), rgb(245, 140, 35), rgb(230, 85, 0), rgb(85, 28, 10)];
const FIRE: &[Rgb] = &[rgb(10, 4, 0), rgb(120, 48, 0), rgb(215, 95, 5), rgb(255, 155, 35)];
const DEEP: &[Rgb] = &[rgb(8, 20, 55), rgb(20, 65, 140), rgb(35, 95, 180), rgb(75, 145, 215)];
const WOODS: &[Rgb] = &[rgb(8, 30, 5), rgb(35, 75, 15), rgb(70, 120, 20), rgb(105, 155, 25)];
const SCREEN: &[Rgb] = &[rgb(0, 30, 60), rgb(0, 60, 105), rgb(25, 60, 130), rgb(60, 45, 150)];

/// Green poison and what a skunk leaves behind.
const VENOM: &[Rgb] = &[rgb(0, 40, 0), rgb(10, 85, 5), rgb(40, 145, 25), rgb(95, 230, 10)];

pub(super) type Word = (&'static str, Motion, &'static [Rgb], Rank);

/// The words Candela knows, those that say more first: a name shows as the first word
/// in this list that it has. Fewer than four colours: the last one goes on.
pub(super) const WORDS: &[Word] = &[
    // Screens that hide the game.
    ("cutscene", Still, &[DIM], Rank::Screen),
    ("loading", Right, &[rgb(60, 90, 160)], Rank::Screen),
    ("benchmark", Grain, SCREEN, Rank::Screen),
    ("credits", Grain, &[DIM, rgb(60, 40, 15), rgb(110, 75, 25), rgb(150, 110, 50)], Rank::Screen),
    ("map", Land, &[rgb(60, 110, 150), rgb(65, 115, 155), rgb(70, 110, 95), rgb(60, 85, 35)], Rank::Screen),
    ("menu", Grain, SCREEN, Rank::Screen),
    ("inventory", Grain, SCREEN, Rank::Screen),
    ("lobby", Grain, SCREEN, Rank::Screen),
    ("logo", Glow, &[WHITE, GREY], Rank::Screen),
    ("fade", FadeTo, &[BLACK], Rank::Screen),
    ("blackout", FadeTo, &[BLACK], Rank::Screen),
    ("redout", FadeTo, &[rgb(190, 0, 0)], Rank::Down),
    ("wipe", Right, &[WHITE], Rank::Screen),
    // How something moves, by Corsair's own words for it.
    ("fireworks", Sparkle, &[WHITE, GOLD, RED, BLUE], Rank::Result),
    ("wave", Up, &[WHITE], Rank::Cue),
    ("flying", Flash, &[rgb(195, 195, 195)], Rank::Cue),
    ("wings", Flash, &[rgb(195, 195, 195)], Rank::Cue),
    ("alarm", Alarm, &[RED], Rank::Alert),
    ("alert", Edges, &[RED], Rank::Alert),
    ("police", Turns, &[RED, rgb(0, 0, 255)], Rank::Alert),
    ("splatter", Splatter, &[rgb(230, 0, 0), rgb(120, 0, 0)], Rank::Hurt),
    ("splash", Splatter, &[WHITE, GREY], Rank::Cue),
    ("sonar", Ring, &[CYAN], Rank::Cue),
    ("pillars", Pillars, &[WHITE], Rank::Cue),
    ("spin", Spin, &[WHITE], Rank::Cue),
    ("sparks", Sparkle, &[YELLOW, WHITE], Rank::Cue),
    ("whirlwind", Sparkle, &[WHITE, GREY], Rank::Cue),
    ("rockets", Shore, &[rgb(4, 2, 1), rgb(20, 8, 2), rgb(45, 18, 5), rgb(90, 35, 8)], Rank::Cue),
    ("highlight", Border, &[WHITE], Rank::Cue),
    // Won, lost, done.
    ("won", Finish, &[rgb(0, 210, 210)], Rank::Result),
    ("win", Finish, &[rgb(0, 230, 0)], Rank::Result),
    ("victory", Finish, &[GOLD], Rank::Result),
    ("lost", Finish, &[rgb(210, 0, 0)], Rank::Result),
    ("loss", Finish, &[rgb(210, 0, 0)], Rank::Result),
    ("over", FadeTo, &[rgb(90, 0, 0)], Rank::Result),
    ("liberated", Rise, &[rgb(15, 50, 235)], Rank::Result),
    ("liberty", Rise, &[RED, WHITE, BLUE], Rank::Result),
    ("restored", Rise, &[GREEN], Rank::Result),
    ("mission", Fill, &[rgb(0, 90, 255), WHITE], Rank::Result),
    ("level", Rise, &[GOLD], Rank::Result),
    ("legend", Rise, &[rgb(240, 185, 0)], Rank::Result),
    ("legendary", Rise, &[rgb(240, 185, 0)], Rank::Result),
    ("epic", Rise, &[rgb(150, 0, 245)], Rank::Result),
    ("rare", Rise, &[rgb(0, 150, 240)], Rank::Result),
    ("crown", Sparkle, &[GOLD, WHITE], Rank::Result),
    // Down.
    ("revive", Up, &[GREEN], Rank::Down),
    ("reviving", Up, &[GREEN], Rank::Down),
    ("resurrect", Up, &[GREEN], Rank::Down),
    ("death", Dead, &[WHITE, rgb(155, 24, 24)], Rank::Down),
    ("downed", Faint, &[rgb(76, 58, 56), rgb(72, 21, 7)], Rank::Down),
    ("down", Faint, &[rgb(76, 58, 56), rgb(72, 21, 7)], Rank::Down),
    ("ffyl", Throb, &[RED], Rank::Down),
    ("ghost", Grain, &[DIM, rgb(50, 60, 75), rgb(90, 110, 140), rgb(170, 190, 215)], Rank::Down),
    ("spirit", Grain, &[DIM, rgb(50, 60, 75), rgb(90, 110, 140), rgb(170, 190, 215)], Rank::Down),
    // Hurt.
    ("takedown", Faint, &[rgb(95, 74, 74), rgb(85, 0, 0)], Rank::Cue),
    ("knockout", Ring, &[WHITE, RED], Rank::Cue),
    ("kill", Ring, &[WHITE, RED], Rank::Cue),
    ("explosion", Burst, HOT, Rank::Hurt),
    ("sides", Sides, &[RED], Rank::Hurt),
    ("center", Middle, &[RED], Rank::Hurt),
    ("claws", Claws, &[RED], Rank::Hurt),
    ("slash", Cross, &[RED], Rank::Hurt),
    ("melee", Slash, &[rgb(216, 0, 0), rgb(86, 0, 0)], Rank::Hurt),
    ("damage", Flash, &[RED], Rank::Hurt),
    ("attack", Claws, &[RED], Rank::Hurt),
    ("hit", Flash, &[RED], Rank::Hurt),
    ("injured", Throb, &[rgb(215, 0, 0)], Rank::Hurt),
    ("bleeding", Grain, &[rgb(3, 0, 0), rgb(24, 0, 0), rgb(48, 0, 0), rgb(95, 0, 0)], Rank::Hurt),
    ("bleed", Grain, &[rgb(3, 0, 0), rgb(24, 0, 0), rgb(48, 0, 0), rgb(95, 0, 0)], Rank::Hurt),
    ("suffocate", Throb, &[rgb(190, 148, 0)], Rank::Hurt),
    ("shock", Sparkle, &[WHITE, GREY], Rank::Hurt),
    ("disrupt", Sparkle, &[rgb(60, 95, 128), rgb(190, 225, 255), BLACK], Rank::Hurt),
    ("emp", Noise, &[BLACK, BLACK, rgb(60, 95, 128), rgb(190, 225, 255)], Rank::Hurt),
    ("confuse", Faint, &[rgb(110, 110, 110), rgb(62, 62, 62)], Rank::Hurt),
    ("blind", Rise, &[WHITE], Rank::Hurt),
    ("ensnare", Grain, &[rgb(60, 45, 10), rgb(130, 95, 30), rgb(175, 130, 40), rgb(200, 150, 50)], Rank::Hurt),
    ("bees", Grain, &[BLACK, BLACK, rgb(90, 76, 10), rgb(255, 220, 0)], Rank::Hurt),
    ("skunk", Grain, VENOM, Rank::Hurt),
    // Something is about to go wrong.
    ("spotted", Arc, &[WHITE], Rank::Alert),
    ("detected", Bar, &[rgb(150, 0, 0)], Rank::Alert),
    ("danger", Edges, &[RED], Rank::Alert),
    // A safe zone is a place, not a warning.
    ("safe", Land, &[rgb(0, 70, 90), rgb(0, 95, 80), rgb(0, 130, 70), rgb(0, 80, 40)], Rank::Place),
    ("zone", Edges, &[ORANGE], Rank::Alert),
    ("overheat", Glow, &[ORANGE, RED], Rank::Alert),
    ("overload", Glow, &[ORANGE, RED], Rank::Alert),
    ("rogue", Edges, &[RED], Rank::Alert),
    ("encounter", Band, &[RED], Rank::Alert),
    ("traitor", Glow, &[RED, DARK_RED], Rank::Alert),
    ("boss", Glow, &[RED, DARK_RED], Rank::Alert),
    ("purge", Edges, &[RED], Rank::Alert),
    ("reactor", Glow, &[ORANGE, RED], Rank::Alert),
    ("combat", Glow, &[ORANGE, RED], Rank::Alert),
    ("qte", Flash, &[RED], Rank::Alert),
    ("heart", Heart, &[RED, DARK_RED], Rank::Alert),
    // What the player does, and signs.
    ("healing", Aid, &[GREEN], Rank::Cue),
    ("heal", Aid, &[GREEN], Rank::Cue),
    ("loot", Course, &[rgb(48, 31, 9), rgb(115, 75, 21), rgb(190, 125, 35), BLACK], Rank::Cue),
    ("salvage", Bar, &[ORANGE], Rank::Cue),
    ("pickup", Sparkle, &[GOLD, WHITE], Rank::Cue),
    ("coin", Sparkle, &[GOLD, WHITE], Rank::Cue),
    ("craft", Sparkle, &[GOLD, ORANGE], Rank::Cue),
    ("build", Sparkle, &[GOLD, ORANGE], Rank::Cue),
    ("construction", Sparkle, &[GOLD, ORANGE], Rank::Cue),
    ("phone", Border, &[WHITE], Rank::Cue),
    ("radio", Border, &[CYAN], Rank::Cue),
    ("notification", Pulse, &[CYAN], Rank::Cue),
    ("horn", Band, &[rgb(255, 215, 0)], Rank::Cue),
    ("checkpoint", Bar, &[GREEN], Rank::Cue),
    ("hint", Hint, &[YELLOW], Rank::Cue),
    ("glow", Throb, &[WHITE], Rank::Cue),
    ("pulse", Pulse, &[ORANGE], Rank::Cue),
    ("flash", Flash, &[WHITE], Rank::Cue),
    ("flashlight", Beam, &[WHITE], Rank::Cue),
    ("lighter", Flames, FIRE, Rank::Cue),
    ("lightning", Lightning, &[WHITE], Rank::Weather),
    ("shoot", Recoil, &[RED], Rank::Cue),
    ("equip", Right, &[GREEN], Rank::Cue),
    ("scanned", Bar, &[RED], Rank::Cue),
    ("scan", Ring, &[ORANGE], Rank::Cue),
    ("sense", Ring, &[CYAN, WHITE], Rank::Cue),
    ("sensory", Ring, &[CYAN, WHITE], Rank::Cue),
    ("blink", Recoil, &[WHITE], Rank::Cue),
    ("dash", Right, &[CYAN], Rank::Cue),
    ("lines", Sparkle, &[rgb(140, 140, 140), rgb(95, 95, 95), rgb(110, 110, 110), rgb(45, 45, 45)], Rank::Cue),
    ("zipline", Right, &[CYAN], Rank::Cue),
    ("jump", Up, &[CYAN], Rank::Cue),
    ("slam", Ring, &[ORANGE, YELLOW], Rank::Cue),
    ("shockwave", Ring, &[ORANGE, YELLOW], Rank::Cue),
    ("reveal", Ring, &[ORANGE], Rank::Cue),
    ("revealed", Edges, &[ORANGE], Rank::Alert),
    ("flare", Burst, &[WHITE, rgb(255, 160, 150), RED, DARK_RED], Rank::Cue),
    ("zoom", Ring, &[WHITE], Rank::Cue),
    ("teleport", Ring, &[PURPLE, CYAN], Rank::Cue),
    ("power", FadeTo, &[WHITE], Rank::Cue),
    ("invisible", Glow, &[rgb(8, 14, 34), rgb(3, 5, 12)], Rank::Cue),
    ("invisibility", Glow, &[rgb(8, 14, 34), rgb(3, 5, 12)], Rank::Cue),
    ("stealth", Glow, &[rgb(8, 14, 34), rgb(3, 5, 12)], Rank::Cue),
    ("rage", Flames, &[rgb(15, 0, 0), rgb(90, 0, 0), rgb(180, 10, 0), rgb(255, 60, 0)], Rank::Cue),
    ("drunk", Grain, &[rgb(110, 60, 115), rgb(90, 115, 85), rgb(110, 160, 75), rgb(155, 180, 135)], Rank::Cue),
    ("drug", Grain, &[rgb(160, 60, 235), rgb(110, 80, 140), rgb(115, 165, 110), rgb(155, 200, 145)], Rank::Cue),
    ("bliss", Grain, &[rgb(80, 125, 90), rgb(115, 170, 120), rgb(145, 205, 140), rgb(220, 240, 220)], Rank::Cue),
    ("psychedelic", Grain, &[rgb(85, 40, 125), rgb(145, 30, 230), rgb(175, 60, 115), rgb(205, 35, 60)], Rank::Cue),
    ("audio", Ground, &[rgb(35, 20, 4), rgb(85, 55, 15), rgb(140, 90, 25), rgb(190, 125, 35)], Rank::Cue),
    ("bonfire", Flames, FIRE, Rank::Cue),
    ("workbench", Flames, FIRE, Rank::Cue),
    ("furnace", Flames, FIRE, Rank::Cue),
    ("firewall", Flames, FIRE, Rank::Cue),
    ("flames", Flames, FIRE, Rank::Cue),
    ("fire", Flames, FIRE, Rank::Hurt),
    ("static", Still, &[WHITE], Rank::Cue),
    ("noise", Noise, &[rgb(20, 20, 20), rgb(60, 60, 60), rgb(110, 110, 110), rgb(190, 190, 190)], Rank::Cue),
    // Weather.
    ("rain", Fall, &[rgb(5, 7, 9), rgb(48, 54, 60), rgb(85, 112, 125), rgb(140, 168, 225)], Rank::Weather),
    ("drizzle", Fall, &[rgb(4, 5, 7), rgb(14, 17, 21), rgb(40, 52, 68), rgb(120, 140, 175)], Rank::Weather),
    ("storm", Fall, &[rgb(5, 7, 15), rgb(30, 38, 65), rgb(70, 90, 140), rgb(170, 190, 235)], Rank::Weather),
    ("snow", Fall, &[rgb(10, 12, 14), rgb(75, 86, 98), rgb(150, 162, 170), rgb(235, 240, 248)], Rank::Weather),
    ("sandstorm", Grain, &[rgb(12, 9, 5), rgb(42, 34, 18), rgb(72, 58, 30), rgb(115, 98, 65)], Rank::Weather),
    ("fog", Grain, &[rgb(15, 14, 13), rgb(40, 38, 35), rgb(70, 63, 55), rgb(100, 92, 84)], Rank::Weather),
    ("smoke", Grain, &[rgb(12, 11, 10), rgb(33, 31, 29), rgb(58, 52, 46), rgb(88, 80, 72)], Rank::Weather),
    ("dust", Grain, &[rgb(40, 28, 16), rgb(75, 55, 32), rgb(115, 85, 52), rgb(160, 125, 85)], Rank::Weather),
    ("gas", Grain, &[rgb(15, 22, 0), rgb(40, 52, 10), rgb(62, 78, 15), rgb(110, 130, 30)], Rank::Weather),
    // Where the player is.
    ("underground", Land, &[rgb(30, 26, 26), rgb(28, 24, 23), rgb(38, 24, 22), rgb(24, 22, 22)], Rank::Place),
    ("underwater", Grain, &[rgb(9, 9, 12), rgb(14, 16, 24), rgb(32, 31, 38), rgb(52, 56, 68)], Rank::Place),
    ("seabed", Land, &[rgb(100, 215, 250), rgb(105, 205, 235), rgb(205, 130, 80), rgb(215, 150, 85)], Rank::Place),
    ("shallows", Land, &[rgb(205, 160, 110), rgb(215, 165, 65), rgb(90, 140, 190), rgb(120, 145, 155)], Rank::Place),
    ("water", Grain, &[rgb(38, 44, 52), rgb(74, 74, 80), rgb(106, 102, 100), rgb(155, 150, 170)], Rank::Place),
    ("fish", Grain, &[rgb(60, 62, 78), rgb(30, 110, 150), rgb(35, 130, 180), rgb(95, 150, 200)], Rank::Place),
    ("flight", Clouds, &[rgb(200, 205, 210)], Rank::Place),
    ("fly", Clouds, &[rgb(200, 205, 210)], Rank::Place),
    ("space", Grain, &[BLACK, rgb(8, 4, 30), rgb(25, 10, 80), rgb(150, 150, 210)], Rank::Place),
    ("void", Grain, &[rgb(5, 15, 35), rgb(15, 40, 78), rgb(20, 60, 125), rgb(55, 120, 210)], Rank::Place),
    ("abyss", Grain, &[BLACK, rgb(5, 5, 25), rgb(10, 5, 50), rgb(30, 0, 90)], Rank::Place),
    ("village", Ground, &[rgb(15, 38, 8), rgb(75, 118, 22), rgb(215, 218, 212), rgb(205, 85, 25)], Rank::Place),
    ("town", Ground, &[rgb(30, 28, 26), rgb(105, 85, 70), rgb(235, 225, 210), rgb(210, 120, 45)], Rank::Place),
    ("hubtown", Ground, &[rgb(30, 28, 26), rgb(105, 85, 70), rgb(235, 225, 210), rgb(210, 120, 45)], Rank::Place),
    ("city", Ground, &[rgb(28, 28, 28), rgb(98, 88, 80), rgb(245, 245, 245), rgb(200, 125, 60)], Rank::Place),
    ("base", Ground, &[rgb(25, 25, 28), rgb(80, 75, 72), rgb(180, 110, 50), rgb(225, 215, 200)], Rank::Place),
    ("indoors", Land, &[rgb(38, 25, 15), rgb(52, 34, 19), rgb(70, 45, 22), rgb(112, 68, 35)], Rank::Place),
    ("interior", Land, &[rgb(38, 25, 15), rgb(52, 34, 19), rgb(70, 45, 22), rgb(112, 68, 35)], Rank::Place),
    // As one game writes it.
    ("intertior", Land, &[rgb(38, 25, 15), rgb(52, 34, 19), rgb(70, 45, 22), rgb(112, 68, 35)], Rank::Place),
    ("industry", Ground, &[rgb(30, 32, 36), rgb(70, 60, 50), rgb(150, 80, 30), rgb(225, 170, 90)], Rank::Place),
    ("tower", Land, &[rgb(70, 80, 110), rgb(50, 57, 80), rgb(36, 41, 58), rgb(25, 28, 40)], Rank::Place),
    ("fortress", Land, &[rgb(70, 80, 110), rgb(50, 57, 80), rgb(36, 41, 58), rgb(25, 28, 40)], Rank::Place),
    ("outside", Ground, WOODS, Rank::Place),
    ("exterior", Land, &[rgb(12, 12, 95), rgb(55, 55, 125), rgb(95, 45, 22), rgb(75, 32, 10)], Rank::Place),
    ("overworld", Ground, WOODS, Rank::Place),
    ("grasslands", Land, &[rgb(130, 190, 255), rgb(120, 175, 190), rgb(95, 145, 30), rgb(90, 140, 35)], Rank::Place),
    ("garden", Ground, &[rgb(10, 50, 15), rgb(30, 120, 30), rgb(95, 160, 40), rgb(210, 60, 120)], Rank::Place),
    ("trees", Land, &[rgb(0, 50, 40), rgb(5, 75, 35), rgb(15, 100, 40), rgb(50, 40, 12)], Rank::Place),
    ("beanstalk", Land, &[rgb(100, 170, 220), rgb(80, 150, 160), rgb(60, 145, 30), rgb(85, 160, 35)], Rank::Place),
    ("mushroom", Grain, &[rgb(5, 40, 5), rgb(25, 110, 15), rgb(40, 200, 15), rgb(130, 220, 0)], Rank::Place),
    ("mold", Grain, &[rgb(25, 25, 10), rgb(60, 80, 20), rgb(95, 60, 90), rgb(130, 55, 150)], Rank::Place),
    ("coral", Grain, &[rgb(0, 70, 110), rgb(0, 120, 150), rgb(255, 80, 60), rgb(255, 150, 120)], Rank::Place),
    ("oasis", Land, &[rgb(60, 125, 240), rgb(70, 120, 220), rgb(185, 130, 70), rgb(205, 155, 75)], Rank::Place),
    ("desert", Land, &[rgb(140, 205, 235), rgb(110, 140, 140), rgb(155, 122, 45), rgb(140, 110, 40)], Rank::Place),
    ("sand", Land, &[rgb(175, 133, 75), rgb(120, 92, 46), rgb(105, 85, 46), rgb(60, 43, 26)], Rank::Place),
    ("mud", Land, &[rgb(75, 60, 48), rgb(95, 60, 22), rgb(80, 48, 10), rgb(45, 26, 5)], Rank::Place),
    ("alpine", Grain, &[rgb(10, 30, 15), rgb(35, 70, 45), rgb(110, 125, 130), rgb(250, 250, 245)], Rank::Place),
    ("tech", Grain, &[rgb(15, 15, 18), rgb(40, 45, 50), rgb(40, 65, 130), rgb(130, 215, 255)], Rank::Place),
    ("sickly", Grain, &[rgb(25, 30, 5), rgb(55, 65, 12), rgb(95, 110, 15), rgb(150, 165, 40)], Rank::Place),
    ("blossom", Grain, &[rgb(40, 70, 15), rgb(60, 95, 25), rgb(200, 85, 75), rgb(255, 130, 130)], Rank::Place),
    ("dream", Grain, &[rgb(40, 20, 90), rgb(90, 40, 160), rgb(140, 60, 220), rgb(0, 150, 210)], Rank::Place),
    ("faction", Border, &[rgb(105, 105, 112)], Rank::Place),
    ("arcade", Grain, &[rgb(35, 5, 90), rgb(60, 12, 140), rgb(110, 50, 200), WHITE], Rank::Place),
    ("earth", Land, &[rgb(0, 60, 170), rgb(0, 95, 220), rgb(25, 130, 60), rgb(20, 90, 200)], Rank::Place),
    ("world", Grain, &[rgb(40, 40, 45), rgb(70, 70, 76), rgb(105, 105, 112), rgb(150, 150, 160)], Rank::Place),
    ("north", Land, &[rgb(60, 110, 140), rgb(30, 110, 85), rgb(60, 115, 60), rgb(90, 120, 40)], Rank::Place),
    // Corsair's materials.
    ("brimstone", Grain, &[rgb(70, 18, 0), rgb(135, 38, 0), rgb(225, 75, 0), rgb(255, 80, 10)], Rank::Place),
    ("lava", Grain, &[rgb(14, 8, 18), rgb(40, 5, 10), rgb(235, 15, 0), rgb(255, 120, 0)], Rank::Place),
    ("cobalt", Grain, &[rgb(0, 10, 55), rgb(0, 40, 170), rgb(0, 75, 235), rgb(0, 130, 255)], Rank::Place),
    ("corrosive", Grain, VENOM, Rank::Place),
    ("crimson", Grain, &[rgb(50, 0, 0), rgb(115, 0, 0), rgb(195, 0, 0), RED], Rank::Place),
    ("ice", Grain, &[rgb(120, 140, 195), rgb(130, 215, 235), rgb(215, 230, 245), WHITE], Rank::Place),
    ("neon", Grain, &[rgb(75, 5, 45), rgb(160, 25, 90), rgb(225, 0, 115), rgb(255, 20, 160)], Rank::Place),
    ("nuclear", Grain, &[rgb(55, 40, 0), rgb(110, 78, 0), rgb(190, 125, 0), rgb(250, 185, 0)], Rank::Place),
    ("radioactive", Grain, &[rgb(20, 20, 0), rgb(95, 90, 0), rgb(165, 155, 0), rgb(255, 220, 0)], Rank::Place),
    ("poison", Grain, &[rgb(45, 0, 95), rgb(70, 0, 150), rgb(100, 10, 215), rgb(130, 50, 255)], Rank::Place),
    ("shadow", Grain, &[rgb(12, 12, 12), rgb(48, 44, 42), rgb(85, 77, 72), rgb(150, 145, 145)], Rank::Place),
    ("shadows", Grain, &[rgb(12, 12, 12), rgb(48, 44, 42), rgb(85, 77, 72), rgb(150, 145, 145)], Rank::Place),
    ("titanium", Grain, &[rgb(48, 48, 48), rgb(100, 100, 100), rgb(165, 165, 165), WHITE], Rank::Place),
    // The time of day and year.
    ("dawn", Sky, &[rgb(60, 130, 250), rgb(105, 75, 235), rgb(200, 85, 165), rgb(210, 85, 70)], Rank::Time),
    ("sunrise", Sky, &[rgb(60, 130, 250), rgb(105, 75, 235), rgb(200, 85, 165), rgb(210, 85, 70)], Rank::Time),
    ("morning", Sky, &[rgb(90, 170, 255), rgb(165, 200, 245), rgb(255, 210, 150), rgb(255, 170, 90)], Rank::Time),
    ("dusk", Sky, &[rgb(38, 158, 235), rgb(68, 78, 200), rgb(108, 72, 175), rgb(185, 88, 172)], Rank::Time),
    ("sunset", Sky, &[rgb(70, 60, 160), rgb(170, 60, 130), rgb(240, 90, 50), rgb(255, 150, 40)], Rank::Time),
    ("midnight", Sky, &[rgb(4, 4, 14), rgb(8, 8, 28), rgb(10, 12, 40), rgb(12, 18, 50)], Rank::Time),
    ("night", Sky, &[rgb(10, 12, 32), rgb(18, 16, 52), rgb(18, 24, 75), rgb(20, 32, 88)], Rank::Time),
    ("day", Sky, &[rgb(0, 175, 255), rgb(40, 180, 255), rgb(95, 200, 255), rgb(135, 220, 255)], Rank::Time),
    ("summer", Land, &[rgb(60, 105, 140), rgb(95, 145, 90), rgb(120, 175, 35), rgb(110, 155, 20)], Rank::Time),
    ("autumn", Land, &[rgb(45, 65, 85), rgb(60, 90, 40), rgb(130, 135, 28), rgb(140, 105, 30)], Rank::Time),
    ("winter", Land, &[rgb(135, 180, 215), rgb(115, 155, 200), rgb(160, 185, 190), rgb(130, 145, 145)], Rank::Time),
    ("default", Grain, &[rgb(35, 35, 50), rgb(60, 60, 78), rgb(90, 90, 110), rgb(130, 130, 150)], Rank::Time),
    // Corsair's word for any surroundings, with a colour behind it.
    ("env", Land, &[rgb(88, 58, 40), rgb(100, 45, 15), rgb(75, 32, 8), rgb(45, 18, 5)], Rank::Place),
];

/// How fast some words run, where it isn't the pace of their motion.
const PACES: &[(&str, f32)] = &[
    ("glow", 0.5),
    ("whirlwind", 1.25),
    ("fireworks", 1.6),
    ("shock", 1.8),
    ("lines", 1.6),
    ("star", 0.8),
    ("range", 1.25),
    ("qte", 0.65),
    ("heart", 1.25),
    ("spin", 1.25),
    ("zoom", 0.8),
    ("wipe", 0.8),
    ("lava", 0.65),
    ("tech", 0.5),
    ("flying", 0.5),
    ("wings", 0.5),
    ("won", 1.2),
    ("win", 1.2),
    ("lost", 1.2),
    ("loss", 1.2),
];

/// A name's words in lower case, without the letters in front that say whose name it is:
/// `FC6_TimeDusk` gives `time` and `dusk`.
fn words(name: &str) -> Vec<String> {
    let name = name.trim();
    let own = name.split_once('_').filter(|(before, after)| {
        !after.is_empty() && before.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    });
    split(own.map_or(name, |(_, after)| after))
}

/// All words of a name, in lower case: `LowHealth_2` gives `low`, `health` and `2`.
pub(crate) fn split(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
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
        if let Ok(i) = OWN.binary_search_by_key(&name.trim(), |own| own.0) {
            let (_, motion, pace, colors, rank) = OWN[i];
            return Some(Look { motion, colors: four(colors), rank, cover: 1.0, pace });
        }
        Self::from_words(&words(name), event)
    }

    /// The look of the words a name is made of, all in lower case.
    pub(crate) fn from_words(words: &[String], event: bool) -> Option<Look> {
        let has = |w: &str| words.iter().any(|x| x == w);
        let mut named = words.iter().filter_map(|w| Some(COLORS.iter().find(|(c, _)| c == w)?.1));
        let (color, second) = (named.next(), named.next());
        let mut known = WORDS.iter().filter(|(w, ..)| has(w));
        let Some(&(word, motion, colors, rank)) = known.next() else {
            if color.is_none() && !event {
                return None;
            }
            return Some(Look { motion: Pulse, colors: [color.unwrap_or(GREY); 4], rank: Rank::Cue, cover: 0.8, pace: 1.0 });
        };
        let mut look = Look { motion, colors: four(colors), rank, cover: 1.0, pace: 1.0 };
        // The green of poison and the blue of water aren't those of a lamp.
        if let Some((_, pace)) = PACES.iter().find(|(w, _)| has(w)) {
            look.pace = *pace;
        }
        let color = match (word, color) {
            ("gas", Some(GREEN)) => None,
            ("poison", Some(GREEN)) => {
                look.colors = four(VENOM);
                None
            }
            ("water" | "underwater", Some(BLUE)) => {
                look.colors = four(DEEP);
                None
            }
            _ => color,
        };
        match word {
            "wave" => {
                let ways = [("down", Down), ("left", Left), ("right", Right)];
                look.motion = ways.into_iter().find(|(w, _)| has(w)).map_or(Up, |(_, m)| m);
                // The long way takes longer.
                look.pace = match look.motion {
                    Left | Right => 0.65,
                    Down => 0.8,
                    _ => 1.0,
                };
            }
            "pulse" if has("bar") => look.motion = Bar,
            "pulse" if has("star") => look.motion = Stars,
            // Only so much light as smoke lets through.
            "blackout" if has("smoke") => {
                (look.motion, look.colors) = (Grain, [rgb(10, 10, 10), rgb(20, 20, 15), rgb(45, 40, 35), rgb(70, 65, 60)]);
            }
            // A body that twitches.
            "death" if has("shock") => {
                (look.motion, look.colors) = (Noise, [rgb(5, 5, 5), rgb(10, 10, 10), rgb(50, 50, 50), rgb(150, 150, 150)]);
                look.pace = 0.8;
            }
            "env" if color.is_some() => (look.motion, look.pace) = (Grain, 0.5),
            "static" if has("edge") => look.motion = Border,
            "static" => {
                // How much it darkens or colours, in hundredths.
                let part = words.iter().find_map(|w| w.parse::<f32>().ok()).filter(|p| (1.0..100.0).contains(p));
                look.cover = part.map_or(1.0, |p| p / 100.0);
                if part.is_none() && matches!(color, None | Some(BLACK | WHITE)) {
                    look.rank = Rank::Screen;
                }
            }
            "city" if has("dead") => {
                (look.motion, look.colors) = (Land, [rgb(88, 58, 40), rgb(100, 45, 15), rgb(75, 32, 8), rgb(45, 18, 5)]);
            }
            "world" => {
                if let Some(n) = words.iter().find_map(|w| w.parse::<f32>().ok()) {
                    look.colors = shades(hue(n * 47.0));
                }
            }
            // The part of a menu it is about: a map, the missions.
            "menu" if has("mission") => {
                look.colors = [rgb(0, 2, 0), rgb(26, 30, 15), rgb(40, 70, 28), rgb(45, 110, 40)];
            }
            "menu" if has("light") => {
                look.colors = [rgb(150, 128, 100), rgb(248, 210, 160), rgb(250, 220, 180), rgb(253, 241, 225)];
            }
            "menu" if has("dark") => {
                look.colors = [rgb(12, 12, 10), rgb(18, 18, 14), rgb(34, 36, 28), rgb(66, 52, 46)];
            }
            "hit" if has("range") => look.motion = Bar,
            // Fire that hits flares up and is gone.
            "hit" if has("fire") => (look.motion, look.colors) = (Burst, four(BURNT)),
            // The sea by the shore; all of it elsewhere.
            "water" if has("env") => (look.motion, look.colors) = (Shore, four(DEEP)),
            // A mushroom cloud has nothing of a mushroom.
            "mushroom" if has("cloud") => (look.motion, look.colors, look.rank) = (Burst, four(HOT), Rank::Hurt),
            "menu" if has("arcade") => {
                look.colors = [rgb(35, 5, 90), rgb(60, 12, 140), rgb(110, 50, 200), WHITE];
            }
            // Light to see by at night, not the night.
            "night" if has("light") => (look.motion, look.colors) = (Beam, [rgb(150, 150, 150); 4]),
            "flight" | "fly" if has("day") => {
                look.motion = Flight;
                look.colors = [rgb(5, 90, 150), rgb(25, 115, 180), rgb(60, 145, 205), rgb(100, 175, 225)];
            }
            "flight" | "fly" if has("night") => {
                look.motion = Flight;
                look.colors = [rgb(30, 25, 90), rgb(30, 28, 110), rgb(35, 30, 130), rgb(40, 30, 145)];
            }
            "liberty" if color.is_some() => look.motion = Finish,
            // How something hurts gives its colour: death by water is blue.
            _ if matches!(rank, Rank::Hurt | Rank::Down) && color.is_none() => {
                if let Some(&(_, _, tint, _)) = known.next()
                    && !matches!(motion, Slash | Claws | Cross | Sides | Middle | Splatter)
                {
                    look.colors = match motion {
                        Burst | Grain | Noise => four(tint),
                        _ => [four(tint)[2], four(tint)[1], four(tint)[2], four(tint)[3]],
                    };
                }
            }
            _ => {}
        }
        if let Some(c) = color {
            look.colors = match look.motion {
                Noise if rank == Rank::Hurt => [BLACK, BLACK, c, blend(c, WHITE, 0.7)],
                Sparkle if word == "shock" => [WHITE, c, blend(c, WHITE, 0.6), BLACK],
                Shore => shades(scaled(c, 0.3)),
                // Green or grey days are dim ones in a wood or in fog.
                Sky => shades(scaled(c, 0.4)),
                Grain if word == "underwater" => shades(scaled(c, 0.5)),
                // Not the pure colour: earth and stone in its light.
                _ if word == "env" => {
                    let c = blend(c, GREY, if has("dark") { 0.4 } else { 0.05 });
                    [0.06, 0.16, 0.26, 0.7].map(|k| scaled(c, if has("dark") { k * 0.5 + 0.03 } else { k }))
                }
                Land | Ground | Grain | Noise | Fall | Flames => shades(c),
                Burst => [blend(c, WHITE, 0.6), c, c, scaled(c, 0.4)],
                Course => [scaled(c, 0.25), scaled(c, 0.6), c, BLACK],
                Dead => [WHITE, c, c, c],
                Glow | Heart | Turns | Splatter | Slash | Faint => {
                    let other = second.unwrap_or(scaled(c, 0.4));
                    [c, other, other, other]
                }
                _ => {
                    let other = second.unwrap_or(c);
                    [c, other, named.next().unwrap_or(other), other]
                }
            };
        }
        if has("env") {
            look.rank = Rank::Place;
        }
        let dark = has("dark") && word != "env" && word != "menu";
        let part = match word {
            // Out of sight.
            _ if has("crouch") => 0.12,
            "night" if dark => 0.12,
            "night" | "flight" | "fly" => 1.0,
            _ if dark || has("night") => 0.4,
            _ => 1.0,
        };
        look.colors = look.colors.map(|c| scaled(c, part));
        // What the weather is like lets the place shine through.
        if matches!(look.motion, Fall | Grain) && look.rank == Rank::Weather {
            look.cover = 0.7;
        }
        Some(look)
    }

    /// Whether the name has a word or a colour Candela can show.
    pub fn knows(name: &str) -> bool {
        Self::of(name, false).is_some()
    }

    /// Whether it shows light at all.
    pub fn is_dark(&self) -> bool {
        self.colors == [BLACK; 4]
    }

    /// Whether it covers all of a device all the time: what lies at the very bottom then
    /// shows in full.
    pub fn fills(&self) -> bool {
        self.motion.fills()
    }

    /// How long an event of it takes, in seconds.
    pub fn seconds(&self) -> f32 {
        self.time() / self.pace
    }

    /// The same at the motion's own pace.
    fn time(&self) -> f32 {
        self.motion.info().seconds
    }

    /// The colour and how much it covers (0 to 1) `t` seconds after it began, at a cell.
    /// An event runs once, a state over and over where it isn't one that happens once.
    pub fn at(&self, cell: Cell, t: f32, event: bool) -> (Rgb, f32) {
        // How far along it is, 0 to 1. States rest between two rounds, so that none
        // blinks faster than once a second.
        let (once, t) = (self.time(), t * self.pace);
        let u = if event || self.motion.happens_once() { t / once } else { (t % (once + 0.5)) / once }.min(1.0);
        let pen = Pen::new(self.motion, Colors(&self.colors), Shape::of(self.motion));
        let (color, cover) = pen.draw(cell, t, u);
        (color, (cover * self.cover).clamp(0.0, 1.0))
    }

    /// The same as an animation, to change or to keep: on a keyboard it draws what the
    /// look draws, as an event and, for as long as a state lasts, held.
    pub fn animation(&self) -> Animation {
        let ms = (self.seconds() * 1000.0).round().clamp(MIN_DURATION_MS as f32, MAX_DURATION_MS as f32) as u32;
        let opacity = (self.cover * 1000.0).round() / 1000.0;
        Animation::of(ms, Track { colors: self.colors.to_vec(), opacity, ..Track::new(self.motion) })
    }
}

/// Four colours, the last one going on where there are fewer.
pub(crate) fn four(colors: &[Rgb]) -> [Rgb; 4] {
    std::array::from_fn(|i| colors.get(i).or(colors.last()).copied().unwrap_or(BLACK))
}

/// One colour from dark to bright.
fn shades(c: Rgb) -> [Rgb; 4] {
    [scaled(c, 0.1), scaled(c, 0.45), scaled(c, 0.8), c]
}

fn hue(degrees: f32) -> Rgb {
    candela_core::Color::from_hsv(degrees % 360.0, 0.85, 0.85).to_rgb8()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A keyboard's cells as the stage draws them.
    fn keyboard() -> Vec<Cell> {
        let (rows, cols) = (6u8, 22u8);
        let mut cells = Vec::new();
        for row in 0..rows {
            for col in 0..cols {
                let along = |i: u8, n: u8| (f32::from(i) + 0.5) / f32::from(n);
                let edge = row == 0 || col == 0 || row + 1 == rows || col + 1 == cols || [1, 14].contains(&col);
                cells.push(Cell { x: along(col, cols), y: along(row, rows), edge, place: Place::Keys, seed: u32::from(row) * 97 + u32::from(col) });
            }
        }
        cells
    }

    /// The look and the animation made from it draw the same on a keyboard, as an event
    /// and as a state, all of the first round and, for those that go on, later too.
    #[test]
    fn a_look_and_its_animation_draw_the_same_on_a_keyboard() {
        let cells = keyboard();
        let words = WORDS.iter().map(|(word, ..)| format!("X_{word}"));
        let names: Vec<String> = OWN.iter().map(|own| own.0.to_string()).chain(words).collect();
        let mut compared = 0;
        for name in &names {
            for event in [true, false] {
                let Some(look) = Look::of(name, event) else { continue };
                let animation = look.animation();
                animation.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
                let round = animation.round_ms() as f32 / 1000.0;
                let mut times: Vec<f32> = (0..10).map(|i| round * i as f32 / 10.0).collect();
                if !event && look.motion.info().goes_on {
                    times.extend([1.5 * round, 2.25 * round, 7.0]);
                }
                for t in times {
                    let drawn = animation.draw_cells(&cells, f64::from(t) * 1000.0, !event);
                    for (cell, (color, cover)) in cells.iter().zip(drawn) {
                        let (want, want_cover) = look.at(*cell, t, event);
                        let lit = |c: Rgb, a: f32| [c.r, c.g, c.b].map(|v| f32::from(v) * a);
                        let (a, b) = (lit(want, want_cover), lit(color, cover));
                        let apart = a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold((want_cover - cover).abs() * 255.0, f32::max);
                        assert!(apart <= 2.0, "{name} {event} at {t} s, {cell:?}: {want:?} {want_cover} against {color:?} {cover}");
                        compared += 1;
                    }
                }
            }
        }
        assert!(compared > 100_000, "{compared}");
    }
}
