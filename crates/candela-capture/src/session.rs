//! A capture being made: USB events in, the capture document out.
//!
//! Each event is paired into a transfer ([`Assembler`]); descriptors that cross the
//! bus are learned (a selected device that is unplugged and plugged back in gets a
//! new address, and is found again by its device descriptor); transfers of devices
//! that weren't selected are dropped and counted; the rest go through the privacy
//! filter ([`crate::privacy`]) into packets. Steps are labelled by the user while it
//! runs; each packet lands in the step whose time span holds it.

use crate::assemble::{Assembler, Done};
use crate::event::{Transfer, UsbEvent};
use crate::format::{self, Capture, CaptureDevice, Dir, Dropped, Kind, Packet, Report, Step};
use crate::privacy::{self, Reason, Verdict};
use crate::{hid, time, usb};
use std::collections::{HashMap, HashSet};

/// How big a capture may grow. Beyond, transfers are only counted
/// (`dropped.over_limit`) and the capture says it is full.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_packets: usize,
    /// Payload bytes over all packets (the file holds them as hex, twice as many).
    pub max_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_packets: 250_000,
            max_bytes: 32 << 20,
        }
    }
}

/// What a capture is, before it has packets.
#[derive(Clone, Debug)]
pub struct Meta {
    pub id: String,
    /// See [`format::source`].
    pub source: String,
    /// `"Candela 0.1.16"`.
    pub tool: String,
    pub note: String,
    pub started_us: i64,
    /// Line up a bus whose clock is more than 2 s off this computer's (a source
    /// stamping local time instead of UTC) with this computer's, from its first
    /// event. For live captures, whose steps are stamped with this clock.
    pub align_clocks: bool,
    pub limits: Limits,
    /// Keep what keyboards send on their maker's channel as it came; without it
    /// only its length is kept ([`crate::privacy`]).
    pub keep_keyboard_answers: bool,
}

/// A selected device and where it sits.
#[derive(Clone, Debug)]
pub struct Target {
    pub device: CaptureDevice,
    pub bus: u16,
    pub address: u16,
}

/// A device on a captured bus that wasn't selected: its traffic is dropped, and a
/// selected device with the same ids can't be told apart from it when it
/// reconnects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bystander {
    pub bus: u16,
    pub address: u16,
    pub vid: u16,
    pub pid: u16,
}

/// What sits at one address of one bus.
#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    ids: Option<(u16, u16)>,
    /// The selected device it is (index into `devices`).
    target: Option<usize>,
}

/// The live view of a running capture.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Live {
    pub id: String,
    pub elapsed_us: i64,
    pub packets: usize,
    pub bytes: usize,
    pub dropped: Dropped,
    /// Packets in the current step.
    pub step_packets: usize,
    pub steps: usize,
    /// The current step's label, if a step is open.
    pub step: Option<String>,
    /// The size limit was reached: the capture should be stopped.
    pub full: bool,
}

/// A capture in the making.
#[derive(Debug)]
pub struct Session {
    meta: Meta,
    devices: Vec<CaptureDevice>,
    steps: Vec<Step>,
    /// Whether the last step is still open (its `end_us` not yet known).
    step_open: bool,
    packets: Vec<Packet>,
    bytes: usize,
    dropped: Dropped,
    asm: Assembler,
    slots: HashMap<(u16, u16), Slot>,
    /// Ids of the devices that weren't selected.
    bystander_ids: HashSet<(u16, u16)>,
    clocks: HashMap<u16, i64>,
    notes: Vec<String>,
    full: bool,
}

