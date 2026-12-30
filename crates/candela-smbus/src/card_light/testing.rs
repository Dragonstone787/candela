//! Stand-ins for graphics cards, and what every driver with own effects has to pass on
//! one: [`check_own_effects`], [`check_random_runs`] and, for a card that keeps every
//! change, [`check_a_session`].

use super::{Card, CardLight};
use crate::bus::{Op, Reply, SharedBus};
use crate::mock::{MockBus, SimDevice};
use candela_core::noise::Rng;
use candela_core::{Device, DeviceError, DeviceResult, OwnEffect, OwnKind, OwnPlay, Rgb};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const RED: Rgb = Rgb::new(0xFF, 0, 0);
pub const BLUE: Rgb = Rgb::new(0, 0, 0xFF);

/// A chip that answers reads of a register with what a test put there (zeros
/// otherwise) and acknowledges every write without keeping it.
#[derive(Clone, Default)]
pub struct Registers(Arc<Mutex<BTreeMap<u8, Vec<u8>>>>);

impl Registers {
    pub fn set(&self, register: u8, value: &[u8]) {
        self.0.lock().unwrap().insert(register, value.to_vec());
    }

    fn get(&self, register: u8, len: usize) -> Vec<u8> {
        let mut value = self
            .0
            .lock()
            .unwrap()
            .get(&register)
            .cloned()
            .unwrap_or_default();
        value.resize(len, 0);
        value
    }
}

impl SimDevice for Registers {
    fn handle(&mut self, op: &Op) -> DeviceResult<Reply> {
        Ok(match *op {
            Op::ReadByteData { cmd, .. } => Reply::Byte(self.get(cmd, 1)[0]),
            Op::ReadI2cBlock { cmd, len, .. } => Reply::Block(self.get(cmd, len)),
            _ => Reply::Done,
        })
    }
}

/// What a stand-in shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Shows {
    /// `None` for still colours.
    pub own: Option<OwnKind>,
    pub colours: Vec<Rgb>,
    /// Its bytes for the speed, the brightness and the direction.
    pub how: Vec<u8>,
}

/// A card that keeps and shows what it is told, built after the description.
pub trait StandIn: Send {
    /// Does what a transfer asks for. An error for one that no such card may get.
    fn take(&mut self, op: &Op) -> Result<Reply, String>;

    /// `None` for whatever Candela never asks for, or is only half told.
    fn shows(&self) -> Option<Shows>;

    /// The changes it was told so far: each is one that it may keep.
    fn changes(&self) -> usize;

    /// How many parts of a change such a card may be told twice after an error, because
    /// it can't tell which it has.
    fn unsure(&self) -> usize {
        0
    }

    /// Another program gives it some other lighting.
    fn spoil(&mut self, random: &mut Rng);
}

/// What becomes of a transfer.
#[derive(Clone, Copy, PartialEq)]
pub enum Luck {
    Arrives,
    GetsLost,
    /// It arrives, but the answer gets lost.
    Unheard,
}

type Open = fn(&SharedBus, &'static Card, &str, &str) -> Result<CardLight, String>;

/// The stand-in with what happened to it.
struct Inside {
    card: Box<dyn StandIn>,
    luck: Box<dyn FnMut() -> Luck + Send>,
    /// The transfers that no such card may get.
    forbidden: Vec<String>,
}

/// A driver's device with a stand-in for its card.
pub struct Rig {
    pub mock: MockBus,
    pub dev: CardLight,
    bus: SharedBus,
    card: &'static Card,
    open: Open,
    inside: Arc<Mutex<Inside>>,
}

/// Something a card is asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Still(Vec<Rgb>),
    Own(OwnPlay),
}

