//! The effects of Razer's Chroma REST API (`PUT /chromasdk/keyboard` and the other
//! devices): `{"effect": "CHROMA_STATIC", "param": {"color": 255}}` and the like,
//! turned into grids. Colours are Razer's `0x00BBGGRR` numbers.
//!
//! Effects: `CHROMA_NONE` (the device shows nothing from the app), `CHROMA_STATIC`
//! (one colour), `CHROMA_CUSTOM` (a grid: keyboard 6 × 22, mouse 30 LEDs in Razer's
//! old order, headset 5, mousepad 15, keypad 4 × 5, Chroma Link 5),
//! `CHROMA_CUSTOM_KEY` (keyboard grid plus key overrides) and `CHROMA_CUSTOM2`
//! (mouse 9 × 7, mousepad 20, the extended 8 × 24 keyboard with key overrides).
//! Grids may come as rows of rows or as one flat list.

use super::wire::{self, Device};
use candela_core::{ChromaGrid, Rgb};
use serde_json::Value;

/// Most colours one effect may carry (the largest is 8 × 24 + 6 × 22 = 324).
const MAX_COLORS: usize = 1024;

/// A Chroma SDK result code other than success.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RzError {
    /// A missing or malformed effect (Razer's `RZRESULT_INVALID_PARAMETER`).
    InvalidParameter,
    /// An effect id that isn't stored (`RZRESULT_NOT_FOUND`).
    NotFound,
    /// A session that isn't open (`RZRESULT_NOT_VALID_STATE`).
    NotValidState,
    /// An effect this device doesn't have (`RZRESULT_NOT_SUPPORTED`).
    NotSupported,
}

impl RzError {
    /// The number Razer's API reports for it.
    pub fn code(self) -> i64 {
        match self {
            RzError::InvalidParameter => 87,
            RzError::NotFound => 1168,
            RzError::NotValidState => 5023,
            RzError::NotSupported => 50,
        }
    }
}

/// A colour number as Razer writes it (an integer, sometimes as a float or a
/// string of digits).
fn number(v: &Value) -> Option<u32> {
    match v {
        Value::Number(n) => n
            .as_u64()
            .or_else(|| n.as_i64().map(|i| i as u64))
            .or_else(|| n.as_f64().filter(|f| f.is_finite() && *f >= 0.0).map(|f| f as u64))
            .map(|n| n as u32),
        Value::String(s) => s.trim().parse::<u32>().ok(),
        _ => None,
    }
}

/// `rows` × `cols` colours from rows of rows or one flat list (missing cells are
/// black, extra ones ignored).
fn grid_colors(v: &Value, rows: usize, cols: usize) -> Result<Vec<u32>, RzError> {
    let Value::Array(items) = v else {
        return Err(RzError::InvalidParameter);
    };
    let mut out = vec![0u32; rows * cols];
    if items.iter().any(Value::is_array) {
        if items.len() > MAX_COLORS {
            return Err(RzError::InvalidParameter);
        }
        for (r, row) in items.iter().take(rows).enumerate() {
            let Value::Array(cells) = row else {
                return Err(RzError::InvalidParameter);
            };
            if cells.len() > MAX_COLORS {
                return Err(RzError::InvalidParameter);
            }
            for (c, cell) in cells.iter().take(cols).enumerate() {
                out[r * cols + c] = number(cell).ok_or(RzError::InvalidParameter)?;
            }
        }
    } else {
        if items.len() > MAX_COLORS {
            return Err(RzError::InvalidParameter);
        }
        for (i, cell) in items.iter().take(rows * cols).enumerate() {
            out[i] = number(cell).ok_or(RzError::InvalidParameter)?;
        }
    }
    Ok(out)
}

fn grid(rows: u8, cols: u8, colors: impl IntoIterator<Item = u32>) -> ChromaGrid {
    let cells = colors
        .into_iter()
        .map(|c| {
            let [r, g, b] = wire::colorref_rgb(c);
            Rgb::new(r, g, b)
        })
        .collect();
    ChromaGrid::new(rows, cols, cells)
}

