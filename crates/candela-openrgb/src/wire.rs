//! Packet framing and field encoding of the OpenRGB SDK protocol.
//!
//! Every packet is a 16-byte header followed by `size` payload bytes:
//!
//! | bytes | field                                                        |
//! |-------|--------------------------------------------------------------|
//! | 0..4  | magic `"ORGB"`                                               |
//! | 4..8  | device id (`u32`): controller index, or its id on protocol 6 |
//! | 8..12 | packet id (`u32`)                                            |
//! | 12..16| payload size (`u32`)                                         |
//!
//! All integers are little-endian. Strings are a `u16` length (counting a trailing
//! NUL) followed by the bytes and the NUL.

use std::fmt;

/// Every packet starts with these four bytes.
pub(crate) const MAGIC: [u8; 4] = *b"ORGB";

/// Size of a packet header.
pub(crate) const HEADER_LEN: usize = 16;

/// Largest payload accepted. OpenRGB uses the same limit (8 MiB).
pub(crate) const MAX_PAYLOAD: u32 = 8 * 1024 * 1024;

/// Packet ids this client sends or understands.
pub(crate) mod packet_id {
    /// Number of controllers (and, from protocol 6, their ids).
    pub const REQUEST_CONTROLLER_COUNT: u32 = 0;
    /// One controller's description.
    pub const REQUEST_CONTROLLER_DATA: u32 = 1;
    /// Acknowledgement of a request (protocol 6).
    pub const ACK: u32 = 10;
    /// Protocol version negotiation.
    pub const REQUEST_PROTOCOL_VERSION: u32 = 40;
    /// Our name, shown in OpenRGB's client list.
    pub const SET_CLIENT_NAME: u32 = 50;
    /// The server's name (protocol 6, unsolicited).
    pub const SET_SERVER_NAME: u32 = 51;
    /// The server's controller list changed (unsolicited).
    pub const DEVICE_LIST_UPDATED: u32 = 100;
    /// Change the LED count of a resizable zone.
    pub const RGBCONTROLLER_RESIZE_ZONE: u32 = 1000;
    /// Set every LED of a controller.
    pub const RGBCONTROLLER_UPDATE_LEDS: u32 = 1050;
    /// Switch to the controller's per-LED ("Direct") mode.
    pub const RGBCONTROLLER_SET_CUSTOM_MODE: u32 = 1100;
    /// Activate a mode with the given settings. Not persisted by OpenRGB.
    pub const RGBCONTROLLER_UPDATE_MODE: u32 = 1101;
    /// Persist a mode to the device's memory. This client never sends it; the
    /// constant exists so tests can check that.
    #[cfg(test)]
    pub const RGBCONTROLLER_SAVE_MODE: u32 = 1102;
}

/// Status codes carried by protocol 6 acknowledgements.
pub(crate) mod ack_status {
    pub const OK: u32 = 0;
    pub const INVALID_ID: u32 = 4;
    pub const INVALID_DATA: u32 = 5;

    /// Human-readable name of a status code.
    pub fn name(status: u32) -> &'static str {
        match status {
            0 => "ok",
            1 => "generic error",
            2 => "unsupported",
            3 => "not allowed",
            4 => "invalid controller id",
            5 => "invalid data",
            _ => "unknown status",
        }
    }
}

/// A packet header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Header {
    pub dev_id: u32,
    pub pkt_id: u32,
    pub size: u32,
}

impl Header {
    /// The header's 16 wire bytes.
    pub(crate) fn encode(self) -> [u8; HEADER_LEN] {
        let mut b = [0u8; HEADER_LEN];
        b[0..4].copy_from_slice(&MAGIC);
        b[4..8].copy_from_slice(&self.dev_id.to_le_bytes());
        b[8..12].copy_from_slice(&self.pkt_id.to_le_bytes());
        b[12..16].copy_from_slice(&self.size.to_le_bytes());
        b
    }

    /// Parses the first 16 bytes of `bytes`, checking the magic and the size limit.
    pub(crate) fn decode(bytes: &[u8]) -> Result<Header, WireError> {
        let b: &[u8; HEADER_LEN] = bytes
            .get(..HEADER_LEN)
            .and_then(|s| s.try_into().ok())
            .ok_or(WireError::Truncated("packet header"))?;
        let word = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        if b[0..4] != MAGIC {
            return Err(WireError::BadMagic([b[0], b[1], b[2], b[3]]));
        }
        let header = Header {
            dev_id: word(4),
            pkt_id: word(8),
            size: word(12),
        };
        if header.size > MAX_PAYLOAD {
            return Err(WireError::TooLarge(header.size));
        }
        Ok(header)
    }
}

