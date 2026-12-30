//! USB headsets through the system's sound devices (`candela_audio::controls`): the
//! module "USB headsets" ([`DRIVER`]).
//!
//! - **A headset no driver knows** (its USB ids aren't in any driver's, screen's or
//!   device rule's list, and no manufacturer's package takes them) becomes a device
//!   of its own, `usb_audio:<vid>:<pid>:<key>`, whose options are its standard
//!   controls. It is a raw USB device to the scan (`Origin::Usb`), by its place
//!   `usb:<vid>:<pid>:<bus>-<ports>`, which the presence check sees too
//!   ([`has_audio`], [`usb_key`]): plugging it in brings an automatic scan, and
//!   unplugging it ends its device like any other's.
//! - **A headset a driver knows** never gets a second device: the controls its
//!   driver has no setting for join that driver's options instead
//!   (`candela_audio::controls::WithControls`).
//!
//! The sound system is asked only in a scan (a user's, at the start, when a
//! headset came or is due to be opened again) and in a device's own worker (its
//! refresh, a setting): never on a timer. A scan asks it in a thread of its own
//! and waits [`WAIT`] at most: a sound driver that hangs holds up neither the scan
//! nor another device, and no second look starts while one still hangs
//! ([`Sound::look`]).

use crate::makers::InUse;
use candela_audio::controls::{Function, Link, System};
use candela_drivers::rules::DeviceRule;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The module's driver name.
pub const DRIVER: &str = candela_audio::controls::DRIVER;

/// How long a scan waits for the sound system's answer.
pub const WAIT: Duration = Duration::from_secs(5);

/// Makes this system's controls (`candela_audio::controls::native`), or a test's
/// stand-in; `None` where there are none.
pub type MakeSystem = dyn Fn() -> Option<Box<dyn System>> + Send + Sync;

/// The look at the sound devices, guarded.
pub struct Sound {
    make: Arc<MakeSystem>,
    /// A look runs (or hangs) now.
    busy: Arc<AtomicBool>,
    wait: Duration,
    /// The places of the USB devices with sound the presence check saw last
    /// ([`usb_key`]), so an automatic scan knows that one of them is new.
    seen: Mutex<std::collections::HashSet<String>>,
}

/// What one look found.
#[derive(Default)]
pub struct Look {
    /// The USB sound devices, with or without their controls.
    pub functions: Vec<Function>,
    /// The USB device each HID path asked about belongs to.
    pub links: Vec<(String, Link)>,
}

impl Sound {
    pub fn new(make: Arc<MakeSystem>, wait: Duration) -> Self {
        Self { make, busy: Arc::default(), wait, seen: Mutex::default() }
    }

    /// The controls for one device of its own, which its worker asks.
    pub fn system(&self) -> Option<Box<dyn System>> {
        (self.make)()
    }

    /// Lists the sound devices, with their controls when `full`, and finds the USB
    /// device of each HID path in `hid`, in a thread of its own: `Err` when the sound
    /// system didn't answer in time, or a look before still hasn't.
    pub fn look(&self, full: bool, hid: Vec<String>) -> Result<Look, String> {
        if self.busy.swap(true, Ordering::SeqCst) {
            return Err("the sound system still hasn't answered the look before".into());
        }
        let (tx, rx) = mpsc::channel();
        let make = Arc::clone(&self.make);
        let busy = Arc::clone(&self.busy);
        let started = std::thread::Builder::new().name("sound-look".into()).spawn(move || {
            let out = match make() {
                None => Ok(Look::default()),
                Some(mut system) => {
                    let functions = if full { system.list() } else { system.find() };
                    functions.map(|functions| Look {
                        functions,
                        links: hid.into_iter().filter_map(|p| system.link_of_hid(&p).map(|l| (p, l))).collect(),
                    })
                }
            };
            busy.store(false, Ordering::SeqCst);
            let _ = tx.send(out);
        });
        if let Err(e) = started {
            self.busy.store(false, Ordering::SeqCst);
            return Err(format!("couldn't start a thread to ask the sound system: {e}"));
        }
        rx.recv_timeout(self.wait).unwrap_or_else(|_| {
            tracing::warn!("the sound system didn't answer in {} s", self.wait.as_secs());
            Err(format!(
                "the sound system didn't answer in {} s; it is asked again at the next search",
                self.wait.as_secs()
            ))
        })
    }

    /// The presence check saw these USB devices with sound (their [`usb_key`]s).
    pub fn saw(&self, keys: std::collections::HashSet<String>) {
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = keys;
    }

