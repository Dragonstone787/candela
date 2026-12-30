//! A keyboard's keys as one matrix zone, from each key's place on a grid: what the
//! Ducky and Das Keyboard drivers share.

use candela_core::{ZoneInfo, ZoneLayout};

/// A key: its row and column on the grid, its LED number and its name.
pub(crate) type Placed<'a> = (u8, u8, u8, &'a str);

/// The zone "Keys" from `keys`, and the LED number of each of its LEDs: the empty
/// rows and columns of the grid left out, the LEDs in reading order.
pub(crate) fn matrix(mut keys: Vec<Placed<'_>>) -> (ZoneInfo, Vec<u8>) {
    keys.sort_unstable();
    let mut rows: Vec<u8> = keys.iter().map(|k| k.0).collect();
    let mut cols: Vec<u8> = keys.iter().map(|k| k.1).collect();
    rows.dedup();
    cols.sort_unstable();
    cols.dedup();
    let (width, height) = (cols.len().max(1), rows.len().max(1));
    let mut map = vec![None; width * height];
    for (i, k) in keys.iter().enumerate() {
        let r = rows.iter().position(|&x| x == k.0).unwrap_or(0);
        let c = cols.iter().position(|&x| x == k.1).unwrap_or(0);
        map[r * width + c] = Some(i as u16);
    }
    let layout = ZoneLayout::Matrix {
        width: width as u16,
        height: height as u16,
        map,
    };
    let mut zone = ZoneInfo::new("Keys", keys.len(), layout);
    zone.led_names = keys.iter().map(|k| k.3.to_string()).collect();
    (zone, keys.iter().map(|k| k.2).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_rows_and_columns_are_left_out() {
        let (zone, leds) = matrix(vec![(3, 9, 7, "B"), (1, 2, 5, "A"), (3, 2, 6, "C")]);
        assert_eq!(leds, [5, 6, 7]);
        assert_eq!(zone.led_names, ["A", "C", "B"]);
        assert_eq!(
            zone.layout,
            ZoneLayout::Matrix {
                width: 2,
                height: 2,
                map: vec![Some(0), None, Some(1), Some(2)],
            }
        );
    }
}
