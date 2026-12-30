//! Property tests of the pcap and pcapng import, which reads files made by other
//! tools (Wireshark, tcpdump, USBPcapCMD):
//!
//! - the two readers (`pcap::read`, `pcap::Stream`, `pcapng::read`) never panic,
//!   on any bytes, and read back what was written;
//! - the whole import (`import::events`, `survey`, `import`) never panics on what
//!   they let through, with USBPcap and usbmon packets that look real enough to get
//!   past the first checks;
//! - truncated and oversized records, huge declared lengths, block types in the
//!   wrong place and many interfaces are read or refused;
//! - memory stays in proportion to the file: nothing is allocated from a length
//!   the file declares, only from the bytes it really holds;
//! - what they refuse, they refuse in a few words.
//!
//! The test binary counts allocations per thread ([`Meter`]).

use candela_capture::import;
use candela_capture::session::{Limits, Meta};
use candela_capture::{pcap, pcapng, usb, usbpcap};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::{Index, select};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::{Duration, Instant};

/// The system allocator, counting the bytes each thread has allocated.
struct Meter;

thread_local! {
    static LIVE: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
}

fn note(delta: isize) {
    // `try_with`: a thread being torn down may still free memory.
    let _ = LIVE.try_with(|live| {
        let now = live.get() + delta;
        live.set(now);
        let _ = PEAK.try_with(|peak| peak.set(peak.get().max(now)));
    });
}

// SAFETY: every call is passed to the system allocator unchanged; the meter only
// counts, in thread-locals that need no allocation themselves.
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's guarantees for `layout` hold for the system allocator.
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            note(layout.size() as isize);
        }
        p
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as for `alloc`.
        let p = unsafe { System.alloc_zeroed(layout) };
        if !p.is_null() {
            note(layout.size() as isize);
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from this allocator, which is the system's.
        unsafe { System.dealloc(ptr, layout) };
        note(-(layout.size() as isize));
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: as for `dealloc`, with the caller's guarantees for `new_size`.
        let p = unsafe { System.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            note(new_size as isize - layout.size() as isize);
        }
        p
    }
}

#[global_allocator]
static METER: Meter = Meter;

/// Runs `f`, and tells the most it had allocated at once on this thread (what it
/// returns included).
fn peak<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let base = LIVE.with(Cell::get);
    PEAK.with(|p| p.set(base));
    let out = f();
    let top = PEAK.with(Cell::get) - base;
    (out, top.max(0) as usize)
}

/// The most reading a file of `len` bytes may take: the packets are copies of its
/// bytes, and each record or block of at least 16 bytes adds a packet of under 80
/// bytes, in a list that may have twice the room it needs.
fn read_budget(len: usize) -> usize {
    16 * len + 4096
}

/// The most the whole import may take: the packets and their events side by side,
/// the sort, the devices (a kilobyte or so each, from 43 bytes of file) and their
/// descriptors, the capture document.
fn import_budget(len: usize) -> usize {
    48 * len + (64 << 10)
}

// ---------------------------------------------------------------------------
// USB packets that look real
// ---------------------------------------------------------------------------

/// Setup packets the import looks at: GET_DESCRIPTOR of a device, a configuration
/// and a HID report descriptor, HID SET_REPORT and GET_REPORT, and anything.
fn setup() -> impl Strategy<Value = [u8; 8]> {
    let get = |kind: u8, recipient: u8| {
        (any::<u8>(), any::<u16>(), any::<u16>()).prop_map(move |(index, w_index, len)| {
            let [i0, i1] = w_index.to_le_bytes();
            let [l0, l1] = len.to_le_bytes();
            [0x80 | recipient, 0x06, index, kind, i0, i1, l0, l1]
        })
    };
    prop_oneof![
        get(1, 0),
        get(2, 0),
        get(0x22, 1),
        any::<[u8; 6]>().prop_map(|r| [0x21, 0x09, r[0], r[1], r[2], r[3], r[4], r[5]]),
        any::<[u8; 6]>().prop_map(|r| [0xA1, 0x01, r[0], r[1], r[2], r[3], r[4], r[5]]),
        any::<[u8; 8]>(),
    ]
}

/// One descriptor of a configuration: interface, HID, endpoint, or anything.
fn sub_descriptor() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        (
            any::<u8>(),
            select(vec![3u8, 0xFF, 8, 1]),
            any::<u8>(),
            any::<u8>()
        )
            .prop_map(|(number, class, sub, proto)| vec![9, 4, number, 0, 2, class, sub, proto, 0]),
        any::<u16>().prop_map(|len| {
            let [l0, l1] = len.to_le_bytes();
            vec![9, 0x21, 0x11, 0x01, 0, 1, 0x22, l0, l1]
        }),
        (any::<u8>(), any::<u8>()).prop_map(|(ep, kind)| vec![7, 5, ep, kind & 3, 64, 0, 1]),
        vec(any::<u8>(), 0..12),
    ]
}