/// Appends one complete packet (header and payload) to `out`.
pub(crate) fn push_packet(out: &mut Vec<u8>, dev_id: u32, pkt_id: u32, payload: &[u8]) {
    let size = u32::try_from(payload.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(
        &Header {
            dev_id,
            pkt_id,
            size,
        }
        .encode(),
    );
    out.extend_from_slice(payload);
}

/// Why bytes from the server could not be decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WireError {
    /// The data ended in the middle of the named field.
    Truncated(&'static str),
    /// A packet did not start with `"ORGB"`: the stream is out of sync.
    BadMagic([u8; 4]),
    /// A packet announced a payload above [`MAX_PAYLOAD`].
    TooLarge(u32),
    /// A value is inconsistent with the rest of the packet.
    Invalid(String),
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WireError::Truncated(what) => write!(f, "data ends inside the {what}"),
            WireError::BadMagic(m) => {
                write!(f, "packet does not start with \"ORGB\" (got {m:02x?})")
            }
            WireError::TooLarge(n) => {
                write!(
                    f,
                    "packet of {n} bytes exceeds the {MAX_PAYLOAD}-byte limit"
                )
            }
            WireError::Invalid(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for WireError {}

/// Reads little-endian fields from a byte slice, never past its end.
pub(crate) struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    /// Bytes not read yet.
    pub(crate) fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    /// The next `n` bytes.
    pub(crate) fn take(&mut self, n: usize, what: &'static str) -> Result<&'a [u8], WireError> {
        if n > self.remaining() {
            return Err(WireError::Truncated(what));
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn array<const N: usize>(&mut self, what: &'static str) -> Result<[u8; N], WireError> {
        let s = self.take(N, what)?;
        let mut a = [0u8; N];
        a.copy_from_slice(s);
        Ok(a)
    }

    pub(crate) fn u16(&mut self, what: &'static str) -> Result<u16, WireError> {
        self.array(what).map(u16::from_le_bytes)
    }

    pub(crate) fn u32(&mut self, what: &'static str) -> Result<u32, WireError> {
        self.array(what).map(u32::from_le_bytes)
    }

    pub(crate) fn i32(&mut self, what: &'static str) -> Result<i32, WireError> {
        self.array(what).map(i32::from_le_bytes)
    }

    /// A string with a `u16` length prefix.
    pub(crate) fn string16(&mut self, what: &'static str) -> Result<String, WireError> {
        let len = self.u16(what)?;
        self.take(len as usize, what).map(decode_string)
    }

    /// A string with a `u32` length prefix (used for long JSON blobs).
    pub(crate) fn string32(&mut self, what: &'static str) -> Result<String, WireError> {
        let len = self.u32(what)?;
        self.take(len as usize, what).map(decode_string)
    }

    /// Fails unless every byte has been read.
    pub(crate) fn finish(&self, what: &str) -> Result<(), WireError> {
        match self.remaining() {
            0 => Ok(()),
            n => Err(WireError::Invalid(format!(
                "{n} unexpected bytes after the {what}"
            ))),
        }
    }
}

/// Decodes string bytes the way OpenRGB does: trailing NULs are dropped. Invalid
/// UTF-8 is replaced rather than rejected, since names are only shown to people.
fn decode_string(bytes: &[u8]) -> String {
    let end = bytes.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// Little-endian field writers.
pub(crate) trait PutLe {
    fn put_u16(&mut self, v: u16);
    fn put_u32(&mut self, v: u32);
    fn put_i32(&mut self, v: i32);
    /// A string with a `u16` length prefix and a trailing NUL, as OpenRGB writes them.
    fn put_str16(&mut self, s: &str);
}

impl PutLe for Vec<u8> {
    fn put_u16(&mut self, v: u16) {
        self.extend_from_slice(&v.to_le_bytes());
    }

    fn put_u32(&mut self, v: u32) {
        self.extend_from_slice(&v.to_le_bytes());
    }

    fn put_i32(&mut self, v: i32) {
        self.extend_from_slice(&v.to_le_bytes());
    }

    fn put_str16(&mut self, s: &str) {
        let bytes = c_string_bytes(s, u16::MAX as usize - 1);
        self.put_u16(bytes.len() as u16 + 1);
        self.extend_from_slice(bytes);
        self.push(0);
    }
}

/// The bytes OpenRGB would send for `s`: up to the first NUL, at most `max` bytes.
pub(crate) fn c_string_bytes(s: &str, max: usize) -> &[u8] {
    let b = s.as_bytes();
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len()).min(max);
    &b[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_round_trips_and_is_little_endian() {
        let h = Header {
            dev_id: 3,
            pkt_id: 1050,
            size: 0x0102_0304,
        };
        let b = h.encode();
        assert_eq!(&b[..4], b"ORGB");
        assert_eq!(&b[4..8], &[3, 0, 0, 0]);
        assert_eq!(&b[8..12], &[0x1a, 0x04, 0, 0]);
        assert_eq!(&b[12..16], &[4, 3, 2, 1]);
        // Sizes above the limit are rejected, so use a small one for the round trip.
        let small = Header { size: 7, ..h };
        assert_eq!(Header::decode(&small.encode()), Ok(small));
    }

    #[test]
    fn header_rejects_bad_magic_short_input_and_huge_sizes() {
        let mut b = Header {
            dev_id: 0,
            pkt_id: 0,
            size: 0,
        }
        .encode();
        assert_eq!(
            Header::decode(&b[..15]),
            Err(WireError::Truncated("packet header"))
        );
        b[12..16].copy_from_slice(&(MAX_PAYLOAD + 1).to_le_bytes());
        assert_eq!(
            Header::decode(&b),
            Err(WireError::TooLarge(MAX_PAYLOAD + 1))
        );
        b[0] = b'X';
        assert!(matches!(Header::decode(&b), Err(WireError::BadMagic(_))));
    }

    #[test]
    fn push_packet_writes_header_then_payload() {
        let mut out = Vec::new();
        push_packet(&mut out, 7, 50, b"hi\0");
        assert_eq!(out.len(), HEADER_LEN + 3);
        assert_eq!(
            Header::decode(&out).unwrap(),
            Header {
                dev_id: 7,
                pkt_id: 50,
                size: 3
            }
        );
        assert_eq!(&out[HEADER_LEN..], b"hi\0");
    }

    #[test]
    fn reader_reads_fields_and_stops_at_the_end() {
        let mut data = Vec::new();
        data.put_u16(0xbeef);
        data.put_u32(0xdead_beef);
        data.put_i32(-2);
        data.put_str16("Direct");
        data.extend_from_slice(&5u32.to_le_bytes());
        data.extend_from_slice(b"json\0");
        let mut r = Reader::new(&data);
        assert_eq!(r.u16("a").unwrap(), 0xbeef);
        assert_eq!(r.u32("b").unwrap(), 0xdead_beef);
        assert_eq!(r.i32("c").unwrap(), -2);
        assert_eq!(r.string16("d").unwrap(), "Direct");
        assert_eq!(r.string32("e").unwrap(), "json");
        assert!(r.finish("test").is_ok());
        assert_eq!(
            r.u16("past the end"),
            Err(WireError::Truncated("past the end"))
        );
    }

    #[test]
    fn strings_drop_trailing_nuls_and_survive_bad_utf8() {
        assert_eq!(decode_string(b"Name\0\0"), "Name");
        assert_eq!(decode_string(b""), "");
        assert_eq!(decode_string(b"\0"), "");
        assert_eq!(decode_string(b"a\xffb\0"), "a\u{fffd}b");
        let mut v = Vec::new();
        v.put_str16("cut\0here");
        assert_eq!(v, [4, 0, b'c', b'u', b't', 0]);
    }

    #[test]
    fn string_length_beyond_data_is_truncation() {
        let data = [10u8, 0, b'a'];
        assert_eq!(
            Reader::new(&data).string16("zone name"),
            Err(WireError::Truncated("zone name"))
        );
    }

    #[test]
    fn finish_reports_leftover_bytes() {
        let data = [1u8, 2, 3];
        let mut r = Reader::new(&data);
        r.u16("x").unwrap();
        assert!(r.finish("thing").is_err());
    }
}
