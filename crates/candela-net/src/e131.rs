//! E1.31 (Streaming ACN, "sACN", ANSI E1.31): DMX512 universes over UDP. WLED
//! takes it when its sync settings choose E1.31; each universe carries up to 512
//! channels, 170 RGB LEDs. Candela sends to the light's address (unicast), one
//! packet per universe per frame. The layout, with its sources, is in
//! `docs/research/network-lights.md`.

/// The receivers' UDP port.
pub const PORT: u16 = 5568;
/// Channels (slots) in one universe.
pub const SLOTS: usize = 512;
/// RGB LEDs in one universe, as WLED's "Multiple RGB" mode fills them.
pub const RGB_PER_UNIVERSE: usize = 170;
/// The highest universe number.
pub const MAX_UNIVERSE: u16 = 63999;
/// The default priority.
pub const PRIORITY: u8 = 100;

const ACN_ID: [u8; 12] = *b"ASC-E1.17\0\0\0";
const VECTOR_ROOT_E131_DATA: u32 = 0x0000_0004;
const VECTOR_E131_DATA_PACKET: u32 = 0x0000_0002;
const VECTOR_DMP_SET_PROPERTY: u8 = 0x02;
/// Framing options, bit 6: the source stops sending this universe.
pub const STREAM_TERMINATED: u8 = 0x40;
/// Where the DMP layer's values start.
pub const HEADER_LEN: usize = 126;

/// A flags-and-length field: the low 12 bits the PDU's length from this field on,
/// the high 4 bits `0x7`.
fn flags_len(len: usize) -> [u8; 2] {
    (0x7000 | (len as u16 & 0x0FFF)).to_be_bytes()
}

/// Who sends: a component id (a UUID, kept for the source's life) and a name.
#[derive(Clone, Debug)]
pub struct Source {
    pub cid: [u8; 16],
    pub name: String,
}

/// One data packet for `universe` with `slots` channel values (at most 512),
/// sequence number `seq` and framing `options`.
pub fn packet(src: &Source, universe: u16, seq: u8, options: u8, slots: &[u8]) -> Vec<u8> {
    let slots = &slots[..slots.len().min(SLOTS)];
    let total = HEADER_LEN + slots.len();
    let mut p = Vec::with_capacity(total);
    // Root layer.
    p.extend_from_slice(&0x0010u16.to_be_bytes());
    p.extend_from_slice(&0x0000u16.to_be_bytes());
    p.extend_from_slice(&ACN_ID);
    p.extend_from_slice(&flags_len(total - 16));
    p.extend_from_slice(&VECTOR_ROOT_E131_DATA.to_be_bytes());
    p.extend_from_slice(&src.cid);
    // Framing layer.
    p.extend_from_slice(&flags_len(total - 38));
    p.extend_from_slice(&VECTOR_E131_DATA_PACKET.to_be_bytes());
    let mut name = [0u8; 64];
    let bytes = src.name.as_bytes();
    let n = bytes.len().min(63);
    name[..n].copy_from_slice(&bytes[..n]);
    p.extend_from_slice(&name);
    p.push(PRIORITY);
    p.extend_from_slice(&0u16.to_be_bytes()); // no synchronization universe
    p.push(seq);
    p.push(options);
    p.extend_from_slice(&universe.to_be_bytes());
    // DMP layer.
    p.extend_from_slice(&flags_len(total - 115));
    p.push(VECTOR_DMP_SET_PROPERTY);
    p.push(0xA1); // address and data type
    p.extend_from_slice(&0u16.to_be_bytes()); // first property address
    p.extend_from_slice(&1u16.to_be_bytes()); // address increment
    p.extend_from_slice(&(slots.len() as u16 + 1).to_be_bytes());
    p.push(0x00); // DMX512 start code: dimmer data
    p.extend_from_slice(slots);
    p
}

/// The packets of one frame of RGB `data` (3 bytes per LED) from `first` on, 170
/// LEDs per universe, as WLED's "Multiple RGB" mode at DMX address 1 reads them.
/// `seqs` holds each universe's sequence number, in order.
pub fn frame(
    src: &Source,
    first: u16,
    data: &[u8],
    seqs: &mut Vec<u8>,
    options: u8,
) -> Vec<Vec<u8>> {
    let per = RGB_PER_UNIVERSE * 3;
    let count = data.len().div_ceil(per).max(1);
    seqs.resize(count, 0);
    let pieces: Vec<&[u8]> = if data.is_empty() {
        vec![&[][..]]
    } else {
        data.chunks(per).collect()
    };
    pieces
        .into_iter()
        .enumerate()
        .filter_map(|(i, piece)| {
            let universe = u16::try_from(usize::from(first) + i)
                .ok()
                .filter(|u| *u <= MAX_UNIVERSE)?;
            seqs[i] = seqs[i].wrapping_add(1);
            Some(packet(src, universe, seqs[i], options, piece))
        })
        .collect()
}