/// A device descriptor: its length and type right, the rest anything.
fn device_descriptor() -> impl Strategy<Value = Vec<u8>> {
    vec(any::<u8>(), 16).prop_map(|rest| {
        let mut d = vec![18, 1];
        d.extend(rest);
        d
    })
}

/// A configuration descriptor, its total length right or wrong.
fn configuration() -> impl Strategy<Value = Vec<u8>> {
    (vec(sub_descriptor(), 0..6), any::<bool>(), any::<u16>()).prop_map(|(parts, honest, wrong)| {
        let body: Vec<u8> = parts.concat();
        let total = if honest {
            (9 + body.len()) as u16
        } else {
            wrong
        };
        let [t0, t1] = total.to_le_bytes();
        let mut d = vec![9, 2, t0, t1, parts.len() as u8, 1, 0, 0x80, 50];
        d.extend(body);
        d
    })
}

/// A HID report descriptor: usage pages, usages, collections, report ids, fields,
/// and anything.
fn report_descriptor() -> impl Strategy<Value = Vec<u8>> {
    vec(
        prop_oneof![
            Just(vec![0x05u8, 0x01]),
            Just(vec![0x06u8, 0x00, 0xFF]),
            Just(vec![0x09u8, 0x06]),
            Just(vec![0x09u8, 0x02]),
            Just(vec![0xA1u8, 0x01]),
            Just(vec![0xC0u8]),
            any::<u8>().prop_map(|id| vec![0x85, id]),
            Just(vec![0x75u8, 0x08, 0x95, 0x40, 0x81, 0x02]),
            vec(any::<u8>(), 1..5),
        ],
        0..24,
    )
    .prop_map(|items| items.concat())
}

/// Data a device might answer: a descriptor, or anything.
fn answer() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        device_descriptor(),
        configuration(),
        report_descriptor(),
        vec(any::<u8>(), 0..80),
    ]
}

/// A USB transfer, as either capture format records it.
#[derive(Clone, Debug)]
struct Transfer {
    id: u64,
    completion: bool,
    status: u32,
    bus: u16,
    device: u16,
    endpoint: u8,
    transfer: u8,
    stage: u8,
    setup: [u8; 8],
    data: Vec<u8>,
}

fn transfer() -> impl Strategy<Value = Transfer> {
    (
        (
            0u64..6,
            any::<bool>(),
            select(vec![0u32, 0xC000_0004, 0xC001_0000, 7]),
        ),
        (
            1u16..3,
            0u16..5,
            select(vec![0x00u8, 0x80, 0x81, 0x01, 0x82, 0x02]),
        ),
        (0u8..5, select(vec![0u8, 1, 2, 3])),
        setup(),
        answer(),
    )
        .prop_map(
            |(
                (id, completion, status),
                (bus, device, endpoint),
                (transfer, stage),
                setup,
                data,
            )| {
                Transfer {
                    id,
                    completion,
                    status,
                    bus,
                    device,
                    endpoint,
                    // Mostly control transfers, as descriptors travel in them.
                    transfer: if transfer == 4 { 2 } else { transfer },
                    stage,
                    setup,
                    data,
                }
            },
        )
}

/// A request for a descriptor and its answer, as a host asks a device it meets:
/// what the survey and the import learn devices from.
fn exchange() -> impl Strategy<Value = [Transfer; 2]> {
    (
        (0u64..1 << 40, 1u16..4, 1u16..8, 0u8..4),
        prop_oneof![
            device_descriptor().prop_map(|d| (1u8, 0u8, d)),
            configuration().prop_map(|d| (2u8, 0u8, d)),
            report_descriptor().prop_map(|d| (0x22u8, 1u8, d)),
        ],
        prop_oneof![5 => Just(0u32), 1 => Just(0xC000_0004u32)],
    )
        .prop_map(
            |((id, bus, device, interface), (kind, recipient, data), status)| {
                let [l0, l1] = (data.len() as u16).to_le_bytes();
                let ask = Transfer {
                    id,
                    completion: false,
                    status: 0,
                    bus,
                    device,
                    endpoint: 0x80,
                    transfer: usbpcap::TRANSFER_CONTROL,
                    stage: usbpcap::STAGE_SETUP,
                    setup: [0x80 | recipient, 0x06, 0, kind, interface, 0, l0, l1],
                    data: Vec::new(),
                };
                let answer = Transfer {
                    completion: true,
                    status,
                    data,
                    ..ask.clone()
                };
                [ask, answer]
            },
        )
}

impl Transfer {
    /// As USBPcap records it (`LINKTYPE_USBPCAP`).
    fn usbpcap(&self) -> Vec<u8> {
        let control = self.transfer == usbpcap::TRANSFER_CONTROL;
        let mut data = Vec::new();
        if control && self.stage == usbpcap::STAGE_SETUP && !self.completion {
            data.extend_from_slice(&self.setup);
        }
        data.extend_from_slice(&self.data);
        usbpcap::write(
            &usbpcap::Write {
                irp_id: self.id,
                status: self.status,
                function: 0x0008,
                completion: self.completion,
                bus: self.bus,
                device: self.device,
                endpoint: self.endpoint,
                transfer: self.transfer,
                stage: control.then_some(if self.completion { 3 } else { self.stage }),
            },
            &data,
        )
    }

