//! DDP, the Distributed Display Protocol (3waylabs): pixel data over UDP, as WLED
//! and many other LED controllers take it. One frame is one or more packets of a
//! 10-byte header and up to [`MAX_DATA`] bytes of channel data; the last packet of
//! a frame carries the PUSH flag, which makes the controller show it. The format,
//! with its sources, is in `docs/research/network-lights.md`.

/// The controllers' UDP port.
pub const PORT: u16 = 4048;
/// The most channel data one packet carries: 480 RGB pixels, so a packet fits one
/// Ethernet frame without fragments.
pub const MAX_DATA: usize = 1440;
/// The header without a timecode.
pub const HEADER_LEN: usize = 10;

/// Byte 0: version 1 (bits 7–6 `01`).
const VERSION_1: u8 = 0x40;
/// Byte 0, bit 0: show the data received so far.
const PUSH: u8 = 0x01;
/// Byte 2, the data type: RGB (type 001 in bits 5–3), 8 bits per element (011 in
/// bits 2–0).
pub const TYPE_RGB8: u8 = 0x0B;
/// RGBW (type 011), 8 bits per element.
pub const TYPE_RGBW8: u8 = 0x1B;
/// Byte 3, the destination: the controller's default output device.
const DEFAULT_OUTPUT: u8 = 0x01;

/// The sequence numbers 1 to 15 packets carry in turn (0 would mean "not used").
#[derive(Clone, Copy, Debug, Default)]
pub struct Sequence(u8);

impl Sequence {
    fn next(&mut self) -> u8 {
        self.0 = self.0 % 15 + 1;
        self.0
    }
}

/// One packet: header and `data`, which starts `offset` bytes into the frame.
fn packet(data: &[u8], offset: usize, push: bool, seq: u8, data_type: u8) -> Vec<u8> {
    let mut p = Vec::with_capacity(HEADER_LEN + data.len());
    p.push(VERSION_1 | if push { PUSH } else { 0 });
    p.push(seq & 0x0F);
    p.push(data_type);
    p.push(DEFAULT_OUTPUT);
    p.extend_from_slice(&(offset as u32).to_be_bytes());
    p.extend_from_slice(&(data.len() as u16).to_be_bytes());
    p.extend_from_slice(data);
    p
}

/// The packets of one frame of `data` (channel bytes, `per_pixel` of them per
/// pixel: 3 for RGB, 4 for RGBW), split at whole pixels; the last has PUSH.
pub fn frame(data: &[u8], per_pixel: usize, seq: &mut Sequence) -> Vec<Vec<u8>> {
    let per_pixel = per_pixel.clamp(1, 4);
    let data_type = if per_pixel == 4 {
        TYPE_RGBW8
    } else {
        TYPE_RGB8
    };
    let chunk = (MAX_DATA / per_pixel) * per_pixel;
    if data.is_empty() {
        return vec![packet(&[], 0, true, seq.next(), data_type)];
    }
    let pieces = data.len().div_ceil(chunk);
    data.chunks(chunk)
        .enumerate()
        .map(|(i, piece)| packet(piece, i * chunk, i + 1 == pieces, seq.next(), data_type))
        .collect()
}

/// What a DDP packet says, for tests and the fakes.
#[derive(Clone, Debug, PartialEq)]
pub struct Parsed {
    pub push: bool,
    pub seq: u8,
    pub data_type: u8,
    pub dest: u8,
    pub offset: u32,
    pub data: Vec<u8>,
}

