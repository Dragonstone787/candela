//! The model against the data sets of `docs/protocols/gpu-vf-curves.md` 13
//! (D1 to D8), within the tolerances the description states or, where it
//! states none, the fit's own error.

use super::cards::*;
use super::*;

/// Runs `card` for `seconds` in steps of 0.1 s; every reading with its time.
fn run(card: &mut SimCard, s: &Settings, d: Demand, seconds: f64) -> Vec<(f64, Reading, Option<Trouble>)> {
    let n = (seconds * 10.0).round() as usize;
    (0..n)
        .map(|i| {
            let (r, t) = card.advance(0.1, s, d);
            (i as f64 / 10.0, r, t)
        })
        .collect()
}

fn near(v: f64, want: f64, tol: f64) -> bool {
    (v - want).abs() <= tol
}

/// D1: this machine's RTX 3090 under a sustained full load at stock (5.2).
#[test]
fn d1_the_rtx_3090_hits_its_power_cap_then_slows_for_heat() {
    let s = Settings::default();
    let mut card = SimCard::new(&RTX_3090, 7);
    card.set_temp(75.0);
    // The first reading still has a sliver of idle in it (its idle flag was
    // set): 1965 MHz at 342 W.
    let first = card.read(&s, Demand { busy: 0.97, ..Demand::full(LoadKind::Compute) });
    assert_eq!(first.clock_mhz, 1965.0, "{first:?}");
    assert!(near(first.power_w, 342.0, 8.0), "{first:?}");
    let full = Demand::full(LoadKind::Compute);
    let trace = run(&mut card, &s, full, 40.0);
    // The power cap within 4 s, at 95–100 % of the 350 W limit.
    let at4 = trace[40].1;
    assert!(at4.reasons.power_cap, "{at4:?}");
    assert!(at4.power_w >= 0.95 * 350.0 && at4.power_w <= 350.0, "{at4:?}");
    assert!((1935.0..=1965.0).contains(&at4.clock_mhz), "{at4:?}");
    // Thermal slowdown from 79 °C, by 6–10 s.
    let slowed = trace.iter().find(|(_, r, _)| r.reasons.thermal).map(|(t, _, _)| *t).expect("thermal slowdown");
    assert!((4.0..=12.0).contains(&slowed), "slowdown at {slowed} s");
    // About 30 s later: 1710 MHz at 270–272 W, 79–80 °C (the log's 32–38 s).
    let late: Vec<&Reading> = trace[320..400].iter().map(|(_, r, _)| r).collect();
    let mean = |f: fn(&Reading) -> f64| late.iter().map(|r| f(r)).sum::<f64>() / late.len() as f64;
    assert!(near(mean(|r| r.clock_mhz), 1710.0, 45.0), "clock {}", mean(|r| r.clock_mhz));
    assert!(near(mean(|r| r.power_w), 271.0, 15.0), "power {}", mean(|r| r.power_w));
    assert!(late.iter().all(|r| (77.0..=81.5).contains(&r.temp_c)), "{:?}", late.iter().map(|r| r.temp_c).collect::<Vec<_>>());
    // In steps of 15 or 30 MHz per 2 s reading (5.2): never more than 45.
    for w in trace[60..400].windows(20) {
        assert!(w[0].1.clock_mhz - w[19].1.clock_mhz <= 45.0, "{:?} → {:?}", w[0].1, w[19].1);
    }
    // The load halves: back to 1890–1965 MHz within 2 s.
    let half = Demand { busy: 0.5, ..full };
    let back = run(&mut card, &s, half, 2.0);
    let r = back.last().unwrap().1;
    assert!((1890.0..=1965.0).contains(&r.clock_mhz), "{r:?}");
    assert!((190.0..=265.0).contains(&r.power_w), "{r:?}");
}