    /// As usbmon records it, in the 64-byte form (`mmapped`) or the 48-byte one.
    fn usbmon(&self, mmapped: bool, big: bool) -> Vec<u8> {
        let mut b = Vec::new();
        let put16 = |b: &mut Vec<u8>, v: u16| {
            b.extend(if big {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            })
        };
        let put32 = |b: &mut Vec<u8>, v: u32| {
            b.extend(if big {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            })
        };
        let put64 = |b: &mut Vec<u8>, v: u64| {
            b.extend(if big {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            })
        };
        put64(&mut b, self.id);
        b.push(if self.completion { b'C' } else { b'S' });
        b.extend([self.transfer, self.endpoint, self.device as u8]);
        put16(&mut b, self.bus);
        b.push(if self.transfer == 2 && !self.completion {
            0
        } else {
            b'-'
        });
        b.push(if self.data.is_empty() { b'<' } else { 0 });
        put64(&mut b, 1_796_916_612 + self.id);
        put32(&mut b, (self.id % 1000) as u32 * 1000);
        put32(&mut b, if self.status == 0 { 0 } else { (-32i32) as u32 });
        put32(&mut b, self.data.len() as u32);
        put32(&mut b, self.data.len() as u32);
        b.extend_from_slice(&self.setup);
        if mmapped {
            b.extend_from_slice(&[0; 12]);
            put32(&mut b, u32::from(self.stage));
        }
        b.extend_from_slice(&self.data);
        b
    }
}

// ---------------------------------------------------------------------------
// pcap files
// ---------------------------------------------------------------------------

/// What a pcap file holds: its header fields and its records.
#[derive(Clone, Debug)]
struct PcapFile {
    big: bool,
    nanos: bool,
    snaplen: u32,
    linktype: u32,
    /// Seconds, fraction (micro- or nanoseconds), original length, data.
    records: Vec<(u32, u32, u32, Vec<u8>)>,
}

impl PcapFile {
    fn bytes(&self) -> Vec<u8> {
        let mut b = Vec::new();
        let put32 = |b: &mut Vec<u8>, v: u32| {
            b.extend(if self.big {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            })
        };
        let put16 = |b: &mut Vec<u8>, v: u16| {
            b.extend(if self.big {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            })
        };
        put32(&mut b, if self.nanos { 0xA1B2_3C4D } else { 0xA1B2_C3D4 });
        put16(&mut b, 2);
        put16(&mut b, 4);
        put32(&mut b, 0);
        put32(&mut b, 0);
        put32(&mut b, self.snaplen);
        put32(&mut b, self.linktype);
        for (sec, frac, orig, data) in &self.records {
            put32(&mut b, *sec);
            put32(&mut b, *frac);
            put32(&mut b, data.len() as u32);
            put32(&mut b, *orig);
            b.extend_from_slice(data);
        }
        b
    }

    /// What reading it gives: microseconds, as the reader converts them.
    fn expected(&self) -> Vec<pcap::Record> {
        self.records
            .iter()
            .map(|(sec, frac, orig, data)| pcap::Record {
                ts_us: i64::from(*sec) * 1_000_000
                    + if self.nanos {
                        i64::from(*frac) / 1000
                    } else {
                        i64::from(*frac)
                    },
                orig_len: *orig,
                data: data.clone(),
            })
            .collect()
    }
}

/// Link types: USBPcap, both usbmon forms, Ethernet, and anything.
fn linktype() -> impl Strategy<Value = u32> {
    prop_oneof![
        3 => select(vec![249u32, 189, 220]),
        1 => select(vec![1u32, 0, 0xFFFF]),
        1 => any::<u32>(),
    ]
}

/// Packets for a link type: USB traffic that looks real for the USB ones (requests
/// for descriptors with their answers, and other transfers), anything for the rest.
fn packets(linktype: u32, big: bool) -> BoxedStrategy<Vec<Vec<u8>>> {
    let traffic = vec(
        prop_oneof![
            2 => exchange().prop_map(Vec::from),
            1 => transfer().prop_map(|t| vec![t]),
        ],
        0usize..12,
    )
    .prop_map(|t| t.concat());
    match linktype & 0xFFFF {
        249 => traffic
            .prop_map(|t| t.iter().map(Transfer::usbpcap).collect())
            .boxed(),
        189 => traffic
            .prop_map(move |t| t.iter().map(|t| t.usbmon(false, big)).collect())
            .boxed(),
        220 => traffic
            .prop_map(move |t| t.iter().map(|t| t.usbmon(true, big)).collect())
            .boxed(),
        _ => vec(vec(any::<u8>(), 0..64), 0usize..24).boxed(),
    }
}