/// A packet's universe, sequence number, options and slots (`None`: not an E1.31
/// data packet).
pub fn parse(p: &[u8]) -> Option<(u16, u8, u8, Vec<u8>)> {
    if p.len() < HEADER_LEN
        || p[4..16] != ACN_ID
        || p[117] != VECTOR_DMP_SET_PROPERTY
        || p[125] != 0
    {
        return None;
    }
    let count = usize::from(u16::from_be_bytes([p[123], p[124]])).checked_sub(1)?;
    let slots = p.get(HEADER_LEN..HEADER_LEN + count)?.to_vec();
    Some((u16::from_be_bytes([p[113], p[114]]), p[111], p[112], slots))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src() -> Source {
        Source {
            cid: [0x01; 16],
            name: "Candela".into(),
        }
    }

    #[test]
    fn a_full_universe_has_the_standard_layout() {
        let slots: Vec<u8> = (0..512).map(|i| i as u8).collect();
        let p = packet(&src(), 1, 7, 0, &slots);
        assert_eq!(p.len(), 638);
        assert_eq!(&p[0..4], &[0x00, 0x10, 0x00, 0x00]);
        assert_eq!(&p[4..16], b"ASC-E1.17\0\0\0");
        // Flags and lengths of the three layers: 622, 600 and 523 bytes.
        assert_eq!(&p[16..18], &[0x72, 0x6E]);
        assert_eq!(&p[18..22], &[0, 0, 0, 4]);
        assert_eq!(&p[22..38], &[0x01; 16]);
        assert_eq!(&p[38..40], &[0x72, 0x58]);
        assert_eq!(&p[40..44], &[0, 0, 0, 2]);
        assert_eq!(&p[44..51], b"Candela");
        assert!(p[51..108].iter().all(|b| *b == 0));
        assert_eq!(p[108], 100);
        assert_eq!(&p[109..111], &[0, 0]);
        assert_eq!((p[111], p[112]), (7, 0));
        assert_eq!(&p[113..115], &[0, 1]);
        assert_eq!(&p[115..117], &[0x72, 0x0B]);
        assert_eq!(
            &p[117..126],
            &[0x02, 0xA1, 0x00, 0x00, 0x00, 0x01, 0x02, 0x01, 0x00]
        );
        assert_eq!(&p[126..], &slots[..]);
        assert_eq!(parse(&p), Some((1, 7, 0, slots)));
    }

    #[test]
    fn a_packet_built_from_the_standards_table() {
        // Universe 1, the CID of E1.31's own example, "Source_A", RGB 255,128,0:
        // built field by field from Table 1 of ANSI E1.31-2016 (the standard's
        // Appendix B example has inconsistent lengths, so it can't serve).
        let src = Source {
            cid: [
                0xef, 0x07, 0xc8, 0xdd, 0x00, 0x64, 0x44, 0x01, 0xa3, 0xa2, 0x45, 0x9e, 0xf8, 0xe6,
                0x14, 0x3e,
            ],
            name: "Source_A".into(),
        };
        let mut want = vec![
            0x00, 0x10, 0x00, 0x00, 0x41, 0x53, 0x43, 0x2d, 0x45, 0x31, 0x2e, 0x31, 0x37, 0x00,
            0x00, 0x00, 0x70, 0x71, 0x00, 0x00, 0x00, 0x04, 0xef, 0x07, 0xc8, 0xdd, 0x00, 0x64,
            0x44, 0x01, 0xa3, 0xa2, 0x45, 0x9e, 0xf8, 0xe6, 0x14, 0x3e, 0x70, 0x5b, 0x00, 0x00,
            0x00, 0x02, 0x53, 0x6f, 0x75, 0x72, 0x63, 0x65, 0x5f, 0x41,
        ];
        want.extend([0u8; 56]);
        want.extend([
            0x64, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x70, 0x0e, 0x02, 0xa1, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x04, 0x00, 0xff, 0x80, 0x00,
        ]);
        assert_eq!(want.len(), 129);
        assert_eq!(packet(&src, 1, 0, 0, &[0xff, 0x80, 0x00]), want);
    }

    #[test]
    fn frames_fill_170_leds_a_universe() {
        let data: Vec<u8> = (0..300 * 3).map(|i| (i % 256) as u8).collect();
        let mut seqs = Vec::new();
        let packets = frame(&src(), 3, &data, &mut seqs, 0);
        assert_eq!(packets.len(), 2);
        let a = parse(&packets[0]).unwrap();
        let b = parse(&packets[1]).unwrap();
        assert_eq!((a.0, a.3.len()), (3, 510));
        assert_eq!((b.0, b.3.len()), (4, 390));
        assert_eq!([a.3, b.3].concat(), data);
        // Each universe counts its own packets.
        let again = frame(&src(), 3, &data, &mut seqs, 0);
        assert_eq!(parse(&again[1]).unwrap().1, 2);
        // A short packet's lengths follow its slots.
        let short = packet(&src(), 1, 0, STREAM_TERMINATED, &[9, 9, 9]);
        assert_eq!(short.len(), 129);
        assert_eq!(&short[16..18], &(0x7000u16 | 113).to_be_bytes());
        assert_eq!(parse(&short).unwrap().2, STREAM_TERMINATED);
    }
}
