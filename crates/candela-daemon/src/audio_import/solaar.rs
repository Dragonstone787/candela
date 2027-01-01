//! Solaar's `config.yaml` (description 3.5, 4.5, 5.5, 6.4): a list, the
//! Solaar version first, then one map per device with the settings Solaar last
//! applied. A Logitech headset's sidetone and the PRO X 2 family's sidetone and
//! auto sleep are shown with the value Candela's option would take; the user
//! sets them on the headset's page (the import never writes a headset, 11).
//! The HID++ equaliser, the microphone gain, the onboard equalisers and the
//! mouse settings are listed as left out.

use super::model::{HeadsetWant, Item, Line, OptionWant, Target, Wanted, num};
use super::yaml;
use serde_json::Value;

/// Candela's driver for HID++ headsets.
pub(super) const HIDPP: &str = "logitech_hidpp";

/// A value as text: a string as it is, a number written plainly.
fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// What a Solaar file gives: its version, its devices' items, and what the
/// YAML reader refused.
type Read = (Option<String>, Vec<Item>, Vec<String>);

/// The file's version and its devices.
pub(super) fn read(bytes: &[u8]) -> Result<Read, String> {
    let t = std::str::from_utf8(bytes).map_err(|_| "not UTF-8 text")?;
    let doc = yaml::parse(t.trim_start_matches('\u{feff}')).map_err(|e| format!("not YAML Candela can read: {e}"))?;
    let Value::Array(list) = &doc.value else {
        return Err("not Solaar’s settings: no list of devices".into());
    };
    let version = list.first().and_then(text);
    let items = list.iter().skip(1).enumerate().filter(|(_, d)| d.is_object()).map(|(i, d)| device(i, d)).collect();
    Ok((version, items, doc.refused))
}

/// One device's map.
fn device(i: usize, d: &Value) -> Item {
    let name = d["_NAME"].as_str().map(str::to_string);
    let serial = ["_serial", "_unitId"].iter().find_map(|k| text(&d[*k])).filter(|s| !s.is_empty());
    let title = name.clone().unwrap_or_else(|| format!("Device {}", i + 1));
    let mut it = Item::new(format!("solaar:{i}"), title, Target::Listed);
    let mut want = HeadsetWant { serial: serial.clone(), name: name.clone(), ..HeadsetWant::default() };
    let num_of = |k: &str| d[k].as_f64().filter(|v| v.is_finite());
    if let Some(v) = num_of("sidetone") {
        want.drivers.push(HIDPP);
        want.settings.push(OptionWant { key: "sidetone", found: format!("sidetone: {}", num(v, 2)), value: Wanted::Exact(Value::from(v.round() as i64)) });
    }
    if let Some(v) = num_of("headset-sidetone") {
        want.drivers.push(super::ghub::CENTURION);
        want.settings.push(OptionWant { key: "sidetone", found: format!("headset-sidetone: {} %", num(v, 2)), value: Wanted::Percent(v) });
    }
    if let Some(v) = num_of("headset-auto-sleep") {
        if !want.drivers.contains(&super::ghub::CENTURION) {
            want.drivers.push(super::ghub::CENTURION);
        }
        want.settings.push(OptionWant { key: "auto_sleep", found: format!("headset-auto-sleep: {} minutes", num(v, 0)), value: Wanted::Minutes(v) });
    }
    let left = |k: &str, why: &str, it: &mut Item| {
        if !d[k].is_null() {
            let shown = match &d[k] {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            it.lines.push(Line::left_out(format!("{k}: {shown}"), None, why));
        }
    };
    // logitech-headsets.md, 11.
    left("equalizer", "Candela never writes a Logitech headset’s HID++ equaliser", &mut it);
    left("headset-mic-gain", "Candela has no microphone gain setting for this headset", &mut it);
    // Description 11.
    for k in ["headset-onboard-eq", "headset-advanced-eq", "headset-eq-active-preset"] {
        left(k, "the headset’s own stored equaliser: never written from an import", &mut it);
    }
    for k in ["dpi", "dpi_extended", "report_rate", "report_rate_extended"] {
        left(k, "Candela has no settings for Logitech mice", &mut it);
    }
    if !want.settings.is_empty() {
        it.target = Target::Headset;
        it.headset = Some(want);
    } else {
        it.headset = None;
    }
    if serial.is_some() {
        it.notes.push("Solaar sends these to the device again whenever it connects: close Solaar after setting them in Candela, or the last one to write wins.".into());
    }
    it
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Golden G8.
    #[test]
    fn a_headsets_sidetone_is_shown_for_the_hidpp_headset() {
        let (version, items, refused) = read(b"- 1.1.14\n- _NAME: PRO X Wireless Gaming Headset\n  _serial: 5E2A01F7\n  sidetone: 60\n  equalizer: {0: 2, 1: 0}\n").unwrap();
        assert_eq!(version.as_deref(), Some("1.1.14"));
        assert!(refused.is_empty());
        let it = &items[0];
        assert_eq!(it.target, Target::Headset);
        let want = it.headset.as_ref().unwrap();
        assert_eq!(want.drivers, [HIDPP]);
        assert_eq!(want.serial.as_deref(), Some("5E2A01F7"));
        assert_eq!(want.settings, [OptionWant { key: "sidetone", found: "sidetone: 60".into(), value: Wanted::Exact(json!(60)) }]);
        assert!(it.lines[0].found.starts_with("equalizer") && it.lines[0].candela.is_none());
    }

    #[test]
    fn pro_x_2_settings_and_mice() {
        let (_, items, _) = read(b"- 1.1.14\n- _NAME: PRO X 2 LIGHTSPEED\n  _modelId: 0AF7\n  _unitId: 1234ABCD\n  headset-sidetone: 40\n  headset-auto-sleep: 10\n- _NAME: G502 X\n  dpi: 1600\n  report_rate: 1\n").unwrap();
        let want = items[0].headset.as_ref().unwrap();
        assert_eq!(want.drivers, [super::super::ghub::CENTURION]);
        assert_eq!(want.serial.as_deref(), Some("1234ABCD"));
        assert_eq!(want.settings.iter().map(|o| o.value.clone()).collect::<Vec<_>>(), [Wanted::Percent(40.0), Wanted::Minutes(10.0)]);
        assert_eq!(items[1].target, Target::Listed);
        assert_eq!(items[1].lines.len(), 2);
        assert!(read(b"just: a map\n").is_err());
    }
}
