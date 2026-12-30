//! Colours as VS Code theme files write them, and the palette harvested from a
//! theme.
//!
//! [`parse`] reads `#rgb`, `#rgba`, `#rrggbb` and `#rrggbbaa` (the `#` may be left
//! out) and `color(srgb …)` or `color(display-p3 …)`: a port of T3 Code's
//! `parseVsCodeColor` and `parseColorFunction` (`apps/web/src/vscodeThemeImport.ts`
//! at 8d1497d4, MIT, © 2026 T3 Tools Inc.; see THIRD-PARTY-NOTICES.md). Every colour
//! Candela keeps is written again as `#rrggbbaa`, so the page only ever gets that.
//!
//! [`harvest`] is the page engine's `harvest` (`web/js/theme/engine.js`) on the
//! service's side, step for step: colours under 0.85 alpha are left out, those
//! within OKLab ΔE 0.02 of one seen before count as that one, and a colour is a
//! syntax colour when one of its first six uses is a token, semantic, terminal or
//! chart colour. The service harvests when it imports, from the parts of a theme it
//! doesn't keep (token colours, every workbench key).

use std::collections::HashMap;

/// sRGB channels and alpha, each 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

/// The longest colour value read (T3 Code's `MAX_COLOR_VALUE_LENGTH`).
pub const MAX_VALUE: usize = 128;

/// A colour as VS Code writes it, or `None`.
pub fn parse(value: &str) -> Option<Rgba> {
    if value.len() > MAX_VALUE {
        return None;
    }
    let t = value.trim();
    if t.starts_with("color(") {
        return parse_function(t);
    }
    let hex = t.strip_prefix('#').unwrap_or(t);
    if !matches!(hex.len(), 3 | 4 | 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    // ASCII hex digits only, so every slice below is on a character boundary.
    let byte = |s: &str| u8::from_str_radix(s, 16).ok().map(f64::from);
    let channel = |i: usize| -> Option<f64> {
        if hex.len() <= 4 {
            byte(&hex[i..=i]).map(|d| d * 17.0 / 255.0)
        } else {
            byte(&hex[i * 2..i * 2 + 2]).map(|d| d / 255.0)
        }
    };
    Some(Rgba {
        r: channel(0)?,
        g: channel(1)?,
        b: channel(2)?,
        a: if hex.len() == 4 || hex.len() == 8 { channel(3)? } else { 1.0 },
    })
}

fn decode_gamma(v: f64) -> f64 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn encode_gamma(v: f64) -> f64 {
    let c = v.clamp(0.0, 1.0);
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// A number or a percentage, as CSS colour functions take them.
fn number(part: &str) -> Option<f64> {
    let v = match part.strip_suffix('%') {
        Some(p) => p.parse::<f64>().ok()? / 100.0,
        None => part.parse::<f64>().ok()?,
    };
    v.is_finite().then_some(v)
}

/// `color(srgb r g b [/ a])` or `color(display-p3 r g b [/ a])`.
fn parse_function(t: &str) -> Option<Rgba> {
    let inner = t.strip_prefix("color(")?.strip_suffix(')')?;
    if inner.contains(')') {
        return None;
    }
    let inner = inner.trim_start();
    let space_end = inner.find(char::is_whitespace)?;
    let space = inner[..space_end].to_ascii_lowercase();
    let body = &inner[space_end..];
    let (channels, alpha) = match body.split_once('/') {
        Some((c, a)) if !a.contains('/') => (c, Some(a.trim())),
        Some(_) => return None,
        None => (body, None),
    };
    let ch: Vec<f64> = channels.split_whitespace().map(number).collect::<Option<_>>()?;
    let [r, g, b] = ch[..] else { return None };
    let a = match alpha {
        Some(a) => number(a)?,
        None => 1.0,
    }
    .clamp(0.0, 1.0);
    match space.as_str() {
        "srgb" => Some(Rgba { r: r.clamp(0.0, 1.0), g: g.clamp(0.0, 1.0), b: b.clamp(0.0, 1.0), a }),
        "display-p3" => {
            let (lr, lg, lb) = (decode_gamma(r), decode_gamma(g), decode_gamma(b));
            Some(Rgba {
                r: encode_gamma(1.224_940_176_280_5 * lr - 0.224_940_176_280_5 * lg),
                g: encode_gamma(-0.042_056_961_239 * lr + 1.042_056_961_239 * lg),
                b: encode_gamma(-0.019_637_554_764_3 * lr - 0.078_636_065_501_2 * lg + 1.098_273_620_265_6 * lb),
                a,
            })
        }
        _ => None,
    }
}

fn byte(x: f64) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// `#rrggbbaa`, the form every kept colour is written in.
pub fn hex8(c: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b), byte(c.a))
}