impl Rig {
    pub fn new(card: &'static Card, stand_in: impl StandIn + 'static, open: Open) -> Self {
        let mock = MockBus::new("port");
        let inside = Arc::new(Mutex::new(Inside {
            card: Box::new(stand_in),
            luck: Box::new(|| Luck::Arrives),
            forbidden: Vec::new(),
        }));
        let shared = Arc::clone(&inside);
        mock.attach(card.address, move |op: &Op| {
            let inside = &mut *shared.lock().unwrap();
            let luck = (inside.luck)();
            if luck == Luck::GetsLost {
                return Err(DeviceError::Io("no acknowledge".into()));
            }
            match inside.card.take(op) {
                Ok(_) if luck == Luck::Unheard => Err(DeviceError::Io("no acknowledge".into())),
                Ok(reply) => Ok(reply),
                Err(why) => {
                    inside.forbidden.push(format!("{op:02X?}: {why}"));
                    Err(DeviceError::Unsupported(why))
                }
            }
        });
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[card.address]).unwrap();
        let dev = Self::opened(&bus, card, open);
        Self {
            mock,
            dev,
            bus,
            card,
            open,
            inside,
        }
    }

    fn opened(bus: &SharedBus, card: &'static Card, open: Open) -> CardLight {
        let mut dev = open(bus, card, "pci-01:00.0", "port").unwrap();
        // Only what comes in which order counts here.
        dev.link.gap = Duration::ZERO;
        dev
    }

    /// The service was closed and is started again.
    pub fn reopen(&mut self) {
        self.dev.stop().unwrap();
        self.dev = Self::opened(&self.bus, self.card, self.open);
        self.dev.start().unwrap();
    }

    pub fn ask(&mut self, ask: &Ask) -> DeviceResult<()> {
        match ask {
            Ask::Still(colours) => self.dev.write_frame(colours),
            Ask::Own(play) => self.dev.play_own(play),
        }
    }

    pub fn shows(&self) -> Option<Shows> {
        self.inside.lock().unwrap().card.shows()
    }

    pub fn changes(&self) -> usize {
        self.inside.lock().unwrap().card.changes()
    }

    pub fn luck(&self, luck: impl FnMut() -> Luck + Send + 'static) {
        self.inside.lock().unwrap().luck = Box::new(luck);
    }

    /// The transfer after `nth` others has this luck.
    fn unlucky(&self, nth: usize, luck: Luck) {
        let mut left = nth;
        self.luck(move || {
            let now = left == 0;
            left = left.wrapping_sub(1);
            if now { luck } else { Luck::Arrives }
        });
    }

    /// Another program that lights such cards was started, or closed.
    pub fn another_program(&mut self, runs: bool) {
        let names = if runs {
            vec!["OpenRGB.exe"]
        } else {
            Vec::new()
        };
        self.dev.running = Box::new(move || names.iter().map(|name| name.to_string()).collect());
        self.dev.looked = None;
    }

    pub fn spoil(&self, random: &mut Rng) {
        self.inside.lock().unwrap().card.spoil(random);
    }

    /// Nothing came that no such card may get.
    pub fn assert_clean(&self) {
        assert_eq!(self.inside.lock().unwrap().forbidden, [""; 0]);
    }

    pub fn still(&self, c: Rgb) -> Ask {
        Ask::Still(vec![c; self.dev.total_leds()])
    }
}

/// The effect as Candela usually plays it, in as many colours as it takes.
pub fn usual(effect: &OwnEffect) -> OwnPlay {
    let colours = [RED, BLUE, Rgb::new(0x10, 0x20, 0x30), Rgb::WHITE];
    OwnPlay {
        id: effect.id.clone(),
        colours: colours[..effect.colours].to_vec(),
        round: match effect.kind {
            OwnKind::Cycle => 10.0,
            OwnKind::Twinkle => 2.4,
            _ => 4.0,
        },
        reverse: false,
        brightness: 1.0,
    }
}

/// What a card shows that had some other lighting when Candela started and was told
/// nothing but this since, and what went out for it.
fn first(rig: &mut Rig, ask: &Ask) -> (Shows, Vec<Op>) {
    rig.dev.stop().unwrap();
    rig.spoil(&mut Rng::new(3));
    rig.dev.start().unwrap();
    rig.mock.take_log();
    rig.ask(ask).unwrap();
    rig.assert_clean();
    let shows = rig.shows().unwrap_or_else(|| panic!("{ask:?} shows"));
    (shows, rig.mock.take_log())
}