/// D1's idle: 210 MHz, memory 405 MHz, 33–35 W, settling at 61–64 °C.
#[test]
fn d1_the_idle_rtx_3090() {
    let mut card = SimCard::new(&RTX_3090, 7);
    card.set_temp(79.0);
    let trace = run(&mut card, &Settings::default(), Demand::IDLE, 120.0);
    let r = trace.last().unwrap().1;
    assert_eq!((r.clock_mhz, r.mem_clock_mhz), (210.0, 405.0));
    assert!((33.0..=35.0).contains(&r.power_w) && (61.0..=64.0).contains(&r.temp_c), "{r:?}");
    assert!(r.reasons.idle && r.reasons.nvml_mask() == 1);
}

/// The stepwise search of [FT] on a model card: the curve held flat at one
/// voltage, that point's clock lowered 15 MHz after each failure, one step
/// more taken off the last that held.
fn flat_search(card: &mut SimCard, mv: f64, start: f64) -> f64 {
    let nv = card.preset().nvidia.as_ref().unwrap();
    let stock = nv.stock_at(mv);
    let mut clock = start;
    loop {
        let s = Settings { core_offset: clock - stock, clock_limit: Some(clock), ..Settings::default() };
        let mut held = true;
        // Three minutes of each (a benchmark run or a stretch of a game).
        for _ in 0..1800 {
            // A cool card: the bins don't move the point (the search's card ran
            // a game at 60–70 °C).
            card.set_temp(60.0);
            let (r, t) = card.advance(0.1, &s, Demand::full(LoadKind::Compute));
            assert!(near(r.voltage_mv, mv, 0.01) || r.clock_mhz < clock, "{r:?}");
            if t.is_some() {
                held = false;
                break;
            }
        }
        if held {
            return clock - 15.0;
        }
        clock -= 15.0;
    }
}

/// D2: the KFA2 RTX 3090's search (6.1). With the game's headroom (+135 MHz
/// at 850 mV, +120 at 925) the search ends at 1785 MHz at 850 mV and 1920 at
/// 925 mV, as the game column less the last step; with the RT benchmark's
/// (+135, +90) at 1890 at 925 mV. (D2 names 1890 at 925 mV for the game: that
/// is the benchmark's column, question 11.)
#[test]
fn d2_a_stepwise_search_on_the_rtx_3090_ends_where_the_kfa2_did() {
    for seed in [1, 2, 3] {
        for (at925, want925) in [(120.0, 1920.0), (90.0, 1890.0)] {
            let mut chip = Chip::at(&RTX_3090, 0.5, seed);
            chip.headroom = vec![(850.0, 135.0), (925.0, at925)];
            let mut card = SimCard::with_chip(chip, seed);
            let found850 = flat_search(&mut card, 850.0, 1665.0 + 180.0);
            let found925 = flat_search(&mut card, 925.0, 1815.0 + 180.0);
            // A one-bin shortfall can pass a three-minute check (12.10): one bin
            // above.
            assert!((1785.0..=1800.0).contains(&found850), "seed {seed}: {found850} at 850 mV");
            assert!((want925..=want925 + 15.0).contains(&found925), "seed {seed}: {found925} at 925 mV");
        }
    }
}

