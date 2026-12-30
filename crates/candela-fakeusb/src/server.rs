//! The USB/IP server: one thread per TCP connection. A connection either lists the
//! devices or imports one, and then carries that device's URBs until the client
//! detaches.
//!
//! Interrupt IN transfers wait until the device has a report to send: each output
//! report's answers are queued and handed to the oldest waiting IN transfer, as a
//! real device answers the host's polling.

use crate::devices::{FakeDevice, Kind, hex};
use crate::usb::{self, Control};
use crate::usbip::{self, Command, ExportedDevice, OpHeader, Submit};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// One served device.
pub struct Slot {
    pub busid: String,
    pub kind: &'static Kind,
    pub dev: Mutex<Box<dyn FakeDevice>>,
    pub attached: AtomicBool,
    /// It takes no more reports (`/do/<device>/hang`): interrupt OUT transfers stay open,
    /// as with a controller that hangs. Until `/do/<device>/work`, or until its USB
    /// connection starts again (plugged in again, or reset: the PC configures it anew).
    pub hangs: AtomicBool,
}

impl Slot {
    pub fn new(kind: &'static Kind, number: usize, index: usize) -> Self {
        Self {
            busid: format!("1-{}", number + 1),
            kind,
            dev: Mutex::new((kind.make)(index)),
            attached: AtomicBool::new(false),
            hangs: AtomicBool::new(false),
        }
    }

    /// Something a test wants of it: `hang` and `work`, else what the device knows.
    pub fn tell(&self, what: &str) -> Result<(), String> {
        match what {
            "hang" | "work" => self.hangs.store(what == "hang", Ordering::SeqCst),
            _ => self.dev.lock().unwrap().tell(what)?,
        }
        Ok(())
    }

    fn devnum(&self) -> u32 {
        self.busid[2..].parse().unwrap_or(1)
    }

    pub fn exported(&self) -> ExportedDevice {
        let spec = self.kind.spec;
        let own = self.dev.lock().unwrap().interfaces();
        ExportedDevice {
            path: format!("/sys/devices/candela-fakeusb/usb1/{}", self.busid),
            busid: self.busid.clone(),
            busnum: 1,
            devnum: self.devnum(),
            speed: usbip::SPEED_FULL,
            vid: spec.vid,
            pid: spec.pid,
            bcd_device: spec.bcd_device,
            class: 0,
            subclass: 0,
            protocol: 0,
            configuration_value: 1,
            num_configurations: 1,
            interfaces: own.unwrap_or_else(|| std::iter::once((3, 0, 0)).chain(spec.bulk.map(|_| (0xFF, 0, 0))).collect()),
        }
    }

    pub fn state(&self, now: Instant) -> Value {
        json!({
            "busid": self.busid,
            "device": self.kind.id,
            "vid_pid": format!("{:04x}:{:04x}", self.kind.spec.vid, self.kind.spec.pid),
            "attached": self.attached.load(Ordering::SeqCst),
            "hangs": self.hangs.load(Ordering::SeqCst),
            "state": self.dev.lock().unwrap().state(now),
        })
    }
}

/// The JSON-lines log of every report, and events.
pub struct Log {
    file: Mutex<Option<File>>,
    verbose: bool,
}

impl Log {
    pub fn new(file: Option<File>, verbose: bool) -> Self {
        Self {
            file: Mutex::new(file),
            verbose,
        }
    }

    fn write(&self, line: Value) {
        if self.verbose {
            eprintln!("{line}");
        }
        if let Some(f) = self.file.lock().unwrap().as_mut() {
            let _ = writeln!(f, "{line}");
        }
    }

