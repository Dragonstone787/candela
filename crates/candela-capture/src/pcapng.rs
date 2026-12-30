//! pcapng files (the IETF draft "PCAP Next Generation (pcapng) Capture File
//! Format"): blocks of a type and a length, in sections that each start with a
//! Section Header Block giving the byte order. Reading takes the interfaces (link
//! type, timestamp resolution) and every packet (Enhanced, Simple and the obsolete
//! Packet Block); other blocks are skipped. Writing makes one section with one
//! interface, which is all a capture export needs.

/// Largest block accepted while reading.
pub const MAX_BLOCK: usize = 16 << 20;

const SHB: u32 = 0x0A0D_0D0A;
const IDB: u32 = 0x0000_0001;
const OLD_PB: u32 = 0x0000_0002;
const SPB: u32 = 0x0000_0003;
const EPB: u32 = 0x0000_0006;
const BYTE_ORDER_MAGIC: u32 = 0x1A2B_3C4D;

const OPT_END: u16 = 0;
const OPT_COMMENT: u16 = 1;
const SHB_HARDWARE: u16 = 2;
const SHB_OS: u16 = 3;
const SHB_USERAPPL: u16 = 4;
const IF_NAME: u16 = 2;
const IF_DESCRIPTION: u16 = 3;
const IF_TSRESOL: u16 = 9;

/// An interface (one link type and timestamp resolution).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Iface {
    pub linktype: u32,
    pub snaplen: u32,
    /// `if_tsresol`: bit 7 clear, a negative power of 10; set, of 2.
    pub tsresol: u8,
}

/// A packet read from a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    /// Index into the file's interfaces (over all sections).
    pub iface: usize,
    pub ts_us: i64,
    pub data: Vec<u8>,
    pub comment: Option<String>,
    /// Its section was written big-endian (usbmon headers follow the writer's order).
    pub big_endian: bool,
}

/// Whether `bytes` start like a pcapng file.
pub fn is_pcapng(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && bytes[..4] == SHB.to_le_bytes()
}

fn rd32(b: &[u8], at: usize, big: bool) -> u32 {
    let w = [b[at], b[at + 1], b[at + 2], b[at + 3]];
    if big {
        u32::from_be_bytes(w)
    } else {
        u32::from_le_bytes(w)
    }
}

fn rd16(b: &[u8], at: usize, big: bool) -> u16 {
    let w = [b[at], b[at + 1]];
    if big {
        u16::from_be_bytes(w)
    } else {
        u16::from_le_bytes(w)
    }
}

/// A timestamp in an interface's units, in microseconds.
fn to_micros(ts: u64, tsresol: u8) -> i64 {
    let ts = u128::from(ts);
    let micros = if tsresol & 0x80 == 0 {
        let exp = u32::from(tsresol & 0x7F).min(30);
        if exp >= 6 {
            ts / 10u128.pow(exp - 6)
        } else {
            ts * 10u128.pow(6 - exp)
        }
    } else {
        let exp = u32::from(tsresol & 0x7F).min(100);
        (ts * 1_000_000) >> exp
    };
    i64::try_from(micros).unwrap_or(i64::MAX)
}

/// The options of a block: `(code, value)` pairs, up to `opt_endofopt`.
fn options(b: &[u8], big: bool) -> Vec<(u16, &[u8])> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 4 <= b.len() {
        let (code, len) = (rd16(b, at, big), usize::from(rd16(b, at + 2, big)));
        if code == OPT_END || at + 4 + len > b.len() {
            break;
        }
        out.push((code, &b[at + 4..at + 4 + len]));
        at += 4 + len.div_ceil(4) * 4;
    }
    out
}

