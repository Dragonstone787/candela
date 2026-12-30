//! A stand-in for the family's devices, for the tests: it speaks the protocol, keeps
//! sessions as section 7 says of the IO Controller, and answers the
//! questions about sensors. It checks every request against the allow-list again.

use super::wire::{self, Command, allowed, check_value, packet};
use super::*;
use crate::hid_util::MockIo;
use crate::read_only::testing::test_info;
use std::sync::{Arc, Mutex, MutexGuard};

/// A packet as the device sends it.
pub(super) fn says(status: u8, number: u8, c: Command, data: &[u8]) -> Vec<u8> {
    let mut p = packet(5, number, c, data)[1..].to_vec();
    p[3] = status;
    let crc = check_value(&p[..62]).to_le_bytes();
    p[62..].copy_from_slice(&crc);
    p
}

/// What was asked of it: when, the node (0: the device), the command and its data.
pub(super) type Heard = (Instant, u8, Command, Vec<u8>);

struct Open {
    id: u8,
    active: bool,
    kept: Instant,
}

/// Something on a hub.
pub(super) struct Hanging {
    pub(super) number: u8,
    pub(super) model: u16,
    /// The protocol it speaks; only 1 is this one.
    pub(super) protocol: u8,
    session: Option<u8>,
    /// It says nothing back.
    pub(super) silent: bool,
    /// Another program runs its cooling. By section 7 that
    /// ends when the last session does, and not while one moved up.
    pub(super) hosted: bool,
}

impl Hanging {
    fn new(number: u8, model: u16) -> Self {
        Self {
            number,
            model,
            protocol: 1,
            session: None,
            silent: false,
            hosted: false,
        }
    }

    /// How a sensor describes itself, or its value; the coolant is at 30 °C.
    fn sensor(&self, index: u8, c: Command) -> (u8, Vec<u8>) {
        let table = parts::sensors(self.model).unwrap_or_default();
        match table.iter().find(|s| s.0 == index) {
            Some(s) if s.3 == SensorKind::Temperature && c == wire::READ => {
                (0, 300i16.to_le_bytes().to_vec())
            }
            Some(s) => sensor_says(s.3, index, c),
            None => (2, Vec::new()),
        }
    }
}

/// How a sensor of a kind describes itself, or its value.
fn sensor_says(kind: SensorKind, index: u8, c: Command) -> (u8, Vec<u8>) {
    let describes = c == wire::DESCRIBE;
    // The kind, a number format and an exponent; then a value in it.
    let (format, value): ([u8; 3], Vec<u8>) = match kind {
        SensorKind::Fan => ([1, 2, 0], (1000 + u16::from(index)).to_le_bytes().to_vec()),
        SensorKind::Temperature => ([2, 3, 0xFF], 305i16.to_le_bytes().to_vec()),
        SensorKind::Power => ([4, 4, 0xFD], 5000u32.to_le_bytes().to_vec()),
        SensorKind::Load => ([6, 0, 0], vec![40]),
        SensorKind::Voltage => ([7, 2, 0xFE], 1200u16.to_le_bytes().to_vec()),
        _ => ([8, 2, 0xFE], 150u16.to_le_bytes().to_vec()),
    };
    (0, if describes { format.to_vec() } else { value })
}

/// What happens right after a request with some command was heard.
pub(super) type Event = Box<dyn FnOnce(&mut Hub) + Send>;

pub(super) struct Hub {
    clock: Arc<Mutex<Instant>>,
    /// Every handle hears what the device says to any of them, and that a session
    /// that waited became the active one.
    pub(super) shared: bool,
    /// All that was said to them then.
    air: Vec<Vec<u8>>,
    pub(super) upon: Vec<(Command, Event)>,
    /// The USB id's product, which is also its model.
    own: u16,
    pub(super) versions: Vec<[u8; 4]>,
    pub(super) lasts: u8,
    sessions: Vec<Open>,
    ids: u8,
    pub(super) nodes: Vec<Hanging>,
    /// The status of its answers to questions about its own sensors.
    pub(super) status: u8,
    /// A sensor of its own that is another than the tables say.
    pub(super) odd: u8,
    pub(super) log: Vec<Heard>,
}

impl Hub {
    pub(super) fn new(own: u16, nodes: &[(u8, u16)]) -> Self {
        Self {
            clock: Arc::new(Mutex::new(Instant::now())),
            shared: false,
            air: Vec::new(),
            upon: Vec::new(),
            own,
            versions: vec![[0x39, 0, 0, 0]],
            lasts: 5,
            sessions: Vec::new(),
            ids: 0,
            nodes: nodes.iter().map(|&(n, m)| Hanging::new(n, m)).collect(),
            status: 0,
            odd: 0xFF,
            log: Vec::new(),
        }
    }

