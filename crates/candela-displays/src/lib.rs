//! The PC's monitors: a lasting id and the name of each ([`names`]), whether
//! HDR is on and how often the picture is drawn, read and set ([`Displays`]), and their
//! own brightness ([`Lights`]).
//!
//! - **Ids.** Windows numbers its displays (`\\.\DISPLAY2`), and the numbers move
//!   when a monitor is plugged in or out. The id here is the monitor's device path
//!   (`\\?\DISPLAY#DELA0F8#...`): the monitor on its connector, the same after a
//!   restart. Where Windows gives none (some virtual displays) it is the number.
//! - **HDR** is the switch of Settings › System › Display. Windows keeps it.
//! - **Refresh rate**: one Windows lists for the resolution shown now, tried first
//!   (`CDS_TEST`), and set for this session only: nothing is written to the
//!   registry, so signing in again brings back the user's own.
//!
//! Windows and the demo ([`Demo`]); elsewhere there are none to list yet.

mod light;
#[cfg(windows)]
mod win;
#[cfg(windows)]
mod win_light;

pub use light::{Light, Lights, MIRRORED, Monitor, NO_ANSWER, NONSENSE};
use serde::Serialize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// What Windows calls a monitor.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Name {
    /// Its number now (`\\.\DISPLAY1`).
    pub device: String,
    /// Its own name ("AW3423DW"); empty when it gives none.
    pub friendly: String,
    /// Its device path; empty when Windows gives none.
    pub path: String,
    /// How bright white is on it while HDR is on, in scRGB (1.0 is 80 nits).
    pub sdr_white: Option<f32>,
}

impl Name {
    /// Its lasting id: the device path, else its number.
    pub fn id(&self) -> &str {
        if self.path.is_empty() { &self.device } else { &self.path }
    }

    /// Whether `id` means it: its lasting id, or its number now (what was stored
    /// before there were lasting ids).
    pub fn is(&self, id: &str) -> bool {
        self.id().eq_ignore_ascii_case(id) || self.device.eq_ignore_ascii_case(id)
    }
}

/// The monitors shown on now, as the display configuration names them.
pub fn names() -> Vec<Name> {
    #[cfg(windows)]
    {
        win::names()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// What to call each of `names`: its own name, with its number where two have the
/// same one; "Display 2" for one without.
pub fn labels(names: &[Name]) -> Vec<String> {
    names
        .iter()
        .map(|n| {
            let number = n.device.trim_start_matches(|c: char| !c.is_ascii_digit());
            let display = if number.is_empty() { n.device.clone() } else { format!("Display {number}") };
            let same = names.iter().filter(|m| m.friendly == n.friendly).count();
            match n.friendly.as_str() {
                "" => display,
                name if same > 1 => format!("{name} ({display})"),
                name => name.to_string(),
            }
        })
        .collect()
}

/// A monitor and what can be set on it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Display {
    pub id: String,
    pub name: String,
    /// The picture's size now, in pixels.
    pub width: u32,
    pub height: u32,
    /// HDR is on; `None` when the monitor (or a policy) has no HDR.
    pub hdr: Option<bool>,
    /// The refresh rate now, in Hz (0: not known).
    pub refresh: u32,
    /// The refresh rates it has at this resolution, highest first.
    pub refresh_rates: Vec<u32>,
}

/// Reads and sets the monitors. Calls may take seconds (the picture goes away for
/// a moment); call them off the async runtime.
pub trait Displays: Send {
    /// Whether there is anything to set here at all.
    fn supported(&self) -> bool {
        true
    }
    /// The monitors shown on now.
    fn list(&mut self) -> Vec<Display>;
    /// Turns HDR on or off on monitor `id`.
    fn set_hdr(&mut self, id: &str, on: bool) -> Result<(), String>;
    /// Sets monitor `id` to `hz`, one of its [`Display::refresh_rates`].
    fn set_refresh(&mut self, id: &str, hz: u32) -> Result<(), String>;
}

/// This PC's monitors and their brightness, or the demo's.
pub fn open(demo: bool) -> (Box<dyn Displays>, Arc<dyn Lights>) {
    if demo {
        let demo = Demo::new();
        return (Box::new(demo.clone()), Arc::new(demo));
    }
    #[cfg(windows)]
    {
        (Box::new(win::WindowsDisplays), Arc::new(win_light::WindowsLights))
    }
    #[cfg(not(windows))]
    {
        (Box::new(Nowhere), Arc::new(Nowhere))
    }
}

/// Where monitors can't be set yet.
#[cfg(not(windows))]
struct Nowhere;

#[cfg(not(windows))]
impl Displays for Nowhere {
    fn supported(&self) -> bool {
        false
    }
    fn list(&mut self) -> Vec<Display> {
        Vec::new()
    }
    fn set_hdr(&mut self, _: &str, _: bool) -> Result<(), String> {
        Err(format!("monitors can't be set on {} yet", std::env::consts::OS))
    }
    fn set_refresh(&mut self, id: &str, _: u32) -> Result<(), String> {
        self.set_hdr(id, false)
    }
}

#[cfg(not(windows))]
impl Lights for Nowhere {
    fn supported(&self) -> bool {
        false
    }
    fn monitors(&self) -> Vec<Monitor> {
        Vec::new()
    }
    fn read(&self, _: &str) -> Result<Light, String> {
        Err(NOT_THERE.into())
    }
    fn write(&self, _: &str, _: u32) -> Result<(), String> {
        Err(NOT_THERE.into())
    }
}

/// Two made-up monitors that remember what is set. A clone is another handle to them.
#[derive(Clone)]
pub struct Demo {
    list: Arc<Mutex<Vec<(Display, Light)>>>,
}

impl Demo {
    pub fn new() -> Demo {
        let display = |id: &str, name: &str, width, height, hdr, rates: &[u32]| Display {
            id: id.into(),
            name: name.into(),
            width,
            height,
            hdr,
            refresh: rates[0],
            refresh_rates: rates.to_vec(),
        };
        Demo {
            list: Arc::new(Mutex::new(vec![
                (display("demo-display-1", "Ultrawide", 3440, 1440, Some(false), &[165, 144, 120, 100, 60]), Light { now: 70, max: 100 }),
                (display("demo-display-2", "Side monitor", 1920, 1080, None, &[60, 50]), Light { now: 102, max: 255 }),
            ])),
        }
    }

    fn all(&self) -> MutexGuard<'_, Vec<(Display, Light)>> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn with<T>(&self, id: &str, f: impl FnOnce(&mut (Display, Light)) -> Result<T, String>) -> Result<T, String> {
        self.all().iter_mut().find(|(d, _)| d.id == id).map_or(Err(NOT_THERE.into()), f)
    }
}

