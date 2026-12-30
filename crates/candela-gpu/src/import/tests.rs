//! The description's golden examples (section 13), built as synthetic files
//! from the values it gives, and the checks of section 5.3.

use super::afterburner::{self, SetRead, file_card, is_card_file};
use super::translate::{Card, Shape, StockPoint, TWEAK_CURVE, afterburner as translate, gpu_tweak as translate_tweak};
use super::tweak;
use crate::fake::{FakeGpu, FakeValue};
use crate::model::{CardBases, GpuReading, NO_LIMIT, Pci, Setting, Values, Vendor};

/// A point as (mV, base MHz, offset MHz).
type P = (f64, f64, f64);

/// A `VFCurve` value: version, the points in use, other slots after them
/// (leftovers of another card), and the trailing block's count (4.3).
fn block(version: u32, points: &[P], leftovers: &[P], trailing: u32, last: Option<u32>) -> String {
    let len = if version == 0x0002_0001 { 3228 } else { 3224 };
    let mut b = vec![0u8; len];
    let put = |b: &mut Vec<u8>, at: usize, w: u32| b[at..at + 4].copy_from_slice(&w.to_le_bytes());
    put(&mut b, 0, version);
    put(&mut b, 4, points.len() as u32);
    for (n, (mv, base, off)) in points.iter().chain(leftovers).enumerate() {
        let at = 12 + 12 * n;
        put(&mut b, at, (*mv as f32).to_bits());
        put(&mut b, at + 4, (*base as f32).to_bits());
        put(&mut b, at + 8, (*off as f32).to_bits());
    }
    put(&mut b, 3156, trailing);
    if let Some(w) = last {
        put(&mut b, 3224, w);
    }
    b.iter().map(|x| format!("{x:02X}")).collect()
}

fn nv_block(points: &[P]) -> String {
    block(0x0002_0000, points, &[], 0, None)
}

/// A card file's text from its sections, LF line ends as Afterburner writes.
fn file(sections: &[(&str, Vec<(&str, String)>)]) -> Vec<u8> {
    let mut s = String::new();
    for (name, keys) in sections {
        s.push_str(&format!("[{name}]\n"));
        for (k, v) in keys {
            s.push_str(&format!("{k}={v}\n"));
        }
    }
    s.into_bytes()
}

fn kv(pairs: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
    pairs.iter().map(|(k, v)| (*k, v.to_string())).collect()
}

