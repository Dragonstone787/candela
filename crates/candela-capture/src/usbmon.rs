//! Linux usbmon's binary event header (`Documentation/usb/usbmon.rst`), as read
//! from `/dev/usbmonN` and as stored in pcap files with the link types
//! `LINKTYPE_USB_LINUX` (189, the first 48 bytes) and `LINKTYPE_USB_LINUX_MMAPPED`
//! (220, all 64 bytes). Fields are in the capturing machine's byte order.
//!
//! | offset | field | |
//! |---|---|---|
//! | 0 | `id` u64 | URB tag, the same for submission and callback |
//! | 8 | `type` u8 | `'S'` submission, `'C'` callback, `'E'` submission error |
//! | 9 | `xfer_type` u8 | 0 isochronous, 1 interrupt, 2 control, 3 bulk |
//! | 10 | `epnum` u8 | bit 7: IN |
//! | 11 | `devnum` u8 | device address |
//! | 12 | `busnum` u16 | |
//! | 14 | `flag_setup` u8 | 0: `setup` holds the setup packet |
//! | 15 | `flag_data` u8 | 0: data follows |
//! | 16 | `ts_sec` i64, `ts_usec` i32 | |
//! | 28 | `status` i32 | 0 or a negative errno |
//! | 32 | `length` u32, `len_cap` u32 | transfer length, captured length |
//! | 40 | `setup` [u8; 8] | (isochronous: error count, descriptor count) |
//! | 48 | `interval`, `start_frame`, `xfer_flags`, `ndesc` | 64-byte form only |

pub const LINKTYPE_USB_LINUX: u32 = 189;
pub const LINKTYPE_USB_LINUX_MMAPPED: u32 = 220;
/// Header sizes.
pub const HEADER_LEN: usize = 48;
pub const HEADER_LEN_MMAPPED: usize = 64;

/// A parsed event header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub id: u64,
    pub kind: u8,
    pub xfer_type: u8,
    pub epnum: u8,
    pub devnum: u8,
    pub busnum: u16,
    pub flag_setup: u8,
    pub flag_data: u8,
    pub ts_sec: i64,
    pub ts_usec: i32,
    pub status: i32,
    pub length: u32,
    pub len_cap: u32,
    pub setup: [u8; 8],
    /// Isochronous descriptors in front of the data (64-byte form).
    pub ndesc: u32,
}

impl Header {
    pub fn ts_us(&self) -> i64 {
        self.ts_sec
            .saturating_mul(1_000_000)
            .saturating_add(i64::from(self.ts_usec))
    }
}

/// Reads an event: the header and the data after it. `mmapped` is the 64-byte form;
/// `big_endian` the capturing machine's byte order.
pub fn parse(packet: &[u8], mmapped: bool, big_endian: bool) -> Result<(Header, &[u8]), String> {
    let len = if mmapped {
        HEADER_LEN_MMAPPED
    } else {
        HEADER_LEN
    };
    if packet.len() < len {
        return Err(format!(
            "a usbmon event of {} bytes, shorter than its {len}-byte header",
            packet.len()
        ));
    }
    let u16_at = |at: usize| {
        let w = [packet[at], packet[at + 1]];
        if big_endian {
            u16::from_be_bytes(w)
        } else {
            u16::from_le_bytes(w)
        }
    };
    let u32_at = |at: usize| {
        let w = [packet[at], packet[at + 1], packet[at + 2], packet[at + 3]];
        if big_endian {
            u32::from_be_bytes(w)
        } else {
            u32::from_le_bytes(w)
        }
    };
    let u64_at = |at: usize| {
        let mut w = [0u8; 8];
        w.copy_from_slice(&packet[at..at + 8]);
        if big_endian {
            u64::from_be_bytes(w)
        } else {
            u64::from_le_bytes(w)
        }
    };
    let mut setup = [0u8; 8];
    setup.copy_from_slice(&packet[40..48]);
    let h = Header {
        id: u64_at(0),
        kind: packet[8],
        xfer_type: packet[9],
        epnum: packet[10],
        devnum: packet[11],
        busnum: u16_at(12),
        flag_setup: packet[14],
        flag_data: packet[15],
        ts_sec: u64_at(16) as i64,
        ts_usec: u32_at(24) as i32,
        status: u32_at(28) as i32,
        length: u32_at(32),
        len_cap: u32_at(36),
        setup,
        ndesc: if mmapped { u32_at(60) } else { 0 },
    };
    let mut start = len;
    // In the 64-byte form an isochronous event's descriptors (16 bytes each) come
    // before the data.
    if mmapped && h.xfer_type == 0 {
        start = start
            .saturating_add((h.ndesc as usize).saturating_mul(16))
            .min(packet.len());
    }
    let end = start.saturating_add(h.len_cap as usize).min(packet.len());
    Ok((h, &packet[start..end]))
}