impl Session {
    pub fn new(meta: Meta, targets: Vec<Target>, bystanders: &[Bystander]) -> Self {
        let mut slots = HashMap::new();
        let mut devices = Vec::new();
        for b in bystanders {
            slots.insert(
                (b.bus, b.address),
                Slot {
                    ids: Some((b.vid, b.pid)),
                    target: None,
                },
            );
        }
        for (i, t) in targets.into_iter().enumerate() {
            let mut d = t.device;
            d.bus = t.bus;
            d.address = t.address;
            d.private_input = privacy::private_device(&d.interfaces).unwrap_or(false);
            slots.insert(
                (t.bus, t.address),
                Slot {
                    ids: Some((d.vid, d.pid)),
                    target: Some(i),
                },
            );
            devices.push(d);
        }
        let bystander_ids = bystanders.iter().map(|b| (b.vid, b.pid)).collect();
        Self {
            meta,
            devices,
            steps: Vec::new(),
            step_open: false,
            packets: Vec::new(),
            bytes: 0,
            dropped: Dropped::default(),
            asm: Assembler::new(),
            slots,
            bystander_ids,
            clocks: HashMap::new(),
            notes: Vec::new(),
            full: false,
        }
    }

    pub fn id(&self) -> &str {
        &self.meta.id
    }

    pub fn devices(&self) -> &[CaptureDevice] {
        &self.devices
    }

    /// Takes events in the order a source delivered them.
    pub fn push(&mut self, events: impl IntoIterator<Item = UsbEvent>) {
        for mut ev in events {
            if self.meta.align_clocks {
                let offset = *self.clocks.entry(ev.bus).or_insert_with(|| {
                    let d = time::now_us() - ev.ts_us;
                    if d.abs() > 2_000_000 { d } else { 0 }
                });
                ev.ts_us += offset;
            }
            if let Some(done) = self.asm.push(ev) {
                self.take(done);
            }
        }
    }

    /// Counts transfers of other devices that a source dropped before they
    /// became events.
    pub fn count_others(&mut self, n: u64) {
        self.dropped.other_devices += n;
    }

    fn take(&mut self, done: Done) {
        self.learn(&done);
        let target = self
            .slots
            .get(&(done.bus, done.address))
            .and_then(|s| s.target);
        let Some(i) = target else {
            self.dropped.other_devices += 1;
            return;
        };
        match privacy::check(&self.devices[i], &done) {
            Verdict::Drop(Reason::Input) => self.dropped.input_reports += 1,
            Verdict::Drop(Reason::UnknownInput) => self.dropped.unknown_input += 1,
            Verdict::Drop(Reason::Media) => self.dropped.media += 1,
            Verdict::Keep => {
                let limits = self.meta.limits;
                if self.packets.len() >= limits.max_packets
                    || self.bytes + done.data.len() > limits.max_bytes
                {
                    self.dropped.over_limit += 1;
                    self.full = true;
                    return;
                }
                // The serial number and input read over control: kept without
                // their bytes.
                let mut done = done;
                if let Some(why) = privacy::blank(&self.devices[i], &done, self.meta.keep_keyboard_answers) {
                    privacy::blank_data(why, &mut done.data);
                    match why {
                        privacy::Blank::Input | privacy::Blank::KeyboardAnswer => self.dropped.input_reports += 1,
                        privacy::Blank::UnknownInput => self.dropped.unknown_input += 1,
                        privacy::Blank::Serial => {}
                    }
                }
                self.bytes += done.data.len();
                let p = self.packet(i, done);
                self.packets.push(p);
            }
        }
    }

    fn packet(&self, i: usize, done: Done) -> Packet {
        let dev = &self.devices[i];
        let kind = match done.transfer {
            Transfer::Control => Kind::Control,
            Transfer::Interrupt => Kind::Interrupt,
            Transfer::Bulk => Kind::Bulk,
            Transfer::Isochronous => Kind::Isochronous,
        };
        let dir = if done.is_in() { Dir::In } else { Dir::Out };
        let (report, report_id) = report_of(dev, &done);
        Packet {
            // Saturating: an imported file's clock may jump anywhere (a usbmon header
            // read in the wrong byte order starts at i64::MIN).
            t_us: done.ts_us.saturating_sub(self.meta.started_us).max(0),
            dev: i as u16,
            kind,
            ep: Some(done.endpoint & 0x0F),
            dir,
            setup: done.setup,
            report,
            report_id,
            status: if done.complete {
                done.status.text()
            } else {
                Some("incomplete".into())
            },
            data: done.data,
            step: None,
            dry: false,
        }
    }