    /// Whether `path` is one of them.
    pub fn is_sound(&self, path: &str) -> bool {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).contains(path)
    }
}

/// This system's controls, never in tests (theirs put in a stand-in).
pub fn native() -> Option<Box<dyn System>> {
    if cfg!(test) { None } else { candela_audio::controls::native() }
}

/// Whether USB ids are some driver's own: a driver's (by its exact ids), a
/// screen's or an AIO's, the wireless controller's, a device rule's, or those of a
/// manufacturer's package. Such a headset never gets a device of its own.
pub fn known(ids: (u16, u16), rules: &[DeviceRule], makers: &[InUse]) -> bool {
    let (vid, pid) = ids;
    candela_drivers::supported_devices().iter().any(|e| e.vid == vid && e.pid == Some(pid))
        || candela_lcd::supported_lcds().iter().any(|e| (e.vid, e.pid) == ids)
        || candela_lcd::supported_serial_lcds().iter().any(|e| (e.vid, e.pid) == ids)
        || candela_lcd::supported_disk_lcds().iter().any(|e| (e.vid, e.pid) == ids)
        || candela_lcd::supported_lighting().iter().any(|e| (e.vid, e.pid) == ids)
        || candela_drivers::lianli_wireless::IDS.contains(&ids)
        || rules.iter().filter_map(DeviceRule::entry).any(|e| e.vid == vid && e.pid == Some(pid))
        || crate::makers::found::takes(makers, ids)
}

/// The headsets among the sound devices that no driver knows: those that may
/// become devices of their own.
pub fn headsets<'a>(
    functions: &'a [Function],
    rules: &'a [DeviceRule],
    makers: &'a [InUse],
) -> impl Iterator<Item = &'a Function> + 'a {
    functions
        .iter()
        .filter(|f| f.is_headset())
        .filter(move |f| f.ids.is_some_and(|ids| !known(ids, rules, makers)))
}

/// The headsets no driver knows, as hardware the module "USB headsets" supports:
/// one entry for each model, with how many are connected.
pub fn found_hw(functions: &[Function], rules: &[DeviceRule], makers: &[InUse]) -> Vec<crate::modules::FoundHw> {
    let mut out: Vec<crate::modules::FoundHw> = Vec::new();
    for f in headsets(functions, rules, makers) {
        let Some((vid, pid)) = f.ids else { continue };
        let (vid, pid) = (format!("{vid:04x}"), format!("{pid:04x}"));
        match out.iter_mut().find(|e| e.vid == vid && e.pid == pid && e.name == f.name) {
            Some(e) => e.count += 1,
            None => out.push(crate::modules::FoundHw {
                module: DRIVER,
                vendor: "USB headset".into(),
                name: f.name.clone(),
                vid,
                pid,
                tested: false,
                count: 1,
                rule: None,
            }),
        }
    }
    out
}

/// Whether a USB device has a sound function: an audio control interface (class 1,
/// subclass 1). Read from the USB device list; nothing is opened.
pub fn has_audio(d: &nusb::DeviceInfo) -> bool {
    d.interfaces().any(|i| i.class() == 1 && i.subclass() == 1)
}

/// A USB device's place, as the raw USB drivers name theirs:
/// `usb:<vid>:<pid>:<bus>-<ports>`.
pub fn usb_key(d: &nusb::DeviceInfo) -> String {
    #[cfg(windows)]
    let instance = d.instance_id().to_string_lossy().into_owned();
    #[cfg(not(windows))]
    let instance = String::new();
    key((d.vendor_id(), d.product_id()), d.bus_id(), d.port_chain(), &instance)
}

/// The place in [`usb_key`]'s form. Windows doesn't tell the ports of every
/// controller (a dock's or a virtual one's, say): two headsets of one model would
/// then have one place, and only the first be opened. A hash of the device's
/// instance id tells them apart there, without its serial number.
fn key((vid, pid): (u16, u16), bus: &str, ports: &[u8], instance: &str) -> String {
    use sha2::{Digest, Sha256};
    let place = if ports.is_empty() && !instance.is_empty() {
        let hash = Sha256::digest(instance.to_ascii_uppercase().as_bytes());
        hash[..4].iter().map(|b| format!("{b:02x}")).collect::<String>()
    } else {
        ports.iter().map(u8::to_string).collect::<Vec<_>>().join(".")
    };
    format!("usb:{vid:04x}:{pid:04x}:{bus}-{place}")
}

