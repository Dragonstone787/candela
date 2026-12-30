//! Which LED of the ROG and TUF keyboards is which key (section 9 of
//! `docs/protocols/asus-rog-keyboards.md`).
//!
//! An LED's number is 8 × column + row, so it also tells where the key is, and
//! Candela draws the keys on that grid.

use candela_core::{ZoneInfo, ZoneLayout};

/// What an ISO keyboard changes in a map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Iso {
    /// The LEDs of the key right of the left Shift and of the one left of Enter.
    At(u8, u8),
    /// The Azoth's: the sources disagree about Enter and the key beside it (question
    /// 2), so both stay without a colour.
    WithoutEnter,
    /// The Claymore's, whose bottom row moves too.
    Claymore,
}

/// Where a Claymore's number block is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Block {
    #[default]
    None,
    Right,
    Left,
}

/// The LEDs of a keyboard: number and name as the map gives it.
type Leds = Vec<(u8, &'static str)>;

fn read(map: &'static str) -> Leds {
    let mut words = map.split_ascii_whitespace();
    let mut out = Vec::new();
    while let (Some(id), Some(name)) = (words.next(), words.next()) {
        out.push((u8::from_str_radix(id, 16).unwrap_or_default(), name));
    }
    out
}

/// `map` as an ISO keyboard has it.
fn as_iso(mut leds: Leds, iso: Iso) -> Leds {
    leds.retain(|l| l.1 != "\\");
    let (left, enter) = match iso {
        Iso::At(left, enter) => (left, Some(enter)),
        Iso::WithoutEnter => {
            leds.retain(|l| l.1 != "Enter");
            (0x0C, None)
        }
        Iso::Claymore => {
            for (id, name) in &mut leds {
                if "ZXCVBNM,./".contains(*name) || *name == "Logo" {
                    *id += 8;
                }
            }
            (0x0C, Some(0x63))
        }
    };
    leds.push((left, "ISO-<"));
    leds.extend(enter.map(|id| (id, "ISO-#")));
    leds
}

/// The number block of a Claymore (section 9.2).
fn with_block(mut leds: Leds, block: Block) -> Leds {
    match block {
        Block::None => {}
        Block::Right => leds.extend(read(M1).into_iter().filter(|l| l.0 >= 0x99)),
        Block::Left => {
            for l in &mut leds {
                l.0 += 0x20;
            }
            leds.extend(read(BLOCK_LEFT));
        }
    }
    leds
}

/// The key's name as Candela's keyboards have it.
fn called(name: &str) -> String {
    match name {
        "Caps" => "Caps Lock",
        "Shift-L" => "Left Shift",
        "Shift-R" => "Right Shift",
        "Ctrl-L" => "Left Ctrl",
        "Ctrl-R" => "Right Ctrl",
        "Alt-L" => "Left Alt",
        "Alt-R" => "Right Alt",
        "Win" => "Left Win",
        "Print" => "Print Screen",
        "Scroll" => "Scroll Lock",
        "Page-up" => "Page Up",
        "Page-down" => "Page Down",
        "NumLock" => "Num Lock",
        "ISO-<" => "\\ (ISO)",
        "ISO-#" => "# (ISO)",
        "Logo-1" => "Logo",
        "Logo-2" => "Logo (2)",
        "Num-Enter" => "KP Enter",
        _ => match name.strip_prefix("Num") {
            Some(key) => return format!("KP {key}"),
            None => name,
        },
    }
    .to_string()
}

/// What the keyboard has besides its map.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Extras {
    /// Without the map's light strip.
    pub(super) no_strip: bool,
    /// Two more LEDs under Space (Scope II 96 RX).
    pub(super) wide_space: bool,
    pub(super) block: Block,
}

