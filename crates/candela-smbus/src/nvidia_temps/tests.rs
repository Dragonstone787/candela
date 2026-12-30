use super::*;
use std::collections::VecDeque;
use std::path::PathBuf;

type Journal = Arc<Mutex<Vec<String>>>;

/// What the fake module answers: cells, or an HRESULT.
#[derive(Clone)]
struct Registers {
    thermal: Arc<Mutex<Result<Vec<u64>, u32>>>,
    memory: Arc<Mutex<Result<Vec<u64>, u32>>>,
}

/// The module's "no sensor here", as a cell holds it.
const NONE: u64 = i32::MIN as u32 as u64;

/// A thermal answer with this hot spot.
fn thermal(c: f64) -> Vec<u64> {
    let mut out = vec![0; THERMAL_OUT];
    out[0] = u64::from(VALID | (c * 256.0) as u32);
    out
}

/// A memory answer with sensors at these places.
fn places(sensors: &[(usize, u64)]) -> Vec<u64> {
    let mut out = vec![NONE; MEMORY_OUT];
    (out[0], out[1]) = (0x1234, 48);
    for &(at, c) in sensors {
        out[MEMORY_FIRST + at] = c;
    }
    out
}

struct FakeModule {
    journal: Journal,
    regs: Registers,
}

impl PawnIoExec for FakeModule {
    fn execute(&mut self, function: &str, input: &[u64], output: &mut [u64]) -> Result<usize, i32> {
        lock(&self.journal).push(format!("{function} {input:?}"));
        let (answer, cells) = match function {
            FN_THERMAL => (lock(&self.regs.thermal).clone(), 6),
            FN_MEMORY => (lock(&self.regs.memory).clone(), 50),
            other => panic!("unexpected function {other}"),
        };
        assert_eq!(output.len(), cells, "{function}");
        let answer = answer.map_err(|code| code as i32)?;
        output[..answer.len()].copy_from_slice(&answer);
        Ok(answer.len())
    }
}

impl Drop for FakeModule {
    fn drop(&mut self) {
        lock(&self.journal).push("close".into());
    }
}

#[derive(Clone)]
struct FakePlatform {
    journal: Journal,
    regs: Registers,
    open_errors: Arc<Mutex<VecDeque<OpenError>>>,
}

impl Platform for FakePlatform {
    type Exec = FakeModule;

    fn open_module(&mut self, file: &str) -> Result<FakeModule, OpenError> {
        lock(&self.journal).push(format!("open {file}"));
        match lock(&self.open_errors).pop_front() {
            Some(e) => Err(e),
            None => Ok(FakeModule { journal: Arc::clone(&self.journal), regs: self.regs.clone() }),
        }
    }
}

const RTX_5090: &str = "NVIDIA GeForce RTX 5090";
const RTX_4090: &str = "NVIDIA GeForce RTX 4090";
const RTX_3090: &str = "NVIDIA GeForce RTX 3090";
const SLOT: Location = Location { bus: 1, device: 0, function: 0 };

/// Cards of a fake system, with a clock the test turns.
struct Rig {
    platform: FakePlatform,
    cards: Cards<FakePlatform>,
    paused: &'static AtomicBool,
    now: Instant,
}

impl Rig {
    fn new() -> Self {
        Self {
            platform: FakePlatform {
                journal: Arc::default(),
                regs: Registers {
                    thermal: Arc::new(Mutex::new(Ok(thermal(71.5)))),
                    memory: Arc::new(Mutex::new(Ok(places(&[(0, 60), (3, 62), (40, 58)])))),
                },
                open_errors: Arc::default(),
            },
            cards: Cards::new(),
            paused: Box::leak(Box::default()),
            now: Instant::now(),
        }
    }

    fn card(&self, name: &str) -> Arc<Card<FakePlatform>> {
        self.cards.card(SLOT, name, self.platform.clone(), self.paused).unwrap()
    }

    fn after(&mut self, seconds: f64) -> Instant {
        self.now += Duration::from_secs_f64(seconds);
        self.now
    }

