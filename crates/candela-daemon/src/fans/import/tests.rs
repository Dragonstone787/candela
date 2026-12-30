//! The description's golden examples (section 13), each as a synthetic file
//! made from the values it gives, and the refusals of 5.5.

use super::plan::{CurvePlan, Input, Offer, Outcome, Translated};
use super::*;
use crate::fans::config::Combine;
use crate::calculated::CalcKind;
use serde_json::json;

fn fc(v: Value) -> Translated {
    let f = fanctl::parse(v.to_string().as_bytes()).expect("parses");
    fanctl_plan::translate(&f)
}

fn offer<'a>(t: &'a Translated, key: &str) -> &'a Offer {
    t.offers.iter().find(|o| o.key == key).unwrap_or_else(|| panic!("no offer {key}: {:#?}", t.offers.iter().map(|o| &o.key).collect::<Vec<_>>()))
}

fn curve(o: &Offer) -> &CurvePlan {
    match &o.outcome {
        Outcome::Curve(p) => p,
        other => panic!("{}: not a curve: {other:?}", o.key),
    }
}

fn sensor_ids(p: &CurvePlan) -> Vec<String> {
    let mut v = Vec::new();
    p.inputs.iter().for_each(|i| i.sensors(&mut v));
    v.into_iter().map(|r| r.id.clone()).collect()
}

fn left_out(o: &Offer) -> String {
    o.left_out.iter().map(|s| s.what.clone()).collect::<Vec<_>>().join(" | ")
}

fn graph(name: &str, points: &[(f64, f64)], source: &str) -> Value {
    json!({
        "Name": name,
        "CommandMode": 0,
        "Points": points.iter().map(|(t, d)| format!("{t},{d}")).collect::<Vec<_>>(),
        "SelectedTempSource": {"Identifier": source},
        "MinimumTemperature": 20, "MaximumTemperature": 100, "MaximumCommand": 100,
        "HysteresisConfig": {"HysteresisValueUp": 2, "HysteresisValueDown": 2, "ResponseTimeUp": 0, "ResponseTimeDown": 0, "IgnoreHysteresisAtLimits": true},
    })
}

fn control(id: &str, curve: Option<&str>, min: f64) -> Value {
    json!({
        "Identifier": id, "NickName": id, "Enable": true, "ManualControl": false, "ManualControlValue": 50,
        "SelectedFanCurve": curve.map(|c| json!({"Name": c})), "SelectedOffset": 0, "MinimumPercent": min, "MaximumPercent": 100,
        "SelectedStart": 0, "SelectedStop": 0, "SelectedCommandStepUp": 10, "SelectedCommandStepDown": 2, "ForceApply": false,
        "PairedFanSensor": null, "Calibration": [],
    })
}

/// G1 and G2's file (FanControl 286, the new layout).
fn g1_g2() -> Value {
    let mut cpu = graph("CPU radiator fans", &[(40.0, 25.0), (50.0, 32.0), (58.0, 42.0), (65.0, 55.0), (72.0, 72.0), (78.0, 90.0), (82.0, 100.0)], "/amdcpu/0/temperature/2");
    cpu["HysteresisConfig"] = json!({"HysteresisValueUp": 2, "HysteresisValueDown": 3, "ResponseTimeUp": 3, "ResponseTimeDown": 15, "IgnoreHysteresisAtLimits": true});
    let mut g1 = control("/lpc/nct6799d/control/1", Some("CPU radiator fans"), 20.0);
    g1["NickName"] = json!("CPU radiator fans (Fan #2, PWM)");
    g1["SelectedCommandStepDown"] = json!(3);
    g1["ForceApply"] = json!(true);
    json!({
        "__VERSION__": "286",
        "FanControl": {
            "Controls": [g1, control("/lpc/nct6799d/control/0", Some("Chassis airflow"), 40.0), control("/lpc/nct6799d/control/2", Some("Chassis airflow"), 40.0)],
            "FanCurves": [
                cpu,
                graph("RAM 1", &[(30.0, 20.0), (50.0, 60.0)], "/memory/dimm/1/temperature/0"),
                graph("RAM 3", &[(30.0, 25.0), (50.0, 60.0)], "/memory/dimm/3/temperature/0"),
                graph("Board", &[(30.0, 30.0), (60.0, 70.0)], "/lpc/nct6799d/temperature/22"),
                graph("CPU", &[(40.0, 30.0), (80.0, 100.0)], "/amdcpu/0/temperature/2"),
                graph("GPU", &[(40.0, 35.0), (75.0, 100.0)], "NVApiWrapper/0-GB202-A/sensor/0"),
                {"Name": "Chassis airflow", "SelectedFanCurves": [{"Name": "RAM 1"}, {"Name": "RAM 3"}, {"Name": "Board"}, {"Name": "CPU"}, {"Name": "GPU"}], "SelectedMixFunction": 0},
            ],
            "CustomSensors": [],
        },
        "MainWindow": {},
    })
}