    fn time() -> f64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0.0, |d| d.as_secs_f64())
    }

    pub fn report(&self, slot: &Slot, dir: &str, via: &str, bytes: &[u8]) {
        self.write(json!({
            "t": Self::time(), "device": slot.kind.id, "busid": slot.busid,
            "dir": dir, "via": via, "len": bytes.len(), "hex": hex(bytes),
        }));
    }

    pub fn event(&self, slot: Option<&Slot>, event: &str) {
        eprintln!(
            "{}{event}",
            slot.map_or(String::new(), |s| format!("{} {}: ", s.busid, s.kind.id))
        );
        self.write(json!({
            "t": Self::time(),
            "device": slot.map(|s| s.kind.id), "busid": slot.map(|s| s.busid.clone()),
            "event": event,
        }));
    }
}

pub struct Server {
    pub slots: Vec<Arc<Slot>>,
    pub log: Log,
}

impl Server {
    /// Accepts connections forever.
    pub fn run(self: Arc<Self>, listener: TcpListener) -> io::Result<()> {
        for stream in listener.incoming() {
            let stream = match stream {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("accept: {e}");
                    continue;
                }
            };
            let server = Arc::clone(&self);
            std::thread::spawn(move || {
                let peer = stream
                    .peer_addr()
                    .map(|a| a.to_string())
                    .unwrap_or_default();
                if let Err(e) = server.connection(stream) {
                    server
                        .log
                        .event(None, &format!("connection from {peer} ended: {e}"));
                }
            });
        }
        Ok(())
    }

    fn connection(&self, stream: TcpStream) -> io::Result<()> {
        stream.set_nodelay(true)?;
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut writer = stream;
        let op = OpHeader::read(&mut reader)?;
        match op.code {
            usbip::OP_REQ_DEVLIST => {
                let list: Vec<ExportedDevice> = self
                    .slots
                    .iter()
                    .filter(|s| !s.attached.load(Ordering::SeqCst))
                    .map(|s| s.exported())
                    .collect();
                usbip::send(&mut writer, &usbip::devlist_reply(&list))
            }
            usbip::OP_REQ_IMPORT => {
                let mut busid = [0u8; 32];
                io::Read::read_exact(&mut reader, &mut busid)?;
                let busid = usbip::read_fixed_str(&busid);
                let slot = self.slots.iter().find(|s| s.busid == busid);
                let Some(slot) = slot.filter(|s| !s.attached.swap(true, Ordering::SeqCst)) else {
                    self.log.event(
                        None,
                        &format!("import of {busid} refused (unknown or attached)"),
                    );
                    return usbip::send(&mut writer, &usbip::import_reply(None));
                };
                usbip::send(&mut writer, &usbip::import_reply(Some(&slot.exported())))?;
                self.log.event(Some(slot), "attached");
                let result = Urbs::new(slot, &self.log).run(&mut reader, &mut writer);
                slot.attached.store(false, Ordering::SeqCst);
                self.log.event(Some(slot), "detached");
                result
            }
            other => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unknown operation {other:#06x}"),
            )),
        }
    }
}

/// The request that ends every start of a USB connection (type and request).
const SET_CONFIGURATION: [u8; 2] = [0x00, 0x09];
/// Most answers kept while the host isn't polling.
const QUEUE_LIMIT: usize = 64;

/// The URB phase of one imported device.
pub struct Urbs<'a> {
    slot: &'a Slot,
    log: &'a Log,
    /// IN transfers waiting for a report: sequence number and buffer length.
    waiting: VecDeque<(u32, u32)>,
    /// Reports waiting for an IN transfer.
    queue: VecDeque<Vec<u8>>,
    /// OUT transfers a hung device didn't take yet.
    stuck: VecDeque<Submit>,
}

impl<'a> Urbs<'a> {
    pub fn new(slot: &'a Slot, log: &'a Log) -> Self {
        Self {
            slot,
            log,
            waiting: VecDeque::new(),
            queue: VecDeque::new(),
            stuck: VecDeque::new(),
        }
    }

    pub fn run(&mut self, r: &mut impl io::Read, w: &mut impl Write) -> io::Result<()> {
        while let Some(cmd) = Command::read(r)? {
            let replies = self.handle(cmd);
            for m in replies {
                usbip::send(w, &m)?;
            }
        }
        Ok(())
    }