/// A keyboard's zones, and the LED number of each colour of a frame.
pub(super) fn zones(
    map: &'static str,
    iso: Option<Iso>,
    extras: Extras,
) -> (Vec<ZoneInfo>, Vec<u8>) {
    let mut leds = read(map);
    if let Some(iso) = iso {
        leds = as_iso(leds, iso);
    }
    leds = with_block(leds, extras.block);
    if extras.wide_space {
        leds.extend([(0x25, "Space"), (0x45, "Space")]);
    }
    let of = |name: &str| (name.starts_with("glow"), name.starts_with("Underglow"));
    let mut keys: Leds = leds
        .iter()
        .copied()
        .filter(|l| of(l.1) == (false, false))
        .collect();
    keys.sort_unstable_by_key(|l| (l.0 & 7, l.0));
    let mut strip: Vec<u8> = leds.iter().filter(|l| of(l.1).0).map(|l| l.0).collect();
    strip.sort_unstable();
    if extras.no_strip {
        strip.clear();
    }
    let mut under: Vec<u8> = leds.iter().filter(|l| of(l.1).1).map(|l| l.0).collect();
    under.sort_unstable();

    let mut numbers: Vec<u8> = keys.iter().map(|l| l.0).collect();
    let mut out = vec![key_zone(&keys)];
    // Left to right in number order is a guess for the strip (section 9.2).
    for (name, part) in [("Light strip", strip), ("Underglow", under)] {
        if part.is_empty() {
            continue;
        }
        out[0].rect = Some([0.0, 0.0, 1.0, 0.92]);
        let zone = ZoneInfo::new(name, part.len(), ZoneLayout::Linear);
        out.push(zone.with_rect([0.0, 0.92, 1.0, 0.08]));
        numbers.extend(part);
    }
    (out, numbers)
}

fn key_zone(keys: &Leds) -> ZoneInfo {
    let cells = keys
        .iter()
        .map(|l| (usize::from(l.0 & 7), usize::from(l.0 >> 3)));
    let top = cells.clone().map(|c| c.0).min().unwrap_or(0);
    let bottom = cells.clone().map(|c| c.0).max().unwrap_or(0);
    let (height, width) = (
        bottom - top + 1,
        cells.clone().map(|c| c.1).max().unwrap_or(0) + 1,
    );
    let mut map = vec![None; width * height];
    for (i, (row, col)) in cells.enumerate() {
        map[(row - top) * width + col] = Some(i as u16);
    }
    let layout = ZoneLayout::Matrix {
        width: width as u16,
        height: height as u16,
        map,
    };
    let mut zone = ZoneInfo::new("Keys", keys.len(), layout);
    zone.led_names = Vec::with_capacity(keys.len());
    for l in keys {
        let name = called(l.1);
        // A wide key with several LEDs.
        let n = zone
            .led_names
            .iter()
            .filter(|o| **o == name || o.starts_with(&format!("{name} (")))
            .count();
        zone.led_names.push(match n {
            0 => name,
            n => format!("{name} ({})", n + 1),
        });
    }
    zone
}

/// A Claymore's number block on its left.
const BLOCK_LEFT: &str = "01 NumLock 02 Num7 03 Num4 04 Num1 05 Num0 09 Num/ 0A Num8 0B Num5 0C Num2 \
    11 Num* 12 Num9 13 Num6 14 Num3 15 Num. 19 Num- 1A Num+ 1C Num-Enter";

