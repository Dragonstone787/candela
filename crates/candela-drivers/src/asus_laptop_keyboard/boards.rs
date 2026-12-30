//! What a keyboard can show: from its capability reply (section 4.2 of
//! `docs/protocols/asus-laptop.md`), or, when it doesn't answer, from the board
//! lists of section 2.1.

/// How a keyboard takes colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Variant {
    PerKey,
    FourZones,
    OneZone,
    /// No direct mode: the letters of the effects it has.
    Effects(&'static str),
}

/// The effects by their letters in the lists: name and code. Static is Candela's
/// own colour.
pub(super) const EFFECTS: &[(char, &str, u8)] = &[
    ('B', "Breathing", 0x01),
    ('C', "Colour cycle", 0x02),
    ('W', "Rainbow wave", 0x03),
    ('s', "Stars", 0x04),
    ('r', "Rain", 0x05),
    ('h', "Highlight", 0x06),
    ('l', "Laser", 0x07),
    ('p', "Ripple", 0x08),
    ('P', "Strobe", 0x0A),
    ('c', "Comet", 0x0B),
    ('F', "Flash and dash", 0x0C),
];
const ALL: &str = "BCWsrhlpPcF";
const STATIC_ONLY: &str = "";

const PER_KEY: &[&str] = &[
    "G513QR", "G513R", "G513RW", "G532", "G533Q", "G533QS", "G533Z", "G614FM", "G614FP", "G614FR",
    "G614JI", "G614JIR", "G614JU", "G614PH", "G614PM", "G614PP", "G614PR", "G614PW", "G615JHR",
    "G615LP", "G615LR", "G615LW", "G634J", "G635L", "G713PI", "G713QM", "G713QR", "G713RS", "G731",
    "G733C", "G733P", "G733Q", "G733QS", "G733Z", "G814J", "G814PP", "G815L", "G834J", "G835L",
    "GL531", "GU502GU", "GU502GV", "GU502L", "GX502", "GX550L", "GX551Q", "GX650P", "GX650R",
    "GX701",
];
const ONE_ZONE: &[&str] = &[
    "FX607V", "FX608JH", "FX608JM", "FX608JP", "GA605W", "GU603H", "GU603V", "GU603Z", "GU604V",
    "GU605C", "GU605M", "GU606", "GV601V",
];
const FOUR_ZONES: &[&str] = &["G513I", "G513RC", "G713RC"];
const BY_EFFECTS: &[(&str, &[&str])] = &[
    (
        "BCWP",
        &[
            "FA506I", "FA506Q", "FA507", "FX505", "FX506", "FX507VV", "FX507Z", "FX705D", "G512L",
            "G513Q", "G531G", "G614J", "G614JJ", "G614JZ", "G615JM", "G615JPR", "G615LM", "G712LI",
            "G712LU", "G712LV", "G712LW", "G713IC", "G713P", "G713QC", "G713QE", "G713RM",
            "G713RW", "G731G", "G731GV", "G731GW", "G814FP", "GA402N", "GA402R", "GA402X",
            "GA403UM", "GA403UV", "GA403WM", "GA403WR", "GA403WW", "GA503Q", "GA503R", "GL503",
            "GL503V", "GL504G", "GL553V", "GL703G", "GL704GM", "GM501G", "GV601R", "GV604V",
            "GX531",
        ],
    ),
    (
        "BCP",
        &[
            "FA607NUG", "FA608PM", "FA608WI", "FA608WV", "FA707NU", "FA707XI", "FX507VU", "GX651A",
        ],
    ),
    (
        "BP",
        &[
            "FA617NS",
            "FA617NT",
            "FA617XS",
            "FA617XT",
            "FX516P",
            "FX517Z",
            "FX607J",
            "FX617X",
            "GA401I",
            "GA401Q",
            "GA402NU-0002",
            "GA402XV-NC012",
            "GA403U",
            "GA503QE",
            "GV301Q",
            "GV301V",
            "GV302X",
            "GZ301V",
            "GZ301Z",
            "GZ302",
        ],
    ),
    ("BC", &["FA506N", "FX706H"]),
    ("BCWPF", &["FA608UH"]),
    (ALL, &["G531GW", "GX703H"]),
];

/// Boards whose entry counts only with this product id.
const TIED: &[(&str, u16)] = &[
    ("G533Q", 0x1866),
    ("G533QS", 0x18C6),
    ("GX651A", 0x1CE6),
    ("GZ301Z", 0x1A30),
    ("GZ302", 0x1A30),
    ("G614FM", 0x19B6),
    ("G614FP", 0x19B6),
    ("G614PH", 0x19B6),
    ("G614PM", 0x19B6),
    ("G614PP", 0x19B6),
    ("G615JPR", 0x19B6),
    ("G615LM", 0x19B6),
    ("G814PP", 0x19B6),
];

