//! SpeedFan's `speedfansens.cfg` (description 3.4, 4.8), as far as the
//! description settles it: blocks from `xxx <kind> from <source>` to
//! `xxx end`; a curve block (`FanControllerTemp`) holds its sensor,
//! `MinTemp`, `MaxTemp`, `hysteresis` and 16 `ControlPoints`. Which
//! temperature each of the 16 values belongs to is only a guess (open
//! question 9), so the curves are shown, never imported.

use super::plan::{Offer, Outcome, Translated};

/// One curve block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SfCurve {
    /// `FanController <n>`.
    pub controller: String,
    pub sensor: Option<String>,
    pub min_temp: Option<String>,
    pub max_temp: Option<String>,
    pub hysteresis: Option<String>,
    pub values: Vec<f64>,
}

/// The curve blocks of a file; an error when it has the shape of none.
pub fn parse(bytes: &[u8]) -> Result<Vec<SfCurve>, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut out = Vec::new();
    let mut cur: Option<SfCurve> = None;
    let mut blocks = 0;
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("xxx ") {
            if rest.trim() == "end" {
                out.extend(cur.take());
                continue;
            }
            blocks += 1;
            cur = rest
                .split_once(" from ")
                .filter(|(kind, _)| kind.trim() == "FanControllerTemp")
                .map(|(_, src)| SfCurve { controller: src.trim().to_string(), ..SfCurve::default() });
            continue;
        }
        let Some(c) = cur.as_mut() else {
            continue;
        };
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let v = v.trim().to_string();
        match k.trim() {
            "temp" => c.sensor = Some(v.split_once(" from ").map_or(v.clone(), |(_, s)| s.trim().to_string())),
            "MinTemp" => c.min_temp = Some(v),
            "MaxTemp" => c.max_temp = Some(v),
            "hysteresis" => c.hysteresis = Some(v),
            "ControlPoints" => c.values = v.split_whitespace().filter_map(|x| x.parse().ok()).collect(),
            _ => {}
        }
    }
    if blocks == 0 {
        return Err("no xxx blocks: not SpeedFan’s sensor file".into());
    }
    Ok(out)
}

/// The curves as offers that can't be imported, with what they hold.
pub fn translate(curves: &[SfCurve]) -> Translated {
    let mut out = Translated::default();
    for (i, c) in curves.iter().enumerate() {
        let dash = |v: &Option<String>| v.clone().unwrap_or_else(|| "–".into());
        let mut notes = vec![
            format!("Temperature: {}; from {} to {} °C; hysteresis {}.", dash(&c.sensor), dash(&c.min_temp), dash(&c.max_temp), dash(&c.hysteresis)),
            format!("Its {} values: {} %.", c.values.len(), c.values.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ")),
        ];
        notes.push("SpeedFan names fans and sensors by chip and port address: matching them is always by hand.".into());
        out.offers.push(Offer {
            key: format!("speedfan:{i}"),
            name: if c.controller.is_empty() { format!("Curve {}", i + 1) } else { c.controller.clone() },
            kind: "speedfan".into(),
            outputs: Vec::new(),
            outcome: Outcome::No {
                why: "which temperature each of SpeedFan’s values belongs to isn’t confirmed yet, so Candela shows the curve and doesn’t import it".into(),
                members: Vec::new(),
                approx: None,
            },
            left_out: Vec::new(),
            notes,
        });
    }
    out
}