/// `kv` plus a curve.
fn with_curve(pairs: &[(&'static str, &str)], curve: String) -> Vec<(&'static str, String)> {
    let mut out = kv(pairs);
    out.push(("VFCurve", curve));
    out
}

fn parse(bytes: &[u8], vendor: Vendor) -> afterburner::CardFile {
    afterburner::parse(bytes, vendor).expect("a text file")
}

fn card(gpu: &GpuReading) -> Card<'_> {
    Card {
        gpu,
        stock_curve: None,
    }
}

/// An NVIDIA card like the fake RTX 5090, with its core clock limit's span
/// ending at `top` (the stock top clock) and power limits up to `max_w`.
fn nvidia(top: f64, max_w: f64) -> GpuReading {
    let mut g = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX");
    g.power = FakeValue::new(575.0, 400.0, max_w, 1.0);
    if let Some(v) = g.value_mut(Setting::CoreClockMax) {
        *v = FakeValue {
            unreported: true,
            current: NO_LIMIT,
            ..FakeValue::new(top, 240.0, top, 1.0)
        };
    }
    g.reading()
}

fn voltages_6_25(n: usize) -> Vec<f64> {
    (0..n).map(|i| 450.0 + 6.25 * i as f64).collect()
}

/// G1's stock clocks by point (127 points).
fn g1_bases() -> Vec<f64> {
    let runs: &[(usize, f64)] = &[
        (14, 210.0), (15, 225.0), (16, 270.0), (17, 300.0), (18, 345.0), (19, 390.0), (20, 420.0),
        (21, 465.0), (22, 510.0), (23, 555.0), (24, 585.0), (25, 630.0), (26, 675.0), (27, 705.0),
        (28, 750.0), (29, 795.0), (30, 825.0), (31, 870.0), (32, 915.0), (33, 945.0), (34, 990.0),
        (35, 1020.0), (36, 1065.0), (37, 1095.0), (38, 1140.0), (39, 1170.0), (40, 1200.0),
        (41, 1215.0), (42, 1245.0), (43, 1260.0), (44, 1275.0), (45, 1305.0), (46, 1320.0),
        (47, 1350.0), (48, 1365.0), (49, 1380.0), (50, 1395.0), (51, 1425.0), (52, 1440.0),
        (53, 1455.0), (54, 1470.0), (55, 1500.0), (56, 1515.0), (57, 1530.0), (58, 1545.0),
        (59, 1560.0), (60, 1575.0), (61, 1590.0), (62, 1605.0), (63, 1620.0), (64, 1635.0),
        (66, 1665.0), (67, 1680.0), (68, 1695.0), (69, 1710.0), (70, 1725.0), (71, 1740.0),
        (72, 1755.0), (73, 1770.0), (74, 1785.0), (76, 1800.0), (77, 1815.0), (78, 1830.0),
        (80, 1845.0), (81, 1860.0), (82, 1875.0), (84, 1890.0), (85, 1905.0), (87, 1920.0),
        (89, 1935.0), (91, 1950.0), (93, 1965.0), (95, 1980.0), (97, 1995.0), (100, 2010.0),
        (103, 2025.0), (107, 2040.0), (118, 2055.0), (126, 2070.0),
    ];
    let mut out = Vec::new();
    for (last, clock) in runs {
        while out.len() <= *last {
            out.push(*clock);
        }
    }
    assert_eq!(out.len(), 127);
    out
}

/// G1's undervolt set: stock to 67, +180 at 68 (875 mV), then 1875 flat.
fn g1_undervolt() -> Vec<P> {
    voltages_6_25(127)
        .into_iter()
        .zip(g1_bases())
        .enumerate()
        .map(|(n, (mv, base))| {
            let off = match n {
                0..=67 => 0.0,
                68 => 180.0,
                _ => 1875.0 - base,
            };
            (mv, base, off)
        })
        .collect()
}

fn g1_file() -> Vec<u8> {
    let set = |curve: String| {
        with_curve(
            &[
                ("Format", "2"),
                ("PowerLimit", "100"),
                ("ThermalPrioritize", "0"),
                ("CoreClkBoost", "0"),
                ("MemClkBoost", "0"),
                ("FanMode", "1"),
                ("FanSpeed", "30"),
                ("CoreVoltageBoost", "0"),
            ],
            curve,
        )
    };
    let curve = block(0x0002_0000, &g1_undervolt(), &[], 3, None);
    file(&[
        ("Startup", set(curve.clone())),
        ("Defaults", kv(&[("Format", "2")])),
        ("Profile1", set(curve)),
        ("Settings", kv(&[("CaptureDefaults", "0")])),
    ])
}

#[test]
fn g1_block_bytes_are_the_descriptions() {
    let hex = block(0x0002_0000, &g1_undervolt(), &[], 3, None);
    assert_eq!(hex.len(), 6448);
    let at = |offset: usize, len: usize| hex[offset * 2..(offset + len) * 2].to_string();
    assert_eq!(at(0, 4), "00000200");
    assert_eq!(at(4, 4), "7F000000");
    assert_eq!(at(8, 4), "00000000");
    assert_eq!(at(12, 12), "0000E1430000524300000000");
    assert_eq!(at(828, 12), "00C05A4400E0D34400003443");
    assert_eq!(at(1524, 12), "00B09A4400600145000043C3");
    assert_eq!(at(3156, 4), "03000000");
    let c = afterburner::curve(&hex, Vendor::Nvidia).unwrap();
    assert_eq!(c.points.len(), 127);
    assert_eq!((c.points[68].mv, c.points[68].base, c.points[68].offset), (875.0, 1695.0, 180.0));
    assert_eq!(c.points[126].offset, -195.0);
}

/// G1: flattened at 1875 MHz from 875 mV; stock from the set's own bases (the
/// file's Defaults holds nothing), and from the card's table the same.
#[test]
fn g1_flattened_at_stock_below_the_knee() {
    let gpu = nvidia(2130.0, 600.0);
    let f = parse(&g1_file(), Vendor::Nvidia);
    assert_eq!(f.set("Defaults"), Some(&SetRead::Empty));
    let table: Vec<StockPoint> = voltages_6_25(127)
        .into_iter()
        .zip(g1_bases())
        .map(|(mv, mhz)| StockPoint { mv, mhz })
        .collect();
    for (stock_curve, from) in [(None, "this set's own stock clocks"), (Some(table.as_slice()), "this card's stock curve")] {
        let t = translate(&f, "Startup", Card { gpu: &gpu, stock_curve });
        assert!(t.importable(), "{t:?}");
        assert_eq!(t.values.core_clock_max_mhz, Some(1875.0));
        assert_eq!(t.values.core_offset_mhz, Some(180.0));
        assert_eq!(t.values.mem_offset_mhz, Some(0.0));
        assert_eq!(t.values.power_limit_w, Some(575.0), "100 % of the default");
        assert_eq!(t.values.temp_target_c, None);
        let c = t.curve.as_ref().unwrap();
        assert_eq!(c.shape, Shape::Flattened);
        assert_eq!((c.flat_mhz, c.knee_mv, c.stock_at_knee_mhz), (Some(1875.0), Some(875.0), Some(1695.0)));
        assert_eq!(c.stock_from.as_deref(), Some(from));
        assert_eq!(c.faster_below.unwrap().mhz, 180.0);
        assert_eq!(c.least_below.unwrap().mhz, 180.0, "every counting point below 875 mV");
        assert!(c.warning.as_ref().unwrap().contains("faster"), "{c:?}");
        assert!(t.skipped.iter().any(|s| s.what.starts_with("fan settings")), "{:?}", t.skipped);
        assert!(!t.skipped.iter().any(|s| s.what.contains("voltage")), "a boost of 0 isn't listed");
    }
    let p1 = translate(&f, "Profile1", card(&gpu));
    assert_eq!(p1.values, translate(&f, "Startup", card(&gpu)).values);
}

/// G2's stock (the Defaults set): G1's clocks 90 MHz lower, top 1950.
fn g2_stock() -> Vec<f64> {
    g1_bases().iter().map(|b| (b - 90.0).clamp(210.0, 1950.0)).collect()
}

/// G2's undervolt: −500 everywhere, the knee at 900 mV (point 72) raised to
/// `plateau` on base `knee_base`, the points above on base `plateau + 500`.
fn g2_set(plateau: f64, knee_base: f64) -> Vec<P> {
    let s = g2_stock();
    voltages_6_25(127)
        .into_iter()
        .enumerate()
        .map(|(n, mv)| match n {
            26 => (mv, 560.0, -500.0),
            64 => (mv, 1895.0, -500.0),
            71 => (mv, plateau + 440.0, -500.0),
            72 => (mv, knee_base, plateau - knee_base),
            73.. => (mv, plateau + 500.0, -500.0),
            _ => (mv, s[n], -500.0),
        })
        .collect()
}

fn g2_file() -> Vec<u8> {
    let stock: Vec<P> = voltages_6_25(127).into_iter().zip(g2_stock()).map(|(mv, b)| (mv, b, 0.0)).collect();
    let keys = |plateau: f64, knee: f64| {
        with_curve(
            &[
                ("Format", "2"),
                ("PowerLimit", "90"),
                ("ThermalLimit", "70"),
                ("ThermalPrioritize", "1"),
                ("CoreClkBoost", "-500000"),
                ("MemClkBoost", "1000000"),
                ("FanMode", "1"),
                ("FanSpeed", "30"),
                ("CoreVoltageBoost", "0"),
            ],
            nv_block(&g2_set(plateau, knee)),
        )
    };
    file(&[
        ("Defaults", with_curve(&[("Format", "2"), ("PowerLimit", "100"), ("CoreClkBoost", "0")], nv_block(&stock))),
        ("Startup", keys(1875.0, 1665.0)),
        ("Profile1", keys(1845.0, 1635.0)),
    ])
}

/// G2: lowered by 500 then one point raised; stock from Defaults (the set's
/// own bases fail: above the top, and falling).
#[test]
fn g2_lowered_then_one_point_raised() {
    let gpu = nvidia(1950.0, 600.0);
    let f = parse(&g2_file(), Vendor::Nvidia);
    let t = translate(&f, "Startup", card(&gpu));
    assert!(t.importable(), "{t:?}");
    assert_eq!(t.values.core_clock_max_mhz, Some(1875.0));
    assert_eq!(t.values.core_offset_mhz, Some(210.0));
    assert_eq!(t.values.mem_offset_mhz, Some(2000.0));
    assert_eq!(t.values.power_limit_w, Some(518.0), "90 % of 575 W");
    assert_eq!(t.values.temp_target_c, Some(70.0));
    let c = t.curve.as_ref().unwrap();
    assert_eq!((c.knee_mv, c.stock_at_knee_mhz), (Some(900.0), Some(1665.0)));
    assert_eq!(c.stock_from.as_deref(), Some("the stock copy in the file's Defaults set"));
    assert_eq!(c.faster_below, Some(super::Gap { mhz: 735.0, mv: 612.5 }));
    assert_eq!(c.least_below, Some(super::Gap { mhz: 45.0, mv: 893.75 }));
    let p1 = translate(&f, "Profile1", card(&gpu));
    assert_eq!(p1.values.core_clock_max_mhz, Some(1845.0));
    assert_eq!(p1.values.core_offset_mhz, Some(180.0), "30 MHz of drift against Defaults");
}

fn g3_name() -> &'static str {
    "VEN_10DE&DEV_2204&SUBSYS_39873842&REV_A1&BUS_10&DEV_0&FN_0.cfg"
}