/// Reads a whole file: its interfaces and packets. A cut-off last block is ignored.
pub fn read(bytes: &[u8]) -> Result<(Vec<Iface>, Vec<Packet>), String> {
    if !is_pcapng(bytes) {
        return Err("not a pcapng file".into());
    }
    let mut ifaces: Vec<Iface> = Vec::new();
    // Interfaces of the current section start here in `ifaces`.
    let mut section_base = 0;
    let mut packets = Vec::new();
    let mut big = false;
    let mut at = 0;
    while at + 12 <= bytes.len() {
        let kind_le = u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        if kind_le == SHB {
            // The byte order of this section comes from its magic.
            let magic =
                u32::from_le_bytes([bytes[at + 8], bytes[at + 9], bytes[at + 10], bytes[at + 11]]);
            big = match magic {
                BYTE_ORDER_MAGIC => false,
                m if m.swap_bytes() == BYTE_ORDER_MAGIC => true,
                _ => return Err("pcapng section with an unknown byte order".into()),
            };
            section_base = ifaces.len();
        }
        let kind = rd32(bytes, at, big);
        let len = rd32(bytes, at + 4, big) as usize;
        if len < 12 || !len.is_multiple_of(4) || len > MAX_BLOCK {
            return Err(format!("broken pcapng block of {len} bytes at offset {at}"));
        }
        if at + len > bytes.len() {
            break;
        }
        let body = &bytes[at + 8..at + len - 4];
        match kind {
            IDB if body.len() >= 8 => {
                let linktype = u32::from(rd16(body, 0, big));
                let snaplen = rd32(body, 4, big);
                let tsresol = options(&body[8..], big)
                    .into_iter()
                    .find(|(c, v)| *c == IF_TSRESOL && !v.is_empty())
                    .map_or(6, |(_, v)| v[0]);
                ifaces.push(Iface {
                    linktype,
                    snaplen,
                    tsresol,
                });
            }
            EPB | OLD_PB if body.len() >= 20 => {
                // The obsolete Packet Block has a 16-bit interface id and a drop count
                // where the EPB has its 32-bit interface id.
                let id = if kind == EPB {
                    rd32(body, 0, big) as usize
                } else {
                    usize::from(rd16(body, 0, big))
                };
                let ts = (u64::from(rd32(body, 4, big)) << 32) | u64::from(rd32(body, 8, big));
                let caplen = rd32(body, 12, big) as usize;
                if 20 + caplen > body.len() {
                    return Err(format!("broken pcapng packet at offset {at}"));
                }
                let iface = section_base + id;
                let Some(info) = ifaces.get(iface) else {
                    return Err(format!("pcapng packet of an undeclared interface {id}"));
                };
                let opts_at = 20 + caplen.div_ceil(4) * 4;
                let comment = body
                    .get(opts_at..)
                    .map(|o| options(o, big))
                    .and_then(|o| o.into_iter().find(|(c, _)| *c == OPT_COMMENT))
                    .map(|(_, v)| String::from_utf8_lossy(v).into_owned());
                packets.push(Packet {
                    iface,
                    ts_us: to_micros(ts, info.tsresol),
                    data: body[20..20 + caplen].to_vec(),
                    comment,
                    big_endian: big,
                });
            }
            SPB if body.len() >= 4 => {
                // No timestamp, and always interface 0 of the section.
                let Some(info) = ifaces.get(section_base) else {
                    return Err("pcapng simple packet before any interface".into());
                };
                let orig = rd32(body, 0, big) as usize;
                let snap = if info.snaplen == 0 {
                    usize::MAX
                } else {
                    info.snaplen as usize
                };
                let caplen = orig.min(snap).min(body.len() - 4);
                packets.push(Packet {
                    iface: section_base,
                    ts_us: 0,
                    data: body[4..4 + caplen].to_vec(),
                    comment: None,
                    big_endian: big,
                });
            }
            _ => {}
        }
        at += len;
    }
    Ok((ifaces, packets))
}

/// Writes a pcapng file in little-endian order.
pub struct Writer {
    out: Vec<u8>,
    /// Interfaces declared so far.
    ifaces: u32,
}

fn push_option(b: &mut Vec<u8>, code: u16, value: &[u8]) {
    let value = &value[..value.len().min(u16::MAX as usize - 3)];
    b.extend_from_slice(&code.to_le_bytes());
    b.extend_from_slice(&(value.len() as u16).to_le_bytes());
    b.extend_from_slice(value);
    b.resize(b.len().div_ceil(4) * 4, 0);
}

fn end_options(b: &mut Vec<u8>) {
    b.extend_from_slice(&[0, 0, 0, 0]);
}

