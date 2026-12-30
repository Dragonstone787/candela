//! A stand-in for the system's controls, for tests (this crate's and the
//! service's): made-up USB audio devices whose controls keep what is written to
//! them, a log of every write, and ways to change a value behind Candela's back,
//! take a control away or make the system hang. Nothing here touches a real sound
//! device.

use super::{Control, Feed, Flow, Function, Kind, Link, Range, Reading, System};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

#[derive(Default)]
pub struct State {
    pub functions: Vec<Function>,
    /// Every write, in order: the control's id and the value.
    pub writes: Vec<(String, Reading)>,
    pub reads: usize,
    pub lists: usize,
    /// The USB device of each HID interface, by path.
    pub hid: HashMap<String, Link>,
    /// Writes fail (a control the system refuses).
    pub refuse_writes: bool,
    /// Listing fails.
    pub refuse_list: bool,
    /// How often the devices were looked for without their controls.
    pub finds: usize,
}

/// Shared, so a test keeps a handle on what the controls it handed out see.
#[derive(Clone, Default)]
pub struct Fake(pub Arc<Mutex<State>>, Arc<AtomicBool>);

impl Fake {
    pub fn new(functions: Vec<Function>) -> Self {
        let fake = Self::default();
        fake.state().functions = functions;
        fake
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn boxed(&self) -> Box<dyn System> {
        Box::new(self.clone())
    }

    pub fn writes(&self) -> Vec<(String, Reading)> {
        self.state().writes.clone()
    }

    /// Changes a control's value as another program would (Windows' Levels tab).
    pub fn set_outside(&self, id: &str, value: Reading) {
        if let Some(c) = find(&mut self.state().functions, id) {
            c.value = Some(value);
        }
    }

    /// Takes a control away (the device's setup changed, or it was unplugged).
    pub fn remove(&self, id: &str) -> Control {
        let mut s = self.state();
        for f in &mut s.functions {
            if let Some(at) = f.controls.iter().position(|c| c.id == id) {
                return f.controls.remove(at);
            }
        }
        panic!("no control {id}");
    }

    /// Puts a control back on the first device.
    pub fn restore(&self, control: Control) {
        self.state().functions[0].controls.push(control);
    }

    pub fn value(&self, id: &str) -> Option<Reading> {
        find(&mut self.state().functions, id).and_then(|c| c.value)
    }

    /// Every call hangs until [`Fake::answer`], as a sound driver that hangs.
    pub fn hang(&self) {
        self.1.store(true, Ordering::SeqCst);
    }

    pub fn answer(&self) {
        self.1.store(false, Ordering::SeqCst);
    }

    fn wait(&self) {
        while self.1.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn find<'a>(functions: &'a mut [Function], id: &str) -> Option<&'a mut Control> {
    functions.iter_mut().flat_map(|f| f.controls.iter_mut()).find(|c| c.id == id)
}

impl System for Fake {
    fn find(&mut self) -> Result<Vec<Function>, String> {
        self.wait();
        let mut s = self.state();
        s.finds += 1;
        if s.refuse_list {
            return Err("listing refused".into());
        }
        Ok(s.functions.iter().map(|f| Function { controls: Vec::new(), ..f.clone() }).collect())
    }

    fn list(&mut self) -> Result<Vec<Function>, String> {
        self.wait();
        let mut s = self.state();
        s.lists += 1;
        if s.refuse_list {
            return Err("listing refused".into());
        }
        Ok(s.functions.clone())
    }

    fn read(&mut self, id: &str) -> Result<Reading, String> {
        self.wait();
        let mut s = self.state();
        s.reads += 1;
        let c = find(&mut s.functions, id).ok_or_else(|| format!("no control {id}"))?;
        c.value.ok_or_else(|| format!("{id} can't be read"))
    }

    fn write(&mut self, id: &str, value: Reading) -> Result<(), String> {
        self.wait();
        let mut s = self.state();
        if s.refuse_writes {
            return Err(format!("{id} refused the write"));
        }
        let c = find(&mut s.functions, id).ok_or_else(|| format!("no control {id}"))?;
        c.value = Some(value);
        s.writes.push((id.to_string(), value));
        Ok(())
    }

    fn link_of_hid(&mut self, path: &str) -> Option<Link> {
        self.state().hid.get(path).cloned()
    }
}

/// A container link made from a short name (`"a"` → `aaaaaaaa-…`).
pub fn container(c: char) -> Link {
    let s = |n: usize| c.to_string().repeat(n);
    Link::container(&format!("{}-{}-{}-{}-{}", s(8), s(4), s(4), s(4), s(12))).expect("a container id")
}

pub fn db(min: f64, max: f64, step: f64) -> Kind {
    Kind::Level(Range::Db { min, max, step })
}

pub fn control(id: &str, flow: Flow, name: &str, kind: Kind, value: Reading) -> Control {
    let part = match kind {
        Kind::Level(_) => "Volume",
        Kind::Mute => "Mute",
        Kind::Switch => "boolean",
        Kind::Agc => "AGC",
    };
    Control {
        id: id.into(),
        endpoint: match flow {
            Flow::Playback => "Headset Earphone (Test Headset)".into(),
            Flow::Capture => "Headset Microphone (Test Headset)".into(),
        },
        flow,
        name: name.into(),
        part: part.into(),
        kind,
        feed: Feed::Unknown,
        value: Some(value),
    }
}

/// The same control fed as `feed` on its playback path.
pub fn fed(mut c: Control, feed: Feed) -> Control {
    c.feed = feed;
    c
}

pub fn function(link: Link, name: &str, controls: Vec<Control>) -> Function {
    Function {
        key: match &link {
            Link::Container(id) => id.clone(),
            Link::Usb(p) => p.display().to_string(),
        },
        place: match &link {
            Link::Container(id) => format!(r"USB\VID_1209&PID_0002&MI_00\{id}"),
            Link::Usb(p) => format!("usb:1209:0002:{}", p.file_name().and_then(|n| n.to_str()).unwrap_or("1-1")),
        },
        link,
        name: name.into(),
        ids: Some((0x1209, 0x0002)),
        serial: None,
        headset: true,
        playback: true,
        capture: true,
        controls,
    }
}

/// A headset as Windows shows one with a sidetone: the headphones' own volume and
/// mute (fed by the stream), the sidetone's level and mute (fed by the mic) on the
/// playback path, and the mic's level, mute and automatic gain.
pub fn sidetone_headset(link: Link) -> Function {
    use Flow::{Capture, Playback};
    function(
        link,
        "Test Headset",
        vec![
            fed(control("speakers-vol", Playback, "Speakers", db(-40.0, 0.0, 0.5), Reading::Level(-10.0)), Feed::Both),
            fed(control("speakers-mute", Playback, "Speakers", Kind::Mute, Reading::On(false)), Feed::Both),
            fed(control("sidetone-vol", Playback, "Sidetone", db(-30.0, 6.0, 1.5), Reading::Level(-12.0)), Feed::Input),
            fed(control("sidetone-mute", Playback, "Sidetone", Kind::Mute, Reading::On(true)), Feed::Input),
            control("mic-vol", Capture, "Microphone", db(-12.0, 12.0, 0.75), Reading::Level(0.0)),
            control("mic-mute", Capture, "Microphone", Kind::Mute, Reading::On(false)),
            control("mic-agc", Capture, "AGC", Kind::Agc, Reading::On(true)),
        ],
    )
}
