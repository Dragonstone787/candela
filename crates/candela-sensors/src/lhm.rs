//! LibreHardwareMonitor's web server (`http://<host>:8085/data.json`).
//!
//! The JSON is a tree: computer, hardware (sometimes nested, e.g. a Super I/O
//! chip under the motherboard), sensor-type groups and finally sensors. Sensors
//! carry `SensorId` (e.g. `/amdcpu/0/temperature/2`), which becomes the reading
//! id `lhm/amdcpu/0/temperature/2`.
//!
//! Values come formatted in the locale of the machine running LHM (`"54,2 °C"`)
//! and, in newer versions, also raw (`RawValue`). Raw values are used where
//! their unit is fixed; data and throughput sizes are parsed from the
//! formatted text, whose unit says what they mean.

use crate::poller::BlockingSource;
use crate::util::{parse_localized, reading, sanitize_id};
use anyhow::Context;
use candela_core::{SensorKind, SensorReading};
use serde::Deserialize;
use std::collections::HashSet;
use std::time::Duration;

/// Responses larger than this are refused.
const MAX_BODY: u64 = 32 * 1024 * 1024;

/// One node of LHM's tree; only the fields Candela uses.
#[derive(Debug, Deserialize)]
struct Node {
    #[serde(rename = "Text", default)]
    text: String,
    #[serde(rename = "Value", default)]
    value: Option<serde_json::Value>,
    #[serde(rename = "SensorId", default)]
    sensor_id: Option<String>,
    #[serde(rename = "Type", default)]
    kind: Option<String>,
    #[serde(rename = "RawValue", default)]
    raw_value: Option<serde_json::Value>,
    #[serde(rename = "Children", default)]
    children: Vec<Node>,
}

/// How an LHM sensor type maps to Candela.
struct TypeInfo {
    kind: SensorKind,
    unit: &'static str,
    /// `RawValue` is in `unit` (times `raw_factor`) in every LHM version.
    raw_factor: Option<f64>,
}

fn type_info(lhm_type: &str) -> Option<TypeInfo> {
    use SensorKind as K;
    let t = |kind, unit, raw_factor| TypeInfo {
        kind,
        unit,
        raw_factor,
    };
    Some(match lhm_type {
        "Voltage" => t(K::Voltage, "V", Some(1.0)),
        "Current" => t(K::Current, "A", Some(1.0)),
        "Power" => t(K::Power, "W", Some(1.0)),
        "Clock" => t(K::Clock, "MHz", Some(1.0)),
        // Raw temperatures are always Celsius, even when LHM shows Fahrenheit.
        "Temperature" => t(K::Temperature, "°C", Some(1.0)),
        "Load" => t(K::Load, "%", Some(1.0)),
        "Control" => t(K::Load, "%", Some(1.0)),
        "Fan" => t(K::Fan, "RPM", Some(1.0)),
        "Frequency" => t(K::Other, "Hz", Some(1.0)),
        "Flow" => t(K::Other, "L/h", Some(1.0)),
        "Level" => t(K::Other, "%", Some(1.0)),
        "Humidity" => t(K::Other, "%", Some(1.0)),
        "Factor" => t(K::Other, "", Some(1.0)),
        "Noise" => t(K::Other, "dBA", Some(1.0)),
        "Conductivity" => t(K::Other, "µS/cm", Some(1.0)),
        "Timing" => t(K::Other, "ns", Some(1.0)),
        "TimeSpan" => t(K::Other, "s", Some(1.0)),
        "Energy" => t(K::Energy, "Wh", Some(1e-3)), // raw mWh
        // Their raw units changed between versions (GB, MB, bytes).
        "Data" | "SmallData" => t(K::Data, "GB", None),
        "Throughput" => t(K::Throughput, "MB/s", None),
        _ => return None,
    })
}

/// Converts a formatted value with its unit into Candela's unit for the type.
/// `None` if the unit makes no sense for the type.
fn convert(lhm_type: &str, value: f64, unit: &str) -> Option<f64> {
    const K: f64 = 1024.0;
    let u = unit.trim();
    let lower = u.to_ascii_lowercase();
    Some(match lhm_type {
        "Temperature" => match u {
            "°C" | "" => value,
            "°F" => (value - 32.0) / 1.8,
            "K" => value - 273.15,
            _ => return None,
        },
        "Data" | "SmallData" => match lower.as_str() {
            "b" => value / (K * K * K),
            "kb" => value / (K * K),
            "mb" => value / K,
            "gb" => value,
            "tb" => value * K,
            "pb" => value * K * K,
            _ => return None,
        },
        "Throughput" => match lower.as_str() {
            "b/s" => value / (K * K),
            "kb/s" => value / K,
            "mb/s" => value,
            "gb/s" => value * K,
            "bps" => value / 8.0 / (K * K),
            "kbps" => value / 8.0 / K,
            "mbps" => value / 8.0,
            "gbps" => value * K / 8.0,
            _ => return None,
        },
        "Energy" => match lower.as_str() {
            "mwh" => value / 1000.0,
            "wh" | "" => value,
            "kwh" => value * 1000.0,
            _ => return None,
        },
        "Voltage" if lower == "mv" => value / 1000.0,
        "Current" if lower == "ma" => value / 1000.0,
        "Power" if lower == "mw" => value / 1000.0,
        "Clock" if lower == "ghz" => value * 1000.0,
        _ => value,
    })
}