/// A pcap file, its records a second apart (so requests come before their answers).
fn pcap_file() -> impl Strategy<Value = PcapFile> {
    (any::<bool>(), any::<bool>(), any::<u32>(), linktype()).prop_flat_map(
        |(big, nanos, snaplen, linktype)| {
            let fracs = if nanos {
                0u32..1_000_000_000
            } else {
                0u32..1_000_000
            };
            (
                packets(linktype, big),
                0u32..2_000_000_000,
                vec((fracs, any::<u32>()), 24),
            )
                .prop_map(move |(packets, start, stamps)| PcapFile {
                    big,
                    nanos,
                    snaplen,
                    linktype,
                    records: packets
                        .into_iter()
                        .zip(stamps)
                        .enumerate()
                        .map(|(i, (data, (frac, orig)))| (start + i as u32, frac, orig, data))
                        .collect(),
                })
        },
    )
}

/// Damage to a file: bytes changed, a 32-bit length overwritten with a huge or
/// edge value, the file cut short, bytes added.
#[derive(Clone, Debug)]
struct Damage {
    bytes: Vec<(Index, u8)>,
    lengths: Vec<(Index, u32)>,
    cut: Option<Index>,
    extra: Vec<u8>,
}

fn damage() -> impl Strategy<Value = Damage> {
    let huge = select(vec![
        u32::MAX,
        u32::MAX - 3,
        0x8000_0000,
        (16 << 20) + 4,
        16 << 20,
        (1 << 20) + 1,
        1 << 20,
        0xFFFF,
        13,
        12,
        11,
        8,
        0,
    ]);
    (
        vec((any::<Index>(), any::<u8>()), 0..4),
        vec((any::<Index>(), huge), 0..3),
        proptest::option::of(any::<Index>()),
        vec(any::<u8>(), 0..24),
    )
        .prop_map(|(bytes, lengths, cut, extra)| Damage {
            bytes,
            lengths,
            cut,
            extra,
        })
}

impl Damage {
    fn apply(&self, mut b: Vec<u8>, big: bool) -> Vec<u8> {
        for (at, v) in &self.bytes {
            if !b.is_empty() {
                let i = at.index(b.len());
                b[i] = *v;
            }
        }
        for (at, v) in &self.lengths {
            if b.len() >= 4 {
                // Lengths sit on 4-byte boundaries in both formats.
                let i = at.index(b.len() / 4) * 4;
                let w = if big {
                    v.to_be_bytes()
                } else {
                    v.to_le_bytes()
                };
                b[i..i + 4].copy_from_slice(&w);
            }
        }
        if let Some(cut) = self.cut {
            b.truncate(cut.index(b.len() + 1));
        }
        b.extend_from_slice(&self.extra);
        b
    }
}

// ---------------------------------------------------------------------------
// pcapng files
// ---------------------------------------------------------------------------

/// One block of a pcapng file, written in its section's byte order.
#[derive(Clone, Debug)]
enum Block {
    /// A new section, big-endian or not.
    Section(bool),
    /// An interface: link type, snaplen, `if_tsresol` (if any), other options.
    Iface(u32, u32, Option<u8>, Vec<(u16, Vec<u8>)>),
    /// An Enhanced Packet Block: interface id, timestamp, original length, data,
    /// comment.
    Packet(u32, u64, u32, Vec<u8>, Option<String>),
    /// A Simple Packet Block: original length, data.
    Simple(u32, Vec<u8>),
    /// The obsolete Packet Block: interface id, timestamp, data.
    Old(u16, u64, Vec<u8>),
    /// A block of any type and body (types of other blocks included, with bodies
    /// too short for them), its length field right.
    Any(u32, Vec<u8>),
}

fn options(opts: &[(u16, Vec<u8>)], big: bool) -> Vec<u8> {
    let mut b = Vec::new();
    for (code, value) in opts {
        b.extend(if big {
            code.to_be_bytes()
        } else {
            code.to_le_bytes()
        });
        let len = value.len() as u16;
        b.extend(if big {
            len.to_be_bytes()
        } else {
            len.to_le_bytes()
        });
        b.extend_from_slice(value);
        b.resize(b.len().div_ceil(4) * 4, 0);
    }
    if !opts.is_empty() {
        b.extend_from_slice(&[0; 4]);
    }
    b
}

