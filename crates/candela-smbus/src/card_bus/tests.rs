//! The client with fake processes: the real process side ([`helper::serve`]) on a
//! thread, over real pipes, with a simulated card behind it.

use super::client::{Process, Started};
use super::helper::{self, Cards};
use super::protocol::{Answer, Hello, Request, line};
use super::*;
use crate::mock::{MockBus, SimEne};
use crate::pci::{PciAddress, PciIds};
use candela_core::{Device, DeviceError, Rgb};
use std::io::{BufReader, PipeWriter, Write};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::Instant;

const ADDR: u8 = 0x67;
const CARD: Card = Card {
    index: 0,
    ids: Some(PciIds { vendor: 0x10DE, device: 0x2B85, subsystem_vendor: 0x1043, subsystem_device: 0x89E3 }),
    address: Some(PciAddress { bus: 1, device: 0, function: 0 }),
};
/// Plenty for a busy computer; tests that wait for one to pass set a short one.
const PLENTY: Duration = Duration::from_secs(20);

fn read(cmd: u8) -> Op {
    Op::ReadByteData { addr: ADDR, cmd }
}

/// A sequence, and the process that ran it.
type Ran = (u32, Vec<Op>);

/// The driver's side of the fakes, shared by all of a test's processes.
#[derive(Clone)]
struct World {
    card: MockBus,
    ran: Arc<Mutex<Vec<Ran>>>,
    started: Arc<AtomicU32>,
    /// Processes that were ended (or died) and those that are gone.
    ended: Arc<Mutex<Vec<u32>>>,
    /// A sequence with [`HANG`] in it is under way in the driver: its process can be
    /// ended, but isn't gone.
    stuck: Arc<AtomicBool>,
    /// How the next processes start.
    start: Arc<Mutex<How>>,
}

#[derive(Clone, Default)]
struct How {
    /// The hello waits for this.
    slow: Option<Duration>,
    /// It can't be started.
    fails: Option<&'static str>,
    /// Its first line instead of the hello.
    says: Option<String>,
}

/// Commands that make the fake process misbehave when a sequence reaches them.
const HANG: u8 = 0xF0;
const DIE: u8 = 0xF1;
const LOST: u8 = 0xF2;

struct FakeCards {
    world: World,
    id: u32,
    out: Arc<Mutex<Option<PipeWriter>>>,
}

impl Cards for FakeCards {
    fn run(&mut self, card: &Card, _speed: u32, ops: &[Op]) -> Result<Vec<Reply>, Failure> {
        assert_eq!(*card, CARD);
        self.world.ran.lock().unwrap().push((self.id, ops.to_vec()));
        let mut replies = Vec::new();
        for op in ops {
            match op {
                Op::ReadByteData { cmd: HANG, .. } => {
                    self.world.stuck.store(true, Ordering::SeqCst);
                    while self.world.stuck.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
                Op::ReadByteData { cmd: DIE, .. } => {
                    *self.out.lock().unwrap() = None;
                    self.world.ended.lock().unwrap().push(self.id);
                }
                Op::ReadByteData { cmd: LOST, .. } => {
                    return Err(Failure::Disconnected(Some("the driver restarted".into())));
                }
                _ => {}
            }
            replies.push(self.world.card.execute(op).map_err(|e| Failure::new(e, None))?);
        }
        Ok(replies)
    }
}

/// The process's stdout, which its end closes.
struct Out(Arc<Mutex<Option<PipeWriter>>>);

impl Write for Out {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().as_mut().ok_or(std::io::ErrorKind::BrokenPipe)?.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct FakeProcess {
    id: u32,
    out: Arc<Mutex<Option<PipeWriter>>>,
    world: World,
}

impl Process for FakeProcess {
    fn id(&self) -> u32 {
        self.id
    }

    fn kill(&mut self) {
        *self.out.lock().unwrap() = None;
        let mut ended = self.world.ended.lock().unwrap();
        if !ended.contains(&self.id) {
            ended.push(self.id);
        }
    }

    fn gone(&mut self) -> bool {
        self.world.ended.lock().unwrap().contains(&self.id) && !self.world.stuck.load(Ordering::SeqCst)
    }
}

impl World {
    fn new() -> Self {
        let card = MockBus::new("card");
        card.attach(ADDR, |op: &Op| match op {
            Op::ReadByteData { cmd, .. } => Ok(Reply::Byte(*cmd)),
            _ => Ok(Reply::Done),
        });
        Self {
            card,
            ran: Arc::default(),
            started: Arc::default(),
            ended: Arc::default(),
            stuck: Arc::default(),
            start: Arc::default(),
        }
    }