/// G3: plain offsets; the start-up set is empty and not offered.
#[test]
fn g3_plain_offsets_and_start_up_off() {
    let gpu = nvidia(2130.0, 600.0);
    let mut bases = g1_bases();
    bases.push(2070.0);
    let curve = |off: f64, drift: f64| {
        nv_block(&voltages_6_25(128).into_iter().zip(&bases).map(|(mv, b)| (mv, b - drift, off)).collect::<Vec<_>>())
    };
    let bytes = file(&[
        ("Startup", kv(&[("Format", "2"), ("PowerLimit", ""), ("CoreClkBoost", ""), ("VFCurve", "")])),
        ("Profile1", with_curve(&[("Format", "2"), ("PowerLimit", "100"), ("ThermalLimit", ""), ("CoreClkBoost", "0"), ("MemClkBoost", "0"), ("FanMode", "1"), ("FanSpeed", "25")], curve(0.0, 0.0))),
        ("Profile2", with_curve(&[("Format", "2"), ("PowerLimit", "80"), ("ThermalLimit", "75"), ("CoreClkBoost", "-350000"), ("MemClkBoost", "600000"), ("FanMode", "0"), ("FanSpeed", "80"), ("FanMode2", ""), ("FanSpeed2", "")], curve(-350.0, 10.0))),
    ]);
    let f = parse(&bytes, Vendor::Nvidia);
    assert_eq!(f.set("Startup"), Some(&SetRead::Empty));
    assert!(!translate(&f, "Startup", card(&gpu)).importable());
    let t = translate(&f, "Profile2", card(&gpu));
    assert_eq!(t.values.core_offset_mhz, Some(-350.0));
    assert_eq!(t.values.core_clock_max_mhz, Some(NO_LIMIT), "explicitly no limit");
    assert_eq!(t.values.mem_offset_mhz, Some(1200.0));
    assert_eq!(t.values.power_limit_w, Some(460.0));
    assert_eq!(t.values.temp_target_c, Some(75.0));
    assert_eq!(t.curve.as_ref().unwrap().shape, Shape::Uniform);
    let fans = t.skipped.iter().find(|s| s.what.starts_with("fan settings")).unwrap();
    assert!(fans.what.contains("FanMode=0") && fans.what.contains("FanSpeed=80") && !fans.what.contains("FanMode2"), "{fans:?}");
    let json = serde_json::to_value(&t.values).unwrap();
    assert_eq!(json["core_clock_max_mhz"], serde_json::Value::Null);
    let p1 = translate(&f, "Profile1", card(&gpu));
    assert_eq!(p1.values.core_offset_mhz, Some(0.0));
    assert_eq!(p1.values.mem_offset_mhz, Some(0.0));
    assert_eq!(p1.values.power_limit_w, Some(575.0));
    assert_eq!(p1.values.temp_target_c, None);
    // Matching: BUS_10 is decimal, Candela's "0a:00.0".
    let fc = file_card(g3_name()).unwrap();
    let pci = Pci {
        bus: 0x0a,
        device: 0,
        function: 0,
        vendor: 0x10DE,
        device_id: 0x2204,
        subsystem_vendor: 0x3842,
        subsystem_device: 0x3987,
    };
    assert!(fc.same_ids(&pci) && fc.same_place(&pci));
    assert_eq!(serde_json::to_value(pci).unwrap()["address"], "0a:00.0");
    assert!(!fc.same_place(&Pci { bus: 0x10, ..pci }), "BUS_10 isn't bus 0x10");
}

/// G4: slots after the point count hold another card's P-states: ignored.
#[test]
fn g4_leftovers_after_the_count_are_ignored() {
    let gpu = nvidia(2130.0, 600.0);
    let mut bases = g1_bases();
    bases.push(2070.0);
    let points: Vec<P> = voltages_6_25(128).into_iter().zip(bases).map(|(mv, b)| (mv, b, -300.0)).collect();
    let leftovers = [(700.0, 214.0, 0.0), (800.0, 551.0, 0.0), (800.0, 734.0, 0.0), (900.0, 980.0, 0.0), (950.0, 1000.0, 0.0), (1000.0, 1020.0, 0.0), (1050.0, 1046.0, 0.0), (1100.0, 1071.0, 0.0)];
    let bytes = file(&[(
        "Profile1",
        with_curve(
            &[("Format", "2"), ("PowerLimit", "70"), ("CoreClkBoost", "-300000"), ("MemClkBoost", "1000000"), ("FanMode", "0"), ("FanSpeed", "100")],
            block(0x0002_0000, &points, &leftovers, 0, None),
        ),
    )]);
    let f = parse(&bytes, Vendor::Nvidia);
    let t = translate(&f, "Profile1", card(&gpu));
    assert_eq!(t.values.core_offset_mhz, Some(-300.0));
    assert_eq!(t.values.core_clock_max_mhz, Some(NO_LIMIT));
    assert_eq!(t.values.mem_offset_mhz, Some(2000.0));
    assert_eq!(t.values.power_limit_w, Some(403.0), "70 % of 575 W");
    assert!(t.skipped.iter().any(|s| s.what.starts_with("fan settings")));
}

/// G5's grid: 10 mV steps to 640 mV, 5 mV to 1110, 10 mV to 1240.
fn g5_volts() -> Vec<f64> {
    let mut v = vec![450.0];
    for i in 1..127 {
        let step = if i <= 19 || i > 113 { 10.0 } else { 5.0 };
        v.push(v[i - 1] + step);
    }
    v
}

fn g5_stock() -> Vec<f64> {
    (0..127)
        .map(|i| match i {
            0..=19 => 210.0,
            20..=76 => 520.0 + (2460.0 - 520.0) * (i - 20) as f64 / 56.0,
            _ => 2460.0 + (3135.0 - 2460.0) * (i - 76) as f64 / 50.0,
        })
        .collect()
}

/// G5: flattened with −2500 above the knee; stock from the Profile3 snapshot.
#[test]
fn g5_flattened_with_a_far_base_above_the_knee() {
    let gpu = nvidia(3135.0, 700.0);
    let v = g5_volts();
    assert_eq!((v[29], v[30], v[76], v[126]), (690.0, 695.0, 925.0, 1240.0));
    let s = g5_stock();
    let undervolt: Vec<P> = (0..127)
        .map(|i| match i {
            0..=29 => (v[i], s[i], 0.0),
            30..=75 => (v[i], s[i] - 6.0, 478.0),
            76 => (v[i], 2454.0, 576.0),
            _ => (v[i], 5530.0, -2500.0),
        })
        .collect();
    let stock: Vec<P> = (0..127).map(|i| (v[i], s[i], 0.0)).collect();
    let set = |mem: &str| with_curve(&[("Format", "2"), ("PowerLimit", "111"), ("CoreClkBoost", "-502296"), ("MemClkBoost", mem), ("FanMode", "1"), ("FanSpeed", "30")], nv_block(&undervolt));
    let bytes = file(&[
        ("Profile1", set("0")),
        ("Profile2", set("2500000")),
        ("Profile3", with_curve(&[("Format", "2"), ("PowerLimit", "100"), ("CoreClkBoost", "0")], nv_block(&stock))),
    ]);
    let f = parse(&bytes, Vendor::Nvidia);
    let t = translate(&f, "Profile1", card(&gpu));
    assert!(t.importable(), "{t:?}");
    assert_eq!(t.values.core_clock_max_mhz, Some(3030.0));
    assert_eq!(t.values.core_offset_mhz, Some(570.0), "the file's own knee says +576: 6 MHz of drift");
    assert_eq!(t.values.power_limit_w, Some(638.0), "111 % of 575 W");
    let c = t.curve.as_ref().unwrap();
    assert_eq!(c.knee_mv, Some(925.0));
    assert_eq!(c.stock_from.as_deref(), Some("the stock copy in the file's Profile3 set"));
    assert_eq!(c.faster_below.unwrap().mhz, 570.0, "where the file left stock");
    assert!((c.least_below.unwrap().mhz - 98.0).abs() < 0.01, "{c:?}");
    assert!(!t.notes.iter().any(|n| n.contains("overclock")), "3030 is below the stock top");
    let p2 = translate(&f, "Profile2", card(&gpu));
    let mem = p2.skipped.iter().find(|s| s.what.starts_with("memory clock offset")).unwrap();
    assert!(mem.what.contains("5000") && mem.why.contains("above this card's maximum"), "{mem:?}");
    assert_eq!(p2.values.mem_offset_mhz, None, "refused, never clamped");
}

fn g6_file(stock_top: f64) -> (Vec<u8>, Vec<f64>) {
    let s: Vec<f64> = g1_bases().iter().map(|b| b.min(stock_top)).collect();
    let v = voltages_6_25(127);
    assert_eq!(v[78], 937.5);
    let startup: Vec<P> = (0..127)
        .map(|i| match i {
            0..=77 => (v[i], s[i].min(1755.0), 0.0),
            78 => (v[i], 1770.0, 0.0),
            _ => (v[i], 2045.0, -275.0),
        })
        .collect();
    let scanner: Vec<P> = (0..127).map(|i| (v[i], s[i] + 3.0, (i as f64 * 1.3).min(165.0))).collect();
    let keys = &[("Format", "2"), ("PowerLimit", "100"), ("CoreClkBoost", "-275000"), ("MemClkBoost", "500000")];
    let bytes = file(&[
        ("Startup", with_curve(keys, nv_block(&startup))),
        ("Profile1", with_curve(keys, nv_block(&startup))),
        ("Defaults", with_curve(&[("Format", "2"), ("PowerLimit", "110"), ("CoreClkBoost", "165000"), ("MemClkBoost", "200000")], nv_block(&scanner))),
    ]);
    (bytes, s)
}