/// An event in the 64-byte form, little-endian, for tests.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn write(
    id: u64,
    kind: u8,
    xfer_type: u8,
    epnum: u8,
    devnum: u8,
    busnum: u16,
    ts_us: i64,
    status: i32,
    setup: Option<[u8; 8]>,
    data: &[u8],
) -> Vec<u8> {
    let mut b = Vec::with_capacity(HEADER_LEN_MMAPPED + data.len());
    b.extend_from_slice(&id.to_le_bytes());
    b.extend_from_slice(&[kind, xfer_type, epnum, devnum]);
    b.extend_from_slice(&busnum.to_le_bytes());
    b.push(if setup.is_some() { 0 } else { b'-' });
    b.push(if data.is_empty() { b'<' } else { 0 });
    b.extend_from_slice(&ts_us.div_euclid(1_000_000).to_le_bytes());
    b.extend_from_slice(&(ts_us.rem_euclid(1_000_000) as i32).to_le_bytes());
    b.extend_from_slice(&status.to_le_bytes());
    b.extend_from_slice(&(data.len() as u32).to_le_bytes());
    b.extend_from_slice(&(data.len() as u32).to_le_bytes());
    b.extend_from_slice(&setup.unwrap_or_default());
    b.extend_from_slice(&[0; 16]);
    b.extend_from_slice(data);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_round_trip_in_both_forms() {
        let setup = [0x21, 0x09, 0x00, 0x02, 0x00, 0x00, 0x02, 0x00];
        let b = write(
            0xDEAD_BEEF,
            b'S',
            2,
            0x00,
            7,
            3,
            10_000_042,
            -115,
            Some(setup),
            &[0xAA, 0xBB],
        );
        assert_eq!(b.len(), 66);
        let (h, data) = parse(&b, true, false).unwrap();
        assert_eq!(
            (h.id, h.kind, h.xfer_type, h.devnum, h.busnum),
            (0xDEAD_BEEF, b'S', 2, 7, 3)
        );
        assert_eq!((h.flag_setup, h.status, h.ts_us()), (0, -115, 10_000_042));
        assert_eq!(h.setup, setup);
        assert_eq!(data, [0xAA, 0xBB]);

        // The 48-byte form (LINKTYPE_USB_LINUX): the same fields, data right after.
        let mut short = b[..48].to_vec();
        short.extend_from_slice(&[0xAA, 0xBB]);
        let (h48, data) = parse(&short, false, false).unwrap();
        assert_eq!((h48.id, h48.setup, h48.ndesc), (h.id, h.setup, 0));
        assert_eq!(data, [0xAA, 0xBB]);
    }

    #[test]
    fn big_endian_events_and_cut_data() {
        let mut b = write(1, b'C', 1, 0x81, 2, 1, 0, 0, None, &[1, 2, 3, 4]);
        // Swap the multi-byte fields a big-endian machine would have written.
        b[0..8].reverse();
        b[12..14].reverse();
        b[16..24].reverse();
        b[24..28].reverse();
        b[28..32].reverse();
        b[32..36].reverse();
        b[36..40].reverse();
        let (h, data) = parse(&b, true, true).unwrap();
        assert_eq!((h.id, h.busnum, h.len_cap, h.epnum), (1, 1, 4, 0x81));
        assert_eq!(data, [1, 2, 3, 4]);
        // Fewer bytes captured than `len_cap` says: what is there.
        let (_, data) = parse(&b[..66], true, true).unwrap();
        assert_eq!(data, [1, 2]);
        assert!(parse(&b[..40], false, false).is_err());
    }

    #[test]
    fn isochronous_descriptors_are_skipped() {
        let mut b = write(1, b'C', 0, 0x82, 2, 1, 0, 0, None, &[]);
        b[60..64].copy_from_slice(&2u32.to_le_bytes());
        b[36..40].copy_from_slice(&3u32.to_le_bytes());
        b.extend_from_slice(&[0xEE; 32]);
        b.extend_from_slice(&[7, 8, 9]);
        let (_, data) = parse(&b, true, false).unwrap();
        assert_eq!(data, [7, 8, 9]);
    }
}
