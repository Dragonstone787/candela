//! tinyuz compression, the format the wireless fans decompress their lighting
//! uploads with.
//!
//! The format is that of tinyuz 1.1 by housisong (<https://github.com/sisong/tinyuz>,
//! MIT licence, Copyright (c) 2012-2022 HouSisong; the full notice is in
//! `THIRD-PARTY-NOTICES.md`), with its defaults: literal lines on, the dictionary
//! size saved in 4 bytes. lian-li-linux and L-Connect compress with that library
//! itself; Candela writes the same stream from Rust:
//! - the code writer is ported from `compress/tuz_enc_private/tuz_enc_code.cpp`
//!   (`TTuzCode`), so every token is laid out exactly as the library lays it out;
//! - the match search is Candela's own, a greedy search over hash chains. The
//!   library searches harder (suffix arrays, cost-based parsing), so its output can
//!   be shorter, but any stream of these tokens decodes the same way;
//! - the decoder, used by the tests only, is ported from `tuz_decompress_mem` in
//!   `decompress/tuz_dec.c`.
//!
//! # The stream
//!
//! Four bytes of dictionary size (little endian: the largest match distance used,
//! at least 1), then tokens. Type bits are packed eight to a byte, low bit first,
//! each type byte placed in the stream where its first bit was written; data bytes
//! go in between, in order. A token is:
//! - type `1`, a byte: a literal;
//! - type `0`, a length, then (only after a literal) one bit "same distance as the
//!   last match", then (unless that bit is set) the distance as a byte, with the
//!   rest of a large distance as a length: a match. Distance 0 is a control code
//!   instead: 1 = a literal line (a length, then that many bytes plus 15), 2 = the
//!   end of a clip, 3 = the end of the stream.
//!
//! Lengths are groups of 1 (match lengths) or 2 (distances, literal lines) value
//! bits, each followed by a "more" bit; each further group adds one before
//! shifting, so every value has one shortest code.

/// Shortest match.
const MIN_MATCH: usize = 2;
/// Literal runs at least this long go out as one literal line.
const MIN_LITERAL_LINE: usize = 15;
/// Matches further back than this are one byte longer at least, their length is
/// stored one shorter (`tuz_kBigPosForLen`).
const BIG_POS: usize = (1 << 11) + (1 << 9) + (1 << 7) - 1;
const CTRL_LITERAL_LINE: usize = 1;
const CTRL_STREAM_END: usize = 3;
/// Bytes of the dictionary size at the start of the stream (`tuz_kDictSizeSavedBytes`
/// for the library's default 1 GiB maximum).
const DICT_SIZE_BYTES: usize = 4;
/// The furthest back a match reaches, so the largest dictionary a decoder needs:
/// lian-li-linux compresses with a 4 KiB dictionary.
pub const MAX_DISTANCE: usize = 4096;
/// Hash-chain steps tried per position.
const MAX_CHAIN: usize = 256;

/// `_getOutCount`: how many groups of `pack` bits `v` takes, and `v` less what the
/// extra groups add.
fn out_count(mut v: usize, pack: u32) -> (u32, usize) {
    let mut count = 1;
    loop {
        let m = 1usize << (count * pack);
        if v < m {
            return (count, v);
        }
        v -= m;
        count += 1;
    }
}

/// Bits a length of `v` takes in groups of `pack`.
fn len_bits(v: usize, pack: u32) -> usize {
    out_count(v, pack).0 as usize * (pack as usize + 1)
}

/// Bits of a match distance (`saved` is the distance itself, 1 or more).
fn pos_bits(saved: usize) -> usize {
    if saved >= 1 << 7 {
        8 + len_bits((saved - (1 << 7)) >> 7, 2)
    } else {
        8
    }
}

/// `TTuzCode`: writes tokens.
struct Coder {
    code: Vec<u8>,
    types_index: usize,
    type_count: u32,
    /// The last match distance (1 at the start, as the decoder assumes).
    pos_back: usize,
    /// The largest distance written: the dictionary the stream needs.
    dict_size: usize,
    /// The last token was literal data.
    data_back: bool,
}

impl Coder {
    fn new() -> Self {
        Self {
            code: vec![0; DICT_SIZE_BYTES],
            types_index: 0,
            type_count: 0,
            pos_back: 1,
            dict_size: 1,
            data_back: false,
        }
    }

    fn out_type(&mut self, bit: bool) {
        if self.type_count == 0 {
            self.types_index = self.code.len();
            self.code.push(0);
        }
        self.code[self.types_index] |= u8::from(bit) << self.type_count;
        self.type_count += 1;
        if self.type_count == 8 {
            self.type_count = 0;
        }
    }