/// G6: no stock in the file: only memory and power without the card's
/// table; with it, offset 1770 − s(V).
#[test]
fn g6_no_stock_in_the_file_needs_the_cards_curve() {
    let gpu = nvidia(2025.0, 600.0);
    let (bytes, s) = g6_file(2025.0);
    let f = parse(&bytes, Vendor::Nvidia);
    let t = translate(&f, "Startup", card(&gpu));
    assert_eq!(t.values.mem_offset_mhz, Some(1000.0));
    assert_eq!(t.values.power_limit_w, Some(575.0));
    assert_eq!((t.values.core_offset_mhz, t.values.core_clock_max_mhz), (None, None));
    let curve = t.skipped.iter().find(|x| x.what.contains("from the curve")).unwrap();
    assert!(curve.why.contains("stock curve"), "{curve:?}");
    let table: Vec<StockPoint> = voltages_6_25(127).into_iter().zip(s.iter()).map(|(mv, mhz)| StockPoint { mv, mhz: *mhz }).collect();
    let t = translate(&f, "Startup", Card { gpu: &gpu, stock_curve: Some(&table) });
    assert_eq!(t.values.core_clock_max_mhz, Some(1770.0));
    assert_eq!(t.values.core_offset_mhz, Some(1770.0 - s[78]));
    // A table of another card (other voltages) gives no curve value.
    let other: Vec<StockPoint> = table.iter().map(|p| StockPoint { mv: p.mv + 5.0, mhz: p.mhz }).collect();
    let t = translate(&f, "Startup", Card { gpu: &gpu, stock_curve: Some(&other) });
    assert_eq!(t.values.core_offset_mhz, None);
    assert!(t.skipped.iter().any(|x| x.why.contains("another card")), "{:?}", t.skipped);
}

/// G7: layout 0x00020001 (3228 bytes), start-up on, +95 on every point.
#[test]
fn g7_newer_layout_start_up_on() {
    let gpu = nvidia(3090.0, 600.0);
    let v = g5_volts();
    let points: Vec<P> = (0..127).map(|i| (v[i], 900.0 + 15.0 * i as f64, 95.0)).collect();
    let curve = block(0x0002_0001, &points, &[], 0, Some(45));
    assert_eq!(curve.len(), 6456);
    let set = |mem: &str| with_curve(&[("Format", "2"), ("PowerLimit", "100"), ("CoreClkBoost", "95000"), ("MemClkBoost", mem), ("FanMode", "1"), ("FanSpeed", "30"), ("CoreVoltageBoost", "0")], curve.clone());
    let bytes = file(&[("Startup", set("200000")), ("Profile1", set("200000")), ("Profile2", set("400000")), ("Profile3", set("600000"))]);
    let f = parse(&bytes, Vendor::Nvidia);
    for (section, mem) in [("Startup", 400.0), ("Profile1", 400.0), ("Profile2", 800.0), ("Profile3", 1200.0)] {
        let t = translate(&f, section, card(&gpu));
        assert_eq!(t.values.core_offset_mhz, Some(95.0), "{section}");
        assert_eq!(t.values.core_clock_max_mhz, Some(NO_LIMIT));
        assert_eq!(t.values.mem_offset_mhz, Some(mem));
        assert_eq!(t.values.power_limit_w, Some(575.0));
    }
    let fc = file_card("VEN_10DE&DEV_2F04&SUBSYS_89E61043&REV_A1&BUS_11&DEV_0&FN_0.cfg").unwrap();
    assert_eq!((fc.bus, fc.subsystem_vendor, fc.subsystem_device), (11, 0x1043, 0x89E6));
}

fn g8_file() -> Vec<u8> {
    file(&[
        ("Startup", kv(&[("Format", "2"), ("PowerLimit", ""), ("CoreClkBoost", "")])),
        ("Profile1", kv(&[("Format", "2"), ("PowerLimit", "103"), ("ThermalPrioritize", "0"), ("CoreClkBoost", "407000"), ("MemClkBoost", "0"), ("FanMode", "1"), ("FanSpeed", "25")])),
        ("Profile2", kv(&[("Format", "2"), ("PowerLimit", "100"), ("ThermalLimit", "79"), ("CoreClkBoost", "431000"), ("MemClkBoost", "139000"), ("FanMode", "1"), ("FanSpeed", "25")])),
        ("PreSuspendedMode", kv(&[("Format", "2"), ("PowerLimit", "")])),
    ])
}

/// G8: no curve key (Maxwell): the plain keys; a card that offers nothing
/// gets every value refused with the driver's reason.
#[test]
fn g8_no_curve_key() {
    let gpu = nvidia(3090.0, 600.0);
    let f = parse(&g8_file(), Vendor::Nvidia);
    let t = translate(&f, "Profile2", card(&gpu));
    assert_eq!(t.values.core_offset_mhz, Some(431.0));
    assert_eq!(t.values.mem_offset_mhz, Some(278.0));
    assert_eq!(t.values.power_limit_w, Some(575.0));
    assert_eq!(t.values.temp_target_c, Some(79.0));
    let mut maxwell = FakeGpu::nvidia("nvml:GPU-9", "NVIDIA GeForce GTX 970");
    let why = "Not Supported";
    maxwell.power = FakeValue::unsupported(why);
    maxwell.core = FakeValue::unsupported(why);
    maxwell.mem = FakeValue::unsupported(why);
    for (_, _, v) in &mut maxwell.extra {
        *v = FakeValue::unsupported(why);
    }
    let t = translate(&f, "Profile2", card(&maxwell.reading()));
    assert!(!t.importable());
    assert_eq!(t.values, Values::default());
    let refused: Vec<_> = t.skipped.iter().filter(|s| !s.what.starts_with("fan")).collect();
    assert_eq!(refused.len(), 4, "{refused:?}");
}

fn amd_card(voltage_default: f64) -> GpuReading {
    let mut g = FakeGpu::amd("adlx:1", "AMD Radeon RX 7800 XT");
    g.core = FakeValue::new(0.0, -500.0, 500.0, 1.0);
    g.mem = FakeValue::new(0.0, -500.0, 500.0, 1.0);
    if let Some(v) = g.value_mut(Setting::Voltage) {
        *v = FakeValue::new(voltage_default, 700.0, voltage_default, 5.0);
    }
    g.bases = CardBases {
        hardware_id: Some(r"PCI\VEN_1002&DEV_747E&SUBSYS_53261849&REV_C8\6&1A2B3C4D&0&00000019".into()),
        core_max_mhz: Some(2525.0),
        mem_max_mhz: Some(2438.0),
        ..CardBases::default()
    };
    g.reading()
}