const LOGO: &[&str] = &[
    "G614FM", "G614FR", "G614JI", "G614JU", "G614PM", "G615JHR", "G615LP", "G615LR", "G634J",
    "G635L", "G733C", "G733QS", "G733Z", "G834J", "G835L",
];
const LID: &[&str] = &["G733C", "G733QS", "G733Z"];

/// Boards and models with a keyboard of one colour (section 4.2).
const RED_ONLY: &[&str] = &[
    "GA401", "FX516P", "FX517Z", "X13", "GZ301VIC", "FA617N", "FA617X",
];

/// The laptop, by the names its firmware gives.
#[derive(Clone, Debug, Default)]
pub(super) struct Laptop {
    pub board: String,
    pub product: String,
}

impl Laptop {
    /// Whether the board is one of `names`: it contains one of them.
    fn is(&self, names: &[&str]) -> bool {
        names.iter().any(|n| self.board.contains(n))
    }

    pub(super) fn named(&self, name: &str) -> bool {
        self.board.contains(name) || self.product.contains(name)
    }

    /// The board's entry in the lists. A longer name wins over a shorter one it
    /// starts with, as the lists are searched from the end of the alphabet.
    fn listed(&self, pid: u16) -> Variant {
        let whole = |names: &'static [&'static str], v: Variant| names.iter().map(move |&n| (n, v));
        whole(PER_KEY, Variant::PerKey)
            .chain(whole(ONE_ZONE, Variant::OneZone))
            .chain(whole(FOUR_ZONES, Variant::FourZones))
            .chain(
                BY_EFFECTS
                    .iter()
                    .flat_map(|(e, names)| whole(names, Variant::Effects(e))),
            )
            .filter(|(name, _)| self.board.contains(name))
            .filter(|(name, _)| TIED.iter().all(|(n, id)| n != name || *id == pid))
            .max_by_key(|(name, _)| *name)
            .map_or(Variant::Effects(STATIC_ONLY), |(_, v)| v)
    }
}

/// The lit parts beside the keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Areas {
    /// `None`: not told, so the drawing of the model decides.
    pub bar: Option<bool>,
    pub logo: bool,
    pub lid: bool,
    pub rear: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Abilities {
    pub variant: Variant,
    pub areas: Areas,
    /// An early Strix: its direct mode starts another way.
    pub early: bool,
    pub iso: bool,
    /// One colour, driven by the red value.
    pub red_only: bool,
}

/// Ids that only ever get effects: a light bar or rear light nobody has pinned
/// down, and the Zephyrus Duo's keyboard.
const EFFECTS_ONLY: [u16; 2] = [0x18C6, 0x1CE6];

pub(super) fn is_asked(pid: u16) -> bool {
    !EFFECTS_ONLY.contains(&pid)
}

/// What the keyboard says, or `None` if the reply doesn't tell how it is lit.
fn told(reply: &[u8], laptop: &Laptop) -> Option<Abilities> {
    let variant = match reply[9] {
        0x02 => Variant::FourZones,
        0x03 => Variant::PerKey,
        0x00 | 0x04 => Variant::OneZone,
        _ => return None,
    };
    let lit = reply[13];
    let strix = if reply[10] >= 0x23 {
        reply[17] == 0x01
    } else {
        // Older keyboards don't tell their family (section 14, question 28).
        laptop.product.contains("Strix")
    };
    let early = strix && lit == 0;
    Some(Abilities {
        variant,
        areas: Areas {
            bar: Some(early || lit & 0x03 != 0),
            logo: early || lit & 0x01 != 0,
            lid: lit & 0x10 != 0,
            rear: lit & 0x80 != 0,
        },
        early,
        iso: reply[12] == 0x02,
        red_only: reply[9] != 0 && reply[14] & 0x10 != 0,
    })
}

/// What a keyboard can show, from its reply if it gave one.
pub(super) fn abilities(pid: u16, reply: Option<&[u8]>, laptop: &Laptop) -> Abilities {
    let told = reply.and_then(|r| told(r, laptop));
    let mut found = told.unwrap_or_else(|| {
        let listed = laptop.listed(pid);
        Abilities {
            variant: match listed {
                // Whatever its board is: these ids never get direct frames.
                Variant::PerKey | Variant::FourZones | Variant::OneZone if !is_asked(pid) => {
                    Variant::Effects(STATIC_ONLY)
                }
                v => v,
            },
            areas: Areas {
                bar: None,
                logo: laptop.is(LOGO),
                lid: laptop.is(LID),
                rear: false,
            },
            early: false,
            iso: false,
            red_only: false,
        }
    });
    found.red_only |= RED_ONLY.iter().any(|n| laptop.named(n));
    found
}

/// How many boards each list has: per key, one zone, four zones, effects only.
#[cfg(test)]
pub(super) fn listed_counts() -> (usize, usize, usize, usize) {
    let by_effects = BY_EFFECTS.iter().map(|(_, names)| names.len()).sum();
    (PER_KEY.len(), ONE_ZONE.len(), FOUR_ZONES.len(), by_effects)
}
