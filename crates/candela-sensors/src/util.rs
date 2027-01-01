//! Small helpers shared by the sources: locale-independent number parsing, CPU
//! name cleanup, id sanitising and bounded file reads.

use candela_core::{SensorKind, SensorReading};
#[cfg(target_os = "linux")]
use std::io::Read;
use std::path::Path;

/// Builds a reading with an explicit unit (one allocation for the unit instead of two).
pub(crate) fn reading(
    id: impl Into<String>,
    hardware: impl Into<String>,
    kind: SensorKind,
    label: impl Into<String>,
    value: f64,
    unit: &str,
) -> SensorReading {
    SensorReading {
        id: id.into(),
        hardware: hardware.into(),
        kind,
        label: label.into(),
        value,
        unit: unit.to_string(),
    }
}

/// Eight hexadecimal digits that tell a serial number, a MAC address or a GUID from
/// another in an id, without it.
#[cfg(any(target_os = "linux", windows))]
pub(crate) fn short_hash(of: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(of)[..4].iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether the PCI device whose `power/runtime_status` file (Linux) this is
/// sleeps. The kernel answers without waking it.
pub(crate) fn asleep(runtime_status: &Path) -> bool {
    std::fs::read_to_string(runtime_status).is_ok_and(|s| s.trim() == "suspended")
}

/// Characters some locales use to group thousands (never the decimal separator).
fn is_group_separator(c: char) -> bool {
    matches!(
        c,
        '\'' | '\u{2019}' | '\u{00A0}' | '\u{202F}' | '\u{2009}' | '\u{2007}'
    )
}

/// Parses a number written in any locale and returns it with the rest of the
/// text (usually the unit), e.g. `"54,2 °C"` gives `(54.2, "°C")`.
///
/// Accepts a decimal point or comma, thousands separators (`1.234,5`,
/// `1,234.5`, `1 234,5` with a no-break space, `1'234.5`), a leading `+`, `-`
/// or Unicode minus, and an exponent. A single `.` or `,` is always taken as the
/// decimal separator, which is what number formats without grouping produce
/// (LibreHardwareMonitor's are like that). Returns `None` for text without a
/// leading number, such as `"-"`, `""` or `"NaN"`.
pub(crate) fn parse_localized(text: &str) -> Option<(f64, &str)> {
    let s = text.trim_start_matches(|c: char| c.is_whitespace() || is_group_separator(c));
    let mut chars = s.char_indices().peekable();
    let mut negative = false;
    if let Some(&(_, c)) = chars.peek() {
        if c == '-' || c == '\u{2212}' {
            negative = true;
            chars.next();
        } else if c == '+' {
            chars.next();
        }
    }

    // Digits and separators, as they appear.
    let mut body = String::new();
    let mut end = s.len();
    let mut saw_digit = false;
    while let Some(&(i, c)) = chars.peek() {
        if c.is_ascii_digit() {
            saw_digit = true;
            body.push(c);
        } else if c == '.' || c == ',' {
            body.push(c);
        } else if is_group_separator(c) {
            // A group separator only counts when a digit follows it; otherwise it
            // separates the number from its unit.
            let next_is_digit = s[i + c.len_utf8()..]
                .chars()
                .next()
                .is_some_and(|n| n.is_ascii_digit());
            if !next_is_digit {
                end = i;
                break;
            }
        } else {
            end = i;
            break;
        }
        chars.next();
    }
    if !saw_digit {
        return None;
    }
    // Trailing separators belong to the text, not the number ("5." is fine, "5.," is not).
    let body = body.trim_end_matches([',', '.']);

    let dots = body.matches('.').count();
    let commas = body.matches(',').count();
    let decimal = match (dots, commas) {
        (0, 0) => None,
        (_, 0) if dots > 1 => None,
        (0, _) if commas > 1 => None,
        (_, 0) => Some('.'),
        (0, _) => Some(','),
        _ => {
            // Both appear: the last one is the decimal separator.
            let last_dot = body.rfind('.').unwrap_or(0);
            let last_comma = body.rfind(',').unwrap_or(0);
            Some(if last_dot > last_comma { '.' } else { ',' })
        }
    };
    let mut normalized = String::with_capacity(body.len() + 8);
    if negative {
        normalized.push('-');
    }
    for c in body.chars() {
        if c.is_ascii_digit() {
            normalized.push(c);
        } else if Some(c) == decimal {
            normalized.push('.');
        }
    }

    // Optional exponent directly after the number ("1,5E+03").
    let mut rest = &s[end..];
    let bytes = rest.as_bytes();
    if matches!(bytes.first(), Some(b'e' | b'E')) {
        let mut j = 1;
        if matches!(bytes.get(1), Some(b'+' | b'-')) {
            j = 2;
        }
        let digits = bytes[j..].iter().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0 {
            normalized.push('e');
            normalized.push_str(&rest[1..j + digits]);
            rest = &rest[j + digits..];
        }
    }

    let value: f64 = normalized.parse().ok()?;
    value.is_finite().then_some((value, rest.trim()))
}

/// Shortens a CPU brand string the way monitoring tools show it:
/// `"AMD Ryzen 9 7950X3D 16-Core Processor"` becomes `"AMD Ryzen 9 7950X3D"` and
/// `"Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz"` becomes `"Intel Core i7-8700K"`.
pub(crate) fn clean_cpu_name(raw: &str) -> String {
    let mut s = raw.to_string();
    for mark in ["(R)", "(r)", "(TM)", "(tm)", "®", "™"] {
        s = s.replace(mark, "");
    }
    if let Some(at) = s.find(" @ ") {
        s.truncate(at);
    }
    let mut words: Vec<&str> = s.split_whitespace().collect();
    if words
        .last()
        .is_some_and(|w| w.eq_ignore_ascii_case("Processor"))
    {
        words.pop();
    }
    if words.last().is_some_and(|w| {
        let lower = w.to_ascii_lowercase();
        lower
            .strip_suffix("-core")
            .or_else(|| lower.strip_suffix("-cores"))
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    }) {
        words.pop();
    }
    words.retain(|w| *w != "CPU");
    let cleaned = words.join(" ");
    if cleaned.is_empty() {
        raw.trim().to_string()
    } else {
        cleaned
    }
}

/// Makes `text` safe for use inside a sensor id: keeps ASCII letters, digits and
/// `. _ - :`, replaces runs of anything else with a single `_`.
pub(crate) fn sanitize_id(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending_underscore = false;
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':') {
            if pending_underscore && !out.is_empty() {
                out.push('_');
            }
            pending_underscore = false;
            out.push(c);
        } else {
            pending_underscore = true;
        }
    }
    out
}