/// G9: AMD's absolute keys as offsets from the driver's defaults.
#[test]
fn g9_amd_absolute_clocks_become_offsets() {
    let name = "VEN_1002&DEV_747E&SUBSYS_53261849&REV_C8&BUS_38&DEV_0&FN_0.cfg";
    let fc = file_card(name).unwrap();
    assert_eq!((fc.maker(), fc.bus), (Some(Vendor::Amd), 0x26));
    let gpu = amd_card(1150.0);
    assert!(fc.same_hardware_id(gpu.bases.hardware_id.as_deref().unwrap()));
    assert!(!fc.same_hardware_id(r"PCI\VEN_1002&DEV_747E&SUBSYS_12345678&REV_C8"));
    let curve = block(0x0002_0000, &[(700.0, 500.0, 0.0), (1080.0, 2590.0, 0.0)], &[(700.0, 500.0, 0.0), (1150.0, 2590.0, 0.0)], 0, None);
    let curve = {
        // Header word 8 = 0x200, as in the file.
        let mut c = curve;
        c.replace_range(16..24, "00020000");
        c
    };
    let set = |voltage: &str| with_curve(&[("Format", "2"), ("PowerLimit", "-10"), ("ThermalLimit", ""), ("CoreClk", "2590000"), ("MemClk", "2550000"), ("CoreVoltage", voltage), ("FanMode", "1"), ("FanSpeed", "82")], curve.clone());
    let bytes = file(&[
        ("Startup", set("1080")),
        ("Profile1", set("1200")),
        ("Defaults", kv(&[("Format", "2"), ("PowerLimit", "0"), ("CoreClk", "2525000"), ("MemClk", "2438000"), ("CoreVoltage", "1150")])),
    ]);
    let f = parse(&bytes, Vendor::Amd);
    let t = translate(&f, "Startup", card(&gpu));
    assert!(t.importable(), "{t:?}");
    assert_eq!(t.values.core_offset_mhz, Some(65.0));
    assert_eq!(t.values.mem_offset_mhz, Some(112.0));
    assert_eq!(t.values.voltage_mv, Some(1080.0));
    assert_eq!(t.values.power_limit_pct, Some(-10.0));
    assert!(t.skipped.iter().any(|s| s.what.starts_with("fan settings")));
    let up = translate(&f, "Profile1", card(&gpu));
    assert_eq!(up.values.voltage_mv, None, "never above stock");
    assert!(up.skipped.iter().any(|s| s.what == "core voltage 1200 mV" && s.why.contains("never raises")), "{:?}", up.skipped);
}

/// G10: a Polaris-class set is skipped, saying why.
#[test]
fn g10_polaris_is_skipped() {
    let points = [(700.0, 214.0, 0.0), (800.0, 551.0, 0.0), (850.0, 734.0, 0.0), (900.0, 980.0, 0.0), (950.0, 1000.0, 0.0), (1000.0, 1020.0, 0.0), (1050.0, 1046.0, 0.0), (1100.0, 1071.0, 0.0)];
    let bytes = file(&[("Profile1", with_curve(&[("Format", "2"), ("PowerLimit", "0"), ("CoreClk", "1071000"), ("MemClk", "1500000"), ("FanMode", "1"), ("FanSpeed", "49")], block(0x0002_0000, &points, &[], 0, None)))]);
    let f = parse(&bytes, Vendor::Amd);
    let t = translate(&f, "Profile1", card(&amd_card(1150.0)));
    assert!(!t.importable());
    assert!(t.refused.unwrap().contains("Polaris"));
}

/// G11's grid: 28 steps of 12.5 mV, 31 of 6.25, 20 of 12.5 (80 points).
fn g11_volts() -> Vec<f64> {
    let mut v = vec![450.0];
    for i in 1..80 {
        v.push(v[i - 1] + if (29..=59).contains(&i) { 6.25 } else { 12.5 });
    }
    v
}

/// G11: Pascal, flattened, but no clock limit in Candela: the curve is skipped.
#[test]
fn g11_pascal_has_no_clock_limit() {
    let v = g11_volts();
    assert_eq!((v[28], v[79]), (800.0, 1243.75));
    let s: Vec<f64> = (0..80)
        .map(|i| match i {
            0..=7 => 250.0,
            8..=28 => 600.0 + (1518.5 - 600.0) * (i - 8) as f64 / 20.0,
            _ => 1518.5 + (1911.0 - 1518.5) * (i - 28) as f64 / 51.0,
        })
        .collect();
    let startup: Vec<P> = (0..80)
        .map(|i| match i {
            0..=27 => (v[i], s[i], -400.0),
            28 => (v[i], 1507.0, 226.5),
            _ => (v[i], s[i], 1733.5 - s[i]),
        })
        .collect();
    let stock: Vec<P> = (0..80).map(|i| (v[i], s[i], 0.0)).collect();
    let bytes = file(&[
        ("Startup", with_curve(&[("Format", "2"), ("CoreClkBoost", "-400000"), ("CoreVoltageBoost", "0")], nv_block(&startup))),
        ("Defaults", with_curve(&[("Format", "2"), ("CoreClkBoost", "0")], nv_block(&stock))),
    ]);
    let f = parse(&bytes, Vendor::Nvidia);
    let mut pascal = FakeGpu::nvidia("nvml:GPU-2", "NVIDIA GeForce GTX 1080");
    if let Some(l) = pascal.value_mut(Setting::CoreClockMax) {
        *l = FakeValue::unsupported("Not Supported");
    }
    let t = translate(&f, "Startup", card(&pascal.reading()));
    let c = t.curve.as_ref().unwrap();
    assert_eq!((c.shape, c.flat_mhz, c.knee_mv, c.offset_mhz), (Shape::Flattened, Some(1733.5), Some(800.0), Some(215.0)));
    assert_eq!((t.values.core_offset_mhz, t.values.core_clock_max_mhz), (None, None));
    assert!(t.skipped.iter().any(|x| x.what.contains("flattened") && x.why.contains("core clock limit")), "{:?}", t.skipped);
    assert!(!t.importable(), "nothing else in the set");
}

/// G12: two offset levels, no flat top: the smallest raise over stock; the
/// drift between the stock copy and the set's own bases is named.
#[test]
fn g12_two_offset_levels() {
    let gpu = nvidia(2610.0, 600.0);
    let v: Vec<f64> = (0..127).map(|i| 450.0 + 5.0 * i as f64).collect();
    assert_eq!((v[14], v[108], v[113], v[114]), (520.0, 990.0, 1015.0, 1020.0));
    let s: Vec<f64> = (0..127).map(|i| if i < 14 { 210.0 } else { 500.0 + 2110.0 * (i - 14) as f64 / 112.0 }).collect();
    let drift = |i: usize| match i {
        0..=13 => 0.0,
        14..=107 => 63.0 - 120.0 * (i - 14) as f64 / 94.0,
        _ => -57.0,
    };
    let set: Vec<P> = (0..127).map(|i| (v[i], s[i] + drift(i), if v[i] <= 1015.0 { 237.0 } else { 252.0 })).collect();
    let stock: Vec<P> = (0..127).map(|i| (v[i], s[i], 0.0)).collect();
    let bytes = file(&[
        ("Startup", with_curve(&[("Format", "2"), ("CoreClkBoost", "252000"), ("MemClkBoost", "347000")], nv_block(&set))),
        ("Defaults", with_curve(&[("Format", "2"), ("CoreClkBoost", "0")], nv_block(&stock))),
    ]);
    let f = parse(&bytes, Vendor::Nvidia);
    let t = translate(&f, "Startup", card(&gpu));
    let c = t.curve.as_ref().unwrap();
    assert_eq!(c.shape, Shape::Shaped);
    assert_eq!(t.values.core_offset_mhz, Some(180.0));
    assert_eq!(t.values.core_clock_max_mhz, Some(NO_LIMIT));
    let best = c.best_mhz.unwrap();
    assert!((best.mhz - 300.0).abs() < 0.01 && best.mv == 520.0, "{best:?}");
    assert!(t.notes.iter().any(|n| n.contains("differ by up to")), "{:?}", t.notes);
    assert_eq!(t.values.mem_offset_mhz, Some(694.0));
    // The card's table comes first.
    let table: Vec<StockPoint> = (0..127).map(|i| StockPoint { mv: v[i], mhz: s[i] }).collect();
    let t = translate(&f, "Startup", Card { gpu: &gpu, stock_curve: Some(&table) });
    assert_eq!(t.curve.as_ref().unwrap().stock_from.as_deref(), Some("this card's stock curve"));
    // Without a stock copy, the set's own bases (they look like stock).
    let alone = file(&[("Startup", with_curve(&[("Format", "2"), ("CoreClkBoost", "252000")], nv_block(&set)))]);
    let t = translate(&parse(&alone, Vendor::Nvidia), "Startup", card(&gpu));
    assert_eq!(t.values.core_offset_mhz, Some(237.0));
}