#[test]
fn g1_a_plain_graph_is_one_exact_curve() {
    let t = fc(g1_g2());
    let o = offer(&t, "curve:CPU radiator fans");
    let p = curve(o);
    assert_eq!(p.points, vec![[40.0, 25.0], [50.0, 32.0], [58.0, 42.0], [65.0, 55.0], [72.0, 72.0], [78.0, 90.0], [82.0, 100.0]], "the floor of 20 changes nothing");
    assert!(p.exact);
    assert_eq!((p.hysteresis, p.combine), (3.0, Combine::Max));
    assert_eq!(sensor_ids(p), ["/amdcpu/0/temperature/2"]);
    assert_eq!(o.outputs.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["/lpc/nct6799d/control/1"]);
    let out = left_out(o);
    for want in ["response time 3 s up, 15 s down", "10 % up and 3 % down", "force apply"] {
        assert!(out.contains(want), "{want} in {out}");
    }
    assert!(o.notes.iter().any(|n| n.contains("2 °C rising, 3 °C falling")), "{:?}", o.notes);
}

#[test]
fn g2_the_highest_of_different_curves_becomes_those_curves() {
    let t = fc(g1_g2());
    let o = offer(&t, "curve:Chassis airflow");
    let Outcome::Highest { curves } = &o.outcome else { panic!("{o:?}") };
    assert_eq!(curves.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["RAM 1", "RAM 3", "Board", "CPU", "GPU"]);
    assert_eq!(o.outputs.len(), 2, "both controls with the same result share the offer");
    // Each on its own sensor, with the fan's floor of 40 %.
    let gpu = &curves[4].plan;
    assert_eq!(sensor_ids(gpu), ["NVApiWrapper/0-GB202-A/sensor/0"]);
    assert_eq!((gpu.points[0], gpu.points.last()), ([40.0, 40.0], Some(&[75.0, 100.0])));
    assert!(curves.iter().all(|c| c.plan.exact && c.plan.points.iter().all(|p| p[1] >= 40.0)), "{curves:?}");
    assert!(o.notes.iter().any(|n| n.starts_with("The highest of these curves")), "{:?}", o.notes);
    // They come with the mix: not offered once more on their own.
    assert_eq!(t.offers.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(), ["curve:CPU radiator fans", "curve:Chassis airflow"]);
    assert_eq!(o.plans(false).len(), 5);
}

/// A mix with a member that isn't a curve can't be followed: its curves are offered
/// on their own, a mix among them as the curves it is.
#[test]
fn a_mix_with_an_average_offers_its_other_members() {
    let mut file = g1_g2();
    let curves = file["FanControl"]["FanCurves"].as_array_mut().unwrap();
    curves[6] = json!({"Name": "Chassis airflow", "SelectedFanCurves": [{"Name": "Both"}, {"Name": "Average"}, {"Name": "Board"}], "SelectedMixFunction": 0});
    curves.push(json!({"Name": "Both", "SelectedFanCurves": [{"Name": "CPU"}, {"Name": "GPU"}], "SelectedMixFunction": 0}));
    curves.push(json!({"Name": "Average", "SelectedFanCurves": [{"Name": "RAM 1"}, {"Name": "RAM 3"}], "SelectedMixFunction": 2}));
    let t = fc(file);
    let Outcome::No { why, members, approx } = &offer(&t, "curve:Chassis airflow").outcome else { panic!() };
    assert!(why.contains("average"), "{why}");
    assert!(approx.is_none());
    assert_eq!(members, &["member:Both", "member:Board"]);
    let board = offer(&t, "member:Board");
    assert!(board.outputs.is_empty(), "a member runs no fan by itself");
    curve(board);
    assert_eq!(offer(&t, "member:Both").plans(false).iter().map(|(n, _)| *n).collect::<Vec<_>>(), ["CPU", "GPU"]);
}

/// A made-up file of mixes that name each other, far deeper than any real one: refused
/// one by one, not followed until the stack is full.
#[test]
fn a_very_long_chain_of_mixes_is_no_trouble() {
    let mut v = g1_g2();
    let curves = v["FanControl"]["FanCurves"].as_array_mut().unwrap();
    let n = 5_000;
    curves.extend((0..n).map(|i| json!({ "Name": format!("m{i}"), "CommandMode": 0, "SelectedFanCurves": [{ "Name": format!("m{}", (i + 1) % n) }], "SelectedMixFunction": 0 })));
    v["FanControl"]["Controls"].as_array_mut().unwrap().push(control("/lpc/nct6799d/control/5", Some("m0"), 0.0));
    let t = fc(v);
    assert!(t.offers.iter().any(|o| o.outputs.iter().any(|x| x.id == "/lpc/nct6799d/control/5") && matches!(o.outcome, Outcome::No { .. })));
}