impl Writer {
    /// A file with a section header naming the application, the OS and the
    /// hardware (any may be empty).
    pub fn new(application: &str, os: &str, hardware: &str) -> Self {
        let mut body = Vec::new();
        body.extend_from_slice(&BYTE_ORDER_MAGIC.to_le_bytes());
        body.extend_from_slice(&1u16.to_le_bytes());
        body.extend_from_slice(&0u16.to_le_bytes());
        body.extend_from_slice(&(-1i64).to_le_bytes());
        for (code, text) in [
            (SHB_HARDWARE, hardware),
            (SHB_OS, os),
            (SHB_USERAPPL, application),
        ] {
            if !text.is_empty() {
                push_option(&mut body, code, text.as_bytes());
            }
        }
        end_options(&mut body);
        let mut w = Self {
            out: Vec::new(),
            ifaces: 0,
        };
        w.block(SHB, &body);
        w
    }

    fn block(&mut self, kind: u32, body: &[u8]) {
        let len = (12 + body.len()) as u32;
        self.out.extend_from_slice(&kind.to_le_bytes());
        self.out.extend_from_slice(&len.to_le_bytes());
        self.out.extend_from_slice(body);
        self.out.extend_from_slice(&len.to_le_bytes());
    }

    /// Declares an interface with microsecond timestamps; returns its id.
    pub fn interface(&mut self, linktype: u16, snaplen: u32, name: &str, description: &str) -> u32 {
        let mut body = Vec::new();
        body.extend_from_slice(&linktype.to_le_bytes());
        body.extend_from_slice(&0u16.to_le_bytes());
        body.extend_from_slice(&snaplen.to_le_bytes());
        if !name.is_empty() {
            push_option(&mut body, IF_NAME, name.as_bytes());
        }
        if !description.is_empty() {
            push_option(&mut body, IF_DESCRIPTION, description.as_bytes());
        }
        push_option(&mut body, IF_TSRESOL, &[6]);
        end_options(&mut body);
        self.block(IDB, &body);
        self.ifaces += 1;
        self.ifaces - 1
    }

    /// One packet (an Enhanced Packet Block), with an optional comment Wireshark shows.
    pub fn packet(&mut self, iface: u32, ts_us: i64, data: &[u8], comment: Option<&str>) {
        let ts = ts_us.max(0) as u64;
        let mut body = Vec::with_capacity(32 + data.len());
        body.extend_from_slice(&iface.to_le_bytes());
        body.extend_from_slice(&((ts >> 32) as u32).to_le_bytes());
        body.extend_from_slice(&(ts as u32).to_le_bytes());
        body.extend_from_slice(&(data.len() as u32).to_le_bytes());
        body.extend_from_slice(&(data.len() as u32).to_le_bytes());
        body.extend_from_slice(data);
        body.resize(body.len().div_ceil(4) * 4, 0);
        if let Some(c) = comment.filter(|c| !c.is_empty()) {
            push_option(&mut body, OPT_COMMENT, c.as_bytes());
            end_options(&mut body);
        }
        self.block(EPB, &body);
    }