/// The grid an effect request shows on `device`: `None` for `CHROMA_NONE`.
pub fn parse_effect(device: Device, body: &Value) -> Result<Option<ChromaGrid>, RzError> {
    let effect = body
        .get("effect")
        .and_then(Value::as_str)
        .ok_or(RzError::InvalidParameter)?;
    let param = body.get("param").unwrap_or(&Value::Null);
    let field = |name: &str| param.get(name).ok_or(RzError::InvalidParameter);
    match effect {
        "CHROMA_NONE" => Ok(None),
        "CHROMA_STATIC" => {
            let color = param.get("color").unwrap_or(param);
            let color = number(color).ok_or(RzError::InvalidParameter)?;
            Ok(Some(grid(1, 1, [color])))
        }
        "CHROMA_CUSTOM" => {
            let (rows, cols) = match device {
                Device::Keyboard => (6, 22),
                // The old mouse layout: 30 LEDs, placed on the 9 × 7 grid.
                Device::Mouse => {
                    let leds = grid_colors(param, 1, 30)?;
                    let mut cells = vec![0u32; wire::MOUSE_ROWS * wire::MOUSE_COLS];
                    for (led, c) in leds.into_iter().enumerate() {
                        if let Some((r, col)) = wire::mouse_led_cell(led) {
                            cells[r * wire::MOUSE_COLS + col] = c;
                        }
                    }
                    return Ok(Some(grid(9, 7, cells)));
                }
                Device::Headset | Device::ChromaLink => (1, 5),
                Device::Mousepad => (1, 15),
                Device::Keypad => (4, 5),
            };
            let colors = grid_colors(param, rows as usize, cols as usize)?;
            Ok(Some(grid(rows, cols, colors)))
        }
        "CHROMA_CUSTOM_KEY" if device == Device::Keyboard => {
            let colors = grid_colors(field("color")?, 6, 22)?;
            let keys = grid_colors(field("key")?, 6, 22)?;
            Ok(Some(grid(6, 22, colors.into_iter().zip(keys).map(|(c, k)| wire::with_key(c, k)))))
        }
        "CHROMA_CUSTOM2" => match device {
            Device::Keyboard => {
                let colors = grid_colors(field("color")?, wire::EXTENDED_ROWS, wire::EXTENDED_COLS)?;
                let keys = match param.get("key") {
                    Some(k) => grid_colors(k, 6, 22)?,
                    None => vec![0; 132],
                };
                Ok(Some(grid(6, 22, wire::keyboard_from_extended(&colors, &keys))))
            }
            Device::Mouse => Ok(Some(grid(9, 7, grid_colors(param, 9, 7)?))),
            Device::Mousepad => Ok(Some(grid(1, 20, grid_colors(param, 1, 20)?))),
            _ => Err(RzError::NotSupported),
        },
        "CHROMA_CUSTOM_KEY" => Err(RzError::NotSupported),
        _ => Err(RzError::InvalidParameter),
    }
}