#[test]
fn g3_linear_and_mixes_of_averages() {
    let linear = |name: &str, src: &str, t1: f64| json!({"Name": name, "SelectedTempSource": {"Identifier": src}, "MinimumTemperature": 35, "MaximumTemperature": t1, "MinimumFanSpeed": 0, "MaximumFanSpeed": 100,
        "HysteresisConfig": {"HysteresisValueUp": 3, "HysteresisValueDown": 3, "ResponseTimeUp": 3, "ResponseTimeDown": 3, "IgnoreHysteresisAtLimits": true}});
    let file = json!({
        "__VERSION__": "265",
        "FanControl": {
            "Controls": [control("/lpc/nct6798d/control/0", Some("CPU"), 0.0), control("/lpc/nct6798d/control/1", Some("Case (20% - 100%)"), 0.0), control("/lpc/nct6798d/control/2", Some("Pump (50% - 90%)"), 0.0)],
            "FanCurves": [
                linear("CPU", "/intelcpu/0/temperature/1", 90.0),
                linear("GPU", "NVApiWrapper/0-GA102-A/sensor/0", 74.0),
                {"Name": "20%", "Percent": 20},
                {"Name": "90%", "Percent": 90},
                {"Name": "Avg. Components", "SelectedFanCurves": [{"Name": "CPU"}, {"Name": "GPU"}], "SelectedMixFunction": 2},
                {"Name": "Case (20% - 100%)", "SelectedFanCurves": [{"Name": "20%"}, {"Name": "Avg. Components"}], "SelectedMixFunction": 0},
                {"Name": "Pump (50% - 90%)", "SelectedFanCurves": [{"Name": "Case (20% - 100%)"}, {"Name": "90%"}], "SelectedMixFunction": 3},
            ],
        },
    });
    let t = fc(file);
    let p = curve(offer(&t, "curve:CPU"));
    assert_eq!((p.points.clone(), p.hysteresis), (vec![[35.0, 0.0], [90.0, 100.0]], 3.0));
    for key in ["curve:Case (20% - 100%)", "curve:Pump (50% - 90%)"] {
        assert!(matches!(offer(&t, key).outcome, Outcome::No { .. }), "{key}");
    }
    let Outcome::No { why, .. } = &offer(&t, "curve:Case (20% - 100%)").outcome else { unreachable!() };
    assert!(why.contains("average"), "{why}");
}

/// G4's file: FanControl 209, the old layout with copies.
fn g4() -> Value {
    let hotspot = [(95.0, 0.0), (95.1, 25.0), (98.9, 25.0), (99.0, 40.0), (102.9, 40.0), (103.0, 55.0), (105.9, 55.0), (106.0, 70.0), (106.9, 70.0), (107.0, 85.0), (107.9, 85.0), (108.0, 100.0)];
    let old = |name: &str, pts: &[(f64, f64)], src: &str| {
        json!({"Name": name, "Points": pts.iter().map(|(t, d)| format!("{t},{d}")).collect::<Vec<_>>(), "SelectedTempSource": {"Identifier": src, "Name": src, "NickName": src, "IsHidden": false},
            "SelectedHysteresis": 1.0, "SelectedResponseTime": 1, "OneWayHysteresis": true, "IgnoreHysteresisAtLimits": true, "IsHidden": false})
    };
    let hs = old("GPU Hotspot", &hotspot, "Time/GPU Hotspot Average");
    let core = old("GPU Core", &[(40.0, 0.0), (50.0, 20.0), (55.0, 25.0), (60.0, 30.0), (62.0, 35.0), (64.0, 40.0), (66.0, 45.0), (68.0, 50.0), (70.0, 55.0), (72.0, 60.0), (74.0, 70.0), (80.0, 100.0)], "Time/GPU Core Average");
    let trigger = json!({"Name": "GPU Zero RPM", "IdleFanSpeed": 0, "LoadFanSpeed": 20, "IdleTemperature": 51, "LoadTemperature": 54, "SelectedResponseTime": 1, "SelectedTempSource": {"Identifier": "ADLX/AMD Radeon RX 7900 XTX/2560/temp/GPU"}});
    let mix = json!({"Name": "GPU", "SelectedFanCurves": [trigger.clone(), hs.clone(), core.clone()], "SelectedMixFunction": 0});
    let rpm = [0, 200, 500, 800, 1100, 1400, 1700, 2000, 2300, 2600, 2935];
    let cal: Vec<Value> = rpm.iter().enumerate().map(|(i, r)| json!([i * 10, r])).collect();
    json!({
        "__VERSION__": "209",
        "Main": {
            "Controls": [{"Identifier": "ADLX/AMD Radeon RX 7900 XTX/2560/control", "Name": "GPU fan", "Enable": true, "ManualControl": false, "SelectedFanCurve": mix.clone(),
                "SelectedOffset": 0, "MinimumPercent": 0, "SelectedStart": 20, "SelectedStop": 20, "SelectedCommandStepUp": 30, "SelectedCommandStepDown": 1.5, "Calibration": cal}],
            "FanCurves": [trigger, hs, core, mix],
            "CustomSensors": [
                {"Identifier": "Time/GPU Hotspot Average", "Name": "GPU Hotspot Average", "SelectedTempSource": {"Identifier": "ADLX/AMD Radeon RX 7900 XTX/2560/temp/Hotspot"}, "SelectedTime": 3},
                {"Identifier": "Time/GPU Core Average", "Name": "GPU Core Average", "SelectedTempSource": {"Identifier": "ADLX/AMD Radeon RX 7900 XTX/2560/temp/GPU"}, "SelectedTime": 3},
            ],
            "Fahrenheit": false,
        },
    })
}