/// G13's voltages: 450, 460, 465, 470, 475, 485 … 1240 mV (+10, +5, +5, +5
/// mV in turn): 600 mV at point 24, 640 at 30, 900 at 72, 1240 at 126.
fn g13_mv(i: usize) -> f64 {
    450.0 + 25.0 * (i / 4) as f64 + [0.0, 10.0, 15.0, 20.0][i % 4]
}

/// G13's clocks: 15 MHz to point 24, then through 255 (30), 1050 (48), 2100
/// (72) and 3000 (96) to 3030 (101), whole MHz between those, then the steps
/// the description lists up to 3120.
fn g13_mhz(i: usize) -> f64 {
    let anchors = [(24, 15.0), (30, 255.0), (48, 1050.0), (72, 2100.0), (96, 3000.0), (101, 3030.0)];
    match i {
        0..=24 => 15.0,
        25..=100 => {
            let w = anchors.windows(2).find(|w| i <= w[1].0).unwrap();
            let ((a, fa), (b, fb)) = (w[0], w[1]);
            (fa + (fb - fa) * (i - a) as f64 / (b - a) as f64).round()
        }
        101..=102 => 3030.0,
        103..=105 => 3045.0,
        106..=108 => 3060.0,
        109..=111 => 3075.0,
        112..=117 => 3090.0,
        118..=122 => 3105.0,
        _ => 3120.0,
    }
}

/// A GPU Tweak III profile file: `points` as (`VolOffset`, `GPUVolOffset`,
/// `GPUClkOffset`), `VolOffset` left out when `None`, inside a wrapper three
/// levels deep as [EU] finds it (root, card profile, its second child, the
/// profile).
fn tweak_file(points: &[(Option<f64>, f64, f64)], extra: &str) -> String {
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- a comment -->\n<Version Value=\"2\">\n<CardProfile Index=\"0\">\n<LastScreen Page=\"1\" />\n<Profiles>\n<Profile Model_Name=\"ROG-STRIX-RTX4090-O24G-GAMING\" _3D_GPUClock=\"2640\" _3D_MemoryClock=\"21002\" PowerTarget=\"100\" GPUTempTarget=\"83\" _3D_GPUVoltage=\"0\" FanDuty1=\"40\" OC_OV_Offset_Mode=\"1\" GPUClk_TempTarget_Mode=\"1\"");
    xml.push_str(&format!(" OC_OV_OffsetNodeCounts=\"{}\"", points.len()));
    for (i, (vol, gv, gc)) in points.iter().enumerate() {
        if let Some(v) = vol {
            xml.push_str(&format!(" VolOffset{i}=\"{v}\""));
        }
        xml.push_str(&format!(" GPUVolOffset{i}=\"{gv}\" PointID{i}=\"{i}\" GPUClkOffset{i}=\"{gc}\""));
    }
    xml.push_str(&format!(" VolOffset_TempTarget0=\"450\" GPUClkOffset_PowerTarget0=\"15\"{extra} />\n</Profiles>\n</CardProfile>\n</Version>\n"));
    xml
}

/// G13 as GPU Tweak III writes it: the voltage twice, then the clock.
fn g13_points() -> Vec<(Option<f64>, f64, f64)> {
    (0..127).map(|i| (Some(g13_mv(i)), g13_mv(i), g13_mhz(i))).collect()
}

/// G14: G13 exchanged for import, flattened at 2100 MHz from 900 mV (point 72).
fn g14_points() -> Vec<(Option<f64>, f64, f64)> {
    (0..127)
        .map(|i| if i < 72 { (Some(g13_mv(i)), g13_mhz(i), g13_mv(i)) } else { (Some(g13_mv(i)), 2100.0, 900.0) })
        .collect()
}

/// An RTX 4090-like card whose stock curve is G13's clocks less 300 MHz up to
/// 1045 mV and less 270 from 1050 mV (placeholders at 210 MHz below 500),
/// whose clock limit goes to 3150 MHz.
fn g13_card() -> (GpuReading, Vec<StockPoint>) {
    let stock = (0..127)
        .map(|i| {
            let s = g13_mhz(i) - if i < 96 { 300.0 } else { 270.0 };
            StockPoint {
                mv: g13_mv(i),
                mhz: if s < 500.0 { 210.0 } else { s },
            }
        })
        .collect();
    (nvidia(3150.0, 600.0), stock)
}

/// G13: GPU Tweak III's curve, 127 absolute points, found three levels below
/// the root; the slider values read, never translated.
#[test]
fn g13_gpu_tweak_curve_is_read() {
    let xml = tweak_file(&g13_points(), "");
    let views = tweak::read(xml.as_bytes()).unwrap();
    assert_eq!(views.len(), 1);
    let view = &views[0];
    assert_eq!(view.element, "Profile");
    assert_eq!(view.curve.len(), 127);
    assert_eq!(view.curve[0], (450.0, 15.0));
    assert_eq!((view.curve[24], view.curve[30], view.curve[72]), ((600.0, 15.0), (640.0, 255.0), (900.0, 2100.0)));
    assert_eq!(view.curve[126], (1240.0, 3120.0));
    assert!(!view.exchanged);
    assert_eq!((view.gpu_clock_mhz, view.memory_clock_mhz, view.power_target_pct, view.temp_target_c), (Some(2640.0), Some(21002.0), Some(100.0), Some(83.0)));
    assert_eq!(view.model.as_deref(), Some("ROG-STRIX-RTX4090-O24G-GAMING"));
    assert_eq!(view.never, ["voltage", "fans"]);
    // UTF-16 with its mark reads the same.
    let mut utf16 = vec![0xFF, 0xFE];
    utf16.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
    assert_eq!(tweak::read(&utf16).unwrap(), views);
    // A count that disagrees with the points: the file is unknown.
    let broken = xml.replace("OC_OV_OffsetNodeCounts=\"127\"", "OC_OV_OffsetNodeCounts=\"128\"");
    assert!(tweak::read(broken.as_bytes()).unwrap_err().contains("disagree"));
    let missing = xml.replace(" GPUClkOffset5=\"15\"", "");
    assert!(tweak::read(missing.as_bytes()).unwrap_err().contains("disagree"));
    assert!(tweak::read(b"<a b=\"1\"").is_err(), "a tag that isn't closed");
    assert!(tweak::read(b"<Root><Other A=\"1\" /></Root>").unwrap_err().contains("no GPU Tweak III profile"));
    // No flat top: translated as a shaped curve against the card's stock.
    let (gpu, stock) = g13_card();
    let t = translate_tweak(view, Card { gpu: &gpu, stock_curve: Some(&stock) });
    // G13 says "no flat top", but its last four points share 3120 MHz, which
    // 7.3 steps 1 to 3 call a flat top (description 14.20): translated by 7.3.
    let c = t.curve.as_ref().unwrap();
    assert_eq!((c.shape, c.flat_mhz, c.knee_mv), (Shape::Flattened, Some(3120.0), Some(1220.0)), "{c:?}");
    assert_eq!((t.values.core_clock_max_mhz, t.values.core_offset_mhz), (Some(3120.0), Some(270.0)));
    assert_eq!(c.faster_below.unwrap().mhz, 0.0, "nowhere faster than the file");
    // With a top that keeps rising, no flat top: 7.3 step 7, the smallest
    // raise over stock, no limit.
    let mut rising = g13_points();
    for (n, p) in rising.iter_mut().enumerate().skip(123) {
        p.2 = 3120.0 + 15.0 * (n - 123) as f64;
    }
    let rising = &tweak::read(tweak_file(&rising, "").as_bytes()).unwrap()[0];
    let t = translate_tweak(rising, Card { gpu: &gpu, stock_curve: Some(&stock) });
    let c = t.curve.as_ref().unwrap();
    assert_eq!(c.shape, Shape::Shaped, "{c:?}");
    assert_eq!(t.values.core_offset_mhz, Some(270.0), "the smallest raise over stock");
    assert_eq!(c.best_mhz.map(|g| g.mhz), Some(315.0));
    assert_eq!(t.values.core_clock_max_mhz, Some(NO_LIMIT));
    assert!(t.importable());
    // Raised the same everywhere: the offset slider.
    let even: Vec<StockPoint> = stock.iter().map(|s| StockPoint { mhz: if s.mhz > 500.0 && s.mv >= 1050.0 { s.mhz - 30.0 } else { s.mhz }, ..*s }).collect();
    let t = translate_tweak(view, Card { gpu: &gpu, stock_curve: Some(&even) });
    assert_eq!((t.curve.as_ref().unwrap().shape, t.values.core_offset_mhz), (Shape::Uniform, Some(300.0)));
    // Without the card's stock curve (Candela doesn't read it yet): nothing.
    let t = translate_tweak(view, card(&gpu));
    assert!(!t.importable());
    assert!(t.skipped.iter().any(|s| s.what == TWEAK_CURVE && s.why.contains("stock V/F curve")), "{:?}", t.skipped);
}