    pub fn finish(self) -> Vec<u8> {
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_round_trip() {
        let mut w = Writer::new("Candela test", "linux", "");
        let i = w.interface(249, 65535, "Candela capture", "UNI HUB SL-INF");
        assert_eq!(i, 0);
        w.packet(
            0,
            1_796_916_612_000_001,
            &[1, 2, 3],
            Some("step 1: fan 1 → 50 %"),
        );
        w.packet(0, 1_796_916_612_000_002, &[], None);
        w.packet(0, 5, &[7; 64], None);
        let b = w.finish();
        assert!(is_pcapng(&b) && !crate::pcap::is_pcap(&b));
        let (ifaces, packets) = read(&b).unwrap();
        assert_eq!(
            ifaces,
            [Iface {
                linktype: 249,
                snaplen: 65535,
                tsresol: 6
            }]
        );
        assert_eq!(packets.len(), 3);
        assert_eq!(packets[0].ts_us, 1_796_916_612_000_001);
        assert_eq!(packets[0].data, [1, 2, 3]);
        assert_eq!(packets[0].comment.as_deref(), Some("step 1: fan 1 → 50 %"));
        assert!(packets[1].data.is_empty() && packets[1].comment.is_none());
        assert_eq!(packets[2].data, [7; 64]);
        // A cut-off file keeps its whole blocks.
        let (_, cut) = read(&b[..b.len() - 3]).unwrap();
        assert_eq!(cut.len(), 2);
    }

    #[test]
    fn big_endian_sections_resolutions_and_simple_packets() {
        // Built by hand, big-endian: SHB, IDB with nanosecond timestamps, an EPB and
        // an SPB.
        let mut b = Vec::new();
        let block = |b: &mut Vec<u8>, kind: u32, body: &[u8]| {
            let len = (12 + body.len()) as u32;
            b.extend_from_slice(&kind.to_be_bytes());
            b.extend_from_slice(&len.to_be_bytes());
            b.extend_from_slice(body);
            b.extend_from_slice(&len.to_be_bytes());
        };
        let mut shb = BYTE_ORDER_MAGIC.to_be_bytes().to_vec();
        shb.extend_from_slice(&[0, 1, 0, 0]);
        shb.extend_from_slice(&[0xFF; 8]);
        block(&mut b, SHB, &shb);
        let mut idb = Vec::new();
        idb.extend_from_slice(&220u16.to_be_bytes());
        idb.extend_from_slice(&[0, 0]);
        idb.extend_from_slice(&4u32.to_be_bytes());
        idb.extend_from_slice(&IF_TSRESOL.to_be_bytes());
        idb.extend_from_slice(&1u16.to_be_bytes());
        idb.extend_from_slice(&[9, 0, 0, 0]);
        idb.extend_from_slice(&[0, 0, 0, 0]);
        block(&mut b, IDB, &idb);
        let ts: u64 = 10_123_456_789; // ns
        let mut epb = Vec::new();
        epb.extend_from_slice(&0u32.to_be_bytes());
        epb.extend_from_slice(&((ts >> 32) as u32).to_be_bytes());
        epb.extend_from_slice(&(ts as u32).to_be_bytes());
        epb.extend_from_slice(&2u32.to_be_bytes());
        epb.extend_from_slice(&2u32.to_be_bytes());
        epb.extend_from_slice(&[0xAB, 0xCD, 0, 0]);
        block(&mut b, EPB, &epb);
        let mut spb = 6u32.to_be_bytes().to_vec();
        spb.extend_from_slice(&[1, 2, 3, 4, 5, 6, 0, 0]);
        block(&mut b, SPB, &spb);
        // An unknown block in between is skipped.
        block(&mut b, 0x0000_0BAD, &[0; 8]);
        let (ifaces, packets) = read(&b).unwrap();
        assert_eq!(ifaces[0].linktype, 220);
        assert_eq!(packets[0].ts_us, 10_123_456);
        assert_eq!(packets[0].data, [0xAB, 0xCD]);
        assert_eq!(packets[1].data, [1, 2, 3, 4], "cut to the snaplen");
    }

    #[test]
    fn timestamp_resolutions() {
        assert_eq!(to_micros(1_500_000, 6), 1_500_000);
        assert_eq!(to_micros(1_500, 3), 1_500_000);
        assert_eq!(to_micros(1_500_000_000, 9), 1_500_000);
        assert_eq!(to_micros(1024, 0x80 | 10), 1_000_000);
        assert_eq!(to_micros(u64::MAX, 0), i64::MAX);
    }

    #[test]
    fn broken_files_are_refused_without_panicking() {
        let mut w = Writer::new("t", "", "");
        w.interface(249, 0, "", "");
        w.packet(0, 1, &[1, 2, 3, 4, 5], None);
        let good = w.finish();
        for n in 0..good.len() {
            let _ = read(&good[..n]);
        }
        let mut bad = good.clone();
        bad[4] = 7; // a block length that isn't a multiple of 4
        assert!(read(&bad).is_err());
        let mut undeclared = good.clone();
        // The packet block is last: 12 bytes of framing, 20 of header, 8 of data.
        let epb_at = good.len() - 40;
        assert_eq!(undeclared[epb_at], 6);
        undeclared[epb_at + 8] = 5; // interface 5
        assert!(read(&undeclared).is_err());
        assert!(read(b"nothing").is_err());
    }
}