#[test]
fn g4_old_layout_copies_and_a_step_curve_reduced_with_its_error() {
    let t = fc(g4());
    let o = offer(&t, "curve:GPU");
    let Outcome::No { why, members, .. } = &o.outcome else { panic!("{o:?}") };
    assert!(why.contains("trigger"), "{why}");
    assert!(members.contains(&"member:GPU Hotspot".to_string()), "{members:?}");
    assert!(!members.contains(&"member:GPU Zero RPM".to_string()), "a trigger isn’t offered as a curve");
    let hs = offer(&t, "member:GPU Hotspot");
    let p = curve(hs);
    assert_eq!(p.points.len(), 8);
    assert_eq!((p.points[0], p.points[7]), ([95.0, 0.0], [108.0, 100.0]));
    assert!(!p.exact && p.error > plan::MAX_ERROR, "a step shape loses much: {}", p.error);
    let Input::Calc { kind, window_s, inputs, .. } = &p.inputs[0] else { panic!("{:?}", p.inputs) };
    assert_eq!((*kind, *window_s), (CalcKind::MovingAverage, 3.0));
    assert_eq!(sensor_ids(p), ["ADLX/AMD Radeon RX 7900 XTX/2560/temp/Hotspot"]);
    assert!(matches!(inputs[0], Input::Sensor(_)));
    assert!(hs.notes.iter().any(|n| n.contains("12 points reduced to 8")), "{:?}", hs.notes);
    let out = left_out(o);
    for want in ["30 % up and 1.5 % down", "start at 20 %", "stop below 20 %", "calibration (11 points)"] {
        assert!(out.contains(want), "{want} in {out}");
    }
}

#[test]
fn g5_rpm_mode_goes_through_the_calibration() {
    let cal: Vec<Value> = [(0, 716), (10, 717), (20, 722), (30, 758), (40, 939), (50, 1192), (60, 1408), (70, 1613), (80, 1798), (90, 1942), (100, 2030)].iter().map(|(p, r)| json!([p, r])).collect();
    let file = json!({
        "__VERSION__": "184",
        "Main": {
            "Controls": [{"Identifier": "/lpc/nct6795d/control/1", "Name": "Fan #2", "Enable": true, "SelectedFanCurve": {"Name": "GPU RPM"}, "Calibration": cal}],
            "FanCurves": [{"Name": "GPU RPM", "CommandMode": 1, "Points": ["40,700", "80,1500"], "MaximumCommand": 2000,
                "SelectedTempSource": {"Identifier": "/intelcpu/0/temperature/14", "Name": "Core Average"}, "SelectedHysteresis": 0}],
        },
    });
    let t = fc(file);
    let o = offer(&t, "curve:GPU RPM");
    let p = curve(o);
    assert_eq!(p.points, vec![[40.0, 0.0], [80.0, 64.49]]);
    assert!(!p.exact && p.error > 0.0, "the difference to the RPM line is reported");
    // The copied name is kept for matching the Intel sensor.
    let mut refs = Vec::new();
    p.inputs[0].sensors(&mut refs);
    assert_eq!(refs[0].name.as_deref(), Some("Core Average"));
    // Without a calibration: refused.
    let bare = fanctl::parse(json!({"__VERSION__": "184", "Main": {"Controls": [{"Identifier": "x", "Enable": true, "SelectedFanCurve": {"Name": "GPU RPM"}}], "FanCurves": [{"Name": "GPU RPM", "CommandMode": 1, "Points": ["40,700", "80,1500"], "SelectedTempSource": {"Identifier": "/amdcpu/0/temperature/2"}}]}}).to_string().as_bytes()).unwrap();
    let t = fanctl_plan::translate(&bare);
    let Outcome::No { why, .. } = &t.offers[0].outcome else { panic!() };
    assert!(why.contains("calibration"), "{why}");
}