/// A finite number from a JSON value (`RawValue` may be a number, `null` or `"NaN"`).
fn json_number(v: Option<&serde_json::Value>) -> Option<f64> {
    v?.as_f64().filter(|x| x.is_finite())
}

/// Walks the tree and collects every sensor.
struct Walker {
    out: Vec<SensorReading>,
    ids: HashSet<String>,
}

impl Walker {
    fn visit<'a>(&mut self, node: &'a Node, ancestors: &mut Vec<&'a str>) {
        let is_sensor = node.children.is_empty()
            && (node.sensor_id.is_some() || node.kind.is_some() || ancestors.len() >= 3);
        if is_sensor {
            self.sensor(node, ancestors);
            return;
        }
        ancestors.push(&node.text);
        for child in &node.children {
            self.visit(child, ancestors);
        }
        ancestors.pop();
    }

    fn sensor(&mut self, node: &Node, ancestors: &[&str]) {
        // ancestors: root ("Sensor"), computer, hardware [, sub-hardware], type group.
        if ancestors.len() < 3 {
            return;
        }
        let group = ancestors[ancestors.len() - 1];
        let hw_chain = &ancestors[2..ancestors.len() - 1];
        let hardware = match hw_chain {
            [] => ancestors[1].to_string(),
            [one] => (*one).to_string(),
            [first, .., last] => format!("{first} ({last})"),
        };
        let lhm_type = node
            .kind
            .clone()
            .unwrap_or_else(|| type_from_group(group).to_string());
        let info = type_info(&lhm_type);

        let formatted = node.value.as_ref().and_then(|v| v.as_str()).unwrap_or("");
        let parsed = parse_localized(formatted);
        let value_unit: Option<(f64, String)> = match &info {
            Some(i) => {
                let raw = i
                    .raw_factor
                    .and_then(|f| json_number(node.raw_value.as_ref()).map(|v| v * f));
                raw.map(|v| (v, i.unit.to_string())).or_else(|| {
                    let (v, unit) = parsed?;
                    match convert(&lhm_type, v, unit) {
                        Some(c) => Some((c, i.unit.to_string())),
                        // Unknown unit for a known type: keep the value as shown.
                        None => Some((v, unit.to_string())),
                    }
                })
            }
            None => parsed.map(|(v, unit)| (v, unit.to_string())),
        };
        let Some((value, unit)) = value_unit else {
            return; // no value ("-")
        };
        let kind = info.as_ref().map_or(SensorKind::Other, |i| i.kind);
        // A network adapter's speeds in Mbit/s, as Candela's own adapters'.
        let network = node.sensor_id.as_deref().is_some_and(|sid| sid.trim_start_matches('/').starts_with("nic/"));
        let (value, unit) = if network && kind == SensorKind::Throughput && unit == "MB/s" {
            (value * crate::util::MBIT_PER_MB, "Mbit/s".to_string())
        } else {
            (value, unit)
        };

        let mut id = match &node.sensor_id {
            Some(sid) if !sid.is_empty() => {
                let sid = sid.strip_prefix('/').unwrap_or(sid);
                format!("lhm/{sid}")
            }
            _ => format!(
                "lhm/{}/{}/{}",
                sanitize_id(&hardware),
                sanitize_id(group),
                sanitize_id(&node.text)
            ),
        };
        if self.ids.contains(&id) {
            let mut n = 2;
            while self.ids.contains(&format!("{id}-{n}")) {
                n += 1;
            }
            id = format!("{id}-{n}");
        }
        self.ids.insert(id.clone());
        self.out
            .push(reading(id, hardware, kind, node.text.clone(), value, &unit));
    }
}