/// D3: the RTX 5060 Ti's stock sweep, the clock held at each step ([HR]).
#[test]
fn d3_the_rtx_5060_ti_sweep() {
    // (clock, V, W, °C) of 7.2.
    let rows = [
        (1236.0, 0.720, 51.2, 41.0),
        (1388.0, 0.720, 55.1, 44.0),
        (1537.0, 0.720, 61.8, 46.0),
        (1695.0, 0.755, 71.0, 49.0),
        (1845.0, 0.800, 86.8, 53.0),
        (2002.0, 0.840, 101.2, 54.0),
        (2152.0, 0.840, 109.0, 54.0),
        (2310.0, 0.885, 123.9, 56.0),
        (2467.0, 0.940, 145.3, 60.0),
    ];
    for (clock, v, w, temp) in rows {
        let mut card = SimCard::new(&RTX_5060_TI, 3);
        card.set_temp(temp);
        let r = card.read(&Settings { clock_limit: Some(clock), ..Settings::default() }, Demand::full(LoadKind::Compute));
        assert!(near(r.clock_mhz, clock, 8.0), "{clock}: {r:?}");
        assert!(near(r.voltage_mv, v * 1000.0, 12.0), "{clock}: {r:?}");
        // The fit's largest error is 3 %; the curve's voltage a step off adds.
        assert!(near(r.power_w, w, w * 0.04), "{clock}: {} W against {w}", r.power_w);
    }
    // The floor: 0.72 V up to 1537 MHz (7.3).
    let mut card = SimCard::new(&RTX_5060_TI, 3);
    card.set_temp(41.0);
    let r = card.read(&Settings { clock_limit: Some(1200.0), ..Settings::default() }, Demand::full(LoadKind::Compute));
    assert_eq!(r.voltage_mv, 720.0);
    // Power-limited at 180 W: 2588–2598 MHz at 0.98 V, 171–175 W, 65–66 °C.
    let mut card = SimCard::new(&RTX_5060_TI, 3);
    let trace = run(&mut card, &Settings::default(), Demand::full(LoadKind::Compute), 90.0);
    let r = trace.last().unwrap().1;
    assert!(r.reasons.power_cap, "{r:?}");
    assert!(near(r.clock_mhz, 2593.0, 90.0), "{r:?}");
    assert!(near(r.voltage_mv, 980.0, 30.0), "{r:?}");
    assert!((171.0..=180.0).contains(&r.power_w), "{r:?}");
    assert!(near(r.temp_c, 65.5, 2.5), "{r:?}");
}

/// D4: the power fits of the RTX 3060, 2060 Super and 3070 at the clock where
/// each settled at its limit (7.2): within the fit's largest error, 95–100 %
/// of the limit.
#[test]
fn d4_the_power_fits_at_the_power_limit() {
    // (S, k, clock, V, limit) and the measured power.
    for (s, k, clock, v, limit, measured) in [
        (22.1, 0.0972, 1685.0, 0.919, 170.0, 165.5),
        (34.3, 0.1256, 1616.0, 0.828, 175.0, 168.5),
        (30.5, 0.1321, 1678.0, 0.885, 220.0, 204.0),
    ] {
        let p = Power { default_w: limit, min_w: limit, max_w: limit, idle_w: 0.0, static_w: s, k, heavy: 1.0 };
        let w = p.at(clock, v * 1000.0, 1.0);
        assert!(near(w, measured, measured * 0.06), "{w} against {measured}");
        assert!(w <= limit && w >= 0.9 * limit, "{w} of {limit}");
    }
}

/// D5: the RTX 5070's stock curve, capped by its maximum clock.
#[test]
fn d5_the_rtx_5070_curve() {
    let nv = RTX_5070.nvidia.as_ref().unwrap();
    for (mv, mhz) in [(800.0, 1162.0), (825.0, 1507.0), (875.0, 2205.0)] {
        assert!(near(nv.stock_at(mv), mhz, 1.0), "{mv}: {}", nv.stock_at(mv));
    }
    assert!((3165.0..=3187.0).contains(&nv.stock_at(1240.0)));
    // Under a light load with the voltage limit out of the way the cap holds.
    let card = SimCard::new(&RTX_5070, 1);
    let pts = card.points(&Settings { core_offset: 300.0, ..Settings::default() }, 40.0);
    assert!(pts.iter().all(|p| p.clock <= nv.max_clock));
    // Blackwell's bins: every clock a multiple of 7.5 MHz.
    assert!(pts.iter().all(|p| (p.clock / 7.5).fract() == 0.0));
}

