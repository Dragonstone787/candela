//! Classic pcap files (libpcap's format): a 24-byte global header, then one
//! 16-byte record header and the packet per packet. USBPcap's capture devices
//! deliver exactly this stream, so [`Stream`] reads it as it arrives.

/// Largest packet accepted. USB transfers in captures are far smaller; anything
/// bigger means a broken or hostile file.
pub const MAX_PACKET: usize = 1 << 20;
/// The magic numbers (as written by a little-endian writer).
const MAGIC_MICROS: u32 = 0xA1B2_C3D4;
const MAGIC_NANOS: u32 = 0xA1B2_3C4D;

/// The global header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub big_endian: bool,
    /// Timestamps in nanoseconds (else microseconds).
    pub nanos: bool,
    pub snaplen: u32,
    pub linktype: u32,
}

/// One packet with its timestamp.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// Microseconds since the Unix epoch.
    pub ts_us: i64,
    /// The packet's length on the wire (may exceed `data.len()` when cut by the snaplen).
    pub orig_len: u32,
    pub data: Vec<u8>,
}

/// Whether `bytes` start like a pcap file.
pub fn is_pcap(bytes: &[u8]) -> bool {
    header(bytes).is_ok()
}

fn u32_at(b: &[u8], at: usize, big: bool) -> u32 {
    let w = [b[at], b[at + 1], b[at + 2], b[at + 3]];
    if big {
        u32::from_be_bytes(w)
    } else {
        u32::from_le_bytes(w)
    }
}

/// Reads the global header.
pub fn header(b: &[u8]) -> Result<Header, String> {
    if b.len() < 24 {
        return Err("too short for a pcap file".into());
    }
    let le = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let be = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let (big_endian, nanos) = match (le, be) {
        (MAGIC_MICROS, _) => (false, false),
        (MAGIC_NANOS, _) => (false, true),
        (_, MAGIC_MICROS) => (true, false),
        (_, MAGIC_NANOS) => (true, true),
        _ => return Err("not a pcap file".into()),
    };
    Ok(Header {
        big_endian,
        nanos,
        snaplen: u32_at(b, 16, big_endian),
        // The low 16 bits are the link type; some writers put flags above.
        linktype: u32_at(b, 20, big_endian) & 0xFFFF,
    })
}

/// One record at `b` (the bytes after the previous one): the record and its size,
/// `Ok(None)` when `b` doesn't hold all of it yet.
fn record(b: &[u8], h: &Header) -> Result<Option<(Record, usize)>, String> {
    if b.len() < 16 {
        return Ok(None);
    }
    let big = h.big_endian;
    let (sec, frac, incl, orig) = (
        u32_at(b, 0, big),
        u32_at(b, 4, big),
        u32_at(b, 8, big),
        u32_at(b, 12, big),
    );
    let incl = incl as usize;
    if incl > MAX_PACKET {
        return Err(format!(
            "a packet of {incl} bytes: not a USB capture, or a broken file"
        ));
    }
    if b.len() < 16 + incl {
        return Ok(None);
    }
    let micros = if h.nanos {
        i64::from(frac) / 1000
    } else {
        i64::from(frac)
    };
    let rec = Record {
        ts_us: i64::from(sec) * 1_000_000 + micros,
        orig_len: orig,
        data: b[16..16 + incl].to_vec(),
    };
    Ok(Some((rec, 16 + incl)))
}

/// Reads a whole file. A cut-off last record is ignored (a capture stopped mid-write).
pub fn read(bytes: &[u8]) -> Result<(Header, Vec<Record>), String> {
    let h = header(bytes)?;
    let mut out = Vec::new();
    let mut at = 24;
    while let Some((rec, used)) = record(&bytes[at..], &h)? {
        out.push(rec);
        at += used;
    }
    Ok((h, out))
}

/// The global header for a little-endian, microsecond file.
pub fn write_header(linktype: u32, snaplen: u32) -> Vec<u8> {
    let mut b = Vec::with_capacity(24);
    b.extend_from_slice(&MAGIC_MICROS.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&0i32.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&snaplen.to_le_bytes());
    b.extend_from_slice(&linktype.to_le_bytes());
    b
}

