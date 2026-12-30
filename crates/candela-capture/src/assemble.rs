//! Pairs each request with its completion into one transfer: OUT data travels with
//! the request, IN data with the completion, and a control transfer's setup packet
//! with its request. Only what is needed is kept: IN requests carry nothing, so
//! they aren't held (a HID driver keeps one pending at all times).

use crate::event::{Phase, Status, Transfer, UsbEvent};
use std::collections::{HashMap, VecDeque};

/// Most requests waiting for their completion; beyond, the oldest are forgotten.
pub const MAX_PENDING: usize = 8192;

/// A finished transfer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    /// OUT: when it was sent; IN: when the data arrived.
    pub ts_us: i64,
    pub bus: u16,
    pub address: u16,
    /// Endpoint address (bit 7: IN). For control transfers, the direction of the
    /// data stage.
    pub endpoint: u8,
    pub transfer: Transfer,
    pub setup: Option<[u8; 8]>,
    pub data: Vec<u8>,
    pub status: Status,
    /// False for requests whose completion never came (the capture stopped first).
    pub complete: bool,
}

impl Done {
    pub fn is_in(&self) -> bool {
        self.endpoint & 0x80 != 0
    }
}

#[derive(Debug)]
struct Pending {
    ts_us: i64,
    bus: u16,
    address: u16,
    endpoint: u8,
    transfer: Transfer,
    setup: Option<[u8; 8]>,
    data: Vec<u8>,
    /// Which hold this was: its entry in `order` carries the same number.
    seq: u64,
}

/// The pairing state of one capture.
#[derive(Debug, Default)]
pub struct Assembler {
    pending: HashMap<(u16, u64), Pending>,
    /// The requests in the order they were held, with their hold's number: an entry
    /// whose request completed, or was replaced by a later one with the same id, is
    /// stale and skipped.
    order: VecDeque<((u16, u64), u64)>,
    /// Holds so far.
    held: u64,
}