    /// Learns from descriptors crossing the bus: who sits at an address, its
    /// interfaces and endpoints, its HID collections.
    fn learn(&mut self, done: &Done) {
        let Some(setup) = done.setup.map(|s| usb::Setup::parse(&s)) else {
            return;
        };
        let Some((kind, _)) = setup.get_descriptor() else {
            return;
        };
        if !done.status.is_ok() || done.address == 0 {
            return;
        }
        let key = (done.bus, done.address);
        match kind {
            usb::DT_DEVICE => {
                if let Some(d) = usb::device_descriptor(&done.data) {
                    self.identify(key, d.vid, d.pid, &done.data[..18]);
                }
            }
            usb::DT_CONFIGURATION
                if usb::config_total_length(&done.data).is_some_and(|n| done.data.len() >= n) =>
            {
                if let Some(i) = self.slots.get(&key).and_then(|s| s.target) {
                    set_configuration(&mut self.devices[i], &done.data);
                }
            }
            usb::DT_HID_REPORT if setup.recipient() == 1 => {
                if let Some(i) = self.slots.get(&key).and_then(|s| s.target) {
                    set_report_descriptor(&mut self.devices[i], setup.index as u8, &done.data);
                }
            }
            _ => {}
        }
    }

    fn identify(&mut self, key: (u16, u16), vid: u16, pid: u16, raw: &[u8]) {
        let slot = self.slots.get(&key).copied().unwrap_or_default();
        if slot.ids == Some((vid, pid)) {
            if let Some(i) = slot.target
                && self.devices[i].descriptors.device.is_none()
            {
                self.devices[i].descriptors.device = Some(raw.to_vec());
            }
            return;
        }
        // Someone else at this address now (an address is reused after an unplug),
        // or a device seen for the first time.
        let same: Vec<usize> = (0..self.devices.len())
            .filter(|&i| (self.devices[i].vid, self.devices[i].pid) == (vid, pid))
            .collect();
        let target = match same.as_slice() {
            [i] if !self.bystander_ids.contains(&(vid, pid)) => Some(*i),
            _ => None,
        };
        self.slots.insert(
            key,
            Slot {
                ids: Some((vid, pid)),
                target,
            },
        );
        if let Some(i) = target {
            let d = &mut self.devices[i];
            d.bus = key.0;
            d.address = key.1;
            d.descriptors.device = Some(raw.to_vec());
            let note = format!(
                "{} re-connected (now address {}) and is captured again",
                name_of(d),
                key.1
            );
            self.note(note);
        } else if let Some(&i) = same.first() {
            let note = format!(
                "a device like {} connected and wasn't captured: more than one of them is connected, so Candela can't tell which it is (start the capture again to pick it)",
                name_of(&self.devices[i])
            );
            self.note(note);
        }
    }

    fn note(&mut self, note: String) {
        if !self.notes.contains(&note) && self.notes.len() < 50 {
            self.notes.push(note);
        }
    }

    /// Starts a step (ending the open one) at `now_us`.
    pub fn step(&mut self, label: &str, now_us: i64) -> Result<usize, String> {
        let label = format::clip(label, format::MAX_LABEL);
        if label.is_empty() {
            return Err("a step needs a label".into());
        }
        if self.steps.len() >= format::MAX_STEPS {
            return Err(format!(
                "a capture holds at most {} steps",
                format::MAX_STEPS
            ));
        }
        let at = (now_us - self.meta.started_us).max(0);
        self.end_step(now_us);
        // A step can't start before the previous one ended.
        let start = self.steps.last().map_or(at, |s| at.max(s.end_us));
        self.steps.push(Step {
            label,
            start_us: start,
            end_us: i64::MAX,
        });
        self.step_open = true;
        Ok(self.steps.len() - 1)
    }