/// One record (after [`write_header`]).
pub fn write_record(out: &mut Vec<u8>, ts_us: i64, data: &[u8]) {
    let ts = ts_us.max(0);
    out.extend_from_slice(&((ts / 1_000_000) as u32).to_le_bytes());
    out.extend_from_slice(&((ts % 1_000_000) as u32).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
}

/// A pcap stream read in pieces of any size, as USBPcap hands it over: feed bytes,
/// take whole records.
#[derive(Debug, Default)]
pub struct Stream {
    buf: Vec<u8>,
    header: Option<Header>,
}

impl Stream {
    pub fn new() -> Self {
        Self::default()
    }

    /// The global header, once it arrived.
    pub fn header(&self) -> Option<Header> {
        self.header
    }

    /// Adds bytes; returns the records completed by them. An error means the
    /// stream isn't pcap (or is broken) and should be closed.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Vec<Record>, String> {
        self.buf.extend_from_slice(bytes);
        let h = match self.header {
            Some(h) => h,
            None if self.buf.len() < 24 => return Ok(Vec::new()),
            None => {
                let h = header(&self.buf)?;
                self.buf.drain(..24);
                self.header = Some(h);
                h
            }
        };
        let mut out = Vec::new();
        let mut at = 0;
        while let Some((rec, used)) = record(&self.buf[at..], &h)? {
            out.push(rec);
            at += used;
        }
        self.buf.drain(..at);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> Vec<u8> {
        let mut b = write_header(249, 65535);
        write_record(&mut b, 1_796_916_612_000_001, &[1, 2, 3]);
        write_record(&mut b, 1_796_916_612_500_000, &[]);
        write_record(&mut b, 1_796_916_613_000_000, &[9; 70]);
        b
    }

    #[test]
    fn files_round_trip() {
        let b = file();
        let (h, recs) = read(&b).unwrap();
        assert_eq!(
            h,
            Header {
                big_endian: false,
                nanos: false,
                snaplen: 65535,
                linktype: 249
            }
        );
        assert_eq!(recs.len(), 3);
        assert_eq!(
            recs[0],
            Record {
                ts_us: 1_796_916_612_000_001,
                orig_len: 3,
                data: vec![1, 2, 3]
            }
        );
        assert_eq!(recs[2].data.len(), 70);
        // A cut-off record at the end is left out.
        let (_, cut) = read(&b[..b.len() - 5]).unwrap();
        assert_eq!(cut.len(), 2);
        assert!(read(&b[..10]).is_err());
        assert!(read(b"\x0a\x0d\x0d\x0a not pcap at all......").is_err());
    }

    #[test]
    fn big_endian_and_nanosecond_files() {
        let mut b = Vec::new();
        b.extend_from_slice(&MAGIC_NANOS.to_be_bytes());
        b.extend_from_slice(&2u16.to_be_bytes());
        b.extend_from_slice(&4u16.to_be_bytes());
        b.extend_from_slice(&[0; 8]);
        b.extend_from_slice(&65535u32.to_be_bytes());
        b.extend_from_slice(&220u32.to_be_bytes());
        b.extend_from_slice(&10u32.to_be_bytes());
        b.extend_from_slice(&123_456_789u32.to_be_bytes());
        b.extend_from_slice(&2u32.to_be_bytes());
        b.extend_from_slice(&2u32.to_be_bytes());
        b.extend_from_slice(&[0xAB, 0xCD]);
        let (h, recs) = read(&b).unwrap();
        assert!(h.big_endian && h.nanos && h.linktype == 220);
        assert_eq!(recs[0].ts_us, 10_123_456);
        assert_eq!(recs[0].data, [0xAB, 0xCD]);
    }

    #[test]
    fn huge_records_are_refused() {
        let mut b = write_header(249, 65535);
        b.extend_from_slice(&[0; 8]);
        b.extend_from_slice(&(MAX_PACKET as u32 + 1).to_le_bytes());
        b.extend_from_slice(&[0; 4]);
        assert!(read(&b).unwrap_err().contains("bytes"));
    }

    #[test]
    fn streams_take_pieces_of_any_size() {
        let b = file();
        for piece in [1, 2, 7, 16, 23, 24, 25, 100] {
            let mut s = Stream::new();
            let mut got = Vec::new();
            for chunk in b.chunks(piece) {
                got.extend(s.feed(chunk).unwrap());
            }
            assert_eq!(got.len(), 3, "pieces of {piece}");
            assert_eq!(got[2].data, [9; 70]);
            assert_eq!(s.header().unwrap().linktype, 249);
        }
        let mut s = Stream::new();
        assert!(s.feed(&[0x55; 30]).is_err());
    }
}