impl Default for Demo {
    fn default() -> Self {
        Self::new()
    }
}

/// Why nothing was set: no such monitor.
pub const NOT_THERE: &str = "the monitor isn't connected";
/// Why HDR wasn't set.
pub const NO_HDR: &str = "the monitor has no HDR";
/// Why the refresh rate wasn't set.
pub const NO_RATE: &str = "the monitor doesn't have this refresh rate at its resolution now";

impl Displays for Demo {
    fn list(&mut self) -> Vec<Display> {
        self.all().iter().map(|(d, _)| d.clone()).collect()
    }

    fn set_hdr(&mut self, id: &str, on: bool) -> Result<(), String> {
        self.with(id, |(d, _)| {
            let hdr = d.hdr.as_mut().ok_or(NO_HDR)?;
            *hdr = on;
            Ok(())
        })
    }

    fn set_refresh(&mut self, id: &str, hz: u32) -> Result<(), String> {
        self.with(id, |(d, _)| {
            if !d.refresh_rates.contains(&hz) {
                return Err(NO_RATE.into());
            }
            d.refresh = hz;
            Ok(())
        })
    }
}

impl Lights for Demo {
    fn monitors(&self) -> Vec<Monitor> {
        let of = |(d, _): &(Display, Light)| Monitor { id: d.id.clone(), name: d.name.clone(), hdr: d.hdr == Some(true) };
        self.all().iter().map(of).collect()
    }

    fn read(&self, id: &str) -> Result<Light, String> {
        self.with(id, |(_, light)| Ok(*light))
    }

    fn write(&self, id: &str, value: u32) -> Result<(), String> {
        self.with(id, |(_, light)| {
            light.now = value.min(light.max);
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(device: &str, friendly: &str, path: &str) -> Name {
        Name { device: device.into(), friendly: friendly.into(), path: path.into(), sdr_white: None }
    }

    #[test]
    fn ids_last_and_the_old_number_still_counts() {
        let n = name(r"\\.\DISPLAY2", "AW3423DW", r"\\?\DISPLAY#DELA0F8#1");
        assert_eq!(n.id(), r"\\?\DISPLAY#DELA0F8#1");
        assert!(n.is(r"\\?\display#dela0f8#1") && n.is(r"\\.\DISPLAY2") && !n.is(r"\\.\DISPLAY1"));
        assert_eq!(name(r"\\.\DISPLAY3", "", "").id(), r"\\.\DISPLAY3");
    }

    #[test]
    fn monitors_have_names_that_tell_them_apart() {
        let list = [name(r"\\.\DISPLAY1", "LG", "a"), name(r"\\.\DISPLAY2", "LG", "b"), name(r"\\.\DISPLAY3", "Dell", "c"), name(r"\\.\DISPLAY4", "", "d"), name(r"\\.\DISPLAY5", "", "e")];
        assert_eq!(labels(&list), ["LG (Display 1)", "LG (Display 2)", "Dell", "Display 4", "Display 5"]);
    }

    #[test]
    fn the_demo_remembers_what_is_set() {
        let (mut d, light) = open(true);
        assert!(d.supported() && light.supported());
        let ids: Vec<String> = d.list().into_iter().map(|d| d.id).collect();
        d.set_hdr(&ids[0], true).unwrap();
        d.set_refresh(&ids[0], 60).unwrap();
        assert_eq!((d.list()[0].hdr, d.list()[0].refresh), (Some(true), 60));
        assert_eq!(d.set_hdr(&ids[1], true), Err(NO_HDR.into()));
        assert_eq!(d.set_refresh(&ids[1], 240), Err(NO_RATE.into()));
        assert_eq!(d.set_refresh("gone", 60), Err(NOT_THERE.into()));
        // The same monitors, with their brightness.
        assert_eq!(light.monitors().iter().map(|m| (m.id.as_str(), m.hdr)).collect::<Vec<_>>(), [(ids[0].as_str(), true), (ids[1].as_str(), false)]);
        let was = light.read(&ids[1]).unwrap();
        light.write(&ids[1], was.at(80)).unwrap();
        assert_eq!((was.percent(), light.read(&ids[1]).unwrap().percent()), (40, 80));
        assert_eq!(light.read("gone"), Err(NOT_THERE.into()));
    }
}