/// `#rrggbb`, alpha left out (palette colours are opaque).
pub fn hex6(c: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b))
}

/// A colour as a kept value: `#rrggbbaa`, or `None` when it isn't one.
pub fn normalise(value: &str) -> Option<String> {
    parse(value).map(hex8)
}

/// Whether `value` is a colour as Candela keeps them: `#` and 8 lowercase hex digits.
#[cfg(test)]
pub fn is_kept(value: &str) -> bool {
    value.len() == 9
        && value.starts_with('#')
        && value[1..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// WCAG relative luminance.
pub fn luminance(c: Rgba) -> f64 {
    0.2126 * decode_gamma(c.r) + 0.7152 * decode_gamma(c.g) + 0.0722 * decode_gamma(c.b)
}

/// `oklch(L C h)` as browsers show it on an sRGB screen: OKLab (`a` and `b` from
/// the chroma and the hue in degrees), linear sRGB by the page engine's matrices
/// (`fromLab` in engine.js: Björn Ottosson's, which CSS Color 4 uses too), each
/// channel clipped to 0..1 (browsers clip a colour outside sRGB rather than map
/// it into the gamut), then the sRGB curve. [`hex6`] rounds it to 8 bits a
/// channel. T3 Code's themes write most colours this way (`t3.rs`).
pub fn from_oklch(l: f64, c: f64, h: f64) -> Rgba {
    let angle = h * std::f64::consts::PI / 180.0;
    let (a, b) = (c * angle.cos(), c * angle.sin());
    let lc = (l + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let mc = (l - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let sc = (l - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
    Rgba {
        r: encode_gamma(4.076_741_662_1 * lc - 3.307_711_591_3 * mc + 0.230_969_929_2 * sc),
        g: encode_gamma(-1.268_438_004_6 * lc + 2.609_757_401_1 * mc - 0.341_319_396_5 * sc),
        b: encode_gamma(-0.004_196_086_3 * lc - 0.703_418_614_7 * mc + 1.707_614_701 * sc),
        a: 1.0,
    }
}

/// OKLab, as the page engine computes it (`oklab` in engine.js).
fn oklab(c: Rgba) -> [f64; 3] {
    let (r, g, b) = (decode_gamma(c.r), decode_gamma(c.g), decode_gamma(c.b));
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
    ]
}

/// OKLCH: lightness 0 to 1, chroma, and hue in degrees, 0 to 360 (`lch` in engine.js).
pub fn oklch(c: Rgba) -> [f64; 3] {
    let [l, a, b] = oklab(c);
    [l, a.hypot(b), b.atan2(a).to_degrees().rem_euclid(360.0)]
}

/// A colour with alpha laid over an opaque one.
pub fn over(c: Rgba, ground: Rgba) -> Rgba {
    let laid = |top: f64, under: f64| top * c.a + under * (1.0 - c.a);
    Rgba { r: laid(c.r, ground.r), g: laid(c.g, ground.g), b: laid(c.b, ground.b), a: 1.0 }
}

/// A colour of the harvested palette: `{"hex", "count", "syntax"}`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Swatch {
    pub hex: String,
    pub count: u32,
    pub syntax: bool,
}

/// The most colours a palette keeps.
pub const MAX_PALETTE: usize = 512;
/// Colours closer than this in OKLab count as one.
const SAME: f64 = 0.02;
/// Fainter colours are layers over others, not colours of the theme.
const MIN_ALPHA: f64 = 0.85;
/// How many of a colour's uses decide whether it is a syntax colour.
const SOURCES_SEEN: usize = 6;

/// A use of a colour in a theme: the value, and whether that use colours code
/// (a token, semantic, terminal or chart colour).
pub struct Use<'a> {
    pub value: &'a str,
    pub syntax: bool,
}

/// The palette of a theme's colours, in the order they first appear. Past
/// [`MAX_PALETTE`] colours the most used ones are kept.
pub fn harvest<'a>(uses: impl IntoIterator<Item = Use<'a>>) -> Vec<Swatch> {
    struct Group {
        color: Rgba,
        lab: [f64; 3],
        count: u32,
        seen: usize,
        syntax: bool,
    }
    let mut groups: Vec<Group> = Vec::new();
    // The groups by OKLab cube of SAME's size: a group near a colour is in the
    // colour's cube or one next to it, so a colour is only compared with a few
    // groups, however many colours a theme has.
    let mut cubes: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    for u in uses {
        let Some(c) = parse(u.value) else { continue };
        if c.a < MIN_ALPHA {
            continue;
        }
        let c = Rgba { a: 1.0, ..c };
        let lab = oklab(c);
        let cube = lab.map(|v| (v / SAME).floor() as i64);
        // The first group seen that is near, as if each were tried in turn.
        let mut near: Option<usize> = None;
        for d in 0..27 {
            let next = [cube[0] + d / 9 - 1, cube[1] + d / 3 % 3 - 1, cube[2] + d % 3 - 1];
            for &i in cubes.get(&next).into_iter().flatten() {
                let g = &groups[i].lab;
                let far = ((g[0] - lab[0]).powi(2) + (g[1] - lab[1]).powi(2) + (g[2] - lab[2]).powi(2)).sqrt();
                if far < SAME && near.is_none_or(|n| i < n) {
                    near = Some(i);
                }
            }
        }
        match near {
            Some(i) => {
                let g = &mut groups[i];
                g.count = g.count.saturating_add(1);
                if g.seen < SOURCES_SEEN {
                    g.seen += 1;
                    g.syntax |= u.syntax;
                }
            }
            None => {
                cubes.entry(cube).or_default().push(groups.len());
                groups.push(Group { color: c, lab, count: 1, seen: 1, syntax: u.syntax });
            }
        }
    }
    if groups.len() > MAX_PALETTE {
        let mut order: Vec<usize> = (0..groups.len()).collect();
        // Stable: equally used colours keep their order.
        order.sort_by_key(|&i| std::cmp::Reverse(groups[i].count));
        order.truncate(MAX_PALETTE);
        order.sort_unstable();
        let mut keep = vec![false; groups.len()];
        for i in order {
            keep[i] = true;
        }
        let mut i = 0;
        groups.retain(|_| {
            i += 1;
            keep[i - 1]
        });
    }
    groups
        .into_iter()
        .map(|g| Swatch { hex: hex6(g.color), count: g.count, syntax: g.syntax })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_parse_as_vs_code_writes_them() {
        assert_eq!(normalise("#abc").as_deref(), Some("#aabbccff"));
        assert_eq!(normalise("ABC8").as_deref(), Some("#aabbcc88"));
        assert_eq!(normalise(" #11223344 ").as_deref(), Some("#11223344"));
        assert_eq!(normalise("#0F1115").as_deref(), Some("#0f1115ff"));
        assert_eq!(normalise("color(srgb 1 0 0 / 50%)").as_deref(), Some("#ff000080"));
        assert_eq!(normalise("color(srgb 100% 0% 0%)").as_deref(), Some("#ff0000ff"));
        // Display P3's red is outside sRGB: clipped to it.
        assert_eq!(normalise("color(display-p3 1 0 0)").as_deref(), Some("#ff0000ff"));
        assert_eq!(normalise("color(display-p3 0.5 0.5 0.5)").as_deref(), Some("#808080ff"));
        for bad in [
            "", "#", "#12345", "#1234567", "#ggg", "red", "rgb(1 2 3)", "url(x)", "#abc;", "color(srgb 1 0)",
            "color(xyz 1 0 0)", "color(srgb 1 0 0 / 1 / 1)", "color(srgb 1 0 0))", "color(srgb a b c)",
            "color(srgb 1 0 0", "#ab\u{0}c",
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
        assert_eq!(parse(&format!("#{}", "a".repeat(200))), None);
        assert!(is_kept("#0f1115ff"));
        assert!(!is_kept("#0F1115FF") && !is_kept("#0f1115") && !is_kept("0f1115ffa"));
    }

    #[test]
    fn oklch_reads_as_browsers_show_it() {
        let hex = |l, c, h| hex6(from_oklch(l, c, h));
        // CSS Color 4's own examples: sRGB's red, green and blue, white and black.
        assert_eq!(hex(0.627_955, 0.257_683, 29.2339), "#ff0000");
        assert_eq!(hex(0.519_752, 0.176_858, 142.495), "#008000");
        assert_eq!(hex(0.452_014, 0.313_214, 264.052), "#0000ff");
        assert_eq!(hex(1.0, 0.0, 0.0), "#ffffff");
        assert_eq!(hex(0.0, 0.0, 0.0), "#000000");
        // As headless Chromium 141 paints them: T3 Chat's canvas, Ocean Dark's
        // accent and Grove Light's text, and colours outside sRGB, clipped channel by
        // channel (T3 Chat Light's search match among them).
        assert_eq!(hex(0.982_446, 0.010_114, 325.653), "#fdf7fd");
        assert_eq!(hex(0.793_363, 0.105_022, 199.893), "#5bd0d6");
        assert_eq!(hex(0.222_003, 0.034_79, 328.979), "#241523");
        assert_eq!(hex(0.915, 0.11, 85.0), "#ffde8b");
        assert_eq!(hex(0.7, 0.4, 150.0), "#00d600");
        assert_eq!(hex(0.5, 0.3, 300.0), "#8500ef");
        assert_eq!(hex(0.9, 0.3, 100.0), "#ffdb00");
    }

    #[test]
    fn the_harvest_merges_near_colours_and_marks_syntax_colours() {
        let uses = [
            ("#282a36", false),
            ("#282a37", false), // within ΔE 0.02 of the first: counted as it
            ("#ff79c6", false),
            ("#ff79c640", true), // too faint
            ("#50fa7b", true),
            ("nonsense", true),
        ];
        let p = harvest(uses.iter().map(|&(value, syntax)| Use { value, syntax }));
        assert_eq!(
            p,
            [
                Swatch { hex: "#282a36".into(), count: 2, syntax: false },
                Swatch { hex: "#ff79c6".into(), count: 1, syntax: false },
                Swatch { hex: "#50fa7b".into(), count: 1, syntax: true },
            ]
        );
        // Only a colour's first six uses decide whether it colours code.
        let late: Vec<(String, bool)> = (0..7).map(|i| ("#123456".to_string(), i == 6)).collect();
        let p = harvest(late.iter().map(|(v, s)| Use { value: v, syntax: *s }));
        assert_eq!(p, [Swatch { hex: "#123456".into(), count: 7, syntax: false }]);
    }

    #[test]
    fn a_huge_palette_keeps_the_most_used_colours_in_order() {
        // 600 colours, each farther than ΔE 0.03 from all before it.
        let mut values: Vec<String> = Vec::new();
        let mut labs: Vec<[f64; 3]> = Vec::new();
        'grid: for r in (0..=255u32).step_by(15) {
            for g in (0..=255u32).step_by(15) {
                for b in (0..=255u32).step_by(15) {
                    let hex = format!("#{r:02x}{g:02x}{b:02x}");
                    let lab = oklab(parse(&hex).unwrap());
                    if labs.iter().all(|o| (0..3).map(|k| (o[k] - lab[k]).powi(2)).sum::<f64>().sqrt() > 0.03) {
                        values.push(hex);
                        labs.push(lab);
                        if values.len() == 600 {
                            break 'grid;
                        }
                    }
                }
            }
        }
        assert_eq!(values.len(), 600);
        values.push(values[599].clone());
        let p = harvest(values.iter().map(|v| Use { value: v, syntax: false }));
        assert_eq!(p.len(), MAX_PALETTE);
        // The colour used twice, and the first 511 used once, in their order.
        let kept: Vec<&str> = p.iter().map(|s| s.hex.as_str()).collect();
        let mut expected: Vec<&str> = values[..MAX_PALETTE - 1].iter().map(String::as_str).collect();
        expected.push(&values[599]);
        assert_eq!(kept, expected);
        assert_eq!(p[MAX_PALETTE - 1].count, 2);
    }

    #[test]
    fn the_harvest_finds_the_first_near_group_as_a_plain_search_would() {
        // Colours on a fine grid, many near each other and across cube edges.
        let mut values: Vec<String> = Vec::new();
        for r in (0..=255u32).step_by(5) {
            for g in (0..=255u32).step_by(25) {
                for b in (0..=255u32).step_by(25) {
                    values.push(format!("#{r:02x}{g:02x}{b:02x}"));
                }
            }
        }
        let p = harvest(values.iter().map(|v| Use { value: v, syntax: false }));
        // The plain search: each colour against every group, in order.
        let mut plain: Vec<([f64; 3], String, u32)> = Vec::new();
        for v in &values {
            let lab = oklab(parse(v).unwrap());
            match plain.iter_mut().find(|(o, ..)| (0..3).map(|k| (o[k] - lab[k]).powi(2)).sum::<f64>().sqrt() < SAME) {
                Some(g) => g.2 += 1,
                None => plain.push((lab, v.clone(), 1)),
            }
        }
        assert!(plain.len() > MAX_PALETTE, "the grid makes more groups than the palette keeps");
        let mut order: Vec<usize> = (0..plain.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(plain[i].2));
        order.truncate(MAX_PALETTE);
        order.sort_unstable();
        let expected: Vec<(String, u32)> = order.iter().map(|&i| (plain[i].1.clone(), plain[i].2)).collect();
        let got: Vec<(String, u32)> = p.iter().map(|s| (s.hex.clone(), s.count)).collect();
        assert_eq!(got, expected);
    }
}
