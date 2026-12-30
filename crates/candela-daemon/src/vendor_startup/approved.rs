//! Windows' "Startup apps" switch for a Run value or a Startup-folder file: a
//! `REG_BINARY` value of the same name under `...\Explorer\StartupApproved`
//! (section 4.1 of docs/protocols/windows-autostart.md). Byte 0's lowest bit set
//! means off; bytes 4 to 11 hold the time it was turned off (a FILETIME); no value
//! at all means on.

/// The value's length as Windows writes it.
pub const LEN: usize = 12;

/// Seconds from 1601-01-01 (FILETIME's start) to 1970-01-01 (Unix time's).
const FILETIME_EPOCH_S: u64 = 11_644_473_600;

/// `unix_s` (seconds since 1970, UTC) as a FILETIME: 100-ns steps since 1601.
pub fn filetime(unix_s: u64) -> u64 {
    (unix_s + FILETIME_EPOCH_S) * 10_000_000
}

/// Whether the value turns its entry off: bit 0 of byte 0, whatever the other
/// bits are. No value is on; an empty one tells nothing (`None`).
pub fn is_off(value: Option<&[u8]>) -> Option<bool> {
    match value {
        None => Some(false),
        Some(v) => v.first().map(|b| b & 1 == 1),
    }
}

/// What "off" writes, or `None` when nothing is to be written: the entry is off
/// already, or its value is shorter than Windows writes (not seen; left as it
/// is, section 8). Without a value: Task Manager's form, `03 00 00 00` and the
/// time. With one: its bit 0 set and the time in bytes 4 to 11, every other byte
/// kept.
pub fn turned_off(value: Option<&[u8]>, unix_s: u64) -> Option<Vec<u8>> {
    let time = filetime(unix_s).to_le_bytes();
    match value {
        None => {
            let mut v = vec![0x03, 0, 0, 0];
            v.extend_from_slice(&time);
            Some(v)
        }
        Some(v) if v.len() < LEN || v[0] & 1 == 1 => None,
        Some(v) => {
            let mut out = v.to_vec();
            out[0] |= 1;
            out[4..LEN].copy_from_slice(&time);
            Some(out)
        }
    }
}

/// Whether a value can be switched by [`turned_off`] at all (none, or one of at
/// least [`LEN`] bytes).
pub fn understood(value: Option<&[u8]>) -> bool {
    value.is_none_or(|v| v.len() >= LEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-17 12:00:00 UTC, the moment of the description's golden values.
    const NOON: u64 = 1_797_508_800;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    #[test]
    fn the_time_is_a_filetime() {
        assert_eq!(filetime(NOON), 134_419_824_000_000_000);
        assert_eq!(filetime(NOON), 0x01DD_8E1E_244A_6000);
    }

    #[test]
    fn golden_values_turn_off() {
        // 13.1: no value yet.
        assert_eq!(turned_off(None, NOON), Some(hex("03 00 00 00 00 60 4a 24 1e 8e dd 01")));
        // 13.2: Settings' form of a user entry.
        let user = hex("00 00 00 00 00 00 00 00 00 00 00 00");
        assert_eq!(turned_off(Some(&user), NOON), Some(hex("01 00 00 00 00 60 4a 24 1e 8e dd 01")));
        // 13.3: Settings' form of a machine entry.
        let machine = hex("04 00 00 00 00 00 00 00 00 00 00 00");
        assert_eq!(turned_off(Some(&machine), NOON), Some(hex("05 00 00 00 00 60 4a 24 1e 8e dd 01")));
        // 13.5: off already, nothing is written.
        let off = hex("03 00 00 00 73 3e 1b 64 92 7a dd 01");
        assert_eq!(turned_off(Some(&off), NOON), None);
    }

    #[test]
    fn golden_values_read() {
        // 13.4.
        for (first, off) in [(0x02, false), (0x03, true), (0x06, false), (0x07, true), (0x00, false), (0x01, true)] {
            let mut v = vec![0u8; LEN];
            v[0] = first;
            assert_eq!(is_off(Some(&v)), Some(off), "{first:02x}");
        }
        assert_eq!(is_off(None), Some(false));
        assert_eq!(is_off(Some(&hex("03 00 00 00 73 3e 1b 64 92 7a dd 01"))), Some(true));
        assert_eq!(is_off(Some(&[])), None);
    }

    #[test]
    fn other_bytes_are_kept_and_short_values_left_alone() {
        let mut odd = hex("06 aa bb cc 00 00 00 00 00 00 00 00 ee ff");
        let out = turned_off(Some(&odd), NOON).unwrap();
        odd[0] = 0x07;
        odd[4..12].copy_from_slice(&hex("00 60 4a 24 1e 8e dd 01"));
        assert_eq!(out, odd, "bytes 1 to 3 and beyond 12 stay");
        let short = hex("02 00 00 00");
        assert_eq!(turned_off(Some(&short), NOON), None);
        assert!(!understood(Some(&short)) && understood(None));
    }
}