/// Writes blocks, each in the byte order of its section.
fn pcapng_bytes(blocks: &[Block]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut big = false;
    for block in blocks {
        if let Block::Section(b) = block {
            big = *b;
        }
        let put32 = |b: &mut Vec<u8>, v: u32| {
            b.extend(if big {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            })
        };
        let put16 = |b: &mut Vec<u8>, v: u16| {
            b.extend(if big {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            })
        };
        let mut body = Vec::new();
        let kind = match block {
            Block::Section(_) => {
                put32(&mut body, 0x1A2B_3C4D);
                put16(&mut body, 1);
                put16(&mut body, 0);
                body.extend_from_slice(&[0xFF; 8]);
                0x0A0D_0D0A
            }
            Block::Iface(linktype, snaplen, tsresol, opts) => {
                put16(&mut body, *linktype as u16);
                put16(&mut body, 0);
                put32(&mut body, *snaplen);
                let mut all = opts.clone();
                if let Some(r) = tsresol {
                    all.push((9, vec![*r]));
                }
                body.extend(options(&all, big));
                1
            }
            Block::Packet(iface, ts, orig, data, comment) => {
                put32(&mut body, *iface);
                put32(&mut body, (ts >> 32) as u32);
                put32(&mut body, *ts as u32);
                put32(&mut body, data.len() as u32);
                put32(&mut body, *orig);
                body.extend_from_slice(data);
                body.resize(body.len().div_ceil(4) * 4, 0);
                if let Some(c) = comment {
                    body.extend(options(&[(1, c.as_bytes().to_vec())], big));
                }
                6
            }
            Block::Simple(orig, data) => {
                put32(&mut body, *orig);
                body.extend_from_slice(data);
                body.resize(body.len().div_ceil(4) * 4, 0);
                3
            }
            Block::Old(iface, ts, data) => {
                put16(&mut body, *iface);
                put16(&mut body, 0);
                put32(&mut body, (ts >> 32) as u32);
                put32(&mut body, *ts as u32);
                put32(&mut body, data.len() as u32);
                put32(&mut body, data.len() as u32);
                body.extend_from_slice(data);
                body.resize(body.len().div_ceil(4) * 4, 0);
                2
            }
            Block::Any(kind, raw) => {
                body.extend_from_slice(raw);
                body.resize(body.len().div_ceil(4) * 4, 0);
                *kind
            }
        };
        let len = (12 + body.len()) as u32;
        put32(&mut out, kind);
        put32(&mut out, len);
        out.extend(body);
        put32(&mut out, len);
    }
    out
}

/// Interfaces and packets in one or more sections: USB traffic on an interface of
/// its own, in time order, between other blocks; packets that name interfaces that
/// may or may not exist, and blocks of every type anywhere.
fn pcapng_blocks() -> impl Strategy<Value = Vec<Block>> {
    (any::<bool>(), linktype()).prop_flat_map(|(big, kind)| {
        let iface = (
            prop_oneof![3 => Just(kind), 1 => linktype()],
            prop_oneof![Just(0u32), Just(4), any::<u32>()],
            proptest::option::of(prop_oneof![Just(6u8), Just(9), Just(3), Just(0x8A), any::<u8>()]),
            vec((1u16..12, vec(any::<u8>(), 0..10)), 0..3),
        )
            .prop_map(|(l, s, r, o)| Block::Iface(l, s, r, o));
        let data = packets(kind, big).prop_map(|p| p.into_iter().next().unwrap_or_default());
        let packet = (0u32..4, any::<u64>(), any::<u32>(), data.clone(), proptest::option::of(".{0,24}"))
            .prop_map(|(i, ts, orig, d, c)| Block::Packet(i, ts, orig, d, c));
        let block = prop_oneof![
            2 => iface,
            6 => packet,
            1 => (any::<u32>(), data.clone()).prop_map(|(o, d)| Block::Simple(o, d)),
            1 => (0u16..3, any::<u64>(), data).prop_map(|(i, ts, d)| Block::Old(i, ts, d)),
            1 => (select(vec![1u32, 2, 3, 6, 0x0A0D_0D0A, 0x0BAD, 0x0600_0000, 0x0100_0000]), vec(any::<u8>(), 0..24))
                .prop_map(|(k, b)| Block::Any(k, b)),
            1 => any::<bool>().prop_map(Block::Section),
        ];
        (vec(block, 0..16), packets(kind, big), vec(any::<bool>(), 0..40)).prop_map(
            move |(others, traffic, picks)| {
                let mut blocks = vec![Block::Section(big)];
                // Interfaces in the current section, and which of them is the traffic's.
                let mut count = 0u32;
                let mut ours: Option<u32> = None;
                let mut traffic = traffic.into_iter().enumerate().peekable();
                let mut others = others.into_iter().peekable();
                let mut picks = picks.into_iter();
                loop {
                    let next_is_traffic = match (traffic.peek(), others.peek()) {
                        (None, None) => break,
                        (Some(_), None) => true,
                        (None, Some(_)) => false,
                        (Some(_), Some(_)) => picks.next().unwrap_or(true),
                    };
                    if next_is_traffic {
                        let Some((i, data)) = traffic.next() else { break };
                        let iface = *ours.get_or_insert_with(|| {
                            blocks.push(Block::Iface(kind, 0, None, Vec::new()));
                            count += 1;
                            count - 1
                        });
                        let len = data.len() as u32;
                        blocks.push(Block::Packet(iface, 1000 * i as u64, len, data, None));
                    } else if let Some(b) = others.next() {
                        match b {
                            Block::Section(_) => (count, ours) = (0, None),
                            Block::Iface(..) => count += 1,
                            _ => {}
                        }
                        blocks.push(b);
                    }
                }
                blocks
            },
        )
    })
}