    fn events(&self) -> Vec<String> {
        std::mem::take(&mut *lock(&self.platform.journal))
    }

    fn fail_open(&self, e: OpenError) {
        lock(&self.platform.open_errors).push_back(e);
    }
}

fn why(a: &Answer) -> Option<&'static str> {
    a.note.as_ref().map(|n| n.why.code())
}

#[test]
fn an_rtx_50_gives_its_hot_spot_and_every_memory_sensor_by_its_place() {
    let mut rig = Rig::new();
    let card = rig.card(RTX_5090);
    assert!(rig.events().is_empty(), "nothing opens before somebody reads");
    let a = card.read_at(rig.now);
    assert_eq!(a.temps.hotspot_c, Some(71.5));
    let sensor = |id, c| MemorySensor { id, c };
    assert_eq!(a.temps.memory, [sensor(0, 60.0), sensor(3, 62.0), sensor(40, 58.0)]);
    assert_eq!((a.temps.memory_c(), a.note), (Some(62.0), None));
    assert_eq!(
        rig.events(),
        [
            "open Nvidia.bin",
            "ioctl_read_thermal_registers [1, 0, 0]",
            "ioctl_read_memory_temperatures [1, 0, 0]"
        ]
    );
    // The module stays open.
    card.read_at(rig.after(1.0));
    assert_eq!(rig.events().len(), 2);
}

#[test]
fn rtx_30_and_40_cards_are_asked_for_their_memory_only_and_others_for_nothing() {
    let rig = Rig::new();
    for name in [RTX_4090, RTX_3090] {
        let a = rig.card(name).read_at(rig.now);
        assert_eq!((a.temps.hotspot_c, a.temps.memory_c()), (None, Some(62.0)), "{name}");
        assert_eq!(rig.events(), ["open Nvidia.bin", "ioctl_read_memory_temperatures [1, 0, 0]", "close"]);
    }
    for (name, chips) in [
        ("NVIDIA RTX PRO 6000 Blackwell Workstation Edition", Some(Chips::Blackwell)),
        ("NVIDIA GeForce RTX 5070 Ti Laptop GPU", Some(Chips::Blackwell)),
        ("NVIDIA RTX 6000 Ada Generation", Some(Chips::Ada)),
        ("NVIDIA RTX A6000", Some(Chips::Ampere)),
        ("NVIDIA GeForce RTX 2080 Ti", None),
        ("NVIDIA GeForce GTX 1080", None),
        ("NVIDIA TITAN RTX", None),
        ("NVIDIA RTX 6090", None),
    ] {
        assert_eq!(Chips::of(name), chips, "{name}");
    }
    assert!(rig.cards.card(SLOT, "NVIDIA GeForce RTX 2080", rig.platform.clone(), rig.paused).is_none());
}

#[test]
fn values_that_cant_be_right_are_no_reading() {
    // Without the valid bit, 0 °C, the "no value" of older interfaces, and a card that
    // has left the bus (every bit set).
    for raw in [71 * 256, VALID, VALID | (255 * 256), u32::MAX] {
        assert_eq!(hotspot(&[u64::from(raw)]), None, "{raw:X}");
    }
    assert_eq!(hotspot(&[]), None);
    assert_eq!(hotspot(&[u64::from(VALID | (130 * 256))]), Some(130.0));
    let read = memory(&places(&[(0, 0), (1, 1), (2, 131), (3, u64::MAX), (4, (-5i64) as u64), (47, 130)]));
    assert_eq!(read.iter().map(|s| (s.id, s.c)).collect::<Vec<_>>(), [(1, 1.0), (47, 130.0)]);
    // An answer that is cut short, or counts more places than it has.
    assert!(memory(&[7]).is_empty());
    let mut odd = places(&[(47, 50)]);
    odd[1] = u64::MAX;
    assert_eq!(memory(&odd).len(), 1);

    let rig = Rig::new();
    *lock(&rig.platform.regs.thermal) = Ok(vec![0; 6]);
    let a = rig.card(RTX_5090).read_at(rig.now);
    assert_eq!((a.temps.hotspot_c, a.temps.memory_c(), why(&a)), (None, Some(62.0), Some("failed")));
}