/// D6: the RTX 5090 at 575 W in a heavy load, at 450 and 400 W, and a 900 mV
/// flattened curve at its stock clock.
#[test]
fn d6_the_rtx_5090_power_limits() {
    let heavy = Demand::full(LoadKind::Compute);
    let at = |s: &Settings| {
        let mut card = SimCard::new(&RTX_5090, 2);
        card.set_temp(77.0);
        card.read(s, heavy)
    };
    let stock = at(&Settings::default());
    assert!(near(stock.clock_mhz, 2645.0, 30.0), "{stock:?}");
    assert!((550.0..=580.0).contains(&stock.power_w), "{stock:?}");
    let w450 = at(&Settings { power_limit_w: Some(450.0), ..Settings::default() });
    let loss = 1.0 - w450.clock_mhz / stock.clock_mhz;
    assert!((0.10..=0.20).contains(&loss), "450 W: {loss}");
    let w400 = at(&Settings { power_limit_w: Some(400.0), ..Settings::default() });
    assert!(w400.clock_mhz < w450.clock_mhz && 1.0 - w400.clock_mhz / stock.clock_mhz <= 0.30, "{w400:?}");
    // The stock clock at 900 mV: the same clock for 75–150 W less.
    let nv = RTX_5090.nvidia.as_ref().unwrap();
    let flat = |clock: f64, mv: f64| Settings { core_offset: clock - nv.stock_at(mv) + nv.bins_mhz(77.0), clock_limit: Some(clock), ..Settings::default() };
    let uv = at(&flat(stock.clock_mhz, 900.0));
    assert_eq!(uv.clock_mhz, stock.clock_mhz);
    assert!((75.0..=150.0).contains(&(stock.power_w - uv.power_w)), "{} W saved", stock.power_w - uv.power_w);
    // [TF]: 2572 MHz at 870 mV, 579 → 444 W peak.
    let uv = at(&flat(2572.5, 870.0));
    assert!((75.0..=150.0).contains(&(stock.power_w - uv.power_w)), "{} W saved", stock.power_w - uv.power_w);
}

/// D7: the RX 9070 XT (Sapphire Pulse) in Cyberpunk 2077, its frame rate
/// following the clock (6.2).
#[test]
fn d7_the_rx_9070_xt_voltage_offset_and_power_limits() {
    // A chip that holds −75 mV and not −125 (about −100).
    let chip = || Chip::at(&RX_9070_XT, (100.0 - 40.0) / 130.0, 4);
    let at = |volt: f64, pct: f64| {
        let card = SimCard::with_chip(chip(), 4);
        let s = Settings { volt_offset_mv: volt, power_limit_w: Some(304.0 * (1.0 + pct / 100.0)), ..Settings::default() };
        card.read(&s, Demand::full(LoadKind::Compute))
    };
    let stock = at(0.0, 0.0);
    assert!(stock.reasons.power_cap && stock.power_w <= 304.0, "{stock:?}");
    for (volt, pct, fps) in [(-75.0, 0.0, 73.1), (-75.0, -10.0, 71.6), (-75.0, -20.0, 69.1), (-75.0, -30.0, 66.6), (0.0, -30.0, 63.4)] {
        let r = at(volt, pct);
        let want = fps / 70.8;
        let got = r.clock_mhz / stock.clock_mhz;
        assert!(near(got, want, 0.025), "{volt} mV {pct} %: {got} against {want}");
        assert!(r.power_w <= 304.0 * (1.0 + pct / 100.0) + 0.5);
    }
    // −125 mV fails within 20 minutes; −75 mV doesn't.
    let fails = |volt: f64| {
        let mut card = SimCard::with_chip(chip(), 9);
        let s = Settings { volt_offset_mv: volt, ..Settings::default() };
        run(&mut card, &s, Demand::full(LoadKind::Compute), 1200.0).iter().any(|x| x.2.is_some())
    };
    assert!(fails(-125.0));
    assert!(!fails(-75.0));
}

/// D8: the RX 6800 XT's maximum voltage 1150 → 1025 mV in a power-limited
/// game: 2150 → about 2293 MHz at the same power; 1000 mV fails.
#[test]
fn d8_the_rx_6800_xt_undervolt() {
    // A chip that crashed below 1025 mV: a margin between 125 and 150 mV.
    let chip = || Chip::at(&RX_6800_XT, 0.75, 5);
    let at = |volt: f64| SimCard::with_chip(chip(), 5).read(&Settings { volt_offset_mv: volt, ..Settings::default() }, Demand::full(LoadKind::Compute));
    let stock = at(0.0);
    assert!(near(stock.clock_mhz, 2150.0, 25.0) && stock.reasons.power_cap, "{stock:?}");
    let uv = at(-125.0);
    assert!(near(uv.clock_mhz, 2293.0, 30.0), "{uv:?}");
    assert!((-20.0..=0.5).contains(&(uv.power_w - stock.power_w)), "{uv:?}");
    assert!(uv.shortfall_mhz <= 0.0);
    let mut card = SimCard::with_chip(chip(), 5);
    let s = Settings { volt_offset_mv: -150.0, ..Settings::default() };
    let trace = run(&mut card, &s, Demand::full(LoadKind::Compute), 1200.0);
    assert!(trace.iter().any(|x| x.2.is_some()), "1000 mV holds");
}