/// The LHM sensor type of a group node, for old versions without `Type`.
fn type_from_group(group: &str) -> &'static str {
    match group {
        "Voltages" => "Voltage",
        "Currents" => "Current",
        "Powers" => "Power",
        "Clocks" => "Clock",
        "Temperatures" => "Temperature",
        "Loads" => "Load",
        "Fans" => "Fan",
        "Controls" => "Control",
        "Flows" => "Flow",
        "Levels" => "Level",
        "Factors" => "Factor",
        "Data" => "Data",
        "Throughput" => "Throughput",
        "Energy" => "Energy",
        _ => "",
    }
}

/// Parses LHM's `data.json`.
pub(crate) fn parse_lhm(json: &[u8]) -> anyhow::Result<Vec<SensorReading>> {
    let root: Node = serde_json::from_slice(json).context("not LibreHardwareMonitor JSON")?;
    let mut walker = Walker {
        out: Vec::new(),
        ids: HashSet::new(),
    };
    walker.visit(&root, &mut Vec::new());
    Ok(walker.out)
}

/// Accepts `127.0.0.1:8085`, `http://host:8085` or the full `.../data.json` URL.
pub(crate) fn normalize_url(input: &str) -> String {
    let mut url = input.trim().to_string();
    if !url.contains("://") {
        url = format!("http://{url}");
    }
    let path_start = url.find("://").map_or(0, |i| i + 3);
    let has_path = url[path_start..].contains('/');
    if !has_path {
        url.push_str("/data.json");
    } else if url.ends_with('/') {
        url.push_str("data.json");
    }
    url
}

/// The LHM source.
pub(crate) struct LhmSource {
    url: String,
    agent: ureq::Agent,
}

impl LhmSource {
    pub(crate) fn new(url: &str) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_millis(500)))
            .timeout_global(Some(Duration::from_secs(2)))
            // LHM usually runs on this machine; never send it through a proxy.
            .proxy(None)
            .build();
        Self {
            url: normalize_url(url),
            agent: config.new_agent(),
        }
    }
}

impl BlockingSource for LhmSource {
    fn name(&self) -> &str {
        "LibreHardwareMonitor"
    }