/// TUF K7, TUF K3 (first).
pub(super) const M1: &str = r"
    00 Esc 01 ` 02 Tab 03 Caps 04 Shift-L 05 Ctrl-L 0D Win 11 1 12 Q 13 A 14 Z 15 Alt-L 18 F1
    19 2 1A W 1B S 1C X 20 F2 21 3 22 E 23 D 24 C 28 F3 29 4 2A R 2B F 2C V 30 F4 31 5 32 T 33 G
    34 B 35 Space 39 6 3A Y 3B H 3C N 40 F5 41 7 42 U 43 J 44 M 48 F6 49 8 4A I 4B K 4C ,
    4D Alt-R 50 F7 51 9 52 O 53 L 54 . 58 F8 59 0 5A P 5B ; 5C / 5D Fn 60 F9 61 - 62 [ 63 '
    65 Menu 68 F10 69 = 6A ] 70 F11 78 F12 79 Backspace 7A \ 7B Enter 7C Shift-R 7D Ctrl-R
    80 Print 81 Insert 82 Delete 85 Left 88 Scroll 89 Home 8A End 8C Up 8D Down 90 Pause
    91 Page-up 92 Page-down 95 Right 99 NumLock 9A Num7 9B Num4 9C Num1 9D Num0 A1 Num/ A2 Num8
    A3 Num5 A4 Num2 A9 Num* AA Num9 AB Num6 AC Num3 AD Num. B1 Num- B2 Num+ B4 Num-Enter
";

/// Strix Scope, Scope RX, Scope NX Wireless Deluxe.
pub(super) const M2: &str = r"
    00 Esc 01 ` 02 Tab 03 Caps 04 Shift-L 05 Ctrl-L 11 1 12 Q 13 A 14 Z 15 Win 18 F1 19 2 1A W
    1B S 1C X 1D Alt-L 20 F2 21 3 22 E 23 D 24 C 28 F3 29 4 2A R 2B F 2C V 30 F4 31 5 32 T 33 G
    34 B 35 Space 39 6 3A Y 3B H 3C N 40 F5 41 7 42 U 43 J 44 M 48 F6 49 8 4A I 4B K 4C ,
    4D Alt-R 50 F7 51 9 52 O 53 L 54 . 58 F8 59 0 5A P 5B ; 5C / 5D Fn 60 F9 61 - 62 [ 63 '
    65 Menu 68 F10 69 = 6A ] 70 F11 78 F12 79 Backspace 7A \ 7B Enter 7C Shift-R 7D Ctrl-R
    80 Print 81 Insert 82 Delete 85 Left 88 Scroll 89 Home 8A End 8C Up 8D Down 90 Pause
    91 Page-up 92 Page-down 95 Right 99 NumLock 9A Num7 9B Num4 9C Num1 9D Num0 A1 Num/ A2 Num8
    A3 Num5 A4 Num2 A8 Logo-1 A9 Num* AA Num9 AB Num6 AC Num3 AD Num. B0 Logo-2 B1 Num- B2 Num+
    B4 Num-Enter
";

/// Strix Scope II, Scope II RX.
pub(super) const M3: &str = r"
    00 Esc 01 ` 02 Tab 03 Caps 04 Shift-L 05 Ctrl-L 0D Win 11 1 12 Q 13 A 14 Z 15 Alt-L 18 F1
    19 2 1A W 1B S 1C X 20 F2 21 3 22 E 23 D 24 C 28 F3 29 4 2A R 2B F 2C V 2D Space 30 F4 31 5
    32 T 33 G 34 B 35 Space 39 6 3A Y 3B H 3C N 3D Space 40 F5 41 7 42 U 43 J 44 M 48 F6 49 8
    4A I 4B K 4C , 4D Alt-R 50 F7 51 9 52 O 53 L 54 . 58 F8 59 0 5A P 5B ; 5C / 5D Fn 60 F9 61 -
    62 [ 63 ' 65 Menu 68 F10 69 = 6A ] 70 F11 78 F12 79 Backspace 7A \ 7B Enter 7C Shift-R
    7D Ctrl-R 80 Print 81 Insert 82 Delete 85 Left 88 Scroll 89 Home 8A End 8C Up 8D Down
    90 Pause 91 Page-up 92 Page-down 95 Right 99 NumLock 9A Num7 9B Num4 9C Num1 9D Num0 A0 Logo
    A1 Num/ A2 Num8 A3 Num5 A4 Num2 A9 Num* AA Num9 AB Num6 AC Num3 AD Num. B1 Num- B2 Num+
    B4 Num-Enter
";

/// Strix Flare, PNK LTD, COD Black Ops 4.
pub(super) const M4: &str = r"
    00 Esc 01 ` 02 Tab 03 Caps 04 Shift-L 05 Ctrl-L 0D Win 11 1 12 Q 13 A 14 Z 15 Alt-L 18 F1
    19 2 1A W 1B S 1C X 20 F2 21 3 22 E 23 D 24 C 28 F3 29 4 2A R 2B F 2C V 30 F4 31 5 32 T 33 G
    34 B 35 Space 39 6 3A Y 3B H 3C N 40 F5 41 7 42 U 43 J 44 M 48 F6 49 8 4A I 4B K 4C ,
    4D Alt-R 50 F7 51 9 52 O 53 L 54 . 58 F8 59 0 5A P 5B ; 5C / 5D Fn 60 F9 61 - 62 [ 63 '
    65 Menu 68 F10 69 = 6A ] 70 F11 78 F12 79 Backspace 7A \ 7B Enter 7C Shift-R 7D Ctrl-R
    80 Print 81 Insert 82 Delete 85 Left 88 Scroll 89 Home 8A End 8C Up 8D Down 90 Pause
    91 Page-up 92 Page-down 95 Right 99 NumLock 9A Num7 9B Num4 9C Num1 9D Num0 A1 Num/ A2 Num8
    A3 Num5 A4 Num2 A9 Num* AA Num9 AB Num6 AC Num3 AD Num. B1 Num- B2 Num+ B4 Num-Enter B8 Logo
    B9 Underglow-left BA Underglow-right