    fn now(&self) -> Instant {
        *self.clock.lock().unwrap()
    }

    pub(super) fn node(&mut self, number: u8) -> &mut Hanging {
        let mut nodes = self.nodes.iter_mut();
        nodes.find(|n| n.number == number).unwrap()
    }

    pub(super) fn plug(&mut self, number: u8, model: u16) {
        self.nodes.push(Hanging::new(number, model));
    }

    /// The id of a new session, which starts over some day.
    fn new_id(&mut self) -> u8 {
        self.ids = self.ids % 250 + 1;
        self.ids
    }

    /// Another program opens a session; it is active when nobody else is.
    pub(super) fn another(&mut self) -> u8 {
        self.expire();
        let id = self.new_id();
        let active = self.sessions.is_empty();
        // It never forgets its keepalive.
        let kept = self.now() + Duration::from_secs(1 << 30);
        self.sessions.push(Open { id, active, kept });
        id
    }

    /// Ends a session; the next one waiting moves up, or the other program's speeds end.
    pub(super) fn end(&mut self, id: u8) {
        let Some(at) = self.sessions.iter().position(|s| s.id == id) else {
            return;
        };
        if self.sessions.remove(at).active {
            match self.sessions.first_mut() {
                Some(next) => {
                    next.active = true;
                    self.air.push(says(0, 0, wire::CHANGED, &[]));
                }
                None => self.nodes.iter_mut().for_each(|n| n.hosted = false),
            }
        }
    }

    /// Ends the sessions that got no keepalive for too long.
    pub(super) fn expire(&mut self) {
        let (now, lasts) = (self.now(), Duration::from_secs(self.lasts.into()));
        let over = |s: &Open| now.saturating_duration_since(s.kept) >= lasts;
        let over: Vec<u8> = self
            .sessions
            .iter()
            .filter(|s| over(s))
            .map(|s| s.id)
            .collect();
        over.into_iter().for_each(|id| self.end(id));
    }

    pub(super) fn open_sessions(&self) -> usize {
        self.sessions.len()
    }

    /// The active session's id.
    pub(super) fn active(&self) -> Option<u8> {
        self.sessions.iter().find(|s| s.active).map(|s| s.id)
    }

    /// Every session is gone, as after a restart.
    pub(super) fn restart(&mut self) {
        self.sessions.clear();
        for n in &mut self.nodes {
            (n.session, n.hosted) = (None, false);
        }
    }

    fn hear(&mut self, report: &[u8]) -> Vec<Vec<u8>> {
        allowed(report, self.own == 0x10).unwrap();
        let now = self.now();
        self.expire();
        let p = &report[1..];
        let (session, number, c) = (p[2], p[4], [p[5], p[6]]);
        let d = p[7..usize::from(p[0]) + 1].to_vec();
        let at = self.sessions.iter().position(|s| s.id == session);
        if c == wire::TO_NODE {
            let command = [d[5], d[6]];
            self.log.push((now, d[0], command, d[7..].to_vec()));
            return match at {
                Some(_) => self.pass_on(number, &d),
                None => vec![says(1, number, c, &[])],
            };
        }
        self.log.push((now, 0, c, d.clone()));
        let (status, data) = match (c, at) {
            (wire::OPEN, _) => {
                let active = self.sessions.is_empty();
                let (id, kept) = (self.new_id(), now);
                self.sessions.push(Open { id, active, kept });
                (0, [&d[..4], &[id, active.into(), self.lasts]].concat())
            }
            (_, None) => (1, Vec::new()),
            (wire::CLOSE, _) => {
                self.end(session);
                (0, Vec::new())
            }
            (wire::KEEP, Some(at)) => {
                self.sessions[at].kept = now;
                (0, Vec::new())
            }
            (wire::ACTIVE, _) => (0, vec![self.active().unwrap_or(0), self.lasts, 1]),
            (wire::DEVICE, _) => {
                let [low, high] = self.own.to_le_bytes();
                let head = [low, high, 1, self.versions.len() as u8];
                (0, [&head, self.versions.concat().as_slice()].concat())
            }
            (wire::HUB, _) => {
                let l: Vec<u8> = self.nodes.iter().map(|n| n.number).collect();
                (0, [&[0, l.len() as u8], l.as_slice()].concat())
            }
            (wire::NODE, _) => match self.nodes.iter().find(|n| n.number == d[0]) {
                Some(n) => (0, vec![1, n.protocol, 64, 0]),
                None => (5, Vec::new()),
            },
            (_, Some(_)) => self.own_sensor(d[0], c),
        };
        vec![says(status, number, c, &data)]
    }