/// Reads a small text file (at most 64 KiB) and returns it trimmed, or `None`
/// if it cannot be read or is empty.
#[cfg(target_os = "linux")]
pub(crate) fn read_trimmed(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut text = String::new();
    file.take(64 * 1024).read_to_string(&mut text).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Parses an integer as written by sysfs (decimal, surrounding whitespace allowed).
#[cfg(target_os = "linux")]
pub(crate) fn parse_int(bytes: &[u8]) -> Option<i64> {
    std::str::from_utf8(bytes).ok()?.trim().parse().ok()
}

/// Reads a hexadecimal sysfs value such as `0x1002`.
#[cfg(target_os = "linux")]
pub(crate) fn read_hex(path: &Path) -> Option<u32> {
    let text = read_trimmed(path)?;
    let digits = text.strip_prefix("0x").unwrap_or(&text);
    u32::from_str_radix(digits, 16).ok()
}

/// Mbit/s in one MB/s as LibreHardwareMonitor's and HWiNFO's throughput is read
/// (1024 × 1024 bytes): a network adapter's speed is given in Mbit/s, as Candela's
/// own adapters' (`net/`), so the numbers on one page can be compared. Drives stay
/// in MB/s.
pub(crate) const MBIT_PER_MB: f64 = 8.0 * 1024.0 * 1024.0 / 1e6;

#[cfg(test)]
mod tests {
    use super::*;

    fn num(text: &str) -> Option<f64> {
        parse_localized(text).map(|(v, _)| v)
    }

    #[test]
    fn parses_decimal_comma_and_point() {
        assert_eq!(parse_localized("54,2 °C"), Some((54.2, "°C")));
        assert_eq!(parse_localized("54.2 °C"), Some((54.2, "°C")));
        assert_eq!(parse_localized("1,104 V"), Some((1.104, "V")));
        assert_eq!(parse_localized("  7 RPM"), Some((7.0, "RPM")));
        assert_eq!(parse_localized("12 %"), Some((12.0, "%")));
        assert_eq!(parse_localized("0,000 V"), Some((0.0, "V")));
        assert_eq!(parse_localized("3.5"), Some((3.5, "")));
        assert_eq!(parse_localized("42W"), Some((42.0, "W")));
    }

    #[test]
    fn parses_grouping_and_signs() {
        assert_eq!(num("1.234,5 MHz"), Some(1234.5));
        assert_eq!(num("1,234.5 MHz"), Some(1234.5));
        assert_eq!(num("1\u{00A0}234,5 W"), Some(1234.5));
        assert_eq!(num("1\u{202F}234,5 W"), Some(1234.5));
        assert_eq!(num("1'234.5"), Some(1234.5));
        assert_eq!(num("1\u{2019}234.5"), Some(1234.5));
        assert_eq!(num("1.234.567"), Some(1_234_567.0));
        assert_eq!(num("1,234,567"), Some(1_234_567.0));
        assert_eq!(num("\u{2212}3,5 °C"), Some(-3.5));
        assert_eq!(num("-3.5 °C"), Some(-3.5));
        assert_eq!(num("+5,0 V"), Some(5.0));
        assert_eq!(num("1,5E+03 W"), Some(1500.0));
        assert_eq!(parse_localized("1,5E+03 W").map(|(_, u)| u), Some("W"));
    }

    #[test]
    fn unit_after_no_break_space() {
        assert_eq!(parse_localized("54,2\u{00A0}°C"), Some((54.2, "°C")));
        assert_eq!(parse_localized("54,2\u{202F}%"), Some((54.2, "%")));
    }

    #[test]
    fn rejects_non_numbers() {
        assert_eq!(num("-"), None);
        assert_eq!(num(""), None);
        assert_eq!(num("NaN"), None);
        assert_eq!(num("n/a"), None);
        assert_eq!(num(". °C"), None);
    }

    #[test]
    fn cleans_cpu_names() {
        assert_eq!(
            clean_cpu_name("AMD Ryzen 9 7950X3D 16-Core Processor"),
            "AMD Ryzen 9 7950X3D"
        );
        assert_eq!(
            clean_cpu_name("AMD Ryzen 7 5800X 8-Core Processor            "),
            "AMD Ryzen 7 5800X"
        );
        assert_eq!(
            clean_cpu_name("Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz"),
            "Intel Core i7-8700K"
        );
        assert_eq!(
            clean_cpu_name("13th Gen Intel(R) Core(TM) i9-13900K"),
            "13th Gen Intel Core i9-13900K"
        );
        assert_eq!(
            clean_cpu_name("Intel(R) Xeon(R) CPU E5-2690 v4 @ 2.60GHz"),
            "Intel Xeon E5-2690 v4"
        );
        assert_eq!(
            clean_cpu_name("AMD Ryzen Threadripper PRO 5995WX 64-Cores"),
            "AMD Ryzen Threadripper PRO 5995WX"
        );
        assert_eq!(clean_cpu_name("Processor"), "Processor");
    }

    #[test]
    fn sanitizes_ids() {
        assert_eq!(sanitize_id("GPU Core"), "GPU_Core");
        assert_eq!(sanitize_id("  a//b  "), "a_b");
        assert_eq!(sanitize_id("020500F4:x.y-z"), "020500F4:x.y-z");
        assert_eq!(sanitize_id("°C"), "C");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn parses_sysfs_ints() {
        assert_eq!(parse_int(b"45250\n"), Some(45250));
        assert_eq!(parse_int(b"-12\n"), Some(-12));
        assert_eq!(parse_int(b"x"), None);
    }
}