/// What reading a file of blocks should give.
#[derive(Debug)]
enum Want {
    /// The packets, as (interface, data).
    Packets(Vec<(usize, Vec<u8>)>),
    /// An error: a packet of an interface its section doesn't have, or a Simple
    /// Packet Block before the section's first interface.
    Refused,
    /// Unknown: a raw block came first, which may be read as anything.
    Unknown,
}

fn expected_packets(blocks: &[Block]) -> Want {
    let mut ifaces: Vec<u32> = Vec::new();
    let mut base = 0;
    let mut out = Vec::new();
    for b in blocks {
        match b {
            Block::Section(_) => base = ifaces.len(),
            Block::Iface(_, snaplen, ..) => ifaces.push(*snaplen),
            Block::Packet(i, _, _, data, _) => {
                let at = base + *i as usize;
                if at >= ifaces.len() {
                    return Want::Refused;
                }
                out.push((at, data.clone()));
            }
            Block::Old(i, _, data) => {
                let at = base + usize::from(*i);
                if at >= ifaces.len() {
                    return Want::Refused;
                }
                out.push((at, data.clone()));
            }
            Block::Simple(orig, data) => {
                let Some(&snap) = ifaces.get(base) else {
                    return Want::Refused;
                };
                let snap = if snap == 0 { usize::MAX } else { snap as usize };
                let padded = data.len().div_ceil(4) * 4;
                let n = (*orig as usize).min(snap).min(padded);
                let mut d = data.clone();
                d.resize(padded, 0);
                d.truncate(n);
                out.push((base, d));
            }
            Block::Any(..) => return Want::Unknown,
        }
    }
    Want::Packets(out)
}

// ---------------------------------------------------------------------------
// The checks
// ---------------------------------------------------------------------------

/// The whole import on `bytes`: read, survey, import some of the devices found (a
/// user picks a few). Never a panic, a refusal in a few words, memory within
/// [`import_budget`].
fn check_import(bytes: &[u8]) -> Result<(), TestCaseError> {
    let (refused, top) = peak(|| {
        let file = match import::events(bytes) {
            Ok(file) => file,
            Err(e) => return Some(e),
        };
        let found = import::survey(&file.events);
        assert!(found.len() <= import::MAX_DEVICES);
        let keys: Vec<String> = found.iter().take(16).map(|f| f.key.clone()).collect();
        if !keys.is_empty() {
            let meta = Meta {
                id: "20261211-000000-0001".into(),
                source: "import".into(),
                tool: "Candela test".into(),
                note: String::new(),
                started_us: 0,
                align_clocks: false,
                limits: Limits::default(),
                keep_keyboard_answers: false,
            };
            let capture = import::import(&file, &keys, meta, |_| {});
            assert!(capture.is_ok(), "{capture:?}");
        }
        None
    });
    if let Some(e) = refused {
        prop_assert!(e.len() <= 200, "a long refusal: {e}");
    }
    prop_assert!(
        top <= import_budget(bytes.len()),
        "importing {} bytes took {top} bytes",
        bytes.len()
    );
    Ok(())
}

/// The pcap readers on `bytes`: `read` and a stream fed in `pieces` agree, nothing
/// panics, memory within [`read_budget`].
fn check_pcap(bytes: &[u8], pieces: &[usize]) -> Result<(), TestCaseError> {
    let (read, top) = peak(|| pcap::read(bytes));
    prop_assert!(
        top <= read_budget(bytes.len()),
        "reading {} bytes took {top}",
        bytes.len()
    );
    let (streamed, top) = peak(|| {
        let mut s = pcap::Stream::new();
        let mut got = Vec::new();
        let mut rest = bytes;
        for &n in pieces.iter().cycle().take(bytes.len() + 1) {
            if rest.is_empty() {
                break;
            }
            let (now, later) = rest.split_at(n.clamp(1, rest.len()));
            rest = later;
            match s.feed(now) {
                Ok(recs) => got.extend(recs),
                Err(e) => return Err(e),
            }
        }
        Ok(got)
    });
    prop_assert!(
        top <= read_budget(bytes.len()),
        "streaming {} bytes took {top}",
        bytes.len()
    );
    // The stream reads what `read` reads (a file `read` refuses for its header is
    // one the stream refuses too, once it has 24 bytes).
    match (&read, &streamed) {
        (Ok((_, recs)), Ok(got)) => prop_assert_eq!(recs, got),
        (Err(_), Err(_)) => {}
        (Err(_), Ok(got)) => prop_assert!(bytes.len() < 24 && got.is_empty()),
        (Ok(_), Err(e)) => prop_assert!(false, "the stream refused what read takes: {e}"),
    }
    Ok(())
}

