//! The games Candela has looks of its own for: they tell iCUE what happens in them
//! (Corsair's game state SDK), and the names they use start with marks of their own.
//! Titles and Steam app ids are as Steam's store has them; what isn't there is left out.

use super::Maker;

/// A game Candela knows before it ever ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Known {
    pub maker: Maker,
    /// What it calls itself when it says hello.
    pub calls_itself: &'static str,
    pub title: Option<&'static str>,
    pub steam_app: Option<u32>,
    /// Its program, where that is sure.
    pub program: Option<&'static str>,
    /// The marks in front of the names that are its own (`FC6` of `FC6_Spotted`). Names
    /// of Corsair's common set (`SDKL_`) every game may use.
    pub marks: &'static [&'static str],
}

const fn icue(
    calls_itself: &'static str,
    title: Option<&'static str>,
    steam_app: Option<u32>,
    program: Option<&'static str>,
    marks: &'static [&'static str],
) -> Known {
    Known { maker: Maker::Corsair, calls_itself, title, steam_app, program, marks }
}

/// Sorted by what they call themselves.
pub const KNOWN: &[Known] = &[
    icue("AgainstTheStorm", Some("Against the Storm"), Some(1_336_490), None, &["ATSM"]),
    icue("BlairWitch", Some("Blair Witch"), Some(1_092_660), None, &["BLW"]),
    icue("Breakpoint", Some("Tom Clancy's Ghost Recon Breakpoint"), Some(2_231_380), None, &["BKPT"]),
    icue("Chernobylite", Some("Chernobylite Complete Edition"), Some(1_016_800), None, &[]),
    icue("CoreKeeper", Some("Core Keeper"), Some(1_621_690), None, &["CORE"]),
    icue("Dwerve", Some("Dwerve"), Some(1_132_760), None, &["DWVE"]),
    icue("Embr", Some("Embr"), Some(1_062_830), None, &["EMBR"]),
    icue("Far Cry New Dawn", Some("Far Cry New Dawn"), Some(939_960), Some("FarCryNewDawn.exe"), &["FCND", "FC"]),
    icue("FarCry5", Some("Far Cry 5"), Some(552_520), Some("FarCry5.exe"), &["FC", "FCLOM", "FCHOD"]),
    icue("FarCry6", Some("Far Cry 6"), Some(2_369_390), Some("FarCry6.exe"), &["FC6"]),
    icue("FreshlyFrosted", Some("Freshly Frosted"), Some(1_070_790), None, &["FRFR"]),
    icue("Gamedec", Some("Gamedec - Definitive Edition"), Some(917_720), None, &["GMDC"]),
    icue("Ghostrunner", Some("Ghostrunner"), Some(1_139_900), None, &["GHST"]),
    icue("GridForce", Some("Grid Force - Mask Of The Goddess"), Some(1_379_960), None, &["GRID"]),
    // Not in Steam's store.
    icue("Hyperscape", None, None, None, &["HYPE"]),
    icue("INMOST", Some("INMOST"), Some(938_560), None, &["INMO"]),
    icue("IXION", Some("IXION"), Some(1_113_120), None, &["IXIO"]),
    icue("MetroExodus", Some("Metro Exodus"), Some(412_020), Some("MetroExodus.exe"), &["METE"]),
    icue("MidnightGhostHunt", Some("Midnight Ghost Hunt"), Some(915_810), None, &["MNGH"]),
    icue("OldWorld", Some("Old World"), Some(597_180), None, &["OLDW"]),
    icue("Overloop", Some("Overloop"), Some(720_660), None, &["OVLP"]),
    icue("PHOGS!", Some("PHOGS!"), Some(850_320), None, &["PHOG"]),
    icue("PlagueTaleRequiem", Some("A Plague Tale: Requiem"), Some(1_182_900), None, &["APTR"]),
    icue("ProjectWinter", Some("Project Winter"), Some(774_861), None, &["PWIN"]),
    icue("RedSolstice2", Some("Red Solstice 2: Survivors"), Some(768_520), None, &["RSL2"]),
    icue("SerialCleaners", Some("Serial Cleaners"), Some(1_337_920), None, &["SECL"]),
    icue("SeveredSteel", Some("Severed Steel"), Some(1_227_690), None, &[]),
    icue("ShipOfFools", Some("Ship of Fools"), Some(1_286_580), None, &["SHIP"]),
    icue("SIFU", Some("Sifu"), Some(2_138_710), None, &["SIFU"]),
    icue("Starmancer", Some("Starmancer"), Some(1_062_000), None, &["STAR"]),
    icue("SubnauticaBZ", Some("Subnautica: Below Zero"), Some(848_450), None, &[]),
    icue("SuperMagBot", Some("Super Magbot"), Some(1_205_170), None, &["MAGB"]),
    icue("SweetTransit", Some("Sweet Transit"), Some(1_612_770), None, &["SWTN"]),
    icue("TerraInvicta", Some("Terra Invicta"), Some(1_176_470), None, &["TRIN"]),
    icue("TheDivision2", Some("Tom Clancy's The Division 2"), Some(2_221_490), Some("TheDivision2.exe"), &["DIV2"]),
    icue("TheMedium", Some("The Medium"), Some(1_293_160), None, &["MEDI"]),
    icue("Thymesia", Some("Thymesia"), Some(1_343_240), None, &["THYM"]),
    icue("TribesOfMidgard", Some("Tribes of Midgard"), Some(858_820), None, &["TOMG"]),
    icue("Vesper", Some("Vesper: Zero Light Edition"), Some(1_187_840), None, &[]),
    icue("Wonderlands", Some("Tiny Tina's Wonderlands"), Some(1_286_680), None, &["TTWL"]),
];

impl Known {
    /// Its id, as [`super::id_of`] makes it.
    pub fn id(&self) -> String {
        super::id_of(self.maker, self.calls_itself).unwrap_or_default()
    }

    /// Whether a name is its own by its mark.
    pub fn owns(&self, name: &str) -> bool {
        name.split_once('_').is_some_and(|(mark, _)| self.marks.contains(&mark))
    }
}

/// The known game of this id.
pub fn by_id(id: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|k| k.id() == id)
}

/// The known game that calls itself so, ignoring case and all but letters and digits.
pub fn calling_itself(maker: Maker, calls_itself: &str) -> Option<&'static Known> {
    let id = super::id_of(maker, calls_itself)?;
    KNOWN.iter().find(|k| k.maker == maker && k.id() == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_known_game_has_an_id_of_its_own() {
        let mut ids: Vec<String> = KNOWN.iter().map(Known::id).collect();
        assert!(ids.iter().all(|id| id.starts_with("icue_") && id.len() > 5));
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n);
        assert!(KNOWN.windows(2).all(|w| w[0].calls_itself.to_ascii_lowercase() < w[1].calls_itself.to_ascii_lowercase()));
        assert_eq!(by_id("icue_farcrynewdawn").map(|k| k.steam_app), Some(Some(939_960)));
        assert_eq!(calling_itself(Maker::Corsair, "farcry6").map(|k| k.title), Some(Some("Far Cry 6")));
        assert!(by_id("icue_farcry6").unwrap().owns("FC6_Spotted"));
        assert!(!by_id("icue_farcry6").unwrap().owns("SDKL_PulseRed"));
    }
}