#[test]
fn a_card_is_read_once_a_second_however_many_ask_and_through_one_handle() {
    let mut rig = Rig::new();
    let (sensors, page) = (rig.card(RTX_5090), rig.card(RTX_5090));
    assert!(Arc::ptr_eq(&sensors, &page));
    let first = sensors.read_at(rig.now);
    rig.events();
    *lock(&rig.platform.regs.thermal) = Ok(thermal(80.0));
    assert_eq!(page.read_at(rig.after(0.5)), first, "the last reading");
    assert!(rig.events().is_empty());
    // A reader every second may come a little early each time, without adding up.
    for _ in 0..20 {
        assert_eq!(sensors.read_at(rig.after(0.499)).temps.hotspot_c, Some(80.0));
        assert_eq!(rig.events().len(), 2);
        page.read_at(rig.after(0.499));
        assert!(rig.events().is_empty());
        rig.after(0.002);
    }
    // The handle closes with its last user.
    drop(sensors);
    assert!(rig.events().is_empty());
    drop(page);
    assert_eq!(rig.events(), ["close"]);
    // Another card gets a handle of its own.
    let one = rig.card(RTX_5090);
    let two = rig.cards.card(Location { bus: 2, ..SLOT }, RTX_5090, rig.platform.clone(), rig.paused).unwrap();
    assert!(!Arc::ptr_eq(&one, &two));
    two.read_at(rig.now);
    assert_eq!(rig.events()[1], "ioctl_read_thermal_registers [2, 0, 0]");
}

#[test]
fn a_game_with_anti_cheat_closes_the_module_at_once_and_reading_goes_on_after_it() {
    let mut rig = Rig::new();
    let card = rig.card(RTX_5090);
    card.read_at(rig.now);
    rig.events();
    rig.paused.store(true, Ordering::SeqCst);
    rig.cards.let_go();
    assert_eq!(rig.events(), ["close"], "without waiting for the next reading");
    let a = card.read_at(rig.after(0.1));
    assert_eq!((a.temps.clone(), why(&a)), (Temps::default(), Some("paused")), "and no old value");
    assert!(rig.events().is_empty());
    rig.paused.store(false, Ordering::SeqCst);
    rig.cards.let_go();
    let a = card.read_at(rig.after(0.1));
    assert_eq!((a.temps.hotspot_c, a.note), (Some(71.5), None));
    assert_eq!(rig.events()[0], "open Nvidia.bin");
}

#[test]
fn without_pawnio_the_values_are_missing_and_the_note_says_why() {
    let mut rig = Rig::new();
    let refused = |code| OpenError::Load { path: PathBuf::from("Nvidia.bin"), code };
    let cases = [
        (OpenError::NotInstalled, "pawnio_missing", "https://pawnio.eu"),
        (refused(0x8007_0241), "pawnio_old", "0x80070241"),
        (OpenError::Open(0x8007_0002), "failed", "0x80070002"),
        (OpenError::ModuleInvalid { path: PathBuf::from("Nvidia.bin") }, "failed", "comes with Candela"),
    ];
    for (error, code, text) in cases {
        let card = rig.card(RTX_5090);
        rig.fail_open(error);
        let a = card.read_at(rig.now);
        assert_eq!((a.temps.clone(), why(&a)), (Temps::default(), Some(code)));
        assert!(a.note.unwrap().message.contains(text), "{text}");
        // PawnIO may be installed meanwhile: tried again after 10 s, then 30 s, not before.
        rig.fail_open(OpenError::NotInstalled);
        rig.events();
        assert_eq!(why(&card.read_at(rig.after(9.0))), Some(code), "still said");
        assert!(rig.events().is_empty());
        assert_eq!(why(&card.read_at(rig.after(1.1))), Some("pawnio_missing"));
        assert_eq!(rig.events(), ["open Nvidia.bin"]);
        card.read_at(rig.after(29.0));
        assert!(rig.events().is_empty());
        let a = card.read_at(rig.after(1.5));
        assert_eq!((a.temps.hotspot_c, a.note), (Some(71.5), None));
        drop(card);
        rig.events();
    }
    // Rights and hardware don't change while Candela runs: not tried again, not even
    // after a pause.
    for error in [OpenError::NotElevated, refused(E_NOT_SUPPORTED)] {
        let card = rig.card(RTX_5090);
        rig.fail_open(error);
        let first = card.read_at(rig.now);
        assert!(matches!(why(&first), Some("no_rights" | "failed")));
        rig.events();
        rig.paused.store(true, Ordering::SeqCst);
        assert_eq!(why(&card.read_at(rig.after(60.0))), Some("paused"));
        rig.paused.store(false, Ordering::SeqCst);
        assert_eq!(card.read_at(rig.after(600.0)), first);
        assert!(rig.events().is_empty());
    }
}