    fn launch(&self) -> Launch {
        let world = self.clone();
        Arc::new(move || {
            let id = world.started.fetch_add(1, Ordering::SeqCst) + 1;
            let how = world.start.lock().unwrap().clone();
            if let Some(why) = how.fails {
                return Err(why.into());
            }
            let (requests, to) = std::io::pipe().unwrap();
            let (from, out) = std::io::pipe().unwrap();
            let out = Arc::new(Mutex::new(Some(out)));
            let (fake, answers) = (world.clone(), Out(Arc::clone(&out)));
            let process = Box::new(FakeProcess { id, out: Arc::clone(&out), world: world.clone() });
            std::thread::spawn(move || {
                if let Some(slow) = how.slow {
                    std::thread::sleep(slow);
                }
                if let Some(text) = how.says {
                    let mut answers = answers;
                    let _ = answers.write_all(text.as_bytes());
                    return;
                }
                helper::serve(BufReader::new(requests), answers, || Ok(FakeCards { world: fake, id, out }), || {});
            });
            Ok(Started { process, to: Box::new(to), from: Box::new(from) })
        })
    }

    fn client(&self, limits: Limits) -> Arc<Client> {
        Arc::new(Client::new(self.launch(), limits))
    }

    fn ran(&self) -> Vec<Ran> {
        self.ran.lock().unwrap().clone()
    }

    fn started(&self) -> u32 {
        self.started.load(Ordering::SeqCst)
    }