";

/// Strix Flare II and Flare II Animate (the glow entries only on the Animate).
pub(super) const M5: &str = r"
    00 Esc 01 ` 02 Tab 03 Caps 04 Shift-L 05 Ctrl-L 06 glow-1 0E glow-2 11 1 12 Q 13 A 14 Z
    15 Win 16 glow-3 18 F1 19 2 1A W 1B S 1C X 1D Alt-L 1E glow-4 20 F2 21 3 22 E 23 D 24 C
    26 glow-5 28 F3 29 4 2A R 2B F 2C V 2E glow-6 30 F4 31 5 32 T 33 G 34 B 35 Space 36 glow-7
    39 6 3A Y 3B H 3C N 3E glow-8 40 F5 41 7 42 U 43 J 44 M 46 glow-9 48 F6 49 8 4A I 4B K 4C ,
    4D Alt-R 4E glow-10 50 F7 51 9 52 O 53 L 54 . 56 glow-11 58 F8 59 0 5A P 5B ; 5C / 5D Fn
    5E glow-12 60 F9 61 - 62 [ 63 ' 65 Menu 66 glow-13 68 F10 69 = 6A ] 6E glow-14 70 F11
    76 glow-15 78 F12 79 Backspace 7A \ 7B Enter 7C Shift-R 7D Ctrl-R 7E glow-16 80 Print
    81 Insert 82 Delete 85 Left 86 glow-17 88 Scroll 89 Home 8A End 8C Up 8D Down 8E glow-18
    90 Pause 91 Page-up 92 Page-down 95 Right 96 glow-19 99 NumLock 9A Num7 9B Num4 9C Num1
    9D Num0 9E glow-20 A1 Num/ A2 Num8 A3 Num5 A4 Num2 A6 glow-21 A9 Num* AA Num9 AB Num6
    AC Num3 AD Num. AE glow-22 B1 Num- B2 Num+ B4 Num-Enter B6 glow-23 BE glow-24 C6 glow-25
    CE glow-26 D6 glow-27 DE glow-28 E6 glow-29 EE glow-30
";

/// Strix Scope TKL family (joined from both sources, see 9.2).
pub(super) const M6: &str = r"
    00 Esc 01 ` 02 Tab 03 Caps 04 Shift-L 05 Ctrl-L 06 glow-1 0E glow-2 11 1 12 Q 13 A 14 Z
    15 Win 16 glow-3 18 F1 19 2 1A W 1B S 1C X 1D Alt-L 1E glow-4 20 F2 21 3 22 E 23 D 24 C
    26 glow-5 28 F3 29 4 2A R 2B F 2C V 2E glow-6 30 F4 31 5 32 T 33 G 34 B 35 Space 36 glow-7
    39 6 3A Y 3B H 3C N 3E glow-8 40 F5 41 7 42 U 43 J 44 M 46 glow-9 48 F6 49 8 4A I 4B K 4C ,
    4D Alt-R 4E glow-10 50 F7 51 9 52 O 53 L 54 . 56 glow-11 58 F8 59 0 5A P 5B ; 5C / 5D Fn
    5E glow-12 60 F9 61 - 62 [ 63 ' 65 Menu 66 glow-13 68 F10 69 = 6A ] 6E glow-14 70 F11
    76 glow-15 78 F12 79 Backspace 7A \ 7B Enter 7C Shift-R 7D Ctrl-R 7E glow-16 80 Logo-1
    81 Insert 82 Delete 85 Left 86 glow-17 89 Home 8A End 8C Up 8D Down 8E glow-18 90 Logo-2
    91 Page-up 92 Page-down 95 Right 96 glow-19 9E glow-20 A6 glow-21 AE glow-22 B6 glow-23
    BE glow-24 C6 glow-25 CE glow-26
";

/// Azoth family.
pub(super) const M7: &str = r"
    00 Esc 01 ` 02 Tab 03 Caps 04 Shift-L 05 Ctrl-L 08 F1 09 1 0A Q 0B A 0D Win 10 F2 11 2 12 W
    13 S 14 Z 15 Alt-L 18 F3 19 3 1A E 1B D 1C X 20 F4 21 4 22 R 23 F 24 C 28 F5 29 5 2A T 2B G
    2C V 30 F6 31 6 32 Y 33 H 34 B 35 Space 38 F7 39 7 3A U 3B J 3C N 40 F8 41 8 42 I 43 K 44 M
    48 F9 49 9 4A O 4B L 4C , 50 F10 51 0 52 P 53 ; 54 . 55 Alt-R 58 F11 59 - 5A [ 5B ' 5C /
    5D Fn 60 F12 61 = 62 ] 64 Shift-R 65 Ctrl-R 69 Backspace 6A \ 6B Enter 6D Left 74 Up 75 Down
    79 Insert 7A Delete 7B Page-up 7C Page-down 7D Right
";

/// Strix Scope II 96 Wireless.
pub(super) const M8: &str = r"
    00 Esc 01 ` 02 Tab 03 Caps 04 Shift-L 05 Ctrl-L 08 F1 09 1 0A Q 0B A 0D Win 10 F2 11 2 12 W
    13 S 14 Z 15 Alt-L 18 F3 19 3 1A E 1B D 1C X 20 F4 21 4 22 R 23 F 24 C 28 F5 29 5 2A T 2B G
    2C V 2D Space 30 F6 31 6 32 Y 33 H 34 B 35 Space 38 F7 39 7 3A U 3B J 3C N 3D Space 40 F8
    41 8 42 I 43 K 44 M 48 F9 49 9 4A O 4B L 4C , 50 F10 51 0 52 P 53 ; 54 . 55 Alt-R 58 F11
    59 - 5A [ 5B ' 5C / 5D Fn 60 F12 61 = 62 ] 64 Shift-R 65 Ctrl-R 68 Insert 69 Backspace 6A \
    6B Enter 6D Left 70 Delete 74 Up 75 Down 78 Page-up 79 NumLock 7A Num7 7B Num4 7C Num1
    7D Right 80 Page-down 81 Num/ 82 Num8 83 Num5 84 Num2 85 Num0 88 Logo 89 Num* 8A Num9
    8B Num6 8C Num3 8D Num. 91 Num- 92 Num+ 94 Num-Enter
";

/// Falchion, Falchion Ace.
pub(super) const M9: &str = r"
    00 Esc 01 Tab 02 Caps 03 Shift-L 04 Ctrl-L 08 1 09 Q 0A A 0C Win 10 2 11 W 12 S 13 Z
    14 Alt-L 18 3 19 E 1A D 1B X 20 4 21 R 22 F 23 C 28 5 29 T 2A G 2B V 30 6 31 Y 32 H 33 B
    34 Space 38 7 39 U 3A J 3B N 40 8 41 I 42 K 43 M 48 9 49 O 4A L 4B , 4C Alt-R 50 0 51 P 52 ;
    53 . 54 Fn 58 - 59 [ 5A ' 5B / 5C Ctrl-R 60 = 61 ] 63 Shift-R 64 Left 68 Backspace 69 \
    6A Enter 6B Up 6C Down 70 Insert 71 Delete 72 Page-up 73 Page-down 74 Right
";

/// Falchion RX Low Profile, Falchion Ace HFX (one source).
pub(super) const M10: &str = r"
    01 Esc 02 Tab 03 Caps 04 Shift-L 05 Ctrl-L 09 1 0A Q 0B A 0D Win 11 2 12 W 13 S 14 Z
    15 Alt-L 19 3 1A E 1B D 1C X 21 4 22 R 23 F 24 C 29 5 2A T 2B G 2C V 31 6 32 Y 33 H 34 B
    35 Space 39 7 3A U 3B J 3C N 41 8 42 I 43 K 44 M 49 9 4A O 4B L 4C , 4D Alt-R 51 0 52 P 53 ;
    54 . 55 Fn 59 - 5A [ 5B ' 5C / 5D Ctrl-R 61 = 62 ] 64 Shift-R 65 Left 69 Backspace 6A \
    6B Enter 6C Up 6D Down 71 Insert 72 Delete 73 Page-up 74 Page-down 75 Right
";

/// Falchion Ace 75 HE (one source).
pub(super) const M11: &str = r"
    00 Esc 01 ` 02 Tab 03 Caps 04 Shift-L 05 Ctrl-L 08 F1 09 1 0A Q 0B A 0D Win 10 F2 11 2 12 W
    13 S 14 Z 15 Alt-L 18 F3 19 3 1A E 1B D 1C X 20 F4 21 4 22 R 23 F 24 C 28 F5 29 5 2A T 2B G
    2C V 30 F6 31 6 32 Y 33 H 34 B 35 Space 38 F7 39 7 3A U 3B J 3C N 40 F8 41 8 42 I 43 K 44 M
    48 F9 49 9 4A O 4B L 4C , 4D Alt-R 50 F10 51 0 52 P 53 ; 54 . 55 Fn 58 F11 59 - 5A [ 5B '
    5C / 5D Copilot 60 F12 61 = 62 ] 64 Shift-R 65 Left 68 Home 69 Backspace 6A \ 6B Enter 6C Up
    6D Down 70 End 71 Insert 72 Delete 73 Page-up 74 Page-down 75 Right
";

/// TUF K3 Gen II, Miku Edition, TX98.
pub(super) const M12: &str = r"
    00 Esc 01 ` 02 Tab 03 Caps 04 Shift-L 05 Ctrl-L 09 1 0A Q 0B A 0D Win 10 F1 11 2 12 W 13 S
    14 Z 15 Alt-L 18 F2 19 3 1A E 1B D 1C X 20 F3 21 4 22 R 23 F 24 C 28 F4 29 5 2A T 2B G 2C V
    30 F5 31 6 32 Y 33 H 34 B 35 Space 38 F6 39 7 3A U 3B J 3C N 40 F7 41 8 42 I 43 K 44 M 48 F8
    49 9 4A O 4B L 4C , 51 0 52 P 53 ; 54 . 55 Fn 58 F9 59 - 5A [ 5B ' 5C / 5D Ctrl-R 60 F10
    61 = 62 ] 68 F11 6C Shift-R 6D Left 70 F12 71 Backspace 72 \ 73 Enter 74 Up 75 Down
    78 Insert 79 NumLock 7A Num7 7B Num4 7C Num1 7D Right 80 Delete 81 Num/ 82 Num8 83 Num5
    84 Num2 85 Num0 88 Page-up 89 Num* 8A Num9 8B Num6 8C Num3 8D Num. 90 Page-down 91 Num-
    92 Num+ 94 Num-Enter
";

/// Claymore and Claymore II without number block.
pub(super) const M13: &str = r"
    00 Esc 01 ` 02 Tab 03 Caps 04 Shift-L 05 Ctrl-L 09 1 0A Q 0B A 0C Z 0D Win 10 F1 11 2 12 W
    13 S 14 X 15 Alt-L 18 F2 19 3 1A E 1B D 1C C 20 F3 21 4 22 R 23 F 24 V 25 Space 28 F4 29 5
    2A T 2B G 2C B 31 6 32 Y 33 H 34 N 38 F5 39 7 3A U 3B J 3C M 3D Logo 40 F6 41 8 42 I 43 K
    44 , 48 F7 49 9 4A O 4B L 4C . 4D Alt-R 50 F8 51 0 52 P 53 ; 54 / 55 Fn 59 - 5A [ 5B '
    5D Menu 60 F9 61 = 62 ] 68 F10 69 Backspace 6A \ 6B Enter 6C Shift-R 6D Ctrl-R 70 F11 78 F12
    80 Print 81 Insert 82 Delete 85 Left 88 Scroll 89 Home 8A End 8C Up 8D Down 90 Pause
    91 Page-up 92 Page-down 95 Right
";

#[cfg(test)]
mod tests {
    use super::*;
    use candela_core::chroma::razer_key;
    use std::collections::BTreeSet;

    fn count(map: &'static str, iso: Option<Iso>, extras: Extras) -> usize {
        let (zones, numbers) = zones(map, iso, extras);
        assert_eq!(
            zones.iter().map(|z| z.led_count).sum::<usize>(),
            numbers.len()
        );
        assert_eq!(
            numbers.iter().collect::<BTreeSet<_>>().len(),
            numbers.len(),
            "every LED once"
        );
        let names = &zones[0].led_names;
        assert_eq!(names.iter().collect::<BTreeSet<_>>().len(), names.len());
        numbers.len()
    }

    #[test]
    fn the_maps_have_as_many_leds_as_section_9_says() {
        let maps = [
            (M1, 104),
            (M2, 106),
            (M3, 107),
            (M4, 107),
            (M5, 134),
            (M6, 112),
            (M7, 81),
            (M8, 101),
            (M9, 68),
            (M10, 68),
            (M11, 83),
            (M12, 97),
            (M13, 88),
        ];
        for (map, n) in maps {
            assert_eq!(count(map, None, Extras::default()), n);
        }
        let wide_space = Extras {
            wide_space: true,
            ..Default::default()
        };
        assert_eq!(count(M8, None, wide_space), 103);
        for block in [Block::Right, Block::Left] {
            let extras = Extras {
                block,
                ..Default::default()
            };
            assert_eq!(count(M13, None, extras), 105);
            assert_eq!(count(M13, Some(Iso::Claymore), extras), 106);
        }
    }

    #[test]
    fn every_key_has_a_name_that_games_know() {
        for map in [M1, M2, M3, M4, M5, M6, M7, M8, M9, M10, M11, M12, M13] {
            let (zones, _) = zones(map, Some(Iso::At(0x0C, 0x63)), Extras::default());
            for name in &zones[0].led_names {
                let known = razer_key(name).is_some();
                let extra = name.starts_with("Space (") || name == "Logo (2)" || name == "Copilot";
                assert!(known || extra, "{name}");
            }
        }
    }

    fn at(map: &'static str, iso: Option<Iso>, name: &str) -> Option<u8> {
        let (zones, numbers) = zones(map, iso, Extras::default());
        let i = zones[0].led_names.iter().position(|n| n == name)?;
        Some(numbers[i])
    }

    #[test]
    fn iso_keyboards_have_their_two_keys_in_place_of_the_backslash() {
        let iso = Some(Iso::At(0x0C, 0x6B));
        assert_eq!(at(M3, None, "\\"), Some(0x7A));
        assert_eq!(at(M3, iso, "\\"), None);
        assert_eq!(at(M3, iso, "\\ (ISO)"), Some(0x0C));
        assert_eq!(at(M3, iso, "# (ISO)"), Some(0x6B));
        // The Claymore's bottom row and logo move by a column.
        let iso = Some(Iso::Claymore);
        let moved = ["Z", ",", "/", "Logo", "\\ (ISO)", "Space"];
        assert_eq!(
            moved.map(|k| at(M13, iso, k).unwrap()),
            [0x14, 0x4C, 0x5C, 0x45, 0x0C, 0x25]
        );
        // Not guessed on the Azoth.
        let iso = Some(Iso::WithoutEnter);
        for key in ["Enter", "# (ISO)", "\\"] {
            assert_eq!(at(M7, iso, key), None);
        }
        let (_, numbers) = zones(M7, iso, Extras::default());
        assert!(![0x63, 0x6A, 0x6B].iter().any(|n| numbers.contains(n)));
        assert_eq!(numbers.len(), 80);
    }

    #[test]
    fn keys_sit_on_the_grid_of_their_numbers_and_strips_apart() {
        let (z, numbers) = zones(M5, None, Extras::default());
        assert_eq!(
            z.iter()
                .map(|z| (z.name.as_str(), z.led_count))
                .collect::<Vec<_>>(),
            [("Keys", 104), ("Light strip", 30)]
        );
        assert_eq!(numbers[104..107], [0x06, 0x0E, 0x16]);
        // Row 0 of this map is empty: the grid starts at its Escape.
        let (z, numbers) = zones(M10, None, Extras::default());
        let ZoneLayout::Matrix { height, map, .. } = &z[0].layout else {
            panic!("keys are a matrix");
        };
        assert_eq!((*height, map[0], numbers[0]), (5, Some(0), 0x01));
        let (z, numbers) = zones(M4, None, Extras::default());
        assert_eq!((z[1].name.as_str(), z[1].led_count), ("Underglow", 2));
        assert_eq!(numbers[105..], [0xB9, 0xBA]);
    }
}