#[test]
fn g6_auto_curves_are_not_curves_and_idle_outputs_are_not_listed() {
    let auto = json!({"Name": "Auto", "SelectedTempSource": {"Identifier": "/amdcpu/0/temperature/2"}, "Step": 2, "Deadband": 2, "SelectedResponseTime": 2, "IdleTemperature": 45, "LoadTemperature": 71, "MinFanSpeed": 0, "MaxFanSpeed": 80});
    let mut off = control("/lpc/it8686e/control/2", Some("Auto"), 0.0);
    off["Enable"] = json!(false);
    off["Calibration"] = json!([[0, 0, false], [100, 1800, false]]);
    let mut none3 = control("/lpc/it8686e/control/3", None, 0.0);
    none3["Enable"] = json!(false);
    let mut gpu0 = control("NVApiWrapper/0-AD103-A/control/0", None, 0.0);
    gpu0["Enable"] = json!(false);
    let mut gpu1 = control("NVApiWrapper/0-AD103-A/control/1", None, 0.0);
    gpu1["Enable"] = json!(false);
    let file = json!({"__VERSION__": "277", "FanControl": {"Controls": [control("/lpc/it8686e/control/0", Some("Auto"), 0.0), control("/lpc/it8686e/control/1", Some("Auto"), 0.0), off, none3, gpu0, gpu1], "FanCurves": [auto]}});
    let t = fc(file);
    assert_eq!(t.offers.len(), 1, "{:#?}", t.offers);
    let o = &t.offers[0];
    assert_eq!(o.outputs.len(), 2);
    let Outcome::No { why, approx, .. } = &o.outcome else { panic!() };
    assert!(why.contains("auto"), "{why}");
    assert_eq!(approx.as_ref().unwrap().points, vec![[45.0, 0.0], [71.0, 80.0]], "offered only on request");
    assert!(o.plans(false).is_empty() && !o.plans(true).is_empty());
    assert_eq!(t.idle.len(), 4);
}

/// The beta.19 test VM: a file with curves but none on a fan offered nothing and
/// didn't say the curves were there. They are offered on their own now.
#[test]
fn curves_no_fan_runs_are_offered_on_their_own() {
    let mut off = control("/lpc/it8686e/control/0", Some("Graph"), 0.0);
    off["Enable"] = json!(false);
    let file = json!({"__VERSION__": "289", "FanControl": {
        "Controls": [off, control("/lpc/it8686e/control/1", None, 0.0)],
        "FanCurves": [
            graph("Graph", &[(40.0, 20.0), (80.0, 80.0)], "NVApiWrapper/0-GA102-A/sensor/0"),
            {"Name": "Flat", "CommandMode": 0, "Percent": 40},
        ],
    }});
    let t = fc(file);
    assert_eq!(t.offers.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(), ["unused:Graph", "unused:Flat"]);
    // The beta.20 test VM: a flat speed went unmentioned. It is listed as the
    // fixed speed it is (nothing to save as a curve).
    let flat = offer(&t, "unused:Flat");
    assert!(matches!(flat.outcome, Outcome::Fixed { duty } if duty == 40.0));
    assert!(flat.plans(true).is_empty());
    let o = offer(&t, "unused:Graph");
    assert!(o.outputs.is_empty());
    assert_eq!(curve(o).points, vec![[40.0, 20.0], [80.0, 80.0]]);
    assert!(o.notes.iter().any(|n| n.starts_with("No fan runs this curve")), "{:?}", o.notes);
    // A curve a fan runs isn't offered twice.
    let t = fc(g1_g2());
    assert!(!t.offers.iter().any(|o| o.key.starts_with("unused:")), "{:#?}", t.offers.iter().map(|o| &o.key).collect::<Vec<_>>());
}