/// The place of a sound function's USB device in that form: on Linux it is already
/// (its USB device's folder in sysfs is `<bus>-<ports>`); on Windows its USB
/// device's instance id, found in the USB device list (`usb`). `None` when it isn't
/// there.
#[cfg_attr(not(windows), allow(unused_variables))]
pub fn place_of(f: &Function, usb: &[nusb::DeviceInfo]) -> Option<String> {
    if f.place.starts_with("usb:") {
        return Some(f.place.clone());
    }
    #[cfg(windows)]
    {
        let same = |d: &&nusb::DeviceInfo| d.instance_id().to_string_lossy().eq_ignore_ascii_case(&f.place);
        usb.iter().find(same).map(usb_key)
    }
    #[cfg(not(windows))]
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_audio::controls::testing::{Fake, container, sidetone_headset};
    use std::time::Instant;

    fn sound(fake: &Fake, wait: Duration) -> Sound {
        let fake = fake.clone();
        Sound::new(Arc::new(move || Some(fake.boxed())), wait)
    }

    #[test]
    fn a_look_lists_the_headsets_and_finds_the_hid_paths_usb_devices() {
        let fake = Fake::new(vec![sidetone_headset(container('a'))]);
        let look = sound(&fake, WAIT).look(false, vec!["/dev/hidraw7".into()]).unwrap();
        assert_eq!(look.functions.len(), 1);
        assert!(look.functions[0].controls.is_empty(), "finding them reads no controls");
        assert_eq!(fake.state().finds, 1);
        let look = sound(&fake, WAIT).look(true, Vec::new()).unwrap();
        assert!(!look.functions[0].controls.is_empty());
    }

    /// A sound driver that hangs: the scan waits a while and goes on, and no second
    /// look starts until the first one is over.
    #[test]
    fn a_sound_system_that_hangs_holds_nothing_up() {
        let fake = Fake::new(vec![sidetone_headset(container('a'))]);
        let s = sound(&fake, Duration::from_millis(200));
        fake.hang();
        let at = Instant::now();
        let e = s.look(true, Vec::new()).err().unwrap();
        assert!(e.contains("didn't answer"), "{e}");
        assert!(at.elapsed() < Duration::from_secs(2));
        let e = s.look(true, Vec::new()).err().unwrap();
        assert!(e.contains("still hasn't answered"), "{e}");
        fake.answer();
        let t = Instant::now();
        while s.busy.load(Ordering::SeqCst) && t.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(s.look(true, Vec::new()).unwrap().functions.len(), 1, "it answers again");
    }

    #[test]
    fn known_ids_are_any_drivers_own() {
        // An Elgato Wave device: its driver lists it by its ids.
        let some = candela_drivers::supported_devices()
            .into_iter()
            .find(|e| e.driver == candela_drivers::elgato_wave::DRIVER && e.pid.is_some())
            .unwrap();
        assert!(known((some.vid, some.pid.unwrap()), &[], &[]));
        assert!(!known((0x1209, 0x0002), &[], &[]), "the made-up headset of the fake USB devices");
    }

    /// Two headsets of one model on a controller whose ports Windows doesn't tell.
    #[test]
    fn two_of_one_model_have_places_of_their_own() {
        let ids = (0x1209, 0x0002);
        assert_eq!(key(ids, "3", &[1, 4], r"USB\VID_1209&PID_0002\HS0001"), "usb:1209:0002:3-1.4");
        let one = key(ids, "", &[], r"USB\VID_1209&PID_0002\HS0001");
        let two = key(ids, "", &[], r"USB\VID_1209&PID_0002\HS0002");
        assert_ne!(one, two);
        assert!(!one.contains("HS0001"), "{one}");
        assert_eq!(one, key(ids, "", &[], r"usb\vid_1209&pid_0002\hs0001"), "however it is written");
        assert_eq!(key(ids, "3", &[], ""), "usb:1209:0002:3-", "without an instance id");
    }

    #[test]
    fn a_linux_place_is_kept_as_it_is() {
        let mut f = sidetone_headset(container('a'));
        f.place = "usb:1209:0002:3-1".into();
        assert_eq!(place_of(&f, &[]).as_deref(), Some("usb:1209:0002:3-1"));
        f.place = r"USB\VID_1209&PID_0002\HS0001".into();
        assert_eq!(place_of(&f, &[]), None, "not in the USB device list");
    }
}