    /// Ends the open step, if any, at `now_us` (what arrived in that microsecond
    /// still belongs to it: a step spans `start_us <= t < end_us`).
    pub fn end_step(&mut self, now_us: i64) {
        if self.step_open
            && let Some(s) = self.steps.last_mut()
        {
            s.end_us = (now_us - self.meta.started_us).max(s.start_us) + 1;
            self.step_open = false;
        }
    }

    pub fn is_full(&self) -> bool {
        self.full
    }

    /// How the capture is going.
    pub fn live(&self, now_us: i64) -> Live {
        let open = self.steps.last().filter(|_| self.step_open);
        let step_packets = open.map_or(0, |s| {
            self.packets
                .iter()
                .rev()
                .take_while(|p| p.t_us >= s.start_us)
                .count()
        });
        Live {
            id: self.meta.id.clone(),
            elapsed_us: (now_us - self.meta.started_us).max(0),
            packets: self.packets.len(),
            bytes: self.bytes,
            dropped: self.dropped,
            step_packets,
            steps: self.steps.len(),
            step: open.map(|s| s.label.clone()),
            full: self.full,
        }
    }

    /// Ends the capture at `now_us`: requests still waiting are kept as incomplete,
    /// the open step ends, packets are put in time order and into their steps.
    pub fn finish(mut self, now_us: i64) -> Capture {
        for done in self.asm.flush() {
            self.take(done);
        }
        self.end_step(now_us);
        self.packets.sort_by_key(|p| p.t_us);
        assign_steps(&mut self.packets, &self.steps);
        let mut c = Capture::new(self.meta.id, self.meta.started_us, &self.meta.source);
        c.tool = self.meta.tool;
        c.note = format::clip(&self.meta.note, format::MAX_NOTE);
        c.duration_us = now_us.saturating_sub(self.meta.started_us).max(0);
        c.devices = self.devices;
        c.steps = self.steps;
        c.packets = self.packets;
        c.dropped = self.dropped;
        c.notes = self.notes;
        if self.full {
            c.notes.push(format!(
                "the capture reached its size limit ({} packets or {} MB); later transfers were only counted",
                self.meta.limits.max_packets,
                self.meta.limits.max_bytes >> 20
            ));
        }
        c
    }
}

fn name_of(d: &CaptureDevice) -> String {
    if d.name.is_empty() {
        format!("{:04x}:{:04x}", d.vid, d.pid)
    } else {
        d.name.clone()
    }
}

/// Puts each packet into the step whose span holds it (steps don't overlap and are
/// in order).
pub fn assign_steps(packets: &mut [Packet], steps: &[Step]) {
    for p in packets {
        let after = steps.partition_point(|s| s.start_us <= p.t_us);
        p.step = after
            .checked_sub(1)
            .filter(|&i| p.t_us < steps[i].end_us)
            .map(|i| i as u32);
    }
}

/// What a transfer is in HID terms: a report and its id, when that can be told.
fn report_of(dev: &CaptureDevice, done: &Done) -> (Option<Report>, Option<u8>) {
    if let Some(s) = done.setup {
        let s = usb::Setup::parse(&s);
        return match s.hid_report() {
            Some((1, id)) => (Some(Report::Input), Some(id)),
            Some((2, id)) => (Some(Report::Output), Some(id)),
            Some((3, id)) => (Some(Report::Feature), Some(id)),
            _ => (None, None),
        };
    }
    let Some(iface) = usb::interface_of(&dev.interfaces, done.endpoint) else {
        return (None, None);
    };
    if iface.class != usb::CLASS_HID || done.transfer != Transfer::Interrupt {
        return (None, None);
    }
    let kind = if done.is_in() {
        Report::Input
    } else {
        Report::Output
    };
    let id = match iface.report_ids {
        Some(true) => done.data.first().copied(),
        Some(false) => Some(0),
        None => None,
    };
    (Some(kind), id)
}