#[test]
fn g7_a_sync_follows_what_its_control_gets_here_nothing() {
    let auto = |name: &str, src: &str| json!({"Name": name, "SelectedTempSource": {"Identifier": src}, "Step": 5, "Deadband": 2, "IdleTemperature": 35, "LoadTemperature": 60, "MinFanSpeed": 50, "MaxFanSpeed": 100});
    let file = json!({"__VERSION__": "272", "FanControl": {
        "Controls": [control("/lpc/nct6798d/control/2", Some("auto-cpu"), 0.0), control("/lpc/nct6798d/control/0", Some("sync-case-fans"), 0.0), control("NVApiWrapper/0-AD104-A/control/0", Some("auto-gpu"), 0.0)],
        "FanCurves": [auto("auto-cpu", "/amdcpu/0/temperature/2"), auto("auto-gpu", "NVApiWrapper/0-AD104-A/sensor/0"),
            {"Name": "sync-case-fans", "SelectedControl": {"Identifier": "/lpc/nct6798d/control/2"}, "SelectedOffset": 0, "Proportional": false}],
    }});
    let t = fc(file);
    assert!(t.offers.iter().all(|o| o.plans(false).is_empty()), "nothing importable");
    let Outcome::No { why, .. } = &offer(&t, "curve:sync-case-fans").outcome else { panic!() };
    assert!(why.contains("syncs to"), "{why}");
    // A sync of a control on a graph, offset 0: the same curve, one offer.
    let file = json!({"__VERSION__": "272", "FanControl": {
        "Controls": [control("/lpc/nct6798d/control/2", Some("Case"), 0.0), control("/lpc/nct6798d/control/0", Some("sync"), 0.0)],
        "FanCurves": [graph("Case", &[(30.0, 20.0), (70.0, 100.0)], "/amdcpu/0/temperature/2"), {"Name": "sync", "SelectedControl": {"Identifier": "/lpc/nct6798d/control/2"}, "SelectedOffset": 10, "Proportional": false}],
    }});
    let t = fc(file);
    assert_eq!(curve(offer(&t, "curve:sync")).points, vec![[30.0, 30.0], [65.0, 100.0], [70.0, 100.0]], "+10 %, capped at 100 with the crossing point");
}

/// G8 and G9: a CoolerControl configuration.
const CC: &str = r#"
[devices]
aaaa = "nct6798"
bbbb = "Commander Core"
cccc = "Kraken"
dddd = "NVIDIA GeForce RTX 4080"

[device-settings.bbbb]
fan1 = { profile_uid = "fans" }
fan2 = { profile_uid = "fans" }
fan3 = { profile_uid = "fans" }
fan4 = { profile_uid = "fans" }
fan5 = { profile_uid = "fans" }
fan6 = { profile_uid = "fans" }
lighting = { lighting = { mode = "static" } }

[device-settings.cccc]
pump = { profile_uid = "pump" }
fan = { speed_fixed = 40, profile_uid = "pump" }

[[profiles]]
uid = "0"
name = "Default Profile"
p_type = "Default"
function = "0"

[[profiles]]
uid = "cpu"
name = "CPU"
p_type = "Graph"
speed_profile = [[20, 0], [35, 20], [50, 30], [70, 50], [90, 90], [100, 100]]
temp_source = { temp_name = "temp1", device_uid = "aaaa" }
temp_min = 0.0
temp_max = 100.0
function_uid = "ema"
offset_profile = []

[[profiles]]
uid = "gpu"
name = "GPU"
p_type = "Graph"
speed_profile = [[20.0, 30], [50.0, 30], [65.0, 55], [80.0, 65], [100.0, 100]]
temp_source = { temp_name = "GPU Temp", device_uid = "dddd" }
function_uid = "0"

[[profiles]]
uid = "fans"
name = "Fans"
p_type = "Mix"
member_profile_uids = ["cpu", "gpu"]
mix_function_type = "Avg"
function_uid = "std"
speed_profile = []

[[profiles]]
uid = "pump"
name = "Pump"
p_type = "Graph"
speed_profile = [[25, 50], [40, 100]]
temp_source = { temp_name = "liquid", device_uid = "cccc" }
function_uid = "std"

[[functions]]
uid = "0"
name = "Default Function"
f_type = "Identity"

[[functions]]
uid = "ema"
name = "Smooth"
f_type = "ExponentialMovingAvg"
sample_window = 12

[[functions]]
uid = "std"
name = "Pump function"
f_type = "Standard"
duty_minimum = 2
duty_maximum = 10
deviance = 2.0
response_delay = 2
only_downward = false
step_size_min_decreasing = 1
step_size_max_decreasing = 3
"#;