    /// The messages one command produces, in order.
    pub fn handle(&mut self, cmd: Command) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        if !self.slot.hangs.load(Ordering::SeqCst) {
            for s in std::mem::take(&mut self.stuck) {
                self.submit(s, &mut out);
            }
            self.deliver(&mut out);
        }
        match cmd {
            Command::Submit(s) => {
                self.submit(s, &mut out);
                self.deliver(&mut out);
            }
            Command::Unlink {
                seqnum,
                unlink_seqnum,
            } => {
                let open = self.waiting.len() + self.stuck.len();
                self.waiting.retain(|(s, _)| *s != unlink_seqnum);
                self.stuck.retain(|s| s.seqnum != unlink_seqnum);
                let found = self.waiting.len() + self.stuck.len() < open;
                let status = if found { usbip::ECONNRESET } else { 0 };
                out.push(usbip::ret_unlink(seqnum, status));
            }
        }
        out
    }

    fn submit(&mut self, s: Submit, out: &mut Vec<Vec<u8>>) {
        let spec = self.slot.kind.spec;
        let now = Instant::now();
        let ep = s.ep & 0x0F;
        if s.number_of_packets != usbip::NOT_ISO && s.number_of_packets > 0 {
            // No fake takes isochronous transfers: each comes back at once, every
            // packet of it missed, so the host goes on with the next.
            let address = ep as u8 | if s.direction == usbip::DIR_IN { 0x80 } else { 0 };
            self.slot.dev.lock().unwrap().isochronous(address);
            out.push(usbip::ret_submit_iso_missed(s.seqnum, &s.iso));
            return;
        }
        if ep == 0 {
            if s.setup[..2] == SET_CONFIGURATION && self.slot.hangs.swap(false, Ordering::SeqCst) {
                self.log.event(Some(self.slot), "configured again: it works again");
            }
            let result = usb::control(&mut **self.slot.dev.lock().unwrap(), s.setup, &s.data, now);
            match result {
                Control::Data(mut d) => {
                    if s.direction == usbip::DIR_IN {
                        d.truncate(s.transfer_buffer_length as usize);
                        out.push(usbip::ret_submit(s.seqnum, 0, d.len() as u32, &d));
                    } else {
                        out.push(usbip::ret_submit(s.seqnum, 0, s.data.len() as u32, &[]));
                    }
                }
                Control::Reports(reports) => {
                    self.log.report(self.slot, "out", "set_report", &s.data);
                    self.enqueue(reports);
                    out.push(usbip::ret_submit(s.seqnum, 0, s.data.len() as u32, &[]));
                }
                Control::Stall => out.push(usbip::ret_submit(s.seqnum, usbip::EPIPE, 0, &[])),
            }
        } else if s.direction == usbip::DIR_IN && ep == u32::from(spec.in_ep & 0x0F) {
            self.waiting.push_back((s.seqnum, s.transfer_buffer_length));
        } else if s.direction == usbip::DIR_OUT
            && spec.out_ep.is_some_and(|(e, _)| u32::from(e & 0x0F) == ep)
        {
            if self.slot.hangs.load(Ordering::SeqCst) {
                self.stuck.push_back(s);
                return;
            }
            self.log.report(self.slot, "out", "interrupt", &s.data);
            let reports = self.slot.dev.lock().unwrap().output_report(&s.data, now);
            self.enqueue(reports);
            out.push(usbip::ret_submit(s.seqnum, 0, s.data.len() as u32, &[]));
        } else if s.direction == usbip::DIR_OUT && spec.bulk.is_some_and(|e| u32::from(e) == ep) {
            if self.slot.hangs.load(Ordering::SeqCst) {
                self.stuck.push_back(s);
                return;
            }
            self.slot.dev.lock().unwrap().bulk(&s.data, now);
            out.push(usbip::ret_submit(s.seqnum, 0, s.data.len() as u32, &[]));
        } else {
            out.push(usbip::ret_submit(s.seqnum, usbip::EPIPE, 0, &[]));
        }
    }

    fn enqueue(&mut self, reports: Vec<Vec<u8>>) {
        for r in reports {
            if self.queue.len() == QUEUE_LIMIT {
                self.queue.pop_front();
            }
            self.queue.push_back(r);
        }
    }

    /// Hands queued reports to waiting IN transfers.
    fn deliver(&mut self, out: &mut Vec<Vec<u8>>) {
        while !self.waiting.is_empty() && !self.queue.is_empty() {
            let (seq, len) = self.waiting.pop_front().unwrap();
            let mut report = self.queue.pop_front().unwrap();
            report.truncate(len as usize);
            self.log.report(self.slot, "in", "interrupt", &report);
            out.push(usbip::ret_submit(seq, 0, report.len() as u32, &report));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::kind;

    fn submit(
        seqnum: u32,
        direction: u32,
        ep: u32,
        len: u32,
        setup: [u8; 8],
        data: Vec<u8>,
    ) -> Command {
        Command::Submit(Submit {
            seqnum,
            devid: 0x0001_0001,
            direction,
            ep,
            transfer_flags: 0,
            transfer_buffer_length: len,
            number_of_packets: usbip::NOT_ISO,
            interval: 1,
            setup,
            data,
            iso: Vec::new(),
        })
    }

    fn status(m: &[u8]) -> i32 {
        i32::from_be_bytes([m[20], m[21], m[22], m[23]])
    }

    fn seq(m: &[u8]) -> u32 {
        u32::from_be_bytes([m[4], m[5], m[6], m[7]])
    }

    #[test]
    fn in_transfers_wait_for_the_answer() {
        let slot = Slot::new(kind("lighting-node-pro").unwrap(), 0, 0);
        let log = Log::new(None, false);
        let mut u = Urbs::new(&slot, &log);
        // Two reads pending, as Windows' HID driver keeps them.
        assert!(
            u.handle(submit(1, usbip::DIR_IN, 1, 64, [0; 8], vec![]))
                .is_empty()
        );
        assert!(
            u.handle(submit(2, usbip::DIR_IN, 1, 64, [0; 8], vec![]))
                .is_empty()
        );
        let mut cmd = vec![0u8; 64];
        cmd[0] = 0x02;
        let out = u.handle(submit(3, usbip::DIR_OUT, 1, 64, [0; 8], cmd));
        assert_eq!(out.len(), 2);
        assert_eq!(
            (seq(&out[0]), status(&out[0]), out[0].len()),
            (3, 0, 48),
            "the OUT completes first"
        );
        assert_eq!(seq(&out[1]), 1, "then the oldest read gets the answer");
        assert_eq!(
            &out[1][48..],
            &[0, 0, 10, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        // Unlinking the second read cancels it; unlinking it again finds nothing.
        let out = u.handle(Command::Unlink {
            seqnum: 4,
            unlink_seqnum: 2,
        });
        assert_eq!((seq(&out[0]), status(&out[0])), (4, usbip::ECONNRESET));
        let out = u.handle(Command::Unlink {
            seqnum: 5,
            unlink_seqnum: 2,
        });
        assert_eq!(status(&out[0]), 0);
    }

    #[test]
    fn a_hung_device_leaves_the_writes_open() {
        let slot = Slot::new(kind("coreliquid-s360").unwrap(), 0, 0);
        let log = Log::new(None, false);
        let mut u = Urbs::new(&slot, &log);
        let question = |seqnum| {
            let mut m = vec![0u8; 64];
            m[..2].copy_from_slice(&[0xD0, 0x31]);
            submit(seqnum, usbip::DIR_OUT, 1, 64, [0; 8], m)
        };
        slot.tell("hang").unwrap();
        assert!(u.handle(question(1)).is_empty() && u.handle(question(2)).is_empty());
        // The host gives the first one up; the second goes through once it works again.
        let unlink = Command::Unlink {
            seqnum: 3,
            unlink_seqnum: 1,
        };
        let out = u.handle(unlink);
        assert_eq!((out.len(), seq(&out[0]), status(&out[0])), (1, 3, usbip::ECONNRESET));
        slot.tell("work").unwrap();
        let out = u.handle(submit(4, usbip::DIR_IN, 1, 64, [0; 8], vec![]));
        assert_eq!((seq(&out[0]), status(&out[0])), (2, 0));
        assert_eq!((seq(&out[1]), &out[1][48..50]), (4, &[0xD0, 0x31][..]));
        assert!(slot.tell("dance").is_err());
        // Its USB connection started again, by a reset, say.
        slot.tell("hang").unwrap();
        let configure = submit(5, usbip::DIR_OUT, 0, 0, [0, 9, 1, 0, 0, 0, 0, 0], vec![]);
        assert_eq!(status(&u.handle(configure)[0]), 0);
        assert!(!slot.hangs.load(Ordering::SeqCst));
    }

    #[test]
    fn answers_wait_for_a_read() {
        let slot = Slot::new(kind("commander-pro").unwrap(), 1, 0);
        let log = Log::new(None, false);
        let mut u = Urbs::new(&slot, &log);
        let mut cmd = vec![0u8; 63];
        cmd[0] = 0x20;
        let out = u.handle(submit(1, usbip::DIR_OUT, 2, 63, [0; 8], cmd));
        assert_eq!(out.len(), 1);
        let out = u.handle(submit(2, usbip::DIR_IN, 1, 16, [0; 8], vec![]));
        assert_eq!(out.len(), 1);
        assert_eq!(&out[0][48..55], &[0, 2, 2, 1, 0, 0, 0]);
    }

    #[test]
    fn control_transfers_and_stalls() {
        let slot = Slot::new(kind("commander-pro").unwrap(), 0, 0);
        let log = Log::new(None, false);
        let mut u = Urbs::new(&slot, &log);
        let out = u.handle(submit(
            1,
            usbip::DIR_IN,
            0,
            18,
            [0x80, 6, 0, 1, 0, 0, 18, 0],
            vec![],
        ));
        assert_eq!(&out[0][24..28], &[0, 0, 0, 18], "actual_length");
        assert_eq!(&out[0][48 + 8..48 + 12], &[0x1C, 0x1B, 0x10, 0x0C]);
        let out = u.handle(submit(
            2,
            usbip::DIR_IN,
            0,
            10,
            [0x80, 6, 0, 6, 0, 0, 10, 0],
            vec![],
        ));
        assert_eq!(status(&out[0]), usbip::EPIPE);
        // An endpoint the device doesn't have.
        let out = u.handle(submit(3, usbip::DIR_OUT, 5, 1, [0; 8], vec![0]));
        assert_eq!(status(&out[0]), usbip::EPIPE);
    }

    #[test]
    fn isochronous_transfers_come_back_at_once_with_every_packet_missed() {
        let slot = Slot::new(kind("usb-headset").unwrap(), 0, 0);
        let log = Log::new(None, false);
        let mut u = Urbs::new(&slot, &log);
        let mut iso = submit(1, usbip::DIR_OUT, 1, 384, [0; 8], vec![0; 384]);
        if let Command::Submit(s) = &mut iso {
            s.number_of_packets = 2;
            s.iso = vec![(0, 192), (192, 192)];
        }
        let out = u.handle(iso);
        assert_eq!(out.len(), 1);
        let m = &out[0];
        let word = |at: usize| u32::from_be_bytes([m[at], m[at + 1], m[at + 2], m[at + 3]]);
        assert_eq!((seq(m), status(m), word(24), word(32), word(36)), (1, 0, 0, 2, 2));
        assert_eq!(m.len(), 48 + 32, "no data, two packet descriptors");
        assert_eq!((word(48), word(52), word(56), word(60) as i32), (0, 192, 0, usbip::EXDEV));
        assert_eq!((word(64), word(68)), (192, 192));
        // A control request goes on as before.
        let out = u.handle(submit(2, usbip::DIR_IN, 0, 18, [0x80, 6, 0, 1, 0, 0, 18, 0], vec![]));
        assert_eq!((seq(&out[0]), status(&out[0])), (2, 0));
        assert_eq!(slot.state(Instant::now())["state"]["iso_refused"]["playback"], 1);
        // The device list names its three audio interfaces.
        assert_eq!(slot.exported().interfaces, [(1, 1, 0), (1, 2, 0), (1, 2, 0)]);
    }

    #[test]
    fn exported_device_names_its_bus_position() {
        let slot = Slot::new(kind("commander-pro").unwrap(), 1, 0);
        let e = slot.exported();
        assert_eq!((e.busid.as_str(), e.busnum, e.devnum), ("1-2", 1, 2));
        assert_eq!((e.vid, e.pid), (0x1B1C, 0x0C10));
    }

    /// A whole session over TCP: list, import, descriptor, a command and its answer.
    #[test]
    fn tcp_session() {
        use std::io::Read;
        let server = Arc::new(Server {
            slots: vec![Arc::new(Slot::new(
                kind("lighting-node-pro").unwrap(),
                0,
                0,
            ))],
            log: Log::new(None, false),
        });
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let s2 = Arc::clone(&server);
        std::thread::spawn(move || s2.run(listener));

        let mut c = TcpStream::connect(addr).unwrap();
        c.write_all(&[0x01, 0x11, 0x80, 0x05, 0, 0, 0, 0]).unwrap();
        let mut list = Vec::new();
        c.read_to_end(&mut list).unwrap();
        assert_eq!(list.len(), 12 + 0x138 + 4);

        let mut c = TcpStream::connect(addr).unwrap();
        let mut req = vec![0x01, 0x11, 0x80, 0x03, 0, 0, 0, 0];
        req.extend_from_slice(b"1-1");
        req.resize(40, 0);
        c.write_all(&req).unwrap();
        let mut rep = vec![0u8; 8 + 0x138];
        c.read_exact(&mut rep).unwrap();
        assert_eq!(&rep[4..8], &[0, 0, 0, 0]);
        assert!(server.slots[0].attached.load(Ordering::SeqCst));

        // A second import of the same device is refused.
        let mut c2 = TcpStream::connect(addr).unwrap();
        c2.write_all(&req).unwrap();
        let mut refused = Vec::new();
        c2.read_to_end(&mut refused).unwrap();
        assert_eq!(&refused[4..8], &[0, 0, 0, 1]);

        let header = |cmd: u32, seq: u32, dir: u32, ep: u32, len: u32| {
            let mut h = vec![0u8; 48];
            h[0..4].copy_from_slice(&cmd.to_be_bytes());
            h[4..8].copy_from_slice(&seq.to_be_bytes());
            h[8..12].copy_from_slice(&0x0001_0001u32.to_be_bytes());
            h[12..16].copy_from_slice(&dir.to_be_bytes());
            h[16..20].copy_from_slice(&ep.to_be_bytes());
            h[24..28].copy_from_slice(&len.to_be_bytes());
            h[32..36].copy_from_slice(&usbip::NOT_ISO.to_be_bytes());
            h
        };
        c.write_all(&header(1, 1, 1, 1, 64)).unwrap();
        let mut out = header(1, 2, 0, 1, 64);
        let mut cmd = vec![0u8; 64];
        cmd[0] = 0x02;
        out.extend(cmd);
        c.write_all(&out).unwrap();
        let mut ret_out = [0u8; 48];
        c.read_exact(&mut ret_out).unwrap();
        assert_eq!(seq(&ret_out), 2);
        let mut ret_in = [0u8; 48 + 16];
        c.read_exact(&mut ret_in).unwrap();
        assert_eq!(seq(&ret_in), 1);
        assert_eq!(&ret_in[48..52], &[0, 0, 10, 4]);
        drop(c);
        // Detached once the connection closes.
        for _ in 0..3000 {
            if !server.slots[0].attached.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("still attached");
    }
}