fn check_pcapng(bytes: &[u8]) -> Result<(), TestCaseError> {
    let (_, top) = peak(|| pcapng::read(bytes));
    prop_assert!(
        top <= read_budget(bytes.len()),
        "reading {} bytes took {top}",
        bytes.len()
    );
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 384,
        ..ProptestConfig::default()
    })]

    #[test]
    fn any_bytes_are_read_or_refused(
        bytes in vec(any::<u8>(), 0..1200),
        pieces in vec(1usize..64, 1..8),
    ) {
        check_pcap(&bytes, &pieces)?;
        check_pcapng(&bytes)?;
        check_import(&bytes)?;
    }

    #[test]
    fn any_bytes_after_a_real_header_are_read_or_refused(
        head in select(vec![0usize, 1, 2, 3]),
        bytes in vec(any::<u8>(), 0..1200),
        pieces in vec(1usize..64, 1..8),
    ) {
        // The magic and header of each format, so the readers get past them.
        let mut b = match head {
            0 => pcap::write_header(249, 65535),
            1 => pcap::write_header(220, 0),
            2 => pcapng_bytes(&[Block::Section(false)]),
            _ => pcapng_bytes(&[Block::Section(true), Block::Iface(189, 0, None, Vec::new())]),
        };
        b.extend(bytes);
        check_pcap(&b, &pieces)?;
        check_pcapng(&b)?;
        check_import(&b)?;
    }

    #[test]
    fn pcap_files_read_back_as_written(f in pcap_file(), pieces in vec(1usize..200, 1..8)) {
        let bytes = f.bytes();
        let (h, recs) = pcap::read(&bytes).map_err(TestCaseError::fail)?;
        prop_assert_eq!((h.big_endian, h.nanos, h.snaplen, h.linktype), (f.big, f.nanos, f.snaplen, f.linktype & 0xFFFF));
        prop_assert_eq!(&recs, &f.expected());
        check_pcap(&bytes, &pieces)?;
        check_import(&bytes)?;
    }

    #[test]
    fn damaged_pcap_files_are_read_or_refused(
        f in pcap_file(),
        d in damage(),
        pieces in vec(1usize..200, 1..8),
    ) {
        let bytes = d.apply(f.bytes(), f.big);
        check_pcap(&bytes, &pieces)?;
        check_import(&bytes)?;
    }

    #[test]
    fn pcapng_files_read_back_as_written(blocks in pcapng_blocks()) {
        let bytes = pcapng_bytes(&blocks);
        let read = pcapng::read(&bytes);
        match expected_packets(&blocks) {
            Want::Packets(want) => {
                let (_, packets) = read.map_err(TestCaseError::fail)?;
                let got: Vec<(usize, Vec<u8>)> = packets.into_iter().map(|p| (p.iface, p.data)).collect();
                prop_assert_eq!(got, want);
            }
            Want::Refused => prop_assert!(read.is_err()),
            Want::Unknown => {}
        }
        check_pcapng(&bytes)?;
        check_import(&bytes)?;
    }

    #[test]
    fn damaged_pcapng_files_are_read_or_refused(blocks in pcapng_blocks(), d in damage()) {
        let big = matches!(blocks.first(), Some(Block::Section(true)));
        let bytes = d.apply(pcapng_bytes(&blocks), big);
        check_pcapng(&bytes)?;
        check_import(&bytes)?;
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 24,
        ..ProptestConfig::default()
    })]

    /// Thousands of interfaces, and packets naming any of them.
    #[test]
    fn many_interfaces(
        n in 500usize..4000,
        big in any::<bool>(),
        picks in vec((any::<Index>(), vec(any::<u8>(), 0..40)), 0..200),
    ) {
        let mut blocks = vec![Block::Section(big)];
        blocks.extend((0..n).map(|i| Block::Iface([249, 189, 220, 1][i % 4], 0, Some(6), Vec::new())));
        for (i, data) in &picks {
            blocks.push(Block::Packet(i.index(n + 2) as u32, 0, 0, data.clone(), None));
        }
        let bytes = pcapng_bytes(&blocks);
        match pcapng::read(&bytes) {
            Ok((ifaces, packets)) => {
                prop_assert_eq!(ifaces.len(), n);
                prop_assert_eq!(packets.len(), picks.len());
            }
            Err(e) => prop_assert!(e.contains("undeclared"), "{e}"),
        }
        check_pcapng(&bytes)?;
        check_import(&bytes)?;
    }
}