    fn poll(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        let mut response = match self.agent.get(&self.url).call() {
            Ok(r) => r,
            Err(ureq::Error::StatusCode(401)) => anyhow::bail!(
                "{} asks for a password: turn off authentication in LibreHardwareMonitor's web server settings",
                self.url
            ),
            Err(e) => {
                return Err(anyhow::Error::new(e).context(format!(
                    "cannot read {} (is LibreHardwareMonitor running with Options > Remote Web Server enabled?)",
                    self.url
                )));
            }
        };
        let body = response
            .body_mut()
            .with_config()
            .limit(MAX_BODY)
            .read_to_vec()
            .with_context(|| format!("reading {}", self.url))?;
        parse_lhm(&body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DE: &[u8] = include_bytes!("../fixtures/lhm_de.json");
    const OLD_EN: &[u8] = include_bytes!("../fixtures/lhm_old_en.json");

    fn find<'a>(r: &'a [SensorReading], id: &str) -> &'a SensorReading {
        r.iter().find(|x| x.id == id).unwrap_or_else(|| {
            panic!(
                "no {id}; have {:?}",
                r.iter().map(|x| &x.id).collect::<Vec<_>>()
            )
        })
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn parses_a_german_locale_tree() {
        let r = parse_lhm(DE).unwrap();

        let tctl = find(&r, "lhm/amdcpu/0/temperature/2");
        assert_eq!(tctl.hardware, "AMD Ryzen 9 9950X3D");
        assert_eq!(tctl.label, "Core (Tctl/Tdie)");
        assert_eq!(
            (tctl.kind, tctl.unit.as_str()),
            (SensorKind::Temperature, "°C")
        );
        assert!(close(tctl.value, 78.375));

        let vcore = find(&r, "lhm/lpc/nct6799d/0/voltage/0");
        assert_eq!(
            vcore.hardware,
            "ASUS ROG CROSSHAIR X870E HERO (Nuvoton NCT6799D)"
        );
        assert!(close(vcore.value, 1.104));

        let fan = find(&r, "lhm/lpc/nct6799d/0/fan/1");
        assert_eq!((fan.kind, fan.unit.as_str()), (SensorKind::Fan, "RPM"));
        assert!(close(fan.value, 1172.3));
        let control = find(&r, "lhm/gpu-nvidia/0/control/1");
        assert_eq!((control.kind, control.value), (SensorKind::Load, 55.0));

        // No value ("-", null) is skipped; "NaN" raw values fall back to the text.
        assert!(!r.iter().any(|x| x.id == "lhm/lpc/nct6799d/0/temperature/5"));
        assert!(close(find(&r, "lhm/nvme/0/level/0").value, 100.0));

        // Data and throughput come from the formatted value with its unit.
        let used = find(&r, "lhm/ram/data/0");
        assert_eq!((used.kind, used.unit.as_str()), (SensorKind::Data, "GB"));
        assert!(close(used.value, 26.3));
        let rx = find(&r, "lhm/gpu-nvidia/0/throughput/1");
        assert!(close(rx.value, 1.5 / 1024.0));
        assert_eq!(rx.unit, "MB/s");

        // Energy: raw mWh to Wh.
        assert!(close(find(&r, "lhm/nvme/0/energy/0").value, 5.678));
        assert!(close(find(&r, "lhm/gpu-nvidia/0/power/0").value, 523.4));
        assert_eq!(
            find(&r, "lhm/gpu-nvidia/0/temperature/2").label,
            "GPU Hot Spot"
        );
        assert_eq!(r.len(), 28);
    }

    #[test]
    fn parses_an_old_english_tree_without_raw_values() {
        let r = parse_lhm(OLD_EN).unwrap();
        // Shown in Fahrenheit, stored in Celsius.
        let pkg = find(&r, "lhm/intelcpu/0/temperature/24");
        assert!(close(pkg.value, 75.0));
        assert_eq!(pkg.unit, "°C");
        // Thousands separator in the en-US text.
        assert!(close(find(&r, "lhm/intelcpu/0/power/0").value, 1253.5));
        // No SensorId: an id from hardware, group and label.
        let load = find(&r, "lhm/Intel_Core_i9-14900K/Loads/CPU_Total");
        assert_eq!((load.kind, load.value), (SensorKind::Load, 12.5));
        assert!(close(find(&r, "lhm/hdd/1/throughput/0").value, 512.0));
        let written = find(&r, "lhm/hdd/1/smalldata/0");
        assert!(close(written.value, 1.0));
        assert_eq!(written.unit, "GB");
    }

    /// A network adapter's speeds in Mbit/s, as Candela's own adapters'; a drive's
    /// stay in MB/s.
    #[test]
    fn network_speeds_are_in_mbit_per_second() {
        let json = br#"{"Text":"Sensor","Children":[{"Text":"PC","Children":[
            {"Text":"Ethernet","Children":[{"Text":"Throughput","Children":[
                {"Text":"Download Speed","Value":"1 MB/s","SensorId":"/nic/0/throughput/8","Type":"Throughput","Children":[]}]}]},
            {"Text":"Samsung SSD","Children":[{"Text":"Throughput","Children":[
                {"Text":"Read Rate","Value":"1 MB/s","SensorId":"/nvme/0/throughput/0","Type":"Throughput","Children":[]}]}]}]}]}"#;
        let r = parse_lhm(json).unwrap();
        let down = find(&r, "lhm/nic/0/throughput/8");
        assert_eq!(down.unit, "Mbit/s");
        assert!(close(down.value, 8.388608));
        let read = find(&r, "lhm/nvme/0/throughput/0");
        assert_eq!((read.unit.as_str(), read.value), ("MB/s", 1.0));
    }

    #[test]
    fn duplicate_ids_get_a_suffix() {
        let json = br#"{"Text":"Sensor","Children":[{"Text":"PC","Children":[{"Text":"Fan Hub","Children":[{"Text":"Fans","Children":[
            {"Text":"Fan","Value":"1000 RPM","SensorId":"/hub/0/fan/0","Type":"Fan","Children":[]},
            {"Text":"Fan","Value":"1100 RPM","SensorId":"/hub/0/fan/0","Type":"Fan","Children":[]}]}]}]}]}"#;
        let r = parse_lhm(json).unwrap();
        assert_eq!(r[0].id, "lhm/hub/0/fan/0");
        assert_eq!(r[1].id, "lhm/hub/0/fan/0-2");
    }

    #[test]
    fn rejects_other_json() {
        assert!(parse_lhm(b"<html>").is_err());
        assert!(parse_lhm(b"42").is_err());
        assert!(parse_lhm(b"{}").unwrap().is_empty());
    }

    #[test]
    fn normalizes_urls() {
        assert_eq!(
            normalize_url("127.0.0.1:8085"),
            "http://127.0.0.1:8085/data.json"
        );
        assert_eq!(normalize_url("http://pc:8085/"), "http://pc:8085/data.json");
        assert_eq!(
            normalize_url(" http://127.0.0.1:8085/data.json "),
            "http://127.0.0.1:8085/data.json"
        );
    }

    #[test]
    fn unreachable_server_is_a_clear_error() {
        // Port 9 (discard) on localhost is closed on any sane machine.
        let mut src = LhmSource::new("http://127.0.0.1:9/data.json");
        let err = src.poll().unwrap_err().to_string();
        assert!(err.contains("LibreHardwareMonitor"), "{err}");
    }
}
