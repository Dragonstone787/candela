//! The laptop models msi-perkeyrgb knows, and the keys each one's keyboard has.
//!
//! Ported from msi-perkeyrgb (<https://github.com/Askannz/msi-perkeyrgb>, commit
//! e185a29e86, MIT, Copyright (c) 2018 Askannz; the licence is in the module docs
//! of [`super`]): its two keymaps from `msi_perkeyrgb/protocol_data/msi_keymaps.py`
//! (`AVAILABLE_MSI_KEYMAPS`), in their order, and the default model from
//! `msi_perkeyrgb/main.py` (`DEFAULT_MODEL`).
//!
//! The source writes each keymap from X11 key codes (the Linux key code plus 8,
//! as `xev` shows them) to the keyboard's own codes, which are Keyboard-page
//! usages with 0xF0 for Fn. Candela keeps the X11 codes for their order only: it
//! is the order in which msi-perkeyrgb sends a model's keys (its alias `all` is
//! the range 9-133, then `fn`).

/// The keys of some models.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Keymap {
    /// The models with these keys, as msi-perkeyrgb names them.
    pub models: &'static [&'static str],
    /// Each key's X11 code and its code on the keyboard, in the source's order.
    /// Fn, which has no X11 code (`'fn'` in the source), comes last, as 0.
    pub keys: &'static [(u8, u8)],
}

/// The model msi-perkeyrgb assumes when none is given.
pub(crate) const DEFAULT_MODEL: &str = "GE63";

/// The keymaps, in the source's order (nine keys to a line, which rustfmt would
/// turn into one a line).
#[rustfmt::skip]
pub(crate) static KEYMAPS: [Keymap; 2] = [
    Keymap {
        models: &[
            "GE63", "GE73", "GE75", "GS63", "GS73", "GS75", "GX63", "GT63", "GL63",
        ],
        keys: &[
            (9, 41), (10, 30), (11, 31), (12, 32), (13, 33), (14, 34), (15, 35), (16, 36), (17, 37),
            (18, 38), (19, 39), (20, 45), (21, 46), (22, 42), (23, 43), (24, 20), (25, 26), (26, 8),
            (27, 21), (28, 23), (29, 28), (30, 24), (31, 12), (32, 18), (33, 19), (34, 47), (35, 48),
            (36, 40), (37, 224), (38, 4), (39, 22), (40, 7), (41, 9), (42, 10), (43, 11), (44, 13),
            (45, 14), (46, 15), (47, 51), (48, 52), (49, 53), (50, 225), (51, 49), (52, 29), (53, 27),
            (54, 6), (55, 25), (56, 5), (57, 17), (58, 16), (59, 54), (60, 55), (61, 56), (62, 229),
            (63, 85), (64, 226), (65, 44), (66, 57), (67, 58), (68, 59), (69, 60), (70, 61), (71, 62),
            (72, 63), (73, 64), (74, 65), (75, 66), (76, 67), (77, 83), (78, 71), (79, 95), (80, 96),
            (81, 97), (82, 86), (83, 92), (84, 93), (85, 94), (86, 87), (87, 89), (88, 90), (89, 91),
            (90, 98), (91, 99), (94, 100), (95, 68), (96, 69), (104, 88), (105, 228), (106, 84),
            (107, 70), (108, 230), (111, 82), (112, 75), (113, 80), (114, 79), (116, 81), (117, 78),
            (118, 73), (119, 76), (127, 72), (133, 227), (0, 240),
        ],
    },
    Keymap {
        models: &["GS65"],
        keys: &[
            (9, 41), (10, 30), (11, 31), (12, 32), (13, 33), (14, 34), (15, 35), (16, 36), (17, 37),
            (18, 38), (19, 39), (20, 45), (21, 46), (22, 42), (23, 43), (24, 20), (25, 26), (26, 8),
            (27, 21), (28, 23), (29, 28), (30, 24), (31, 12), (32, 18), (33, 19), (34, 47), (35, 48),
            (36, 40), (37, 224), (38, 4), (39, 22), (40, 7), (41, 9), (42, 10), (43, 11), (44, 13),
            (45, 14), (46, 15), (47, 51), (48, 52), (49, 53), (50, 225), (51, 49), (52, 29), (53, 27),
            (54, 6), (55, 25), (56, 5), (57, 17), (58, 16), (59, 54), (60, 55), (61, 56), (62, 229),
            (63, 85), (64, 226), (65, 44), (66, 57), (67, 58), (68, 59), (69, 60), (70, 61), (71, 62),
            (72, 63), (73, 64), (74, 65), (75, 66), (76, 67), (77, 83), (78, 71), (79, 95), (80, 96),
            (81, 97), (82, 86), (83, 92), (84, 93), (85, 94), (86, 87), (87, 89), (88, 90), (89, 91),
            (90, 98), (91, 99), (94, 100), (95, 68), (96, 69), (104, 88), (105, 228), (106, 84),
            (107, 70), (108, 230), (110, 74), (111, 82), (112, 75), (113, 80), (114, 79), (115, 77),
            (116, 81), (117, 78), (118, 73), (119, 76), (127, 72), (133, 227), (0, 240),
        ],
    },
];

/// The keymap of the model called `model`.
pub(crate) fn find(model: &str) -> Option<&'static Keymap> {
    KEYMAPS.iter().find(|k| k.models.contains(&model))
}

/// Every model's name, in the keymaps' order.
pub(crate) fn models() -> impl Iterator<Item = &'static str> {
    KEYMAPS.iter().flat_map(|k| k.models.iter().copied())
}