/// 12.3 and 12.4: an offset raises the clock at the same voltage; with a
/// clock limit at the stock clock the same clock runs at a lower voltage and
/// power, never above stock.
#[test]
fn an_offset_and_a_clock_limit_undervolt_the_curve() {
    for p in PRESETS.iter().filter(|p| p.maker == Maker::Nvidia) {
        let light = Demand { busy: 1.0, activity: 0.3, kind: LoadKind::Compute };
        let card = SimCard::new(p, 1);
        let stock = card.read(&Settings::default(), light);
        let fast = card.read(&Settings { core_offset: 90.0, ..Settings::default() }, light);
        assert_eq!(fast.voltage_mv, stock.voltage_mv, "{}", p.key);
        assert!(fast.clock_mhz > stock.clock_mhz || fast.clock_mhz >= p.nvidia.as_ref().unwrap().max_clock, "{}", p.key);
        let eff = card.read(&Settings { core_offset: 90.0, clock_limit: Some(stock.clock_mhz), ..Settings::default() }, light);
        assert_eq!(eff.clock_mhz, stock.clock_mhz, "{}", p.key);
        assert!(eff.voltage_mv < stock.voltage_mv && eff.power_w < stock.power_w, "{}: {eff:?} {stock:?}", p.key);
        assert!(eff.reasons.clock_limit);
    }
}

/// The voltage never goes above the highest the card uses at stock, whatever
/// the tuning can set (the guard's rule, `gpu-undervolt-interfaces.md` 11).
#[test]
fn no_setting_runs_more_voltage_than_stock() {
    for p in PRESETS {
        let card = SimCard::new(p, 1);
        let top = [0.1, 0.5, 1.0].iter().map(|a| card.read(&Settings::default(), Demand { busy: 1.0, activity: *a, kind: LoadKind::Compute }).voltage_mv).fold(0.0, f64::max);
        let tries = [
            Settings { core_offset: 300.0, ..Settings::default() },
            Settings { core_offset: -200.0, ..Settings::default() },
            Settings { clock_limit: Some(1500.0), core_offset: 300.0, ..Settings::default() },
            Settings { clock_limit: Some(3500.0), ..Settings::default() },
            Settings { volt_offset_mv: -100.0, clock_limit: Some(3000.0), ..Settings::default() },
            Settings { power_limit_w: Some(p.power.max_w), ..Settings::default() },
        ];
        for s in tries {
            for a in [0.1, 0.5, 1.0] {
                let r = card.read(&s, Demand { busy: 1.0, activity: a, kind: LoadKind::Compute });
                assert!(r.voltage_mv <= top + 0.01, "{}: {s:?} at {a}: {} mV above {top}", p.key, r.voltage_mv);
            }
        }
    }
}

/// 8.1: the bins are a step function, 15 MHz per 5 °C.
#[test]
fn temperature_bins_are_steps() {
    let nv = RTX_3090.nvidia.as_ref().unwrap();
    assert_eq!([69.9, 70.0, 74.9, 75.0, 80.0].map(|t| nv.bins_mhz(t)), [0.0, 15.0, 15.0, 30.0, 45.0]);
    let card = SimCard::new(&RTX_3090, 1);
    let light = Demand { busy: 1.0, activity: 0.3, kind: LoadKind::Compute };
    let clock = |t: f64| {
        let mut c = card.clone();
        c.set_temp(t);
        c.read(&Settings::default(), light).clock_mhz
    };
    assert_eq!((clock(65.0), clock(72.0), clock(77.0), clock(82.0)), (1995.0, 1980.0, 1965.0, 1950.0));
}