    fn ended(&self) -> Vec<u32> {
        self.ended.lock().unwrap().clone()
    }
}

fn limits() -> Limits {
    Limits { answer: PLENTY, start: PLENTY, calls: u64::MAX }
}

fn bytes(replies: Vec<Reply>) -> Vec<u8> {
    replies.into_iter().map(|r| r.into_byte().unwrap()).collect()
}

fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + PLENTY;
    while !done() {
        assert!(Instant::now() < until, "{what}: not within {PLENTY:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Every kind of transaction, reply and failure is the same after its way through the
/// pipe, and stays on one line.
#[test]
fn what_goes_through_the_pipe_comes_out_the_same() {
    let ops = vec![
        Op::ReadByte { addr: 1 },
        Op::ReadByteData { addr: 2, cmd: 3 },
        Op::WriteByteData { addr: 4, cmd: 5, value: 0xAA },
        Op::ReadWordData { addr: 6, cmd: 7 },
        Op::WriteWordData { addr: 8, cmd: 9, value: 0xA080 },
        Op::ReadBlockData { addr: 10, cmd: 11 },
        Op::WriteBlockData { addr: 12, cmd: 13, data: vec![b'\n', 0, 255] },
        Op::I2cRead { addr: 14, len: 64 },
        Op::ReadI2cBlock { addr: 15, cmd: 16, len: 24 },
        Op::I2cWrite { addr: 17, data: vec![10; 122] },
    ];
    let one_line = |text: &[u8]| text.ends_with(b"\n") && text.iter().filter(|b| **b == b'\n').count() == 1;
    for card in [CARD, Card { index: 3, ids: None, address: None }] {
        let request = Request { id: 7, card, speed: 4, ops: ops.clone() };
        let text = line(&request);
        assert!(one_line(&text));
        assert_eq!(serde_json::from_slice::<Request>(&text).unwrap(), request);
    }
    let failures = [
        DeviceError::Io("NVAPI I2C status -1\n".into()),
        DeviceError::Timeout,
        DeviceError::Protocol("p".into()),
        DeviceError::Unsupported("u".into()),
        DeviceError::Disconnected,
        DeviceError::NotAnswering("n".into()),
    ];
    let mut results = vec![Ok(vec![Reply::Done, Reply::Byte(1), Reply::Word(0xBEEF), Reply::Block(vec![1, 2])])];
    for e in failures {
        let text = e.to_string();
        let failure = Failure::new(e, Some("why".into()));
        assert_eq!(failure.clone().error().to_string(), text);
        results.push(Err(failure));
    }
    for result in results {
        let answer = Answer { id: 1, result };
        let text = line(&answer);
        assert!(one_line(&text));
        assert_eq!(serde_json::from_slice::<Answer>(&text).unwrap(), answer);
    }
}

/// The card is found again by its place and its ids, never by its number alone when
/// it has a place.
#[test]
fn a_card_is_the_same_card_in_another_process() {
    let moved = Card { index: 5, ..CARD };
    assert!(CARD.is(&moved));
    let second = Card { address: Some(PciAddress { bus: 2, device: 0, function: 0 }), ..CARD };
    assert!(!CARD.is(&second), "a twin in another slot");
    assert!(!CARD.is(&Card { ids: None, ..CARD }));
    assert!(!CARD.is(&Card { address: None, ..CARD }));
    let nowhere = Card { address: None, ..CARD };
    assert!(nowhere.is(&nowhere) && !nowhere.is(&Card { index: 1, ..nowhere }));
}

/// A sequence goes over as one request and comes back whole and in order, also when
/// several cards' threads ask at once.
#[test]
fn a_sequence_goes_over_whole() {
    let world = World::new();
    let client = world.client(limits());
    let threads: Vec<_> = (0..4u8)
        .map(|t| {
            let client = Arc::clone(&client);
            std::thread::spawn(move || {
                for n in 0..10u8 {
                    let cmds: Vec<u8> = (0..20).map(|i| t * 40 + n + i).collect();
                    let ops: Vec<Op> = cmds.iter().map(|&c| read(c)).collect();
                    assert_eq!(bytes(client.run(CARD, 0, &ops).unwrap()), cmds);
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let ran = world.ran();
    assert_eq!(ran.len(), 40);
    assert!(ran.iter().all(|(id, ops)| *id == 1 && ops.len() == 20));
    assert_eq!(world.started(), 1, "one process for all");
    let status = client.status();
    assert_eq!((status.process, status.processes, status.failed, status.calls), (1, 1, 0, 800));
}

/// It stops at the first failure, and the driver gets the same error as without a
/// process in between.
#[test]
fn a_failure_ends_the_sequence() {
    let world = World::new();
    world.card.set_hook(|op| (*op == read(3)).then(|| Err(DeviceError::Io("NVAPI I2C status -1".into()))));
    let client = world.client(limits());
    let failure = client.run(CARD, 0, &[read(1), read(3), read(5)]).unwrap_err();
    assert_eq!(failure, Failure::Io("NVAPI I2C status -1".into()));
    assert_eq!(world.card.log(), [read(1), read(3)]);
    // Nothing wrong with the process.
    assert_eq!(bytes(client.run(CARD, 0, &[read(1)]).unwrap()), [1]);
    assert_eq!(world.started(), 1);
}

/// After its number of calls a fresh process takes over. The one before goes on until
/// that one is ready, so no sequence fails, waits or runs twice.
#[test]
fn a_fresh_process_takes_over_between_two_sequences() {
    let world = World::new();
    let slow = Duration::from_millis(150);
    *world.start.lock().unwrap() = How { slow: Some(slow), ..How::default() };
    let client = world.client(Limits { calls: 30, ..limits() });
    client.warm_up();
    assert_eq!(client.status().process, 1);
    let mut asked = Vec::new();
    let mut longest = Duration::ZERO;
    let until = Instant::now() + PLENTY;
    while client.status().processes < 4 {
        assert!(Instant::now() < until, "no fresh process took over");
        let n = asked.len() as u8;
        let ops = vec![read(n % 100), read(n % 100 + 1), read(n % 100 + 2)];
        let began = Instant::now();
        assert_eq!(bytes(client.run(CARD, 0, &ops).unwrap()), [n % 100, n % 100 + 1, n % 100 + 2]);
        longest = longest.max(began.elapsed());
        asked.push(ops);
        std::thread::sleep(Duration::from_millis(2));
    }
    let ran = world.ran();
    assert_eq!(ran.iter().map(|(_, ops)| ops.clone()).collect::<Vec<_>>(), asked, "each once, in order");
    let ids: Vec<u32> = ran.iter().map(|(id, _)| *id).collect();
    assert!(ids.is_sorted(), "never back to an old one");
    assert!(ids.iter().filter(|id| **id == 1).count() > 10, "the first went on past its 30 calls meanwhile");
    assert!(longest < slow, "no sequence waited for a process to start: {longest:?}");
    eventually("the old ones end", || world.ended() == [1, 2, 3]);
    assert_eq!(client.status().failed, 0);
}

/// One that is to take over and can't be started: the one before goes on, and it isn't
/// tried at every sequence.
#[test]
fn without_a_fresh_process_the_one_before_goes_on() {
    let world = World::new();
    let client = world.client(Limits { calls: 2, ..limits() });
    client.warm_up();
    *world.start.lock().unwrap() = How { fails: Some("no memory"), ..How::default() };
    for _ in 0..50 {
        assert_eq!(bytes(client.run(CARD, 0, &[read(1), read(2)]).unwrap()), [1, 2]);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(world.ran().iter().all(|(id, _)| *id == 1));
    assert_eq!(world.started(), 2, "tried once, then a pause");
}

/// A call that never comes back: the caller has its error in time, the process is
/// ended, and nothing goes to the card before that process is really gone. The
/// sequence isn't repeated.
#[test]
fn a_process_that_hangs_is_replaced_once_it_is_gone() {
    let world = World::new();
    let answer = Duration::from_millis(600);
    let client = world.client(Limits { answer, ..limits() });
    client.warm_up();
    let began = Instant::now();
    let write = Op::WriteBlockData { addr: ADDR, cmd: 3, data: vec![1, 2, 3] };
    let failure = client.run(CARD, 0, &[read(HANG), write.clone()]).unwrap_err();
    assert!(matches!(&failure, Failure::Io(why) if why.contains("didn't answer within")), "{failure:?}");
    assert!(began.elapsed() < answer * 3, "{:?}", began.elapsed());
    assert_eq!(world.ended(), [1]);
    // Its call is in the driver still.
    let failure = client.run(CARD, 0, &[read(1)]).unwrap_err();
    assert!(matches!(&failure, Failure::Io(why) if why.contains("can't be ended yet")), "{failure:?}");
    assert_eq!((world.ran().len(), world.started()), (1, 1), "nothing sent, nothing started");
    // Now the call comes back, and the process is gone.
    world.stuck.store(false, Ordering::SeqCst);
    eventually("a fresh process answers", || client.run(CARD, 0, &[read(9)]).is_ok_and(|r| bytes(r) == [9]));
    let ran = world.ran();
    assert_eq!(ran[0], (1, vec![read(HANG), write]));
    assert!(ran[1..].iter().all(|(id, ops)| *id == 2 && *ops == [read(9)]), "{ran:?}");
    assert_eq!(client.status().failed, 1);
}

/// One that dies in the middle of a sequence: an error at once, not repeated, and the
/// next sequence has a fresh process.
#[test]
fn a_process_that_dies_is_replaced() {
    let world = World::new();
    let client = world.client(limits());
    let began = Instant::now();
    let failure = client.run(CARD, 0, &[read(DIE)]).unwrap_err();
    assert!(matches!(failure, Failure::Io(_)), "{failure:?}");
    assert!(began.elapsed() < PLENTY / 2, "without waiting for the time limit");
    assert_eq!(bytes(client.run(CARD, 0, &[read(4)]).unwrap()), [4]);
    assert_eq!(world.ran(), [(1, vec![read(DIE)]), (2, vec![read(4)])]);
}

/// One that ended while nobody asked it anything: the next sequence doesn't notice.
#[test]
fn a_process_that_ended_between_two_sequences_is_not_noticed() {
    let world = World::new();
    let client = world.client(limits());
    assert!(client.run(CARD, 0, &[read(1)]).is_ok());
    world.ended.lock().unwrap().push(1);
    assert_eq!(bytes(client.run(CARD, 0, &[read(2)]).unwrap()), [2]);
    assert_eq!(world.ran(), [(1, vec![read(1)]), (2, vec![read(2)])]);
}

/// NVIDIA's driver restarted: the bus is lost with the driver's reason, as without a
/// process in between, and the card is opened again on fresh handles.
#[test]
fn stale_handles_go_with_their_process() {
    let world = World::new();
    let client = world.client(limits());
    let mut bus = Remote { client: Arc::clone(&client), card: CARD, label: "card".into(), speed: 0, lost: None };
    assert!(matches!(bus.execute(&read(LOST)), Err(DeviceError::Disconnected)));
    assert_eq!(bus.lost_because().as_deref(), Some("the driver restarted"));
    assert_eq!(world.ended(), [1]);
    assert_eq!(bus.execute(&read(6)).unwrap(), Reply::Byte(6));
    assert_eq!(world.started(), 2);
    assert_eq!(client.status().failed, 0, "nothing wrong with the process");
}

/// One that never works: the reason reaches the user, and it isn't started for every
/// sequence.
#[test]
fn a_process_that_does_not_start_is_not_tried_at_every_sequence() {
    let another = String::from_utf8(line(&Hello { version: "0.0.1".into(), ..Hello::new(None) })).unwrap();
    let trouble = String::from_utf8(line(&Hello::new(Some("nvapi64.dll not found".into())))).unwrap();
    for (how, says) in [
        (How { fails: Some("Windows is ending the session"), ..How::default() }, "Windows is ending the session"),
        (How { says: Some("Segmentation fault\n".into()), ..How::default() }, "isn't one of Candela's"),
        (How { says: Some(another), ..How::default() }, "another version's (0.0.1"),
        (How { says: Some(trouble), ..How::default() }, "nvapi64.dll not found"),
    ] {
        let world = World::new();
        *world.start.lock().unwrap() = how;
        let client = world.client(limits());
        for _ in 0..30 {
            let failure = client.run(CARD, 0, &[read(1)]).unwrap_err();
            assert!(matches!(&failure, Failure::Io(why) if why.contains(says)), "{failure:?}");
        }
        assert!(world.started() <= 3, "{} starts", world.started());
        assert!(world.ran().is_empty());
        // It works again after the pause.
        *world.start.lock().unwrap() = How::default();
        eventually("it works again", || client.run(CARD, 0, &[read(1)]).is_ok());
    }
}

/// One that takes too long to start is given up, without a caller waiting longer than
/// for an answer.
#[test]
fn a_process_that_is_slow_to_start_holds_nobody_up() {
    let world = World::new();
    *world.start.lock().unwrap() = How { slow: Some(Duration::from_millis(500)), ..How::default() };
    let client = world.client(Limits { answer: Duration::from_millis(100), ..limits() });
    let failure = client.run(CARD, 0, &[read(1)]).unwrap_err();
    assert_eq!(failure, Failure::Timeout);
    eventually("the same process answers", || client.run(CARD, 0, &[read(1)]).is_ok());
    assert_eq!(world.started(), 1);

    let world = World::new();
    *world.start.lock().unwrap() = How { slow: Some(PLENTY), ..How::default() };
    let client = world.client(Limits { start: Duration::from_millis(50), ..limits() });
    // (The wait begins a moment before the process does, so it can end a moment before
    // the process's time is over: the next caller gives it up then.)
    eventually("it is given up", || {
        client.warm_up();
        client.status().failed == 1
    });
    assert_eq!((world.started(), world.ended()), (1, vec![1]));
}

/// The service's end, and the last card's port closing.
#[test]
fn it_ends_with_the_service_and_with_its_last_user() {
    let world = World::new();
    let client = world.client(limits());
    assert!(client.run(CARD, 0, &[read(1)]).is_ok());
    client.end(PLENTY);
    assert_eq!(world.ended(), [1]);
    assert!(client.run(CARD, 0, &[read(1)]).is_err());
    client.warm_up();
    assert_eq!(world.started(), 1, "none is started after");

    let world = World::new();
    let client = world.client(limits());
    assert!(client.run(CARD, 0, &[read(1)]).is_ok());
    drop(client);
    assert_eq!(world.ended(), [1]);
}

/// The process's side: a closed stdin ends it, though a call hangs in the driver.
#[test]
fn a_closed_stdin_ends_it_even_while_a_call_hangs() {
    let world = World::new();
    let (requests, mut to) = std::io::pipe().unwrap();
    let (_from, out) = std::io::pipe().unwrap();
    let (closed, end) = mpsc::channel();
    let out = Arc::new(Mutex::new(Some(out)));
    let cards = FakeCards { world: world.clone(), id: 1, out: Arc::clone(&out) };
    std::thread::spawn(move || {
        helper::serve(BufReader::new(requests), Out(out), || Ok(cards), move || {
            let _ = closed.send(());
        });
    });
    to.write_all(&line(&Request { id: 1, card: CARD, speed: 0, ops: vec![read(HANG)] })).unwrap();
    eventually("the call hangs", || world.stuck.load(Ordering::SeqCst));
    assert!(end.try_recv().is_err());
    drop(to);
    end.recv_timeout(PLENTY).expect("it ends");
    world.stuck.store(false, Ordering::SeqCst);
}

/// What the service would never send: refused before anything of it goes out.
#[test]
fn a_sequence_with_a_wrong_transaction_does_not_start() {
    let world = World::new();
    let client = world.client(limits());
    let failure = client.run(CARD, 0, &[read(1), Op::I2cRead { addr: 0x80, len: 1 }]).unwrap_err();
    assert!(matches!(failure, Failure::Protocol(_)), "{failure:?}");
    assert!(world.ran().is_empty());
}

/// A whole ENE card behind it, as the service opens it: its lighting goes on over
/// processes that take over and one that dies, each sequence starts with its register
/// address, and nothing ever saves to the card's flash.
#[test]
fn an_ene_card_stays_lit_over_new_processes() {
    let mut cfg = [0u8; 64];
    cfg[3] = 22;
    cfg[0x1B] = 0x8B;
    let ene = SimEne::new("AUMA0-E6K5-1113", &cfg);
    let world = World::new();
    world.card.attach(ADDR, ene.clone());
    let client = world.client(Limits { calls: 60, ..limits() });
    let remote = Remote { client: Arc::clone(&client), card: CARD, label: "NVAPI GPU 0".into(), speed: 0, lost: None };
    let locked = crate::ports::Locked::for_sequences(remote, "test:card-bus-ene");
    let bus = crate::bus::SharedBus::spawn(Box::new(locked), &[ADDR]).unwrap();
    let model = crate::ene::find_gpu(&CARD.ids.unwrap()).unwrap();
    let card = crate::ene::GpuCard { model, key: "pci-01:00.0".into(), location: "NVAPI GPU 0".into() };
    let mut dev = crate::ene::open(bus, &card, &[]).unwrap();
    dev.start().unwrap();
    let mut errors = 0;
    for n in 0..30u8 {
        if n == 15 {
            // Ended by somebody (the Task Manager).
            let id = client.status().process;
            world.ended.lock().unwrap().push(id);
        }
        let color = Rgb::new(n, 0xAA, 200 - n);
        errors += usize::from(dev.write_frame(&[color; 22]).is_err());
        // (Red, blue, green; 0xAA goes out one brighter.)
        assert_eq!((ene.reg(0x8100), ene.reg(0x8101), ene.reg(0x8102)), (n, 200 - n, 0xAB));
        assert_eq!(ene.reg(0x8100 + 3 * 21), n, "the last LED too");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(errors, 0);
    assert!(client.status().processes >= 3, "{:?}", client.status());
    dev.stop().unwrap();
    for (_, ops) in world.ran() {
        if ops.iter().any(Op::is_write) {
            assert!(matches!(ops[0], Op::WriteWordData { cmd: 0, .. }) && ops.len() >= 2, "{ops:?}");
        }
        assert!(!ops.iter().any(|op| matches!(op, Op::WriteByteData { value: 0xAA, .. })), "{ops:?}");
    }
}

/// Real processes: their pipes, their end, and one that never answers.
#[cfg(unix)]
#[test]
fn a_real_process_is_started_and_ended() {
    let hello = String::from_utf8(line(&Hello::new(None))).unwrap();
    let sh = |script: String| {
        let launch: Launch = Arc::new(move || start::start(std::path::Path::new("/bin/sh"), &["-c", &script]));
        launch
    };
    // Says hello, takes a request and says nothing more.
    let mute = sh(format!("echo '{}'; read request; exec sleep 60", hello.trim()));
    let client = Client::new(mute, Limits { answer: Duration::from_millis(500), ..limits() });
    client.warm_up();
    let id = client.status().process;
    let runs = || std::fs::read_to_string(format!("/proc/{id}/stat")).is_ok_and(|s| !s.contains(") Z "));
    assert!(runs());
    assert!(matches!(client.run(CARD, 0, &[read(1)]), Err(Failure::Io(why)) if why.contains("didn't answer")));
    eventually("it is ended", || !runs());

    let missing: Launch = Arc::new(|| start::start(std::path::Path::new("/nowhere/candela"), &[ARG]));
    let client = Client::new(missing, limits());
    assert!(matches!(client.run(CARD, 0, &[read(1)]), Err(Failure::Io(why)) if why.contains("can't be started")));
}