/// Reads a packet as a controller would (`None`: not DDP version 1, or cut short).
pub fn parse(p: &[u8]) -> Option<Parsed> {
    if p.len() < HEADER_LEN || p[0] & 0xC0 != VERSION_1 {
        return None;
    }
    // A timecode (flag bit 4) adds four bytes to the header.
    let start = if p[0] & 0x10 != 0 {
        HEADER_LEN + 4
    } else {
        HEADER_LEN
    };
    let len = usize::from(u16::from_be_bytes([p[8], p[9]]));
    let data = p.get(start..start + len)?.to_vec();
    Some(Parsed {
        push: p[0] & PUSH != 0,
        seq: p[1] & 0x0F,
        data_type: p[2],
        dest: p[3],
        offset: u32::from_be_bytes([p[4], p[5], p[6], p[7]]),
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn six_hundred_leds_as_the_spec_splits_them() {
        // Built from the DDP spec's pseudo-code: 480 RGB pixels a packet, PUSH on
        // the last, sequence numbers counting up.
        let data = vec![7u8; 600 * 3];
        let packets = frame(&data, 3, &mut Sequence::default());
        assert_eq!(packets.len(), 2);
        assert_eq!(
            &packets[0][..10],
            &[0x40, 0x01, 0x0B, 0x01, 0x00, 0x00, 0x00, 0x00, 0x05, 0xA0]
        );
        assert_eq!(packets[0].len(), 10 + 1440);
        assert_eq!(
            &packets[1][..10],
            &[0x41, 0x02, 0x0B, 0x01, 0x00, 0x00, 0x05, 0xA0, 0x01, 0x68]
        );
        assert_eq!(packets[1].len(), 10 + 360);
    }

    #[test]
    fn a_small_frame_is_one_pushed_packet() {
        let mut seq = Sequence::default();
        let packets = frame(&[255, 0, 0, 0, 255, 0], 3, &mut seq);
        assert_eq!(packets.len(), 1);
        // Version 1 with PUSH, sequence 1, RGB 8-bit, default output, offset 0,
        // 6 bytes of data.
        assert_eq!(
            packets[0],
            [
                0x41, 0x01, 0x0B, 0x01, 0, 0, 0, 0, 0x00, 0x06, 255, 0, 0, 0, 255, 0
            ]
        );
    }

    #[test]
    fn large_frames_split_at_whole_pixels_and_push_last() {
        let data: Vec<u8> = (0..1000 * 3).map(|i| (i % 251) as u8).collect();
        let mut seq = Sequence::default();
        let packets = frame(&data, 3, &mut seq);
        assert_eq!(packets.len(), 3);
        let parsed: Vec<Parsed> = packets.iter().map(|p| parse(p).unwrap()).collect();
        assert_eq!(
            parsed.iter().map(|p| p.offset).collect::<Vec<_>>(),
            [0, 1440, 2880]
        );
        assert_eq!(
            parsed.iter().map(|p| p.push).collect::<Vec<_>>(),
            [false, false, true]
        );
        assert_eq!(parsed.iter().map(|p| p.seq).collect::<Vec<_>>(), [1, 2, 3]);
        assert!(
            parsed
                .iter()
                .all(|p| p.data.len() % 3 == 0 && p.data.len() <= MAX_DATA)
        );
        let joined: Vec<u8> = parsed.iter().flat_map(|p| p.data.clone()).collect();
        assert_eq!(joined, data);
        // RGBW: 360 pixels a packet, the RGBW type.
        let rgbw = vec![7u8; 400 * 4];
        let packets = frame(&rgbw, 4, &mut seq);
        assert_eq!(packets.len(), 2);
        let first = parse(&packets[0]).unwrap();
        assert_eq!((first.data_type, first.data.len()), (TYPE_RGBW8, 1440));
        assert_eq!(parse(&packets[1]).unwrap().offset, 1440);
    }

    #[test]
    fn sequence_numbers_run_from_1_to_15() {
        let mut seq = Sequence::default();
        let seen: Vec<u8> = (0..17).map(|_| seq.next()).collect();
        assert_eq!(seen[0], 1);
        assert_eq!(seen[14], 15);
        assert_eq!(seen[15], 1);
        assert!(!seen.contains(&0));
    }

    #[test]
    fn parsing_rejects_other_versions_and_short_packets() {
        assert!(
            parse(&[0x41, 0, 0x0B, 1, 0, 0, 0, 0, 0, 3, 1, 2]).is_none(),
            "cut short"
        );
        assert!(
            parse(&[0x81, 0, 0x0B, 1, 0, 0, 0, 0, 0, 0]).is_none(),
            "version 2"
        );
        let timecoded = [0x51, 1, 0x0B, 1, 0, 0, 0, 3, 0, 3, 9, 9, 9, 9, 1, 2, 3];
        let p = parse(&timecoded).unwrap();
        assert_eq!((p.offset, p.data), (3, vec![1, 2, 3]));
    }
}
