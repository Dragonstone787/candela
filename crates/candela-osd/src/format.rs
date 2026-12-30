//! Numbers as the OSD writes them: the LCD dashboards' formatting (`"--"` for a
//! missing value, never `"-0"`), and how many decimals a value gets when nobody
//! said.

/// `v` with `decimals` places, or `"--"` without a value.
pub fn number(v: Option<f64>, decimals: u8) -> String {
    candela_lcd::render::format_number(v, decimals)
}

/// Decimals for a value with no fixed format (a signal): three significant digits
/// or so, never more than two places.
pub fn auto_decimals(v: f64) -> u8 {
    let a = v.abs();
    if !a.is_finite() || a >= 100.0 {
        0
    } else if a >= 10.0 {
        1
    } else {
        2
    }
}

/// `v` with [`auto_decimals`] places, or `"--"`.
pub fn auto(v: Option<f64>) -> String {
    let decimals = v.map_or(0, auto_decimals);
    number(v, decimals)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_with_fixed_decimals() {
        assert_eq!(number(Some(143.6), 0), "144");
        assert_eq!(number(Some(6.94), 1), "6.9");
        assert_eq!(number(Some(-0.04), 1), "0.0");
        assert_eq!(number(None, 1), "--");
        assert_eq!(number(Some(f64::NAN), 0), "--");
        assert_eq!(number(Some(f64::INFINITY), 0), "--");
    }

    #[test]
    fn automatic_decimals_keep_about_three_digits() {
        assert_eq!(auto(Some(412.4)), "412");
        assert_eq!(auto(Some(-12.34)), "-12.3");
        assert_eq!(auto(Some(0.756)), "0.76");
        assert_eq!(auto(Some(0.0)), "0.00");
        assert_eq!(auto(None), "--");
        assert_eq!(auto_decimals(f64::NAN), 0);
    }
}
