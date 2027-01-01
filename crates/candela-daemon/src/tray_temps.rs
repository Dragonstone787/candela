//! Temperatures in the tray (Windows; Settings → General): the tray
//! icon's tooltip shows the chosen values (the CPU, the GPU and the coolant by
//! default, those there are), and one value may be drawn as the icon itself, like
//! HWiNFO's tray icons (off by default).
//!
//! The Candela app draws them. `/api/status` says which is on (`tray`), and the app
//! asks `GET /api/tray` only then: with its other questions every 10 seconds and
//! when the pointer is on the icon, and every 3 seconds while a value is the icon.
//! The service itself runs nothing for this.
//!
//! - `GET /api/tray`: the settings, the tooltip's lines and the icon's value.
//! - `PUT /api/tray` (this PC only): `{"tooltip", "sensors", "icon"}`, any of them.

use crate::language::Lang;
use crate::quick::{self, COOLANT};
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, from_this_pc};
use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// The settings (`tray_temps` in the configuration).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrayTemps {
    /// Values in the tooltip.
    pub tooltip: bool,
    /// The signals the tooltip shows, in order; empty: [`DEFAULT_SENSORS`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sensors: Vec<String>,
    /// The signal whose value is drawn as the icon; none by default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

impl Default for TrayTemps {
    fn default() -> Self {
        Self {
            tooltip: true,
            sensors: Vec::new(),
            icon: None,
        }
    }
}

/// What the tooltip shows unless the user chose: those there are.
pub const DEFAULT_SENSORS: [&str; 3] = ["cpu.temp", "gpu.temp", COOLANT];
/// A tooltip has room for about this many lines (128 characters in all).
pub const MAX_SENSORS: usize = 6;
const MAX_NAME: usize = 128;

/// For `/api/status`: `{"temps", "icon"}`, what the app should ask for.
pub fn status(t: &TrayTemps) -> Value {
    json!({ "temps": t.tooltip, "icon": t.icon.is_some() })
}

/// A value short enough for a 16-pixel icon: "54", "105", "4.8k".
fn icon_text(v: f64) -> String {
    let r = v.round();
    if r.abs() < 1000.0 {
        // No "-0".
        format!("{:.0}", if r == 0.0 { 0.0 } else { r })
    } else if r.abs() < 10_000.0 {
        format!("{:.1}k", v / 1000.0)
    } else {
        format!("{:.0}k", v / 1000.0)
    }
}

/// A shown value's name and value in `lang`: "Kühlmittel", "30,4 °C". A sensor's
/// own label stays as the sensor names it.
fn in_lang(s: &quick::Shown, lang: Lang) -> (String, String) {
    let label = quick::short_name(&s.name, lang).map_or_else(|| s.label.clone(), str::to_string);
    (label, lang.marked(s.text.clone()))
}

/// `{"tooltip", "sensors", "icon", "defaults", "lines", "icon_value"}`, in the
/// interface's language.
fn view(state: &AppState) -> Value {
    let (t, lang) = {
        let cfg = lock(&state.config);
        (cfg.tray_temps.clone(), Lang::of_screen(&cfg))
    };
    let names: Vec<String> = if t.sensors.is_empty() {
        DEFAULT_SENSORS.iter().map(|s| s.to_string()).collect()
    } else {
        t.sensors.clone()
    };
    // The values there are, as "CPU 54 °C".
    let lines: Vec<String> = if t.tooltip {
        names
            .iter()
            .map(|n| quick::shown(state, n))
            .filter(|s| s.value.is_some())
            .map(|s| {
                let (label, text) = in_lang(&s, lang);
                format!("{label} {text}")
            })
            .collect()
    } else {
        Vec::new()
    };
    let icon_value = t.icon.as_deref().map(|n| {
        let s = quick::shown(state, n);
        let (label, text) = in_lang(&s, lang);
        json!({
            "name": n,
            "label": label,
            "value": s.value,
            "unit": s.unit,
            // Null while there is no value: the app shows Candela's icon then.
            "text": s.value.map(|v| lang.marked(icon_text(v))),
            "tooltip": format!("{label} {text}"),
        })
    });
    json!({
        "tooltip": t.tooltip,
        "sensors": t.sensors,
        "icon": t.icon,
        "defaults": DEFAULT_SENSORS,
        "lines": lines,
        "icon_value": icon_value,
    })
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/tray", get(get_tray).put(put_tray))
}