/// The effect ids of a `PUT`/`DELETE /chromasdk/effect` body: `{"id": "…"}` or
/// `{"ids": ["…", …]}` (at most 256).
pub fn effect_ids(body: &Value) -> Result<Vec<String>, RzError> {
    if let Some(id) = body.get("id").and_then(Value::as_str) {
        return Ok(vec![id.to_string()]);
    }
    let ids = body
        .get("ids")
        .and_then(Value::as_array)
        .ok_or(RzError::InvalidParameter)?;
    if ids.len() > 256 {
        return Err(RzError::InvalidParameter);
    }
    ids.iter()
        .map(|v| v.as_str().map(str::to_string).ok_or(RzError::InvalidParameter))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const RED: u32 = 0x0000_00FF;
    const BLUE: u32 = 0x00FF_0000;

    #[test]
    fn static_and_none() {
        let g = parse_effect(Device::Keyboard, &json!({"effect": "CHROMA_STATIC", "param": {"color": RED}}))
            .unwrap()
            .unwrap();
        assert_eq!(g.at(3, 7), Rgb::new(255, 0, 0));
        assert_eq!(parse_effect(Device::Mouse, &json!({"effect": "CHROMA_NONE"})), Ok(None));
        // Lenient: a bare number, a float.
        let g = parse_effect(Device::ChromaLink, &json!({"effect": "CHROMA_STATIC", "param": 16711680.0}))
            .unwrap()
            .unwrap();
        assert_eq!(g.at(0, 0), Rgb::new(0, 0, 255));
    }

    #[test]
    fn keyboard_grids() {
        let mut rows = vec![vec![0u32; 22]; 6];
        rows[2][3] = RED;
        let g = parse_effect(Device::Keyboard, &json!({"effect": "CHROMA_CUSTOM", "param": rows}))
            .unwrap()
            .unwrap();
        assert_eq!((g.rows(), g.cols()), (6, 22));
        assert_eq!(g.at(2, 3), Rgb::new(255, 0, 0));
        assert_eq!(g.at(2, 4), Rgb::BLACK);
        let mut keys = vec![vec![0u32; 22]; 6];
        keys[2][4] = wire::KEY_FLAG | BLUE;
        keys[2][3] = BLUE; // no flag: the grid's colour stays
        let g = parse_effect(
            Device::Keyboard,
            &json!({"effect": "CHROMA_CUSTOM_KEY", "param": {"color": rows, "key": keys}}),
        )
        .unwrap()
        .unwrap();
        assert_eq!(g.at(2, 3), Rgb::new(255, 0, 0));
        assert_eq!(g.at(2, 4), Rgb::new(0, 0, 255));
        let mut ext = vec![vec![0u32; 24]; 8];
        ext[1][1] = BLUE;
        let g = parse_effect(Device::Keyboard, &json!({"effect": "CHROMA_CUSTOM2", "param": {"color": ext}}))
            .unwrap()
            .unwrap();
        assert_eq!(g.at(0, 0), Rgb::new(0, 0, 255));
    }

    #[test]
    fn other_devices() {
        let mut mouse = vec![vec![0u32; 7]; 9];
        mouse[7][3] = RED;
        let g = parse_effect(Device::Mouse, &json!({"effect": "CHROMA_CUSTOM2", "param": mouse}))
            .unwrap()
            .unwrap();
        assert_eq!(g.at(7, 3), Rgb::new(255, 0, 0));
        // The old mouse layout: LED 2 is the logo.
        let mut leds = vec![0u32; 30];
        leds[2] = BLUE;
        let g = parse_effect(Device::Mouse, &json!({"effect": "CHROMA_CUSTOM", "param": leds}))
            .unwrap()
            .unwrap();
        assert_eq!(g.at(7, 3), Rgb::new(0, 0, 255));
        let g = parse_effect(Device::Headset, &json!({"effect": "CHROMA_CUSTOM", "param": [RED, BLUE]}))
            .unwrap()
            .unwrap();
        assert_eq!(g.cells().len(), 5);
        assert_eq!(g.at(0, 1), Rgb::new(0, 0, 255));
        let g = parse_effect(Device::Mousepad, &json!({"effect": "CHROMA_CUSTOM2", "param": vec![RED; 20]}))
            .unwrap()
            .unwrap();
        assert_eq!(g.cells().len(), 20);
        let g = parse_effect(Device::Keypad, &json!({"effect": "CHROMA_CUSTOM", "param": vec![vec![RED; 5]; 4]}))
            .unwrap()
            .unwrap();
        assert_eq!((g.rows(), g.cols()), (4, 5));
        // A flat list for a 2D grid works too.
        let g = parse_effect(Device::Keypad, &json!({"effect": "CHROMA_CUSTOM", "param": vec![BLUE; 20]}))
            .unwrap()
            .unwrap();
        assert_eq!(g.at(3, 4), Rgb::new(0, 0, 255));
    }

    #[test]
    fn bad_requests() {
        use RzError::*;
        assert_eq!(parse_effect(Device::Keyboard, &json!({})), Err(InvalidParameter));
        assert_eq!(parse_effect(Device::Keyboard, &json!({"effect": "CHROMA_WAVE"})), Err(InvalidParameter));
        assert_eq!(parse_effect(Device::Keyboard, &json!({"effect": "CHROMA_STATIC", "param": {}})), Err(InvalidParameter));
        assert_eq!(parse_effect(Device::Keyboard, &json!({"effect": "CHROMA_CUSTOM", "param": "red"})), Err(InvalidParameter));
        assert_eq!(parse_effect(Device::Keyboard, &json!({"effect": "CHROMA_CUSTOM", "param": [["x"]]})), Err(InvalidParameter));
        assert_eq!(parse_effect(Device::Headset, &json!({"effect": "CHROMA_CUSTOM2", "param": [1]})), Err(NotSupported));
        assert_eq!(parse_effect(Device::Mouse, &json!({"effect": "CHROMA_CUSTOM_KEY", "param": {}})), Err(NotSupported));
        assert_eq!(parse_effect(Device::Keyboard, &json!({"effect": "CHROMA_CUSTOM", "param": vec![0; 5000]})), Err(InvalidParameter));
        assert_eq!(InvalidParameter.code(), 87);
    }

    #[test]
    fn effect_id_bodies() {
        assert_eq!(effect_ids(&json!({"id": "a"})), Ok(vec!["a".to_string()]));
        assert_eq!(effect_ids(&json!({"ids": ["a", "b"]})), Ok(vec!["a".to_string(), "b".to_string()]));
        assert_eq!(effect_ids(&json!({"ids": [1]})), Err(RzError::InvalidParameter));
        assert_eq!(effect_ids(&json!({})), Err(RzError::InvalidParameter));
    }
}