#[test]
fn g8_g9_cooler_control_graphs_mixes_and_functions() {
    let t = coolerctl::translate(&coolerctl::parse(CC.as_bytes()).unwrap());
    let fans = offer(&t, "profile:fans");
    assert_eq!(fans.outputs.len(), 6, "the lighting entry isn’t a fan");
    let Outcome::No { why, members, .. } = &fans.outcome else { panic!("{fans:?}") };
    assert!(why.contains("average"), "{why}");
    assert_eq!(members, &["member:cpu", "member:gpu"]);
    assert!(left_out(fans).contains("its own function “Pump function”"), "{}", left_out(fans));
    // The highest of them, as the mix's name says elsewhere: both curves.
    let max = coolerctl::translate(&coolerctl::parse(CC.replace("\"Avg\"", "\"Max\"").as_bytes()).unwrap());
    let both = offer(&max, "profile:fans");
    assert_eq!(both.plans(false).iter().map(|(n, _)| *n).collect::<Vec<_>>(), ["CPU", "GPU"]);
    assert!(!max.offers.iter().any(|o| o.key.starts_with("member:")), "they come with the mix");
    let cpu = offer(&t, "member:cpu");
    assert_eq!(curve(cpu).points.len(), 6);
    assert_eq!(curve(cpu).hysteresis, 0.0);
    assert!(left_out(cpu).contains("moving average over 12 samples"), "{}", left_out(cpu));
    let cpu_ref = &sources(cpu)[0];
    assert_eq!((cpu_ref.device.as_deref(), cpu_ref.name.as_deref()), (Some("nct6798"), Some("temp1")));
    let pump = offer(&t, "profile:pump");
    assert_eq!((curve(pump).points.clone(), curve(pump).hysteresis), (vec![[25.0, 50.0], [40.0, 100.0]], 2.0));
    let out = left_out(pump);
    for want in ["delay of 2 s", "2 to 10 %", "falling steps of 1 to 3 %"] {
        assert!(out.contains(want), "{want} in {out}");
    }
    // A fixed speed wins over a profile on the same channel.
    assert!(matches!(offer(&t, "fixed:40").outcome, Outcome::Fixed { duty } if duty == 40.0));
    assert!(coolerctl::parse(b"profiles = 3").unwrap_err().contains("profiles"));
    assert!(coolerctl::parse(b"[other]\nx = 1").is_err());
}

#[test]
fn g10_fancontrol_one_line_per_output() {
    let file = "# made by pwmconfig\nINTERVAL=10\nDEVPATH=hwmon2=devices/platform/nct6775.656\nDEVNAME=hwmon2=nct6798\nFCTEMPS=hwmon2/pwm2=hwmon2/temp1_input\nFCFANS=hwmon2/pwm2=hwmon2/fan2_input\nMINTEMP=hwmon2/pwm2=40\nMAXTEMP=hwmon2/pwm2=70\nMINSTART=hwmon2/pwm2=150\nMINSTOP=hwmon2/pwm2=60\nMINPWM=hwmon2/pwm2=0\n";
    let t = lmfan::translate(&lmfan::parse(file.as_bytes()).unwrap());
    let o = offer(&t, "output:hwmon2/pwm2");
    assert_eq!(curve(o).points, vec![[40.0, 0.0], [40.1, 23.78], [70.0, 100.0]]);
    let out = left_out(o);
    assert!(out.contains("Start at") && out.contains("every 10 s"), "{out}");
    assert_eq!((o.outputs[0].device.as_deref(), o.outputs[0].path.as_deref()), (Some("nct6798"), Some("devices/platform/nct6775.656")));
    // A temperature from a command: never run, that output not imported.
    let cmd = file.replace("hwmon2/temp1_input", "!/usr/bin/gputemp");
    let t = lmfan::translate(&lmfan::parse(cmd.as_bytes()).unwrap());
    assert!(matches!(&t.offers[0].outcome, Outcome::No { why, .. } if why.contains("command")));
    // A required variable missing, an unknown path: the whole file refused.
    assert!(lmfan::parse(file.replace("MINSTOP=hwmon2/pwm2=60\n", "").as_bytes()).unwrap_err().contains("MINSTOP"));
    assert!(lmfan::parse(file.replace("FCTEMPS=hwmon2/pwm2", "FCTEMPS=pwm2").as_bytes()).is_err());
}