/// G14: the same curve exchanged for import and flattened: recognised, read
/// back the right way round, F 2100 MHz from 900 mV; without `VolOffset`n,
/// refused.
#[test]
fn g14_exchanged_curve_is_put_back() {
    let xml = tweak_file(&g14_points(), "");
    let view = &tweak::read(xml.as_bytes()).unwrap()[0];
    assert!(view.exchanged, "{view:?}");
    assert_eq!(view.curve_problem, None);
    assert_eq!(view.curve[30], (640.0, 255.0));
    assert!(view.curve[72..].iter().all(|(_, mhz)| *mhz == 2100.0));
    assert_eq!((view.curve[72].0, view.curve[126].0), (900.0, 1240.0), "voltages from VolOffset");
    let (gpu, stock) = g13_card();
    let t = translate_tweak(view, Card { gpu: &gpu, stock_curve: Some(&stock) });
    assert!(t.importable(), "{t:?}");
    let c = t.curve.as_ref().unwrap();
    assert_eq!((c.shape, c.flat_mhz, c.knee_mv), (Shape::Flattened, Some(2100.0), Some(900.0)));
    assert_eq!(c.stock_at_knee_mhz, Some(1800.0));
    assert_eq!((t.values.core_clock_max_mhz, t.values.core_offset_mhz), (Some(2100.0), Some(300.0)));
    assert!(t.notes.iter().any(|n| n.contains("exchanged")), "{:?}", t.notes);
    // Below the knee the file kept G13's clocks, which are stock + 300: the
    // same as Candela's settings.
    assert_eq!(c.faster_below.unwrap().mhz, 0.0);
    // The slider values and the voltage aren't among the values; fans and the
    // voltage are listed.
    assert_eq!((t.values.mem_offset_mhz, t.values.power_limit_w, t.values.temp_target_c, t.values.voltage_mv), (None, None, None, None));
    assert!(t.skipped.iter().any(|s| s.what == "fan settings"));
    assert!(t.skipped.iter().any(|s| s.what == "voltage settings"));
    // Without VolOffset the voltages read the usual way run to 2100 "mV".
    let bare: Vec<_> = g14_points().into_iter().map(|(_, gv, gc)| (None, gv, gc)).collect();
    let view = &tweak::read(tweak_file(&bare, "").as_bytes()).unwrap()[0];
    assert!(view.curve.is_empty());
    assert!(view.curve_problem.as_ref().unwrap().contains("to 2100 mV"), "{view:?}");
    let t = translate_tweak(view, Card { gpu: &gpu, stock_curve: Some(&stock) });
    assert!(!t.importable());
    assert!(t.skipped.iter().any(|s| s.what == TWEAK_CURVE && s.why.contains("can't be used")));
    // G13 without VolOffset is the usual way round (its voltages pass).
    let bare: Vec<_> = g13_points().into_iter().map(|(_, gv, gc)| (None, gv, gc)).collect();
    let view = &tweak::read(tweak_file(&bare, "").as_bytes()).unwrap()[0];
    assert!(!view.exchanged && view.curve.len() == 127 && view.curve_problem.is_none());
}

/// The same flat top written the usual way round (as GPU Tweak III's own
/// export has it) reads the same; a third kind of file is refused.
#[test]
fn a_flat_top_written_the_usual_way_reads_the_same() {
    let usual: Vec<_> = (0..127).map(|i| if i < 72 { (Some(g13_mv(i)), g13_mv(i), g13_mhz(i)) } else { (Some(g13_mv(i)), 900.0, 2100.0) }).collect();
    let view = &tweak::read(tweak_file(&usual, "").as_bytes()).unwrap()[0];
    assert!(!view.exchanged);
    assert_eq!(view.curve, tweak::read(tweak_file(&g14_points(), "").as_bytes()).unwrap()[0].curve);
    // GPUVolOffset neither the voltage nor the exchanged clock at point 10,
    // and not a voltage: refused.
    let mut odd = g13_points();
    odd[10].1 = 5000.0;
    let view = &tweak::read(tweak_file(&odd, "").as_bytes()).unwrap()[0];
    assert!(view.curve.is_empty() && view.curve_problem.as_ref().unwrap().contains("5000"), "{view:?}");
    // VolOffset that falls is refused.
    let mut falling = g13_points();
    falling[50].0 = Some(400.0);
    falling[50].1 = 400.0;
    let view = &tweak::read(tweak_file(&falling, "").as_bytes()).unwrap()[0];
    assert!(view.curve_problem.as_ref().unwrap().contains("don't rise"), "{view:?}");
}