#[test]
fn an_rtx_30_says_nothing_since_nvapi_gives_what_it_has() {
    let rig = Rig::new();
    rig.fail_open(OpenError::NotInstalled);
    assert_eq!(rig.card(RTX_3090).read_at(rig.now), Answer::default());
}

#[test]
fn one_value_that_fails_doesnt_take_the_other_with_it() {
    let mut rig = Rig::new();
    let card = rig.card(RTX_5090);
    // A refusal is asked about again after 10 s, 30 s, then every minute: the card may
    // only have been off the bus.
    *lock(&rig.platform.regs.thermal) = Err(E_NOT_SUPPORTED);
    for _ in 0..160 {
        let a = card.read_at(rig.after(1.0));
        assert_eq!((a.temps.hotspot_c, a.temps.memory_c(), why(&a)), (None, Some(62.0), Some("failed")));
    }
    let asked = rig.events();
    assert_eq!(asked.iter().filter(|e| e.starts_with(FN_THERMAL)).count(), 4);
    assert_eq!(asked.iter().filter(|e| e.starts_with("open")).count(), 1);
    // Then the memory fails too: the module closes, and is opened afresh with the next
    // reading, then after the wait.
    *lock(&rig.platform.regs.memory) = Err(0x8007_001F);
    let a = card.read_at(rig.after(1.0));
    assert_eq!((a.temps, rig.events().last().map(String::as_str)), (Temps::default(), Some("close")));
    card.read_at(rig.after(1.0));
    let asked = rig.events();
    assert_eq!((asked[0].as_str(), asked.last().map(String::as_str)), ("open Nvidia.bin", Some("close")));
    *lock(&rig.platform.regs.memory) = Ok(places(&[(5, 44)]));
    card.read_at(rig.after(5.0));
    assert!(rig.events().is_empty());
    assert_eq!(card.read_at(rig.after(5.0)).temps.memory_c(), Some(44.0));
    assert_eq!(rig.events()[0], "open Nvidia.bin");
}

#[test]
fn a_card_that_stops_answering_leaves_no_old_value() {
    let mut rig = Rig::new();
    let card = rig.card(RTX_4090);
    assert_eq!(card.read_at(rig.now).temps.memory_c(), Some(62.0));
    *lock(&rig.platform.regs.memory) = Ok(places(&[]));
    let a = card.read_at(rig.after(1.0));
    assert_eq!((a.temps.memory_c(), why(&a)), (None, Some("failed")));
}

#[test]
fn a_single_failed_reading_costs_one_second() {
    let mut rig = Rig::new();
    let card = rig.card(RTX_4090);
    assert_eq!(card.read_at(rig.now).temps.memory_c(), Some(62.0));
    let good = std::mem::replace(&mut *lock(&rig.platform.regs.memory), Err(0x8007_001F));
    assert_eq!(card.read_at(rig.after(1.0)).temps.memory_c(), None);
    *lock(&rig.platform.regs.memory) = good;
    let a = card.read_at(rig.after(1.0));
    assert_eq!((a.temps.memory_c(), a.note), (Some(62.0), None));
}