    fn out_len(&mut self, v: usize, pack: u32) {
        let (count, v) = out_count(v, pack);
        for c in (0..count).rev() {
            for i in 0..pack {
                self.out_type((v >> (c * pack + i)) & 1 == 1);
            }
            self.out_type(c > 0);
        }
    }

    fn out_pos(&mut self, pos: usize) {
        let long = pos >= 1 << 7;
        let pos = if long { pos - (1 << 7) } else { pos };
        self.code.push((pos & 0x7F) as u8 | (u8::from(long) << 7));
        if long {
            self.out_len(pos >> 7, 2);
        }
    }

    fn out_ctrl(&mut self, ctrl: usize) {
        self.out_type(false);
        self.out_len(ctrl, 1);
        if self.data_back {
            self.out_type(false);
        }
        self.out_pos(0);
    }

    fn out_data(&mut self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        if data.len() >= MIN_LITERAL_LINE {
            self.out_ctrl(CTRL_LITERAL_LINE);
            self.out_len(data.len() - MIN_LITERAL_LINE, 2);
            self.code.extend_from_slice(data);
        } else {
            for &b in data {
                self.out_type(true);
                self.code.push(b);
            }
        }
        self.data_back = true;
    }

    /// A match of `len` bytes from `distance` back.
    fn out_match(&mut self, len: usize, distance: usize) {
        debug_assert!(len >= MIN_MATCH && distance >= 1);
        self.out_type(false);
        self.dict_size = self.dict_size.max(distance);
        let same = self.pos_back == distance && self.data_back;
        let mut stored = len - MIN_MATCH;
        if !same && distance > BIG_POS {
            debug_assert!(len > MIN_MATCH);
            stored -= 1;
        }
        self.out_len(stored, 1);
        if self.data_back {
            self.out_type(same);
        }
        if !same {
            self.out_pos(distance);
        }
        self.data_back = false;
        self.pos_back = distance;
    }

    /// Bits a match costs here.
    fn match_bits(&self, len: usize, distance: usize, data_back: bool) -> usize {
        let same = self.pos_back == distance && data_back;
        let stored = len - MIN_MATCH - usize::from(!same && distance > BIG_POS);
        1 + len_bits(stored, 1) + usize::from(data_back) + if same { 0 } else { pos_bits(distance) }
    }

    fn finish(mut self) -> Vec<u8> {
        self.out_ctrl(CTRL_STREAM_END);
        let size = self.dict_size as u32;
        self.code[..DICT_SIZE_BYTES].copy_from_slice(&size.to_le_bytes());
        self.code
    }
}

/// How many bytes from `i` repeat those `distance` back (overlapping, as the
/// decoder copies byte by byte).
fn match_len(data: &[u8], i: usize, distance: usize) -> usize {
    data[i..]
        .iter()
        .zip(&data[i - distance..])
        .take_while(|(a, b)| a == b)
        .count()
}

/// Hash chains over the two bytes at each position, most recent first.
struct Chains {
    head: Vec<usize>,
    prev: Vec<usize>,
}

impl Chains {
    const NONE: usize = usize::MAX;

    fn new(n: usize) -> Self {
        Self {
            head: vec![Self::NONE; 1 << 16],
            prev: vec![Self::NONE; n],
        }
    }

    fn key(data: &[u8], i: usize) -> usize {
        usize::from(data[i]) << 8 | usize::from(data[i + 1])
    }

    fn insert(&mut self, data: &[u8], i: usize) {
        if i + 1 < data.len() {
            let k = Self::key(data, i);
            self.prev[i] = self.head[k];
            self.head[k] = i;
        }
    }

    /// Earlier positions starting with the same two bytes as `i`, nearest first,
    /// at most [`MAX_DISTANCE`] back and [`MAX_CHAIN`] of them.
    fn candidates(&self, data: &[u8], i: usize) -> impl Iterator<Item = usize> + '_ {
        let first = if i + 1 < data.len() {
            self.head[Self::key(data, i)]
        } else {
            Self::NONE
        };
        let valid = |j: &usize| *j != Self::NONE;
        std::iter::successors(Some(first).filter(valid), move |&j| {
            Some(self.prev[j]).filter(valid)
        })
        .take_while(move |&j| i - j <= MAX_DISTANCE)
        .take(MAX_CHAIN)
    }
}