/// Every effect of its own is what it is listed as; it shows after a colour, after every
/// other effect, after a transfer that failed and once another program is closed; and
/// what the card shows already goes out never. `reverses`: the effects with two
/// directions; `one_pace`: those that know no speed.
pub fn check_own_effects(mut rig: Rig, reverses: &[OwnKind], one_pace: &[OwnKind]) {
    let effects = rig.dev.own_effects();
    assert!(!effects.is_empty());
    for effect in &effects {
        let kind = effect.kind;
        let same_kind = effects.iter().filter(|e| e.kind == kind);
        assert_eq!(same_kind.count(), 1, "one of each");
        let mut with = |change: fn(&mut OwnPlay)| {
            let mut play = usual(effect);
            change(&mut play);
            first(&mut rig, &Ask::Own(play)).0
        };
        let shows = with(|_| {});
        assert_eq!(shows.own, Some(kind));
        assert_eq!(shows.colours.is_empty(), effect.colours == 0, "{kind:?}");
        assert_eq!(with(|p| p.brightness = 0.5) != shows, effect.dims);
        let dark = with(|p| p.brightness = 0.001);
        assert_eq!(dark.own, Some(kind));
        assert_eq!(
            with(|p| p.reverse = true) != shows,
            reverses.contains(&kind)
        );
        let (slow, fast) = (with(|p| p.round = 3600.0), with(|p| p.round = 0.05));
        assert_eq!(slow != fast, !one_pace.contains(&kind), "{kind:?}");
    }

    let mut asks: Vec<Ask> = effects.iter().map(|e| Ask::Own(usual(e))).collect();
    asks.extend([rig.still(RED), rig.still(BLUE)]);
    let wanted: Vec<_> = asks.iter().map(|ask| first(&mut rig, ask)).collect();
    rig.dev.start().unwrap();
    let white = rig.still(Rgb::WHITE);
    let keeps = rig.dev.lighting.keeps_every_change();
    let unsure = rig.inside.lock().unwrap().card.unsure();
    for from in &asks {
        for (to, (shows, everything)) in asks.iter().zip(&wanted) {
            if from == to {
                continue;
            }
            let step = format!("{from:?}, then {to:?}");
            // An effect without colours may leave the earlier ones on the card, so what
            // came before it is the same each time.
            rig.ask(&white).unwrap();
            rig.ask(from).unwrap();
            let before = rig.changes();
            rig.mock.take_log();
            rig.ask(to).unwrap();
            assert_eq!(rig.shows().as_ref(), Some(shows), "{step}");
            let whole = rig.changes() - before;
            assert!(whole > 0);
            let transfers = rig.mock.log().len();

            // Once more, and at a pace that comes to the same.
            rig.mock.take_log();
            rig.ask(to).unwrap();
            if let Ask::Own(play) = to {
                let round = play.round * 1.0001;
                rig.ask(&Ask::Own(OwnPlay {
                    round,
                    ..play.clone()
                }))
                .unwrap();
            }
            assert_eq!(rig.mock.take_log(), [], "{step}");

            // Every transfer of the change fails once.
            for luck in [Luck::GetsLost, Luck::Unheard] {
                for nth in 0..transfers {
                    rig.ask(&white).unwrap();
                    rig.ask(from).unwrap();
                    let before = rig.changes();
                    rig.unlucky(nth, luck);
                    let failed = rig.ask(to).is_err();
                    rig.luck(|| Luck::Arrives);
                    rig.mock.take_log();
                    rig.ask(to).unwrap();
                    assert_eq!(rig.shows().as_ref(), Some(shows), "{step}, {nth} failed");
                    if !keeps {
                        assert!(failed, "{step}, {nth}");
                        assert_eq!(rig.mock.take_log(), *everything, "{step}");
                    } else if failed {
                        // Not so when only the look at what the card has failed: then
                        // all of it goes out.
                        let again = (rig.changes() - before).saturating_sub(whole);
                        assert!(again <= unsure, "{step}: {again} told twice");
                    }
                }
            }

            // Another program lights the card for a while.
            rig.ask(from).unwrap();
            rig.mock.take_log();
            rig.another_program(true);
            assert!(rig.ask(to).is_err());
            assert_eq!(rig.mock.take_log(), [], "{step}");
            rig.spoil(&mut Rng::new(7));
            rig.another_program(false);
            rig.ask(to).unwrap();
            assert_eq!(rig.shows().as_ref(), Some(shows), "{step}, spoilt between");
        }
    }

    // One that the card doesn't have, and one before the start.
    let mut play = usual(&effects[0]);
    play.id = "no-such-effect".into();
    rig.mock.take_log();
    let unknown = rig.dev.play_own(&play);
    assert!(matches!(unknown, Err(DeviceError::Unsupported(_))));
    rig.dev.stop().unwrap();
    assert!(rig.dev.play_own(&usual(&effects[0])).is_err());
    assert_eq!(rig.mock.take_log(), [], "nothing at stop either");
    rig.assert_clean();
}

/// A card that keeps every change is asked for one lighting after the other, from red
/// on. Each is told once, in so many parts, and nothing goes out when the card is opened,
/// started or stopped, or shows it already.
pub fn check_a_session(mut rig: Rig, asks: &[(Ask, usize)]) {
    rig.dev.start().unwrap();
    rig.ask(&rig.still(RED)).unwrap();
    let mut told = rig.changes();
    rig.reopen();
    rig.ask(&rig.still(RED)).unwrap();
    assert_eq!(rig.changes(), told, "opened while it shows red");
    for (ask, changes) in asks {
        told += changes;
        rig.ask(ask).unwrap();
        assert_eq!(rig.changes(), told, "{ask:?}: in {changes} parts");
        let shows = rig.shows();
        assert!(shows.is_some(), "{ask:?}");
        rig.ask(ask).unwrap();
        // Started again without being opened, as after sleep.
        rig.dev.stop().unwrap();
        rig.dev.start().unwrap();
        rig.ask(ask).unwrap();
        rig.reopen();
        rig.ask(ask).unwrap();
        assert_eq!(rig.changes(), told, "{ask:?}: told once");
        assert_eq!(rig.shows(), shows);
    }
    rig.dev.stop().unwrap();
    assert_eq!(rig.changes(), told, "nothing at stop");
    // Another program came and went, and nobody noticed.
    let ask = &asks[0].0;
    let (shows, _) = first(&mut rig, ask);
    rig.ask(&asks[1].0).unwrap();
    rig.spoil(&mut Rng::new(11));
    rig.ask(ask).unwrap();
    assert_eq!(rig.shows(), Some(shows), "after an unnoticed change");
    rig.assert_clean();
}