    fn own_sensor(&self, index: u8, c: Command) -> (u8, Vec<u8>) {
        let table = if matches!(self.own, 0x23 | 0x24) {
            POWER_SUPPLY
        } else {
            CONTROLLER
        };
        let known = table.iter().find(|s| s.0 == index).unwrap();
        let kind = if index == self.odd {
            SensorKind::Fan
        } else {
            known.3
        };
        match self.status {
            0 => sensor_says(kind, index, c),
            status => (status, Vec::new()),
        }
    }

    /// A message for a node: the hub's own answer, then the node's.
    fn pass_on(&mut self, number: u8, d: &[u8]) -> Vec<Vec<u8>> {
        let (c, data) = ([d[5], d[6]], &d[7..]);
        let (ids, lasts) = (self.ids, self.lasts);
        let Some(node) = self.nodes.iter_mut().find(|n| n.number == d[0]) else {
            return vec![says(10, number, wire::TO_NODE, &[])];
        };
        let mut out = vec![says(0, number, wire::TO_NODE, &[])];
        if node.silent {
            return out;
        }
        let (status, said) = match c {
            wire::OPEN => {
                // Any number does; the controller makes it up itself.
                let id = 100 + ids % 150;
                node.session = Some(id);
                (0, [&data[..4], &[id, 1, lasts]].concat())
            }
            _ if node.session != Some(d[2]) => (1, Vec::new()),
            wire::CLOSE => {
                node.session = None;
                (0, Vec::new())
            }
            wire::KEEP => (0, Vec::new()),
            wire::DEVICE => {
                let [low, high] = node.model.to_le_bytes();
                (0, vec![low, high, 1, 1, 0x10, 0, 0, 0])
            }
            wire::DESCRIBE | wire::READ => node.sensor(data[0], c),
            _ => (2, Vec::new()),
        };
        let mut m = vec![d[0], 0, d[2], status, d[4], d[5], d[6]];
        m.extend(said);
        out.push(says(0, 0, wire::FROM_NODE, &m));
        out
    }
}

/// The USB connection to it.
pub(super) struct Line {
    pub(super) mock: MockIo,
    hub: Arc<Mutex<Hub>>,
    /// How much of what was said to all it has heard.
    heard: usize,
}

impl HidIo for Line {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let mut hub = self.hub.lock().unwrap();
        let own = [data[6], data[7]];
        let c = if own == wire::TO_NODE {
            [data[13], data[14]]
        } else {
            own
        };
        let answers = hub.hear(data);
        for r in answers {
            if hub.shared {
                hub.air.push(r);
            } else {
                self.mock.push_reply(r);
            }
        }
        while let Some(at) = hub.upon.iter().position(|e| e.0 == c) {
            let event = hub.upon.remove(at).1;
            event(&mut hub);
        }
        self.mock.write(data)
    }
    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        {
            let mut hub = self.hub.lock().unwrap();
            hub.expire();
            if hub.shared {
                for r in &hub.air[self.heard..] {
                    self.mock.push_reply(r.clone());
                }
            }
            self.heard = hub.air.len();
        }
        self.mock.read_timeout(buf, timeout_ms)
    }
    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.mock.send_feature_report(data)
    }
    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.mock.get_feature_report(buf)
    }
}

/// A hub and the line to it.
#[derive(Clone)]
pub(super) struct Bench {
    hub: Arc<Mutex<Hub>>,
    clock: Arc<Mutex<Instant>>,
}

impl Bench {
    pub(super) fn new(hub: Hub) -> Self {
        Self {
            clock: hub.clock.clone(),
            hub: Arc::new(Mutex::new(hub)),
        }
    }

    pub(super) fn hub(&self) -> MutexGuard<'_, Hub> {
        self.hub.lock().unwrap()
    }

    pub(super) fn pass(&self, time: Duration) {
        *self.clock.lock().unwrap() += time;
    }

    pub(super) fn try_open(&self) -> DeviceResult<Io<Line>> {
        let own = self.hub().own;
        let io = Line {
            mock: MockIo::new(),
            hub: self.hub.clone(),
            heard: self.hub().air.len(),
        };
        let info = test_info(DRIVER);
        Io::open(io, Clock(Some(self.clock.clone())), model(own).unwrap(), info)
    }

    pub(super) fn open(&self) -> Io<Line> {
        self.try_open().unwrap()
    }

    /// What was asked since the last look, a node's with its number.
    pub(super) fn heard(&self) -> Vec<(u8, Command, Vec<u8>)> {
        let log = std::mem::take(&mut self.hub().log);
        log.into_iter().map(|(_, n, c, d)| (n, c, d)).collect()
    }

    /// The same without what was said with it.
    pub(super) fn asked(&self) -> Vec<(u8, Command)> {
        self.heard().into_iter().map(|(n, c, _)| (n, c)).collect()
    }
}