/// Lengths the files declare but don't hold: refused or read as far as the bytes
/// go, without allocating them.
#[test]
fn huge_declared_lengths_allocate_nothing_of_their_size() {
    // A pcap record that says it is just under the limit, with 10 bytes of it.
    let mut b = pcap::write_header(249, 65535);
    b.extend_from_slice(&[0; 8]);
    b.extend_from_slice(&((pcap::MAX_PACKET as u32) - 1).to_le_bytes());
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(&[7; 10]);
    let (r, top) = peak(|| pcap::read(&b));
    assert!(r.unwrap().1.is_empty(), "a cut-off record is left out");
    assert!(top < 4096, "{top}");
    let (r, top) = peak(|| {
        let mut s = pcap::Stream::new();
        s.feed(&b)
    });
    assert!(r.unwrap().is_empty());
    assert!(top < 4096, "{top}");
    // A pcapng block of the most accepted, and of more.
    for len in [
        pcapng::MAX_BLOCK as u32,
        pcapng::MAX_BLOCK as u32 + 4,
        u32::MAX - 3,
    ] {
        let mut b = pcapng_bytes(&[Block::Section(false)]);
        b.extend_from_slice(&6u32.to_le_bytes());
        b.extend_from_slice(&len.to_le_bytes());
        b.extend_from_slice(&[0; 40]);
        let (_, top) = peak(|| pcapng::read(&b));
        assert!(top < 4096, "{len}: {top}");
    }
    // An Enhanced Packet Block whose captured length is far more than it holds.
    let mut blocks = vec![
        Block::Section(false),
        Block::Iface(249, 0, None, Vec::new()),
    ];
    blocks.push(Block::Packet(0, 0, 0, vec![1; 8], None));
    let mut b = pcapng_bytes(&blocks);
    let epb = b.len() - 40;
    b[epb + 20..epb + 24].copy_from_slice(&u32::MAX.to_le_bytes());
    let (r, top) = peak(|| pcapng::read(&b));
    assert!(r.is_err());
    assert!(top < 4096, "{top}");
}

/// Every link type there is, in 200 000 interfaces: read at once, and refused in a
/// few words. Each was looked up in the list of those seen (13 s for 100 000
/// interfaces, 29 s for this file), and the refusal named all 65 536.
#[test]
fn thousands_of_link_types_are_read_at_once() {
    let mut w = pcapng::Writer::new("", "", "");
    for i in 0..200_000u32 {
        // Not USB: 189, 220 and 249 are below 1000.
        w.interface((1000 + i % 64_536) as u16, 0, "", "");
    }
    let file = w.finish();
    let started = Instant::now();
    let e = import::events(&file).unwrap_err();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    assert!(e.len() <= 200, "{e}");
    assert!(e.contains("64531 more"), "{e}");
}

/// A file naming 20 000 devices, one transfer each: the survey lists the first
/// MAX_DEVICES, in memory that doesn't grow with the file. Each took a kilobyte or
/// so, from 43 bytes of file: 28 times its size, 3.6 GB for the largest file the
/// service takes.
#[test]
fn a_file_of_thousands_of_devices_lists_the_first_ones() {
    let mut f = pcap::write_header(usbpcap::LINKTYPE, 0);
    for i in 0..20_000u32 {
        let w = usbpcap::Write {
            irp_id: u64::from(i),
            status: 0,
            function: usbpcap::URB_BULK_OR_INTERRUPT_TRANSFER,
            completion: true,
            bus: 1 + (i / 100) as u16,
            device: 1 + (i % 100) as u16,
            endpoint: 0x81,
            transfer: usbpcap::TRANSFER_INTERRUPT,
            stage: None,
        };
        pcap::write_record(&mut f, i64::from(i), &usbpcap::write(&w, &[1, 2, 3, 4]));
    }
    let file = import::events(&f).unwrap();
    assert_eq!(file.events.len(), 20_000);
    let (found, top) = peak(|| import::survey(&file.events));
    assert_eq!(found.len(), import::MAX_DEVICES);
    assert!(found.iter().any(|d| d.key == "1:1"), "the first ones");
    assert!(top < 2 << 20, "{top}");
}

/// Timestamps as far apart as they go: a request stamped at the start of time (a
/// usbmon header read in the wrong byte order gives one) and its answer now. The
/// import measures from the first without overflowing (it panicked).
#[test]
fn timestamps_far_apart_are_imported() {
    let ask = Transfer {
        id: 9,
        completion: false,
        status: 0,
        bus: 1,
        device: 5,
        endpoint: 0x80,
        transfer: usbpcap::TRANSFER_CONTROL,
        stage: usbpcap::STAGE_SETUP,
        setup: [0x80, 0x06, 0, 1, 0, 0, 18, 0],
        data: Vec::new(),
    };
    let answer = Transfer {
        completion: true,
        data: usb::make_device_descriptor(0x0cf2, 0xa102, 0),
        ..ask.clone()
    };
    let mut first = ask.usbmon(true, false);
    first[16..24].copy_from_slice(&i64::MIN.to_le_bytes());
    let mut f = pcap::write_header(220, 0);
    pcap::write_record(&mut f, 0, &first);
    pcap::write_record(&mut f, 0, &answer.usbmon(true, false));
    let file = import::events(&f).unwrap();
    assert!(file.events[0].ts_us < -(1 << 62));
    let found = import::survey(&file.events);
    assert_eq!(found.len(), 1);
    let meta = Meta {
        id: "20261211-000000-0001".into(),
        source: "import".into(),
        tool: "Candela test".into(),
        note: String::new(),
        started_us: 0,
        align_clocks: false,
        limits: Limits::default(),
        keep_keyboard_answers: false,
    };
    let c = import::import(&file, &[found[0].key.clone()], meta, |_| {}).unwrap();
    assert_eq!(c.packets.len(), 1);
    assert_eq!((c.packets[0].t_us, c.duration_us), (i64::MAX, i64::MAX));
}