/// 12.9 and 12.10: chips differ; beyond its headroom a chip fails, sooner the
/// further beyond, with wrong results first and a reset far beyond.
#[test]
fn chips_differ_and_fail_beyond_their_headroom() {
    let at = |seed: u64| Chip::draw(&RTX_3080, seed).headroom_at(850.0);
    let spread: Vec<f64> = (0..40).map(at).collect();
    let (lo, hi) = spread.iter().fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    assert!(lo >= 125.0 && hi <= 185.0 && hi - lo >= 30.0, "{lo}..{hi}");
    assert!(mean_time_to_fail_s(1.0) > 600.0 && mean_time_to_fail_s(15.0) < 600.0 && mean_time_to_fail_s(45.0) < 2.0);
    // Time to the first failure at shortfalls of half a bin, one, two and four
    // (on average over seeds): falling.
    let time_to_fail = |over: f64| {
        let mut total = 0.0;
        for seed in 0..12 {
            let mut card = SimCard::new(&RTX_3080, seed);
            card.set_temp(60.0);
            let nv = RTX_3080.nvidia.as_ref().unwrap();
            let mv = 900.0;
            let clock = nv.stock_at(mv) + card.chip.headroom_at(mv) + over;
            let clock = nv.on_bin(clock);
            let s = Settings { core_offset: clock - nv.stock_at(mv), clock_limit: Some(clock), ..Settings::default() };
            let mut t = 0.0;
            loop {
                card.set_temp(60.0);
                let (_, tr) = card.advance(1.0, &s, Demand::full(LoadKind::Compute));
                t += 1.0;
                if tr.is_some() || t >= 7200.0 {
                    break;
                }
            }
            total += t;
        }
        total / 12.0
    };
    let times = [20.0, 35.0, 65.0].map(time_to_fail);
    assert!(times[0] > times[1] && times[1] > times[2] && times[2] < 5.0, "{times:?}");
    // Far beyond: a reset or a hang rather than wrong results.
    let mut card = SimCard::new(&RTX_3080, 1);
    let s = Settings { core_offset: 300.0, ..Settings::default() };
    let first = run(&mut card, &s, Demand::full(LoadKind::Compute), 10.0).into_iter().find_map(|x| x.2);
    assert!(matches!(first, Some(Trouble::DeviceLost | Trouble::Hang)), "{first:?}");
}

/// Partial load and load changes make a small shortfall fail more often (9).
#[test]
fn load_changes_fail_more_often() {
    let count = |pattern: &dyn Fn(usize) -> f64| {
        let mut fails = 0;
        for seed in 0..30 {
            // Half a bin and a bit beyond the headroom at the top of the curve.
            let mut card = SimCard::with_chip(Chip::at(&RTX_3090, 0.5, seed), seed);
            let s = Settings { core_offset: card.chip.headroom_at(1075.0) + 12.0, ..Settings::default() };
            for i in 0..600 {
                card.set_temp(60.0);
                let d = Demand { busy: pattern(i), ..Demand::full(LoadKind::Compute) };
                if card.advance(0.1, &s, d).1.is_some() {
                    fails += 1;
                    break;
                }
            }
        }
        fails
    };
    let steady = count(&|_| 1.0);
    let bursts = count(&|i| if (i / 5) % 2 == 0 { 1.0 } else { 0.3 });
    assert!(bursts > steady, "{bursts} with bursts, {steady} steady");
}

/// 10: the memory is fastest at the chip's best offset; GDDR7 gives wrong
/// results further up, GDDR6X only gets slower.
#[test]
fn memory_peaks_then_slows() {
    for p in PRESETS {
        let card = SimCard::new(p, 3);
        let best = card.chip.mem_best;
        let at = |o: f64| card.memory_gbps(&Settings { mem_offset: o, ..Settings::default() });
        assert!(near(at(0.0), p.memory.check_gbps, 0.01));
        assert!(at(best) >= at(best * 0.5) && at(best * 0.5) >= at(0.0), "{}", p.key);
        let step = if p.maker == Maker::Nvidia { 100.0 } else { 20.0 };
        assert!(at(best + step) < at(best) * 0.995, "{}: no slower past its best", p.key);
        assert_eq!(card.chip.mem_fails.is_some(), p.memory.kind == "GDDR7", "{}", p.key);
    }
}