/// Compresses `data` (not empty) into a tinyuz stream.
pub fn compress(data: &[u8]) -> Vec<u8> {
    let n = data.len();
    let mut coder = Coder::new();
    let mut chains = Chains::new(n);
    let mut literals = 0;
    let mut i = 0;
    while i < n {
        let data_back = literals > 0 || coder.data_back;
        // The match that saves the most bits over sending its bytes as literals;
        // the last distance first, as it may cost no distance at all.
        let repeat = (coder.pos_back <= i).then_some(coder.pos_back);
        let best = repeat
            .into_iter()
            .chain(chains.candidates(data, i).map(|j| i - j))
            .filter_map(|distance| {
                let len = match_len(data, i, distance);
                let same = coder.pos_back == distance && data_back;
                if len < MIN_MATCH || (len == MIN_MATCH && distance > BIG_POS && !same) {
                    return None;
                }
                let gain = (9 * len) as isize - coder.match_bits(len, distance, data_back) as isize;
                Some((len, distance, gain))
            })
            .fold(None, |best: Option<(usize, usize, isize)>, c| match best {
                Some(b) if b.2 >= c.2 => Some(b),
                _ => Some(c),
            });
        match best {
            Some((len, distance, gain)) if gain > 0 => {
                coder.out_data(&data[i - literals..i]);
                literals = 0;
                coder.out_match(len, distance);
                for p in i..i + len {
                    chains.insert(data, p);
                }
                i += len;
            }
            _ => {
                chains.insert(data, i);
                literals += 1;
                i += 1;
            }
        }
    }
    coder.out_data(&data[n - literals..]);
    coder.finish()
}