/// What else 4.5 and 6.3 ask: values with a decimal point and nothing else,
/// a curve only with its switch on, several profiles in one file, another
/// card's points, an AMD card, and the model text.
#[test]
fn gpu_tweak_profiles_the_rest() {
    assert_eq!(tweak::number(" 2100 "), Some(2100.0));
    assert_eq!(tweak::number("887.5"), Some(887.5));
    assert_eq!(tweak::number("-30"), Some(-30.0));
    for bad in ["", "1e3", "0x10", "12.", ".5", "inf", "1,5", "+5"] {
        assert_eq!(tweak::number(bad), None, "{bad:?}");
    }
    let xml = tweak_file(&g13_points(), "").replace("PowerTarget=\"100\"", "PowerTarget=\"lots\"");
    let view = &tweak::read(xml.as_bytes()).unwrap()[0];
    assert_eq!((view.power_target_pct, view.unreadable.clone()), (None, vec!["PowerTarget".to_string()]));
    let bad_point = tweak_file(&g13_points(), "").replace("GPUClkOffset40=\"", "GPUClkOffset40=\"x");
    let view = &tweak::read(bad_point.as_bytes()).unwrap()[0];
    assert!(view.curve_problem.as_ref().unwrap().contains("point 40"), "{view:?}");
    // The curve switch.
    let (gpu, stock) = g13_card();
    let with_card = Card { gpu: &gpu, stock_curve: Some(&stock) };
    for (mode, why) in [("0", "switched off"), ("2", "holds 2")] {
        let xml = tweak_file(&g14_points(), "").replace("OC_OV_Offset_Mode=\"1\"", &format!("OC_OV_Offset_Mode=\"{mode}\""));
        let t = translate_tweak(&tweak::read(xml.as_bytes()).unwrap()[0], with_card);
        assert!(!t.importable() && t.skipped.iter().any(|s| s.what == TWEAK_CURVE && s.why.contains(why)), "{:?}", t.skipped);
    }
    let xml = tweak_file(&g14_points(), "").replace(" OC_OV_Offset_Mode=\"1\"", "");
    let t = translate_tweak(&tweak::read(xml.as_bytes()).unwrap()[0], with_card);
    assert!(t.skipped.iter().any(|s| s.why.contains("doesn't say")));
    // Two profiles in one file: each its own; one without a curve.
    let two = tweak_file(&g14_points(), "").replace("<Profiles>\n", "<Profiles>\n<Profile _3D_GPUClock=\"2610\" />\n");
    let views = tweak::read(two.as_bytes()).unwrap();
    assert_eq!(views.len(), 2);
    assert_eq!((views[0].gpu_clock_mhz, views[0].curve.len()), (Some(2610.0), 0));
    assert_eq!(views[0].model.as_deref(), Some("ROG-STRIX-RTX4090-O24G-GAMING"), "the file's model text");
    assert!(!translate_tweak(&views[0], with_card).importable(), "no curve, sliders not translated");
    assert!(views[1].exchanged);
    // Another card's points (another grid): no curve-derived value.
    let other: Vec<StockPoint> = voltages_6_25(127).into_iter().map(|mv| StockPoint { mv, mhz: 1500.0 }).collect();
    let t = translate_tweak(&views[1], Card { gpu: &gpu, stock_curve: Some(&other) });
    assert!(!t.importable() && t.skipped.iter().any(|s| s.why.contains("another card")));
    let t = translate_tweak(&views[1], Card { gpu: &gpu, stock_curve: Some(&stock[..100]) });
    assert!(!t.importable());
    // An AMD card: no curve.
    let amd = amd_card(1150.0);
    let t = translate_tweak(&views[1], card(&amd));
    assert!(t.skipped.iter().any(|s| s.why.contains("NVIDIA cards only")));
    // The model text and the cards' names.
    assert!(tweak::model_names_card("ROG-STRIX-RTX4090-O24G-GAMING", "NVIDIA GeForce RTX 4090"));
    assert!(tweak::model_names_card("ROG-ASTRAL-RTX5090-O32G", "NVIDIA GeForce RTX 5090"));
    assert!(!tweak::model_names_card("ROG-ASTRAL-RTX5080-O16G", "NVIDIA GeForce RTX 5090"));
    assert!(tweak::model_names_card("TUF-RX7900XTX-O24G", "AMD Radeon RX 7900 XTX"));
    assert!(!tweak::model_names_card("ANYTHING", "NVIDIA GeForce"), "no model in the name");
}

#[test]
fn file_names_and_folders() {
    assert!(is_card_file(g3_name()));
    assert!(!is_card_file("MSIAfterburner.cfg"));
    assert!(!is_card_file("Profile3.cfg"));
    assert!(!is_card_file("notes.txt"));
    assert!(file_card("VEN_10DE&DEV_0000&SUBSYS_00000000&REV_A1&BUS_1&DEV_0&FN_0.cfg").unwrap_err().contains("placeholder"));
    assert!(file_card("VEN_10DE_225W_uncapped.cfg").is_err(), "a renamed copy names no card");
    assert!(file_card("VEN_10DE&DEV_2204&SUBSYS_39873842&REV_A1&BUS_1A&DEV_0&FN_0.cfg").is_err(), "the bus is decimal");
    assert!(file_card("VEN_10DE&DEV_2204&SUBSYS_39873842&REV_A1&BUS_256&DEV_0&FN_0.cfg").is_err());
    assert_eq!(afterburner::section_label("Profile3"), "Slot 3");
}

#[test]
fn sets_that_cant_be_read_are_refused_with_the_reason() {
    let good = nv_block(&g1_undervolt());
    let check = |keys: Vec<(&'static str, String)>| match parse(&file(&[("Profile1", keys)]), Vendor::Nvidia).set("Profile1") {
        Some(SetRead::Refused(why)) => why.clone(),
        other => panic!("{other:?}"),
    };
    assert!(check(kv(&[("Format", "3"), ("PowerLimit", "100")])).contains("Format"));
    assert!(check(kv(&[("Format", "2"), ("PowerLimit", "lots")])).contains("isn't a number"));
    assert!(check(with_curve(&[("Format", "2")], good[..6000].to_string())).contains("bytes long"));
    let mut v3 = good.clone();
    v3.replace_range(0..8, "00000300");
    assert!(check(with_curve(&[("Format", "2")], v3)).contains("unknown layout"));
    let mut falling = g1_undervolt();
    falling[10].0 = 400.0;
    assert!(check(with_curve(&[("Format", "2")], nv_block(&falling))).contains("don't rise"));
    let mut nan = g1_undervolt();
    nan[5].1 = f64::NAN;
    assert!(check(with_curve(&[("Format", "2")], nv_block(&nan))).contains("isn't a number"));
    assert!(check(with_curve(&[("Format", "2")], block(0x0002_0000, &g1_undervolt()[..100], &[], 0, None))).contains("100 points"));
    // A trailing "h", CR LF line ends and a byte order mark are fine.
    let mut text = vec![0xEF, 0xBB, 0xBF];
    text.extend(format!("[Profile1]\r\nFormat=2\r\nVFCurve={good}h\r\n").bytes());
    assert!(matches!(parse(&text, Vendor::Nvidia).set("Profile1"), Some(SetRead::Read(_))));
}

/// An unknown header word refuses the curve-derived values only.
#[test]
fn an_unknown_curve_header_word_skips_the_core_values() {
    let mut curve = nv_block(&g1_undervolt());
    curve.replace_range(16..24, "00080000");
    let bytes = file(&[("Profile1", with_curve(&[("Format", "2"), ("PowerLimit", "100"), ("CoreClkBoost", "0")], curve))]);
    let t = translate(&parse(&bytes, Vendor::Nvidia), "Profile1", card(&nvidia(2130.0, 600.0)));
    assert_eq!(t.values.core_offset_mhz, None);
    assert_eq!(t.values.power_limit_w, Some(575.0));
    assert!(t.skipped.iter().any(|s| s.why.contains("locked point")));
}

/// Section 11: a voltage raise and fans are listed, never in the values; an
/// NVIDIA set never yields an AMD or fan field.
#[test]
fn forbidden_settings_never_become_values() {
    let bytes = file(&[("Profile1", kv(&[("Format", "2"), ("CoreClkBoost", "50000"), ("CoreVoltageBoost", "100"), ("FanMode", "1"), ("FanSpeed", "100"), ("CoreClk", "1100")]))]);
    let t = translate(&parse(&bytes, Vendor::Nvidia), "Profile1", card(&nvidia(3090.0, 600.0)));
    assert!(t.skipped.iter().any(|s| s.what == "voltage boost 100 %" && s.why.contains("raises the voltage")));
    assert!(t.skipped.iter().any(|s| s.what.starts_with("fan settings")));
    assert!(t.skipped.iter().any(|s| s.what.starts_with("absolute core clock")));
    let v = &t.values;
    assert_eq!((v.voltage_mv, v.zero_rpm, v.fan_min_rpm, v.fan_target_rpm, v.fan_acoustic_limit_mhz, v.core_clock_min_mhz, v.tdc_limit_pct), (None, None, None, None, None, None, None));
    assert_eq!(v.core_offset_mhz, Some(50.0));
}