#[test]
fn files_that_are_not_configurations_are_refused_with_the_reason() {
    assert!(fanctl::parse(&[0; 64]).unwrap_err().contains("backups"));
    assert!(fanctl::parse(b"").unwrap_err().contains("damaged"));
    assert!(fanctl::parse(br#"{"Main": {"Controls": []}}"#).unwrap_err().contains("__VERSION__"));
    assert!(fanctl::parse(br#"{"__VERSION__": "200", "Other": {}}"#).unwrap_err().contains("Main"));
    assert!(fanctl::parse(b"{nope").unwrap_err().contains("JSON"));
    // A byte order mark and a number for the version are fine; a newer one is marked.
    let f = fanctl::parse(b"\xEF\xBB\xBF{\"__VERSION__\": 300, \"FanControl\": {\"Controls\": []}}").unwrap();
    assert_eq!(f.version, 300);
    assert!(fanctl_plan::translate(&f).notes[0].contains("newer"));
    // A point that doesn't parse refuses its curve only.
    let t = fc(json!({"__VERSION__": "250", "Main": {"Controls": [control("a", Some("bad"), 0.0), control("b", Some("good"), 0.0)],
        "FanCurves": [{"Name": "bad", "Points": ["40;20"], "SelectedTempSource": {"Identifier": "/amdcpu/0/temperature/2"}}, graph("good", &[(30.0, 20.0), (60.0, 80.0)], "/amdcpu/0/temperature/2")]}}));
    assert!(matches!(offer(&t, "curve:bad").outcome, Outcome::No { .. }));
    curve(offer(&t, "curve:good"));
    // The CACHE names the configuration in use.
    assert_eq!(fanctl::active_name(br#"{"CurrentConfigFileName": "C:\\FanControl\\Configurations\\silent.json"}"#).as_deref(), Some("silent.json"));
    assert_eq!(fanctl::active_name(b"silent.json"), None, "a format not known names none");
}

#[test]
fn speedfan_curves_are_shown_never_imported() {
    let file = "xxx Sensor from ISA\nname=x\nxxx end\nxxx FanControllerTemp from FanController 0\ntemp=0 from INTEL CORE@$0(onISA@$290)\nMinTemp=30\nMaxTemp=80\nhysteresis=2\nControlPoints=0 10 20 30 40 50 60 70 80 90 100 100 100 100 100 100\nxxx end\n";
    let curves = speedfan::parse(file.as_bytes()).unwrap();
    assert_eq!(curves.len(), 1);
    assert_eq!(curves[0].values.len(), 16);
    let t = speedfan::translate(&curves);
    assert!(t.offers[0].plans(true).is_empty());
    assert!(speedfan::parse(b"hello").is_err());
}

/// A folder of the test's own, removed at the end.
pub(crate) struct Dir(pub PathBuf);

impl Dir {
    pub(crate) fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("candela-fan-import-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    /// Writes `rel` (its parts joined as the service joins them: with `\` on Windows).
    pub(crate) fn file(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let p = rel.split('/').fold(self.0.clone(), |dir, part| dir.join(part));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
        p
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// G1's file, for the service's tests.
pub(crate) fn g1_file() -> Vec<u8> {
    g1_g2().to_string().into_bytes()
}

/// G4's file, for the service's tests.
pub(crate) fn g4_file() -> Vec<u8> {
    g4().to_string().into_bytes()
}

#[test]
fn a_picked_folder_is_searched_for_every_program_and_the_active_file_comes_first() {
    let dir = Dir::new("find");
    dir.file("Configurations/userConfig.json", &g1_file());
    dir.file("Configurations/silent.json", &g4_file());
    dir.file("Configurations/CACHE", br#"{"CurrentConfigFileName": "silent.json"}"#);
    dir.file("Configurations/Backups/backup_V285_userConfig.json", &g1_file());
    dir.file("config.toml", CC.as_bytes());
    dir.file("notes.txt", b"not a configuration");
    let places = Places { picked: Some(dir.0.clone()), ..Places::default() };
    let v = overview(&places, &Here::default(), (32, 32), Duration::ZERO);
    let files = v["files"].as_array().unwrap();
    let names: Vec<&str> = files.iter().map(|f| f["file"].as_str().unwrap()).collect();
    assert_eq!(names.len(), 3, "{names:?}: no backups unless asked");
    assert_eq!(names[0], "silent.json", "the configuration in use first");
    assert_eq!(files[0]["active"], true);
    assert!(names.contains(&"config.toml"));
    let backups = Places { backups: true, ..places };
    assert_eq!(overview(&backups, &Here::default(), (32, 32), Duration::ZERO)["files"].as_array().unwrap().len(), 4);
    // A damaged file is listed with its problem.
    let bad = Dir::new("damaged");
    bad.file("userConfig.json", &[0; 16]);
    let v = overview(&Places { picked: Some(bad.0.clone()), ..Places::default() }, &Here::default(), (32, 32), Duration::ZERO);
    assert!(v["files"][0]["problem"].as_str().unwrap().contains("damaged"));
    assert_eq!(v["stop_other"], STOP_OTHER);
}

#[test]
fn names_are_cut_and_numbered_on_a_clash() {
    assert_eq!(free_name("CPU", &[]), "CPU");
    assert_eq!(free_name("CPU", &["cpu".into(), "CPU (2)".into()]), "CPU (3)");
    let long = "x".repeat(80);
    assert_eq!(free_name(&long, &[]).chars().count(), 64);
    let n = free_name(&long, &["x".repeat(64)]);
    assert!(n.ends_with(" (2)") && n.chars().count() == 64, "{n}");
}