/// Decompresses a tinyuz stream (`tuz_decompress_mem`), checking every match
/// against the dictionary size the stream announces, as the fans' streaming
/// decoder needs. `limit` caps the output.
#[cfg(test)]
pub fn decompress(code: &[u8], limit: usize) -> Result<Vec<u8>, String> {
    struct Reader<'a> {
        code: &'a [u8],
        at: usize,
        types: u32,
        type_count: u32,
    }
    impl Reader<'_> {
        fn byte(&mut self) -> Result<u8, String> {
            let b = *self.code.get(self.at).ok_or("stream ends early")?;
            self.at += 1;
            Ok(b)
        }
        fn low_bits(&mut self, mut count: u32) -> Result<u32, String> {
            let have = self.type_count;
            let result = self.types;
            if have >= count {
                self.type_count = have - count;
                self.types = result >> count;
                Ok(result)
            } else {
                let v = u32::from(self.byte()?);
                count -= have;
                self.type_count = 8 - count;
                self.types = v >> count;
                Ok(result | (v << have))
            }
        }
        fn len(&mut self, read_bits: u32) -> Result<usize, String> {
            let mut v = 0usize;
            loop {
                let low = self.low_bits(read_bits)?;
                v = (v << (read_bits - 1)) + (low & ((1 << (read_bits - 1)) - 1)) as usize;
                if low & (1 << (read_bits - 1)) == 0 {
                    return Ok(v);
                }
                v += 1;
            }
        }
        fn pos(&mut self) -> Result<usize, String> {
            let b = usize::from(self.byte()?);
            if b < 1 << 7 {
                Ok(b)
            } else {
                Ok(((b & 0x7F) | (self.len(3)? << 7)) + (1 << 7))
            }
        }
    }
    let header: [u8; DICT_SIZE_BYTES] = code
        .get(..DICT_SIZE_BYTES)
        .and_then(|h| h.try_into().ok())
        .ok_or("no dictionary size")?;
    let dict_size = u32::from_le_bytes(header) as usize;
    if dict_size == 0 {
        return Err("dictionary size 0".into());
    }
    let mut r = Reader {
        code,
        at: DICT_SIZE_BYTES,
        types: 0,
        type_count: 0,
    };
    let mut out: Vec<u8> = Vec::new();
    let mut pos_back = 1usize;
    let mut data_back = false;
    loop {
        if r.low_bits(1)? & 1 == 0 {
            let mut len = r.len(2)?;
            let pos = if data_back && r.low_bits(1)? & 1 == 1 {
                pos_back
            } else {
                let p = r.pos()?;
                len += usize::from(p > BIG_POS);
                p
            };
            data_back = false;
            if pos > 0 {
                let len = len + MIN_MATCH;
                pos_back = pos;
                if pos > out.len() {
                    return Err(format!("distance {pos} reaches before the start"));
                }
                if pos > dict_size {
                    return Err(format!(
                        "distance {pos} beyond the dictionary of {dict_size}"
                    ));
                }
                if out.len() + len > limit {
                    return Err("output too long".into());
                }
                for _ in 0..len {
                    out.push(out[out.len() - pos]);
                }
            } else if len == CTRL_LITERAL_LINE {
                let len = r.len(3)? + MIN_LITERAL_LINE;
                let bytes = code
                    .get(r.at..r.at + len)
                    .ok_or("literal line ends early")?;
                if out.len() + len > limit {
                    return Err("output too long".into());
                }
                out.extend_from_slice(bytes);
                r.at += len;
                data_back = true;
            } else {
                pos_back = 1;
                r.type_count = 0;
                match len {
                    2 => {}
                    CTRL_STREAM_END => return Ok(out),
                    other => return Err(format!("unknown control {other}")),
                }
            }
        } else {
            if out.len() >= limit {
                return Err("output too long".into());
            }
            out.push(r.byte()?);
            data_back = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// lian-li-linux's reference vectors (`crates/lianli-devices/tests/fixtures`,
    /// made with the tinyuz library and a 4 KiB dictionary), with their inputs from
    /// `tests/tinyuz_reference.rs`.
    fn reference() -> Vec<(&'static str, Vec<u8>, &'static str)> {
        let palette: [[u8; 3]; 16] = [
            [255, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [255, 255, 0],
            [255, 0, 255],
            [0, 255, 255],
            [128, 0, 0],
            [0, 128, 0],
            [0, 0, 128],
            [128, 128, 0],
            [128, 0, 128],
            [0, 128, 128],
            [64, 64, 64],
            [192, 192, 192],
            [255, 255, 255],
            [0, 0, 0],
        ];
        vec![
            (
                "01_static_16led",
                (0..16).flat_map(|_| [255u8, 128, 0]).collect(),
                "03000000e7ff80001b030600",
            ),
            (
                "02_static_40led",
                (0..40).flat_map(|_| [0u8, 255, 0]).collect(),
                "03000000f700ff006e180300",
            ),
            (
                "03_breathing_40led",
                (0..40)
                    .flat_map(|i| if i % 2 == 0 { [255, 0, 0] } else { [0, 0, 255] })
                    .collect(),
                "060000006bff00ffaf83060100",
            ),
            (
                "04_palette_16",
                palette.iter().flatten().copied().collect(),
                "2200000023ff008304016a08ff80610e04500108800d400151c022621600",
            ),
            (
                "05_slv3_group",
                (0..6u8)
                    .flat_map(|fan| {
                        (0..40).flat_map(move |_| {
                            [fan.wrapping_mul(40), 128, 255 - fan.wrapping_mul(40)]
                        })
                    })
                    .collect(),
                "03000000f70080ff6eee032880d7ddde5080afbbbd788087777ba0805feff6c88037de2d0300",
            ),
            (
                "06_slinf_group",
                (0..5u8)
                    .flat_map(|fan| (0..44).flat_map(move |_| [fan.wrapping_mul(50), 200, 55]))
                    .collect(),
                "03000000a700c837aa490332d59b64aa3796556fc8aa5e0600",
            ),
            (
                "07_gradient_80",
                (0..80u8)
                    .flat_map(|i| [i, i.wrapping_mul(2), 255 - i])
                    .collect(),
                concat!(
                    "0100000032001f0000ff0102fe0204fd0306fc0408fb050afa060cf9070ef80810f70912f60a14f5",
                    "0b16f40c18f30d1af20e1cf10f1ef01020ef1122ee1224ed1326ec1428eb152aea162ce9172ee818",
                    "30e71932e61a34e51b36e41c38e31d3ae21e3ce11f3ee02040df2142de2244dd2346dc2448db254a",
                    "da264cd9274ed82850d72952d62a54d52b56d42c58d32d5ad22e5cd12f5ed03060cf3162ce3264cd",
                    "3366cc3468cb356aca366cc9376ec83870c73972c63a74c53b76c43c78c33d7ac23e7cc13f7ec040",
                    "80bf4182be4284bd4386bc4488bb458aba468cb9478eb84890b74992b64a94b54b96b44c98b34d9a",
                    "b24e9cb14f9eb00600"
                ),
            ),
            ("08_black", vec![0u8; 240], "01000000bd007f1900"),
            ("09_white", vec![255u8; 240], "01000000bdff7f1900"),
            (
                "10_tl_flex",
                (0..4u8)
                    .flat_map(|fan| {
                        (0..26).flat_map(move |led| [fan * 60 + led, 100, fan * 30 + led])
                    })
                    .collect(),
                concat!(
                    "010000007a001b0064000164010264020364030464040564050664060764070864080964090a640a",
                    "0b640b0c640c0d640d0e640e0f640f1064101164111264121364131464141564151664161764171864",
                    "181964193c641e3d641f3e64203f642140642241642342642443642544642645642746642847642948",
                    "642a49642b4a642c4b642d4c642e4d642f4e64304f643150643251643352643453643554643655643778",
                    "643c79643d7a643e7b643f7c64407d64417e64427f644380644481644582644683644784644885644986",
                    "644a87644b88644c89644d8a644e8b644f8c64508d64518e64528f6453906454916455b4645ab5645bb6",
                    "645cb7645db8645eb9645fba6460bb6461bc6462bd6463be6464bf6465c06466c16467c26468c36469c4",
                    "646ac5646bc6646cc7646dc8646ec9646fca6470cb6471cc6472cd64730600"
                ),
            ),
        ]
    }

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn the_reference_streams_decode_to_their_inputs() {
        // The library's own output: proof that this decoder reads the format the
        // fans read, and so that what `compress` writes is that format too.
        for (name, raw, stream) in reference() {
            assert_eq!(decompress(&unhex(stream), 1 << 16).unwrap(), raw, "{name}");
        }
    }

    #[test]
    fn simple_frames_compress_byte_for_byte_like_the_library() {
        for (name, raw, stream) in reference() {
            let ours = compress(&raw);
            assert_eq!(
                decompress(&ours, raw.len()).unwrap(),
                raw,
                "{name} round trip"
            );
            if [
                "01_static_16led",
                "02_static_40led",
                "03_breathing_40led",
                "08_black",
                "09_white",
            ]
            .contains(&name)
            {
                assert_eq!(ours, unhex(stream), "{name}");
            }
            // The greedy search is never much worse than the library's.
            assert!(
                ours.len() <= unhex(stream).len() * 3 / 2 + 8,
                "{name}: {} bytes",
                ours.len()
            );
        }
    }

    /// A deterministic pseudo-random byte source.
    fn noise(seed: u32, n: usize) -> Vec<u8> {
        let mut s = seed.max(1);
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                s as u8
            })
            .collect()
    }

    #[test]
    fn everything_round_trips() {
        let mut inputs: Vec<Vec<u8>> = vec![
            vec![7],
            vec![1, 2],
            vec![9; 3],
            noise(1, 14),
            noise(2, 15),
            noise(3, 16),
            noise(4, 528),
            noise(5, 5000),
        ];
        // Long runs, patterns at large distances (past the "big position" rule and
        // the dictionary cap), mixed literal lines and matches.
        let block = noise(6, 3000);
        inputs.push([block.clone(), block.clone()].concat());
        let block = noise(7, 5000);
        inputs.push([block.clone(), vec![0; 40], block].concat());
        inputs.push(
            (0..176u32)
                .flat_map(|i| [(i * 7) as u8, (i * 3) as u8, 255 - i as u8])
                .collect(),
        );
        for (k, raw) in inputs.iter().enumerate() {
            let code = compress(raw);
            assert_eq!(decompress(&code, raw.len()).unwrap(), *raw, "input {k}");
            let dict = u32::from_le_bytes(code[..4].try_into().unwrap()) as usize;
            assert!(
                (1..=MAX_DISTANCE).contains(&dict),
                "input {k}: dictionary {dict}"
            );
        }
    }

    #[test]
    fn lengths_use_the_shortest_codes() {
        // Values 0..: one group up to the group size, then each further group adds one.
        assert_eq!(out_count(0, 1), (1, 0));
        assert_eq!(out_count(1, 1), (1, 1));
        assert_eq!(out_count(2, 1), (2, 0));
        assert_eq!(out_count(5, 1), (2, 3));
        assert_eq!(out_count(6, 1), (3, 0));
        assert_eq!(out_count(3, 2), (1, 3));
        assert_eq!(out_count(4, 2), (2, 0));
        assert_eq!(pos_bits(127), 8);
        assert_eq!(pos_bits(128), 11);
        // A broken stream is an error, never a panic.
        assert!(decompress(&[1, 0, 0, 0], 10).is_err());
        assert!(decompress(&[0, 0, 0, 0, 0], 10).is_err());
        assert!(
            decompress(&unhex("01000000bd007f1900"), 100).is_err(),
            "longer than allowed"
        );
    }
}
