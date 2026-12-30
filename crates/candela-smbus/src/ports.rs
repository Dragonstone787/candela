//! One lock per graphics card I²C port in this process.
//!
//! An ASUS ROG Astral card has two chips on the same port: the ENE lighting
//! controller at 0x67 ([`crate::ene`]) and the Power Detector+ chip at 0x2B
//! ([`crate::asus_power`]). Each driver has a [`SharedBus`](crate::bus::SharedBus)
//! of its own; wrapping both backends in [`Locked`] with the same key makes their
//! transactions take turns, so one never starts while the other's is on the wire.
//!
//! The lock is per transaction. That is enough here: the chips have different
//! addresses, and each transaction (a register address, a repeated start and the
//! data) is one call into the driver, so another chip's transaction in between
//! changes nothing for either.
//!
//! A controller whose commands are several transactions ([`crate::ene`],
//! [`crate::gigabyte_gpu`]) holds the lock for the whole command instead
//! ([`Locked::for_sequences`]).
//!
//! Other programs can't see this lock. On Windows the hardware tools agree on a
//! named mutex per maker instead ([`NVIDIA_MUTEX`], [`AMD_MUTEX`]); a port given it
//! ([`Locked::sharing`]) takes it inside its own lock, for as long as it holds that.
//! While another program keeps it longer than [`LOCK_TIMEOUT`], nothing is sent and
//! the caller gets a [`Timeout`](candela_core::DeviceError::Timeout) to try again.

use crate::bus::{Bus, Checked, Op, Reply, run_checked};
use crate::pci::PciAddress;
use crate::sysmutex::{LOCK_TIMEOUT, SystemMutex, with_lock};
use candela_core::DeviceResult;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// The mutex hardware tools hold around their use of an NVIDIA card's I²C ports.
pub const NVIDIA_MUTEX: &str = "Global\\Access_NV_I2C";
/// The same for a Radeon card's.
pub const AMD_MUTEX: &str = "Global\\Access_ATI_I2C";

/// The mutex called `name`, for [`Locked::sharing`]. Without it (another program
/// made it out of Candela's reach) the port works as before.
#[cfg(windows)]
pub fn shared_mutex(name: &str) -> Option<Box<dyn SystemMutex>> {
    match crate::sysmutex::NamedMutex::open(name) {
        Ok(mutex) => Some(Box::new(mutex)),
        Err(e) => {
            tracing::warn!("{name}: {e}; Candela uses the graphics card's I2C port without this mutex");
            None
        }
    }
}

/// The locks, by port key. Ports are few (one or two per graphics card), so the
/// map is never pruned.
static PORTS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();

/// The lock of the port named `key`: the same lock for every caller with this key.
pub fn lock_of(key: &str) -> Arc<Mutex<()>> {
    let ports = PORTS.get_or_init(Mutex::default);
    let mut ports = ports.lock().unwrap_or_else(|e| e.into_inner());
    Arc::clone(ports.entry(key.to_string()).or_default())
}

/// How long [`unstick`] waits for a port's lock before it gives up on it: far
/// longer than any one transaction (milliseconds), as long as a bus's deadline.
pub const UNSTICK_PATIENCE: std::time::Duration = crate::bus::DEFAULT_TIMEOUT;