fn one_of(random: &mut Rng, n: usize) -> usize {
    (random.next_u64() >> 33) as usize % n
}

fn any_ask(rig: &Rig, random: &mut Rng) -> Ask {
    // Few colours, so that some come twice.
    fn colour(random: &mut Rng) -> Rgb {
        [
            Rgb::BLACK,
            RED,
            BLUE,
            Rgb::WHITE,
            Rgb::new(0x10, 0x20, 0x30),
            Rgb::new(0xAA, 0x01, 0xFE),
        ][one_of(random, 6)]
    }
    let effects = rig.dev.own_effects();
    if effects.is_empty() || one_of(random, 2) == 0 {
        let c = colour(random);
        let alike = one_of(random, 2) == 0;
        let leds = 0..rig.dev.total_leds();
        return Ask::Still(
            leds.map(|_| if alike { c } else { colour(random) })
                .collect(),
        );
    }
    let effect = &effects[one_of(random, effects.len())];
    let many = match effect.colours {
        0 => 0,
        most => 1 + one_of(random, most),
    };
    Ask::Own(OwnPlay {
        id: effect.id.clone(),
        colours: (0..many).map(|_| colour(random)).collect(),
        // 0.05 to 3600 seconds, each doubling as likely as the next.
        round: 0.05 * 72000_f32.powf(random.next_f32()),
        reverse: one_of(random, 2) == 0,
        brightness: [1.0, 0.8, 0.5, 0.01][one_of(random, 4)],
    })
}

/// Colours, effects, failed transfers, other programs and restarts in any order: whenever
/// the driver says that a card shows what it was asked for, it does, and in the end it
/// shows what it was asked for last. Each card runs by itself.
pub fn check_random_runs<T: Copy + Send>(
    cards: impl IntoIterator<Item = T>,
    new: impl Fn(T) -> Rig + Sync,
) {
    std::thread::scope(|runs| {
        for (n, card) in cards.into_iter().enumerate() {
            let new = &new;
            runs.spawn(move || random_run(&|| new(card), n as u64 + 1));
        }
    });
}

fn random_run(new: &dyn Fn() -> Rig, seed: u64) {
    let mut random = Rng::new(seed);
    // The twin is told the same without any trouble.
    let (mut rig, mut twin) = (new(), new());
    rig.dev.start().unwrap();
    twin.dev.start().unwrap();
    let mut wanted = any_ask(&rig, &mut random);
    let mut done = 0;
    for _ in 0..150 {
        match one_of(&mut random, 24) {
            0 => {
                rig.luck(|| Luck::Arrives);
                rig.reopen();
            }
            1 | 2 => {
                // A live card is told something then, which may fail.
                let _ = rig.dev.stop();
                // Tried until it works, as the service does.
                while rig.dev.start().is_err() {}
            }
            3 | 4 => {
                let mut dice = Rng::new(random.next_u64());
                rig.luck(move || match one_of(&mut dice, 12) {
                    0 => Luck::GetsLost,
                    1 => Luck::Unheard,
                    _ => Luck::Arrives,
                });
            }
            5..=8 => rig.luck(|| Luck::Arrives),
            9 => {
                rig.another_program(true);
                // It is noticed at a change, so this is one: no other colour is it.
                assert!(rig.ask(&rig.still(Rgb::new(9, 9, 9))).is_err());
                rig.spoil(&mut random);
                rig.another_program(false);
            }
            10 => rig.dev.forget_shown(),
            _ => wanted = any_ask(&rig, &mut random),
        }
        if rig.ask(&wanted).is_ok() {
            done += 1;
            twin.ask(&wanted).unwrap();
            let (shows, twins) = (rig.shows(), twin.shows());
            assert!(
                shows.is_some() && shows == twins,
                "{seed}: {wanted:?}: {shows:02X?}, not {twins:02X?}"
            );
        }
    }
    assert!(done > 50, "{done}");
    rig.luck(|| Luck::Arrives);
    rig.ask(&wanted).unwrap();
    let last = first(&mut new(), &wanted).0;
    assert_eq!(rig.shows(), Some(last), "{seed}: in the end");
    rig.assert_clean();
    twin.assert_clean();
}