#[test]
fn the_seed_decides_the_chip() {
    let a = Chip::draw(&RTX_5070, 11);
    let b = Chip::draw(&RTX_5070, 11);
    let c = Chip::draw(&RTX_5070, 12);
    assert_eq!(a.headroom, b.headroom);
    assert_ne!(a.headroom, c.headroom);
}

/// Every card at stock under five minutes of full load: stable, and below the
/// tuning's heat stops (84 °C, hot spot 95 °C), so a search can run on it.
#[test]
fn stock_full_load_stays_below_the_tunings_heat_stop() {
    for p in PRESETS {
        let mut card = SimCard::new(p, 1);
        let trace = run(&mut card, &Settings::default(), Demand::full(LoadKind::Compute), 300.0);
        let hot = trace.iter().map(|x| x.1.temp_c).fold(0.0, f64::max);
        assert!(hot < 84.0, "{}: {hot} °C", p.key);
        assert!(trace.iter().all(|x| x.2.is_none()), "{}: unstable at stock", p.key);
        if let Some(h) = trace.iter().filter_map(|x| x.1.hotspot_c).reduce(f64::max) {
            assert!(h < 95.0, "{}: hot spot {h} °C", p.key);
        }
    }
}

#[test]
fn the_demo_lists_the_cards_it_is_asked_for() {
    assert_eq!(backend::selected(None).len(), PRESETS.len());
    assert!(backend::selected(Some("none")).is_empty());
    let two: Vec<&str> = backend::selected(Some("rx9070xt, RTX3090,nothing")).iter().map(|p| p.key).collect();
    assert_eq!(two, ["rtx3090", "rx9070xt"]);
    assert_eq!(backend::preset_of("demo:sim-rtx5070").map(|p| p.key), Some("rtx5070"));
    assert!(backend::preset_of("demo:gpu0").is_none());
}

/// The fake cards carry each model's ranges, and their live values come from
/// the model at rest with the values set.
#[test]
fn the_simulated_backend_reads_and_changes_in_memory() {
    use crate::backend::GpuBackend;
    let mut b = SimBackend::new(&[&RTX_3090, &RX_9070_XT]);
    let gpus = b.read();
    assert_eq!(gpus.len(), 2);
    let nv = &gpus[0];
    assert_eq!(nv.id, "demo:sim-rtx3090");
    let lim = nv.control(Setting::CoreClockMax).and_then(Control::range).unwrap();
    assert_eq!((lim.min, lim.max, lim.current), (240.0, 2130.0, crate::NO_LIMIT));
    assert_eq!(nv.power_limit.range().unwrap().max, 350.0);
    assert_eq!(nv.live.core_clock_mhz, Some(210.0));
    let amd = &gpus[1];
    assert_eq!(amd.control(Setting::Voltage).and_then(Control::range).map(|r| (r.min, r.max)), Some((-200.0, 0.0)));
    assert_eq!(amd.core_offset.range().map(|r| (r.min, r.max)), Some((-500.0, 1000.0)));
    b.write("demo:sim-rx9070xt", Setting::Voltage, -50.0).unwrap();
    let r = &b.read()[1];
    assert_eq!(Settings::of(r, &RX_9070_XT).volt_offset_mv, -50.0);
    assert!(b.write("demo:sim-rx9070xt", Setting::Voltage, 10.0).is_err());
    // A demo load's reading stands for the live values while it is fresh.
    let busy = SimCard::new(&RTX_3090, 1).read(&Settings::default(), Demand::full(LoadKind::Compute));
    crate::sim::backend::under_load("demo:sim-rtx3090", busy);
    assert_eq!(b.read()[0].live.core_clock_mhz, Some(busy.clock_mhz));
}