async fn get_tray(State(s): St) -> ApiResult {
    Ok(Json(view(&s)))
}

fn signal_name(v: &Value, field: &str) -> Result<String, ApiError> {
    let name = v
        .as_str()
        .map(str::trim)
        .ok_or_else(|| ApiError::bad(format!("{field}: a signal's name, like \"cpu.temp\"")))?;
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(ApiError::bad(format!("{field}: names are 1 to {MAX_NAME} characters")));
    }
    Ok(name.to_string())
}

/// Applies a change to the settings; nothing changes when a part is wrong.
fn patched(current: &TrayTemps, body: &Map<String, Value>) -> Result<TrayTemps, ApiError> {
    let mut t = current.clone();
    for (key, v) in body {
        match key.as_str() {
            "tooltip" => {
                t.tooltip = v
                    .as_bool()
                    .ok_or_else(|| ApiError::bad("tooltip: true or false"))?;
            }
            "sensors" => {
                let list = match v {
                    Value::Null => Vec::new(),
                    Value::Array(items) => items
                        .iter()
                        .map(|i| signal_name(i, "sensors"))
                        .collect::<Result<Vec<_>, _>>()?,
                    _ => return Err(ApiError::bad("sensors: a list of signal names")),
                };
                if list.len() > MAX_SENSORS {
                    return Err(ApiError::bad(format!(
                        "sensors: at most {MAX_SENSORS}, as the tooltip has room for no more"
                    )));
                }
                let mut seen = Vec::new();
                for name in list {
                    if !seen.contains(&name) {
                        seen.push(name);
                    }
                }
                t.sensors = seen;
            }
            "icon" => {
                t.icon = match v {
                    Value::Null => None,
                    Value::String(s) if s.trim().is_empty() => None,
                    _ => Some(signal_name(v, "icon")?),
                };
            }
            _ => return Err(ApiError::bad(format!("unknown setting {key:?}"))),
        }
    }
    Ok(t)
}

/// `PUT /api/tray`. From this PC only.
async fn put_tray(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Map<String, Value>>) -> ApiResult {
    from_this_pc(peer)?;
    let changed = {
        let mut cfg = lock(&s.config);
        let next = patched(&cfg.tray_temps, &body)?;
        std::mem::replace(&mut cfg.tray_temps, next.clone()) != next
    };
    if changed {
        s.save_config();
    }
    Ok(Json(view(&s)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_values_fit_a_small_icon() {
        assert_eq!(icon_text(54.4), "54");
        assert_eq!(icon_text(104.6), "105");
        assert_eq!(icon_text(-0.3), "0");
        assert_eq!(icon_text(-12.0), "-12");
        assert_eq!(icon_text(4812.0), "4.8k");
        assert_eq!(icon_text(12_500.0), "12k");
    }

    #[test]
    fn settings_change_by_parts_and_wrong_ones_are_refused() {
        let t = TrayTemps::default();
        let body = |v: Value| v.as_object().unwrap().clone();
        let p = patched(&t, &body(json!({"icon": "cpu.temp", "sensors": ["gpu.temp", "gpu.temp", " coolant "]}))).unwrap();
        assert_eq!(p.icon.as_deref(), Some("cpu.temp"));
        assert_eq!(p.sensors, ["gpu.temp", "coolant"]);
        assert!(p.tooltip);
        let p = patched(&p, &body(json!({"icon": "", "sensors": null, "tooltip": false}))).unwrap();
        assert_eq!(p, TrayTemps { tooltip: false, ..TrayTemps::default() });
        for bad in [json!({"tooltip": 1}), json!({"sensors": "cpu.temp"}), json!({"icon": 5}), json!({"colour": "red"}), json!({"sensors": ["a", "b", "c", "d", "e", "f", "g"]})] {
            assert!(patched(&t, &body(bad.clone())).is_err(), "{bad}");
        }
    }
}