/// Before a port is opened afresh after its bus was lost: when its lock is still
/// held after `patience`, a call into the driver stalled while holding it (its
/// bus thread can't be stopped, and the call may never return), and every new
/// bus on the port would wait behind it. The key then gets a new lock, which
/// whatever opens the port from now on shares; the stalled thread keeps the old
/// one. Anything still using the old lock queued its transactions behind the
/// stalled call, and its bus missed its deadline and is no longer used, so the
/// two locks never guard live transactions side by side. Returns whether the lock
/// was replaced. A process exit (a restart of the service) did the same by
/// starting with no locks at all.
pub fn unstick(key: &str, patience: std::time::Duration) -> bool {
    let old = lock_of(key);
    let deadline = std::time::Instant::now() + patience;
    loop {
        match old.try_lock() {
            Ok(_) | Err(std::sync::TryLockError::Poisoned(_)) => return false,
            Err(std::sync::TryLockError::WouldBlock) => {}
        }
        if std::time::Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let ports = PORTS.get_or_init(Mutex::default);
    let mut ports = ports.lock().unwrap_or_else(|e| e.into_inner());
    // Only the lock waited for: another caller may have replaced it meanwhile.
    if ports.get(key).is_some_and(|l| Arc::ptr_eq(l, &old)) {
        ports.insert(key.to_string(), Arc::default());
        tracing::warn!(
            "{key}: a stalled call still holds this port after {:.1} s; the port is opened afresh with a new lock",
            patience.as_secs_f32()
        );
    }
    true
}

/// The key of an NVIDIA card's I²C port through NVAPI (Windows): by the card's
/// PCI address where NVAPI reports it, else by its NVAPI index.
pub fn nvapi_port_key(address: Option<PciAddress>, index: usize, port: u8) -> String {
    match address {
        Some(a) => format!("nvapi:pci-{a}:port{port}"),
        None => format!("nvapi:gpu{index}:port{port}"),
    }
}

/// The key of a Linux I²C adapter: its device node.
pub fn i2c_dev_key(number: u32) -> String {
    format!("/dev/i2c-{number}")
}

/// A backend whose every transaction holds its port's lock.
pub struct Locked<B> {
    bus: B,
    lock: Arc<Mutex<()>>,
    /// A sequence ([`Bus::execute_all`]) holds the lock from its first transaction
    /// to its last.
    sequences: bool,
    /// The mutex other programs take for this port too.
    shared: Option<Box<dyn SystemMutex>>,
}

impl<B: Bus> Locked<B> {
    /// Wraps `bus`, which talks on the port named `key`.
    pub fn new(bus: B, key: &str) -> Self {
        Self {
            bus,
            lock: lock_of(key),
            sequences: false,
            shared: None,
        }
    }

    /// Like [`Locked::new`], but a sequence holds the lock as a whole.
    pub fn for_sequences(bus: B, key: &str) -> Self {
        Self {
            sequences: true,
            ..Self::new(bus, key)
        }
    }

    /// Also takes `mutex`, which other programs share, inside the port's lock.
    pub fn sharing(self, mutex: Option<Box<dyn SystemMutex>>) -> Self {
        Self { shared: mutex, ..self }
    }

    /// `f` on the bus while holding the port's lock and the shared mutex.
    fn held<T>(&mut self, f: impl FnOnce(&mut B) -> DeviceResult<T>) -> DeviceResult<T> {
        // A poisoned lock only means another driver panicked mid-transaction; the
        // port itself is fine.
        let _turn = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let bus = &mut self.bus;
        match &self.shared {
            Some(mutex) => with_lock(mutex.as_ref(), LOCK_TIMEOUT, || f(bus)),
            None => f(bus),
        }
    }
}

impl<B: Bus> Bus for Locked<B> {
    fn describe(&self) -> String {
        self.bus.describe()
    }

    fn lost_because(&self) -> Option<String> {
        self.bus.lost_because()
    }

    fn execute(&mut self, op: &Op) -> DeviceResult<Reply> {
        self.held(|bus| bus.execute(op))
    }

    fn execute_all(&mut self, ops: &[Op]) -> DeviceResult<Vec<Reply>> {
        if !self.sequences {
            return ops.iter().map(|op| self.execute(op)).collect();
        }
        self.held(|bus| bus.execute_all(ops))
    }

    /// Held as [`Bus::execute_all`] is: the whole of it where sequences hold the
    /// lock, its tail included, else each transaction. When the lock or the shared
    /// mutex can't be had, nothing goes out.
    fn execute_checked(&mut self, seq: &Checked) -> DeviceResult<Vec<Reply>> {
        if !self.sequences {
            return run_checked(seq, |op| self.execute(op));
        }
        self.held(|bus| bus.execute_checked(seq))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::SharedBus;
    use crate::mock::{FakeMutex, MockBus};
    use crate::sysmutex::Acquired;
    use candela_core::DeviceError;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[test]
    fn keys_name_the_port() {
        let a = PciAddress {
            bus: 1,
            device: 0,
            function: 0,
        };
        assert_eq!(nvapi_port_key(Some(a), 3, 1), "nvapi:pci-01:00.0:port1");
        assert_eq!(nvapi_port_key(None, 3, 1), "nvapi:gpu3:port1");
        assert_eq!(i2c_dev_key(4), "/dev/i2c-4");
        assert!(Arc::ptr_eq(&lock_of("k"), &lock_of("k")));
        assert!(!Arc::ptr_eq(&lock_of("k"), &lock_of("other")));
    }

    /// Two drivers on one port: their transactions never overlap.
    #[test]
    fn transactions_on_one_port_take_turns() {
        let busy = Arc::new(AtomicUsize::new(0));
        let overlaps = Arc::new(AtomicUsize::new(0));
        let mut threads = Vec::new();
        for (addr, name) in [(0x67u8, "ene"), (0x2Bu8, "power")] {
            let mock = MockBus::new(name);
            mock.attach(addr, |_: &Op| Ok(Reply::Byte(1)));
            let (b, o) = (Arc::clone(&busy), Arc::clone(&overlaps));
            mock.set_hook(move |_| {
                if b.fetch_add(1, Ordering::SeqCst) > 0 {
                    o.fetch_add(1, Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_millis(2));
                b.fetch_sub(1, Ordering::SeqCst);
                None
            });
            let mut bus = Locked::new(mock, "test:shared-port");
            assert_eq!(bus.describe(), name);
            threads.push(std::thread::spawn(move || {
                for _ in 0..20 {
                    bus.execute(&Op::ReadByteData { addr, cmd: 0 }).unwrap();
                }
            }));
        }
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(overlaps.load(Ordering::SeqCst), 0);
    }

    /// A sequence holds the port's lock from its first transaction to its last
    /// where the driver asks for it, and only for each transaction otherwise.
    #[test]
    fn a_whole_sequence_holds_the_port_when_asked() {
        for whole in [true, false] {
            let key = format!("test:sequence-{whole}");
            let port = lock_of(&key);
            let mock = MockBus::new("card");
            mock.attach(0x47, |_: &Op| Ok(Reply::Done));
            let free_between = Arc::new(AtomicUsize::new(0));
            let (seen, lock) = (Arc::clone(&free_between), Arc::clone(&port));
            // Runs before each hold of the mock's bus: one for a sequence passed on
            // whole, one for each transaction otherwise.
            mock.set_between(move || {
                assert!(lock.try_lock().is_err(), "never on the bus without the lock");
                seen.fetch_add(1, Ordering::SeqCst);
            });
            let write = |b: u8| Op::I2cWrite { addr: 0x47, data: vec![b] };
            let ops = [write(0x40), write(1), write(2), write(3)];
            let mut bus = if whole {
                Locked::for_sequences(mock.clone(), &key)
            } else {
                Locked::new(mock.clone(), &key)
            };
            assert_eq!(bus.execute_all(&ops).unwrap().len(), 4);
            assert_eq!(mock.log(), ops);
            assert_eq!(free_between.load(Ordering::SeqCst), if whole { 1 } else { 4 });
            assert!(port.try_lock().is_ok());
        }
    }

    /// A checked sequence holds the port, and the mutex other programs share, from
    /// its first transaction to the last of its tail where sequences hold it, and for
    /// each transaction otherwise. While another program keeps the mutex nothing goes
    /// out, the tail neither.
    #[test]
    fn a_checked_sequence_holds_the_port_with_its_tail() {
        use crate::bus::{Checked, Step};
        let w = |cmd, value| Op::WriteByteData { addr: 0x49, cmd, value };
        let seq = Checked {
            steps: [w(0x0E, 0xE5), w(0x6C, 1), w(0x6D, 2), w(0x6E, 3)].into_iter().map(Step::plain).collect(),
            tail: vec![w(0x08, 0x01), w(0x0E, 0xF0)],
        };
        let card = || {
            let mock = MockBus::new("card");
            mock.attach(0x49, |op: &Op| match *op {
                Op::WriteByteData { cmd: 0x6D, .. } => Err(DeviceError::Io("no acknowledge".into())),
                _ => Ok(Reply::Done),
            });
            mock
        };
        for whole in [true, false] {
            let key = format!("test:checked-{whole}");
            let port = lock_of(&key);
            let mock = card();
            let free_between = Arc::new(AtomicUsize::new(0));
            let (seen, lock) = (Arc::clone(&free_between), Arc::clone(&port));
            mock.set_between(move || {
                assert!(lock.try_lock().is_err(), "never on the bus without the lock");
                seen.fetch_add(1, Ordering::SeqCst);
            });
            let mut bus = if whole {
                Locked::for_sequences(mock.clone(), &key)
            } else {
                Locked::new(mock.clone(), &key)
            };
            assert!(bus.execute_checked(&seq).is_err());
            assert_eq!(mock.log(), [w(0x0E, 0xE5), w(0x6C, 1), w(0x6D, 2), w(0x08, 0x01), w(0x0E, 0xF0)]);
            assert_eq!(free_between.load(Ordering::SeqCst), if whole { 1 } else { 5 });
            assert!(port.try_lock().is_ok());
        }
        let mock = card();
        let mutex = FakeMutex::new(Arc::new(Mutex::new(Vec::new())));
        mutex.set_outcome(None);
        let locked = Locked::for_sequences(mock.clone(), "test:checked-mutex").sharing(Some(Box::new(mutex)));
        let bus = SharedBus::spawn(Box::new(locked), &[0x49]).unwrap();
        assert!(matches!(bus.execute_checked(seq), Err(DeviceError::Timeout)));
        assert_eq!(mock.log(), [], "nothing is sent");
    }

    /// The mutex other programs share is held for each transaction, or for the
    /// whole sequence where asked. While another program keeps it nothing is sent,
    /// and the bus works again after.
    #[test]
    fn the_mutex_other_programs_share_is_held_too() {
        let ops = [1, 2].map(|b| Op::I2cWrite { addr: 0x67, data: vec![b] });
        for whole in [true, false] {
            let mock = MockBus::new("card");
            mock.attach(0x67, |_: &Op| Ok(Reply::Done));
            let journal = Arc::new(Mutex::new(Vec::new()));
            let mutex = FakeMutex::new(Arc::clone(&journal));
            let held = mutex.clone();
            mock.set_between(move || assert!(held.is_held(), "never on the bus without the mutex"));
            let key = format!("test:shared-mutex-{whole}");
            let locked = if whole {
                Locked::for_sequences(mock.clone(), &key)
            } else {
                Locked::new(mock.clone(), &key)
            };
            let bus = SharedBus::spawn(Box::new(locked.sharing(Some(Box::new(mutex.clone())))), &[0x67]).unwrap();
            bus.execute_all(ops.to_vec()).unwrap();
            let holds = if whole { 1 } else { 2 };
            assert_eq!(*journal.lock().unwrap(), ["lock Clean", "unlock"].repeat(holds));
            assert_eq!(mock.take_log(), ops);

            mutex.set_outcome(None);
            assert!(matches!(bus.execute_all(ops.to_vec()), Err(DeviceError::Timeout)));
            assert!(mock.log().is_empty(), "nothing is sent");
            mutex.set_outcome(Some(Acquired::Clean));
            bus.execute_all(ops.to_vec()).unwrap();
            assert_eq!(mock.take_log(), ops);
        }
    }

    /// A port whose lock a stalled call holds: opened afresh, it gets a new lock,
    /// so a new bus on it works while the stalled thread keeps the old one. A
    /// port whose lock is free keeps it.
    #[test]
    fn a_port_held_by_a_stalled_call_gets_a_new_lock() {
        let key = "test:stalled-port";
        let free = lock_of(key);
        assert!(!unstick(key, Duration::from_millis(20)), "free: kept");
        assert!(Arc::ptr_eq(&free, &lock_of(key)));

        // A driver call that never returns, holding the port's lock.
        let mock = MockBus::new("stalled");
        mock.attach(0x67, |_: &Op| Ok(Reply::Byte(1)));
        let (stalled, release) = std::sync::mpsc::channel::<()>();
        let release = Mutex::new(release);
        mock.set_hook(move |_| {
            let _ = release.lock().unwrap().recv();
            None
        });
        let mut old = Locked::new(mock, key);
        let t = std::thread::spawn(move || old.execute(&Op::ReadByte { addr: 0x67 }));
        let held = std::time::Instant::now() + Duration::from_secs(3);
        while free.try_lock().is_ok() {
            assert!(std::time::Instant::now() < held, "the call never took the lock");
            std::thread::sleep(Duration::from_millis(1));
        }

        assert!(unstick(key, Duration::from_millis(20)), "stuck: replaced");
        assert!(!Arc::ptr_eq(&free, &lock_of(key)));
        let fresh = MockBus::new("fresh");
        fresh.attach(0x67, |_: &Op| Ok(Reply::Byte(7)));
        let mut bus = Locked::new(fresh, key);
        assert!(matches!(bus.execute(&Op::ReadByte { addr: 0x67 }), Ok(Reply::Byte(7))), "not behind the stalled call");
        // The stalled call ends some day and frees the old lock only.
        drop(stalled);
        t.join().unwrap().unwrap();
        assert!(!unstick(key, Duration::from_millis(20)));
    }
}