/// Takes a device's configuration descriptor: its interfaces and endpoints, keeping
/// the HID collections already known.
pub fn set_configuration(d: &mut CaptureDevice, raw: &[u8]) {
    let Some((_, mut ifaces)) = usb::configuration(raw) else {
        return;
    };
    for i in &mut ifaces {
        if let Some(old) = d.interfaces.iter().find(|o| o.number == i.number) {
            i.collections = old.collections.clone();
            i.report_ids = old.report_ids;
        }
    }
    d.interfaces = ifaces;
    d.descriptors.configuration = Some(raw.to_vec());
    d.private_input = privacy::private_device(&d.interfaces).unwrap_or(false);
}

/// Takes a HID report descriptor of interface `number`.
pub fn set_report_descriptor(d: &mut CaptureDevice, number: u8, raw: &[u8]) {
    let info = hid::parse(raw);
    match d.interfaces.iter_mut().find(|i| i.number == number) {
        Some(i) => {
            i.collections = info.collections;
            i.report_ids = Some(info.numbered);
        }
        None => d.interfaces.push(format::Interface {
            number,
            class: usb::CLASS_HID,
            collections: info.collections,
            report_ids: Some(info.numbered),
            ..Default::default()
        }),
    }
    d.descriptors.reports.insert(number, raw.to_vec());
    d.private_input = privacy::private_device(&d.interfaces).unwrap_or(false);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::assemble::tests::ev;
    use crate::event::Phase;
    use crate::hid::samples;

    pub(crate) const T0: i64 = 1_796_916_612_000_000;

    pub(crate) fn meta() -> Meta {
        Meta {
            id: "20261210-153012-0001".into(),
            source: format::source::USBPCAP.into(),
            tool: "Candela test".into(),
            note: String::new(),
            started_us: T0,
            align_clocks: false,
            limits: Limits::default(),
            keep_keyboard_answers: false,
        }
    }

    /// The UNI HUB SL-INF as a target: vendor HID, fan speed as feature report E0.
    pub(crate) fn hub_target() -> Target {
        let cfg =
            usb::make_configuration(&[(3, 0, 0, &[0x81, 0x01], samples::VENDOR.len() as u16)]);
        let mut device = CaptureDevice {
            vid: 0x0cf2,
            pid: 0xa102,
            name: "UNI HUB SL-INF".into(),
            ..Default::default()
        };
        set_configuration(&mut device, &cfg);
        set_report_descriptor(&mut device, 0, samples::VENDOR);
        Target {
            device,
            bus: 1,
            address: 5,
        }
    }

    pub(crate) fn set_report(ts: i64, id: u64, address: u16, data: &[u8]) -> [UsbEvent; 2] {
        let len = (data.len() as u16).to_le_bytes();
        let setup = [0x21, 0x09, data[0], 0x03, 0x00, 0x00, len[0], len[1]];
        [
            ev(
                ts,
                address,
                0x00,
                Transfer::Control,
                Phase::Submit,
                id,
                Some(setup),
                data,
            ),
            ev(
                ts + 50,
                address,
                0x00,
                Transfer::Control,
                Phase::Complete,
                id,
                None,
                &[],
            ),
        ]
    }

    fn keyboard_events(ts: i64, id: u64) -> [UsbEvent; 1] {
        [ev(
            ts,
            3,
            0x81,
            Transfer::Interrupt,
            Phase::Complete,
            id,
            None,
            &[0, 0, 0x04, 0, 0, 0, 0, 0],
        )]
    }

    #[test]
    fn selected_devices_are_captured_and_others_counted() {
        let keyboard = Bystander {
            bus: 1,
            address: 3,
            vid: 0x046d,
            pid: 0xc31c,
        };
        let mut s = Session::new(meta(), vec![hub_target()], &[keyboard]);
        s.push(set_report(T0 + 1_000, 1, 5, &[0xE0, 0x20, 0x00, 0x1E]));
        s.push(keyboard_events(T0 + 1_500, 2));
        s.push([ev(
            T0 + 2_000,
            5,
            0x81,
            Transfer::Interrupt,
            Phase::Complete,
            3,
            None,
            &[1, 2, 3],
        )]);
        // An unknown address on the bus: not selected either.
        s.push([ev(
            T0 + 2_100,
            9,
            0x81,
            Transfer::Interrupt,
            Phase::Complete,
            4,
            None,
            &[1],
        )]);
        let live = s.live(T0 + 3_000);
        assert_eq!((live.packets, live.dropped.other_devices), (2, 2));
        let c = s.finish(T0 + 10_000);
        assert_eq!(c.packets.len(), 2);
        let p = &c.packets[0];
        assert_eq!(
            (p.t_us, p.kind, p.dir, p.report, p.report_id),
            (
                1_000,
                Kind::Control,
                Dir::Out,
                Some(Report::Feature),
                Some(0xE0)
            )
        );
        assert_eq!(p.data, [0xE0, 0x20, 0x00, 0x1E]);
        let r = &c.packets[1];
        assert_eq!(
            (r.kind, r.dir, r.report, r.report_id, r.ep),
            (
                Kind::Interrupt,
                Dir::In,
                Some(Report::Input),
                Some(0),
                Some(1)
            )
        );
        assert_eq!(c.duration_us, 10_000);
        assert!(!c.devices[0].private_input);
        // Nothing of the keyboard's is in the document.
        let text = c.to_json();
        assert!(
            !text.contains("0000040000000000"),
            "keystrokes never written"
        );
    }

    /// A control read: the request, then its reply.
    fn control_in(ts: i64, id: u64, address: u16, setup: [u8; 8], reply: &[u8]) -> [UsbEvent; 2] {
        [
            ev(ts, address, 0x80, Transfer::Control, Phase::Submit, id, Some(setup), &[]),
            ev(ts + 50, address, 0x80, Transfer::Control, Phase::Complete, id, None, reply),
        ]
    }

    #[test]
    fn the_serial_number_is_never_written() {
        let mut s = Session::new(meta(), vec![hub_target()], &[]);
        // The device descriptor crosses the bus: string 3 is the serial number.
        let mut device = usb::make_device_descriptor(0x0cf2, 0xa102, 0);
        device[16] = 3;
        s.push(control_in(T0 + 1_000, 1, 5, [0x80, 6, 0, 1, 0, 0, 18, 0], &device));
        // "S9" as the serial number, "HB" as the product name.
        let string = |index: u8| [0x80, 6, index, 3, 9, 4, 255, 0];
        s.push(control_in(T0 + 2_000, 2, 5, string(3), &[6, 3, b'S', 0, b'9', 0]));
        s.push(control_in(T0 + 3_000, 3, 5, string(2), &[6, 3, b'H', 0, b'B', 0]));
        let c = s.finish(T0 + 10_000);
        assert_eq!(c.packets.len(), 3);
        assert_eq!(c.packets[1].data, [6, 3, 0, 0, 0, 0], "its length stays, its characters don't");
        assert_eq!(c.packets[2].data, [6, 3, b'H', 0, b'B', 0], "other strings stay");
        assert!(!c.to_json().contains("060353003900"));
    }

    #[test]
    fn steps_split_the_packets() {
        let mut s = Session::new(meta(), vec![hub_target()], &[]);
        s.push(set_report(T0 + 1_000, 1, 5, &[0xE0, 0x20, 0x00, 0x1E]));
        s.step("fan 1 → 50 %", T0 + 2_000).unwrap();
        s.push(set_report(T0 + 2_500, 2, 5, &[0xE0, 0x20, 0x00, 0x32]));
        assert_eq!(s.live(T0 + 2_600).step.as_deref(), Some("fan 1 → 50 %"));
        assert_eq!(s.live(T0 + 2_600).step_packets, 1);
        s.step("fan 1 → 100 %", T0 + 3_000).unwrap();
        s.push(set_report(T0 + 3_500, 3, 5, &[0xE0, 0x20, 0x00, 0x64]));
        s.end_step(T0 + 4_000);
        s.push(set_report(T0 + 4_500, 4, 5, &[0xE0, 0x10, 0x62]));
        assert!(s.step("", T0 + 5_000).is_err());
        let c = s.finish(T0 + 6_000);
        let steps: Vec<Option<u32>> = c.packets.iter().map(|p| p.step).collect();
        assert_eq!(steps, [None, Some(0), Some(1), None]);
        assert_eq!(
            c.steps[0],
            Step {
                label: "fan 1 → 50 %".into(),
                start_us: 2_000,
                end_us: 3_001
            }
        );
        assert_eq!((c.steps[1].start_us, c.steps[1].end_us), (3_001, 4_001));
    }

    #[test]
    fn a_reconnected_device_is_found_by_its_descriptor() {
        let mut s = Session::new(meta(), vec![hub_target()], &[]);
        // Unplugged and back at address 12: the system reads its device descriptor.
        let get = [0x80, 0x06, 0x00, 0x01, 0x00, 0x00, 0x12, 0x00];
        let dd = usb::make_device_descriptor(0x0cf2, 0xa102, 0);
        s.push([
            ev(
                T0 + 10,
                12,
                0x80,
                Transfer::Control,
                Phase::Submit,
                1,
                Some(get),
                &[],
            ),
            ev(
                T0 + 20,
                12,
                0x80,
                Transfer::Control,
                Phase::Complete,
                1,
                None,
                &dd,
            ),
        ]);
        s.push(set_report(T0 + 30, 2, 12, &[0xE0, 0x20, 0x00, 0x32]));
        let c = s.finish(T0 + 100);
        assert_eq!(c.packets.len(), 2, "the descriptor read and the report");
        assert_eq!(c.devices[0].address, 12);
        assert!(c.notes[0].contains("re-connected"), "{:?}", c.notes);
    }

    #[test]
    fn a_twin_that_reconnects_is_not_taken() {
        let twin = Bystander {
            bus: 1,
            address: 6,
            vid: 0x0cf2,
            pid: 0xa102,
        };
        let mut s = Session::new(meta(), vec![hub_target()], &[twin]);
        let get = [0x80, 0x06, 0x00, 0x01, 0x00, 0x00, 0x12, 0x00];
        let dd = usb::make_device_descriptor(0x0cf2, 0xa102, 0);
        s.push([
            ev(
                T0 + 10,
                13,
                0x80,
                Transfer::Control,
                Phase::Submit,
                1,
                Some(get),
                &[],
            ),
            ev(
                T0 + 20,
                13,
                0x80,
                Transfer::Control,
                Phase::Complete,
                1,
                None,
                &dd,
            ),
        ]);
        s.push(set_report(T0 + 30, 2, 13, &[0xE0, 0x20, 0x00, 0x32]));
        let c = s.finish(T0 + 100);
        assert!(c.packets.is_empty());
        assert_eq!(c.dropped.other_devices, 2);
        assert!(c.notes[0].contains("more than one"), "{:?}", c.notes);
    }

    #[test]
    fn descriptors_on_the_bus_teach_the_filter() {
        // A device selected with nothing known about it: its input is dropped...
        let unknown = Target {
            device: CaptureDevice {
                vid: 0x1234,
                pid: 0x5678,
                ..Default::default()
            },
            bus: 1,
            address: 7,
        };
        let mut s = Session::new(meta(), vec![unknown], &[]);
        s.push([ev(
            T0 + 10,
            7,
            0x81,
            Transfer::Interrupt,
            Phase::Complete,
            1,
            None,
            &[1],
        )]);
        assert_eq!(s.live(T0).dropped.unknown_input, 1);
        // ...until its configuration and report descriptors cross the bus.
        let cfg =
            usb::make_configuration(&[(3, 0, 0, &[0x81, 0x01], samples::VENDOR.len() as u16)]);
        let get_cfg = [0x80, 0x06, 0x00, 0x02, 0x00, 0x00, cfg.len() as u8, 0x00];
        let get_report = [
            0x81,
            0x06,
            0x00,
            0x22,
            0x00,
            0x00,
            samples::VENDOR.len() as u8,
            0x00,
        ];
        s.push([
            ev(
                T0 + 20,
                7,
                0x80,
                Transfer::Control,
                Phase::Submit,
                2,
                Some(get_cfg),
                &[],
            ),
            ev(
                T0 + 21,
                7,
                0x80,
                Transfer::Control,
                Phase::Complete,
                2,
                None,
                &cfg,
            ),
            ev(
                T0 + 22,
                7,
                0x80,
                Transfer::Control,
                Phase::Submit,
                3,
                Some(get_report),
                &[],
            ),
            ev(
                T0 + 23,
                7,
                0x80,
                Transfer::Control,
                Phase::Complete,
                3,
                None,
                samples::VENDOR,
            ),
            ev(
                T0 + 30,
                7,
                0x81,
                Transfer::Interrupt,
                Phase::Complete,
                4,
                None,
                &[2],
            ),
        ]);
        let c = s.finish(T0 + 100);
        assert_eq!(
            c.packets.len(),
            3,
            "two descriptor reads and the input report"
        );
        assert_eq!(c.packets[2].data, [2]);
        assert_eq!(c.devices[0].interfaces[0].collections[0].page, 0xFF00);
        assert!(c.devices[0].descriptors.reports.contains_key(&0));
    }

    #[test]
    fn the_size_limit_counts_the_rest() {
        let mut m = meta();
        m.limits = Limits {
            max_packets: 2,
            max_bytes: 1 << 20,
        };
        let mut s = Session::new(m, vec![hub_target()], &[]);
        for i in 0..5 {
            s.push(set_report(
                T0 + i * 100,
                i as u64,
                5,
                &[0xE0, 0x20, 0x00, i as u8],
            ));
        }
        assert!(s.is_full() && s.live(T0).full);
        let c = s.finish(T0 + 1_000);
        assert_eq!((c.packets.len(), c.dropped.over_limit), (2, 3));
        assert!(c.notes.iter().any(|n| n.contains("size limit")));
    }

    #[test]
    fn unfinished_writes_are_kept_as_incomplete() {
        let mut s = Session::new(meta(), vec![hub_target()], &[]);
        s.push([ev(
            T0 + 10,
            5,
            0x01,
            Transfer::Interrupt,
            Phase::Submit,
            1,
            None,
            &[0, 1, 2],
        )]);
        let c = s.finish(T0 + 100);
        assert_eq!(c.packets[0].status.as_deref(), Some("incomplete"));
        assert_eq!(
            (c.packets[0].report, c.packets[0].report_id),
            (Some(Report::Output), Some(0))
        );
    }

    #[test]
    fn clocks_that_are_hours_off_are_lined_up() {
        let mut m = meta();
        m.align_clocks = true;
        m.started_us = time::now_us();
        let started = m.started_us;
        let mut s = Session::new(m, vec![hub_target()], &[]);
        // A source stamping local time two hours ahead.
        let ahead = started + 2 * 3600 * 1_000_000;
        s.push(set_report(ahead + 1_000, 1, 5, &[0xE0, 0x20, 0x00, 0x1E]));
        let c = s.finish(time::now_us());
        assert!(c.packets[0].t_us < 5_000_000, "{}", c.packets[0].t_us);
    }
}