impl Assembler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes an event; returns the transfer it finishes, if any.
    pub fn push(&mut self, ev: UsbEvent) -> Option<Done> {
        let key = (ev.bus, ev.id);
        match (ev.transfer, ev.phase) {
            // Isochronous data is never paired: it is only counted and dropped.
            (Transfer::Isochronous, _) => {
                let carries = if ev.is_in() {
                    ev.phase == Phase::Complete
                } else {
                    ev.phase == Phase::Submit
                };
                carries.then_some(Done {
                    ts_us: ev.ts_us,
                    bus: ev.bus,
                    address: ev.address,
                    endpoint: ev.endpoint,
                    transfer: ev.transfer,
                    setup: None,
                    data: ev.data,
                    status: ev.status,
                    complete: true,
                })
            }
            (Transfer::Control, Phase::Submit) => {
                if ev.setup.is_some() {
                    self.hold(key, ev);
                } else if let Some(p) = self.pending.get_mut(&key) {
                    // USBPcap before 1.5: a separate DATA stage with the OUT data.
                    p.data.extend_from_slice(&ev.data);
                }
                None
            }
            (Transfer::Control, Phase::Complete) => {
                let p = self.pending.remove(&key)?;
                let setup = p.setup?;
                let is_in = setup[0] & 0x80 != 0;
                Some(Done {
                    ts_us: if is_in { ev.ts_us } else { p.ts_us },
                    bus: p.bus,
                    address: p.address,
                    endpoint: (p.endpoint & 0x0F) | if is_in { 0x80 } else { 0 },
                    transfer: Transfer::Control,
                    setup: Some(setup),
                    data: if is_in { ev.data } else { p.data },
                    status: ev.status,
                    complete: true,
                })
            }
            (_, Phase::Submit) if !ev.is_in() => {
                self.hold(key, ev);
                None
            }
            (_, Phase::Submit) => None,
            (_, Phase::Complete) if ev.is_in() => {
                // A cancelled read (a handle closed) carries nothing worth keeping.
                if ev.status == Status::Cancelled && ev.data.is_empty() {
                    return None;
                }
                Some(Done {
                    ts_us: ev.ts_us,
                    bus: ev.bus,
                    address: ev.address,
                    endpoint: ev.endpoint,
                    transfer: ev.transfer,
                    setup: None,
                    data: ev.data,
                    status: ev.status,
                    complete: true,
                })
            }
            (_, Phase::Complete) => {
                let p = self.pending.remove(&key)?;
                Some(Done {
                    ts_us: p.ts_us,
                    bus: p.bus,
                    address: p.address,
                    endpoint: p.endpoint,
                    transfer: p.transfer,
                    setup: None,
                    data: p.data,
                    status: ev.status,
                    complete: true,
                })
            }
        }
    }

    fn hold(&mut self, key: (u16, u64), ev: UsbEvent) {
        if self.pending.len() >= MAX_PENDING {
            while let Some((old, seq)) = self.order.pop_front() {
                if self.pending.get(&old).is_some_and(|p| p.seq == seq) {
                    self.pending.remove(&old);
                    break;
                }
            }
        }
        // Keep the order queue from growing without bound when ids repeat. Only the
        // latest hold of each pending request stays, so this runs at most once per
        // MAX_PENDING holds (keeping every entry of a pending id made it run at each
        // hold once one id had been reused 16384 times: a file that hung the import).
        if self.order.len() > MAX_PENDING * 2 {
            let pending = &self.pending;
            self.order
                .retain(|(k, seq)| pending.get(k).is_some_and(|p| p.seq == *seq));
        }
        self.held += 1;
        self.order.push_back((key, self.held));
        self.pending.insert(
            key,
            Pending {
                ts_us: ev.ts_us,
                bus: ev.bus,
                address: ev.address,
                endpoint: ev.endpoint,
                transfer: ev.transfer,
                setup: ev.setup,
                data: ev.data,
                seq: self.held,
            },
        );
    }

    /// The OUT requests still waiting when the capture stops: what was sent is
    /// known, how it ended isn't. In the order they were sent.
    pub fn flush(&mut self) -> Vec<Done> {
        let mut out: Vec<Done> = self
            .pending
            .drain()
            .filter_map(|(_, p)| {
                let is_in = match p.setup {
                    Some(s) => s[0] & 0x80 != 0,
                    None => p.endpoint & 0x80 != 0,
                };
                (!is_in).then_some(Done {
                    ts_us: p.ts_us,
                    bus: p.bus,
                    address: p.address,
                    endpoint: p.endpoint & 0x7F,
                    transfer: p.transfer,
                    setup: p.setup,
                    data: p.data,
                    status: Status::Ok,
                    complete: false,
                })
            })
            .collect();
        self.order.clear();
        out.sort_by_key(|d| d.ts_us);
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An event for tests.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ev(
        ts: i64,
        address: u16,
        endpoint: u8,
        transfer: Transfer,
        phase: Phase,
        id: u64,
        setup: Option<[u8; 8]>,
        data: &[u8],
    ) -> UsbEvent {
        UsbEvent {
            ts_us: ts,
            bus: 1,
            address,
            endpoint,
            transfer,
            phase,
            id,
            status: Status::Ok,
            setup,
            data: data.to_vec(),
        }
    }

    const SET_REPORT: [u8; 8] = [0x21, 0x09, 0xE0, 0x03, 0x01, 0x00, 0x04, 0x00];
    const GET_DEVICE: [u8; 8] = [0x80, 0x06, 0x00, 0x01, 0x00, 0x00, 0x12, 0x00];

    #[test]
    fn control_transfers_pair_by_id() {
        let mut a = Assembler::new();
        assert!(
            a.push(ev(
                10,
                5,
                0x00,
                Transfer::Control,
                Phase::Submit,
                1,
                Some(SET_REPORT),
                &[0xE0, 0x20, 0, 0x32]
            ))
            .is_none()
        );
        assert!(
            a.push(ev(
                11,
                5,
                0x80,
                Transfer::Control,
                Phase::Submit,
                2,
                Some(GET_DEVICE),
                &[]
            ))
            .is_none()
        );
        let get = a
            .push(ev(
                15,
                5,
                0x80,
                Transfer::Control,
                Phase::Complete,
                2,
                None,
                &[18, 1, 0, 2],
            ))
            .unwrap();
        assert_eq!(
            (get.ts_us, get.endpoint, get.data.as_slice()),
            (15, 0x80, &[18u8, 1, 0, 2][..])
        );
        let set = a
            .push(ev(
                20,
                5,
                0x00,
                Transfer::Control,
                Phase::Complete,
                1,
                None,
                &[],
            ))
            .unwrap();
        assert_eq!(
            (set.ts_us, set.endpoint, set.data.as_slice()),
            (10, 0x00, &[0xE0u8, 0x20, 0, 0x32][..])
        );
        assert_eq!(set.setup, Some(SET_REPORT));
        // A completion without its request is dropped.
        assert!(
            a.push(ev(
                30,
                5,
                0x80,
                Transfer::Control,
                Phase::Complete,
                99,
                None,
                &[1]
            ))
            .is_none()
        );
    }

    #[test]
    fn old_usbpcap_data_stages_join_their_setup() {
        let mut a = Assembler::new();
        let mut set = SET_REPORT;
        set[6] = 2;
        a.push(ev(
            1,
            5,
            0,
            Transfer::Control,
            Phase::Submit,
            7,
            Some(set),
            &[],
        ));
        a.push(ev(
            2,
            5,
            0,
            Transfer::Control,
            Phase::Submit,
            7,
            None,
            &[0xAB, 0xCD],
        ));
        let done = a
            .push(ev(
                3,
                5,
                0,
                Transfer::Control,
                Phase::Complete,
                7,
                None,
                &[],
            ))
            .unwrap();
        assert_eq!(done.data, [0xAB, 0xCD]);
    }

    #[test]
    fn interrupt_and_bulk_transfers() {
        let mut a = Assembler::new();
        // OUT: data with the request, finished by the completion.
        assert!(
            a.push(ev(
                10,
                5,
                0x02,
                Transfer::Interrupt,
                Phase::Submit,
                1,
                None,
                &[1, 2]
            ))
            .is_none()
        );
        let out = a
            .push(ev(
                12,
                5,
                0x02,
                Transfer::Interrupt,
                Phase::Complete,
                1,
                None,
                &[],
            ))
            .unwrap();
        assert_eq!(
            (out.ts_us, out.data.as_slice(), out.complete),
            (10, &[1u8, 2][..], true)
        );
        // IN: the request isn't held; the completion carries the data.
        assert!(
            a.push(ev(13, 5, 0x81, Transfer::Bulk, Phase::Submit, 2, None, &[]))
                .is_none()
        );
        assert!(a.pending.is_empty());
        let inp = a
            .push(ev(
                14,
                5,
                0x81,
                Transfer::Bulk,
                Phase::Complete,
                2,
                None,
                &[9],
            ))
            .unwrap();
        assert_eq!((inp.ts_us, inp.data.as_slice()), (14, &[9u8][..]));
        // A cancelled empty read is nothing.
        let mut cancelled = ev(
            15,
            5,
            0x81,
            Transfer::Interrupt,
            Phase::Complete,
            3,
            None,
            &[],
        );
        cancelled.status = Status::Cancelled;
        assert!(a.push(cancelled).is_none());
        // Isochronous data passes through unpaired (to be dropped by the filter).
        assert!(
            a.push(ev(
                16,
                5,
                0x83,
                Transfer::Isochronous,
                Phase::Complete,
                4,
                None,
                &[1]
            ))
            .is_some()
        );
    }

    #[test]
    fn unfinished_writes_are_flushed_in_order() {
        let mut a = Assembler::new();
        a.push(ev(
            20,
            5,
            0x02,
            Transfer::Interrupt,
            Phase::Submit,
            2,
            None,
            &[2],
        ));
        a.push(ev(
            10,
            5,
            0x01,
            Transfer::Bulk,
            Phase::Submit,
            1,
            None,
            &[1],
        ));
        a.push(ev(
            30,
            5,
            0x80,
            Transfer::Control,
            Phase::Submit,
            3,
            Some(GET_DEVICE),
            &[],
        ));
        let left = a.flush();
        assert_eq!(left.iter().map(|d| d.data[0]).collect::<Vec<_>>(), [1, 2]);
        assert!(left.iter().all(|d| !d.complete));
        assert!(a.flush().is_empty());
    }

    #[test]
    fn pending_requests_are_bounded() {
        let mut a = Assembler::new();
        for id in 0..(MAX_PENDING as u64 + 100) {
            a.push(ev(
                id as i64,
                5,
                0x01,
                Transfer::Bulk,
                Phase::Submit,
                id,
                None,
                &[0],
            ));
        }
        assert_eq!(a.pending.len(), MAX_PENDING);
        assert!(!a.pending.contains_key(&(1, 0)), "the oldest went first");
        assert!(a.order.len() <= MAX_PENDING * 2 + 1);
    }

    /// A file that reuses one id for every request: the order queue stays short, so
    /// each request costs the same (it grew by one entry each, all of them kept and
    /// walked at every request: 20 000 requests took 11 s, 40 000 minutes).
    #[test]
    fn a_reused_id_keeps_the_order_queue_short() {
        let send = |id: u64| ev(0, 5, 0x01, Transfer::Bulk, Phase::Submit, id, None, &[1]);
        let done = |id: u64| ev(0, 5, 0x01, Transfer::Bulk, Phase::Complete, id, None, &[]);
        let mut a = Assembler::new();
        for _ in 0..MAX_PENDING * 5 {
            a.push(send(7));
            assert!(a.order.len() <= MAX_PENDING * 2 + 1);
        }
        assert_eq!(a.pending.len(), 1);
        // Requests completed and sent again with the same id, others in between.
        for i in 0..MAX_PENDING as u64 * 5 {
            a.push(send(7));
            a.push(send(100 + i % 3));
            a.push(done(7));
            assert!(a.order.len() <= MAX_PENDING * 2 + 1);
        }
        // The oldest still goes first, a reused id counting from its latest request:
        // the last of these evicts id 2.
        let mut a = Assembler::new();
        a.push(send(1));
        a.push(send(2));
        a.push(ev(0, 5, 0x01, Transfer::Bulk, Phase::Submit, 1, None, &[3]));
        for id in 10..(MAX_PENDING as u64 + 9) {
            a.push(send(id));
        }
        assert_eq!(a.pending.len(), MAX_PENDING);
        assert!(!a.pending.contains_key(&(1, 2)), "the oldest went first");
        assert_eq!(a.pending[&(1, 1)].data, [3]);
    }
}
