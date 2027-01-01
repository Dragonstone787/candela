//! Dashboard windows: a screen's dashboard full screen on a monitor (a small
//! second display, a case-side panel), in a plain window that shows the pictures the
//! service draws (`dashboard.rs`). The service draws a dashboard only while somebody
//! asks for its pictures, so a closed window costs it nothing.
//!
//! The app remembers which window fills which monitor and shows them again when
//! it starts, but only on the same monitor: one that is missing (turned off,
//! unplugged) is waited for, never replaced by another.

use super::app::UserEvent;
use super::dashboard::{Dashboard, Heard, Owner, Told};
use super::worker::Cmd;
use crate::api::{ScreenWindow, ScreenWindows};
use crate::log::log;
use crate::place::Rect;
use crate::screens::{self, Monitor, ScreensMenu};
use crate::settings::ScreenPlace;
use crate::words::{self, Why, messages};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use tao::event_loop::{EventLoopProxy, EventLoopWindowTarget};
use tao::monitor::MonitorHandle;

/// While there are dashboard windows to show, the app looks this often whether
/// their monitors came, went or changed size. (Windows tells the windows shown, not
/// one that waits for its monitor.)
const CHECK_EVERY: Duration = Duration::from_secs(5);

/// What showing dashboard windows needs from the app.
pub struct Ctx<'a> {
    pub target: &'a EventLoopWindowTarget<UserEvent>,
    /// The remembered windows (the app's settings).
    pub places: &'a mut Vec<ScreenPlace>,
    /// Where what happens to the windows goes ([`Screens::event`]).
    pub proxy: &'a EventLoopProxy<UserEvent>,
}

/// What happened to the dashboard windows.
pub enum ScreenEvent {
    /// To one of them (its screen id).
    Window { screen: String, told: Told },
    All(Heard),
}

/// A dashboard window shown now.
struct Shown {
    window: Dashboard,
    /// The service's screen id.
    screen: String,
    name: String,
    /// Windows' name for the monitor it fills.
    monitor: String,
}

/// The dashboard windows shown, and what the app knows to show them.
pub struct Screens {
    shown: Vec<Shown>,
    /// Declared after them, so it goes last: it owns their windows. There while one is
    /// shown or waits for its monitor.
    owner: Option<Owner>,
    /// Nobody can see any window now: the PC is locked, or the displays are off.
    away: bool,
    /// The service's dashboard windows, as it listed them last.
    list: Option<ScreenWindows>,
    /// The monitors, as last looked at.
    monitors: Vec<Monitor>,
    /// When to look at the monitors again.
    check_at: Option<Instant>,
    worker: Sender<Cmd>,
}

/// The lasting id of the monitor shown on display `name` (`\\.\DISPLAY2`): the
/// device path of the first monitor on it, as the service's displays have it;
/// empty when Windows gives none.
fn lasting_id(name: &str) -> String {
    use windows::Win32::Graphics::Gdi::{DISPLAY_DEVICEW, EnumDisplayDevicesW};
    use windows::Win32::UI::WindowsAndMessaging::EDD_GET_DEVICE_INTERFACE_NAME;
    use windows::core::PCWSTR;
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let mut device = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
    // SAFETY: `wide` ends in a 0 and outlives the call; `device` is ours, its size set.
    let found = unsafe { EnumDisplayDevicesW(PCWSTR(wide.as_ptr()), 0, &mut device, EDD_GET_DEVICE_INTERFACE_NAME) };
    if !found.as_bool() {
        return String::new();
    }
    let id = &device.DeviceID;
    String::from_utf16_lossy(&id[..id.iter().position(|&c| c == 0).unwrap_or(id.len())])
}

/// The monitors there are now, as the app sees them and as handles.
fn read_monitors(target: &EventLoopWindowTarget<UserEvent>) -> Vec<(Monitor, MonitorHandle)> {
    let primary = target.primary_monitor().and_then(|m| m.name());
    target
        .available_monitors()
        .filter_map(|handle| {
            let name = handle.name()?;
            let size = handle.size();
            let monitor = Monitor {
                primary: primary.as_deref() == Some(name.as_str()),
                id: lasting_id(&name),
                name,
                width: size.width,
                height: size.height,
            };
            Some((monitor, handle))
        })
        .collect()
}

fn title(w: &ScreenWindow) -> String {
    format!("{} – Candela", w.name)
}

fn rect_of(monitor: &MonitorHandle) -> Rect {
    let (at, size) = (monitor.position(), monitor.size());
    Rect { x: at.x, y: at.y, w: size.width as i32, h: size.height as i32 }
}

impl Screens {
    pub fn new(worker: Sender<Cmd>) -> Self {
        Self {
            shown: Vec::new(),
            owner: None,
            away: false,
            list: None,
            monitors: Vec::new(),
            check_at: None,
            worker,
        }
    }

    /// The tray menu's part, with the remembered windows (the app's settings).
    pub fn menu(&self, places: &[ScreenPlace]) -> ScreensMenu {
        let shown: Vec<(String, String)> = self
            .shown
            .iter()
            .map(|s| (s.screen.clone(), s.monitor.clone()))
            .collect();
        screens::screens_menu(self.list.as_ref(), &self.monitors, &shown, places, words::speaks())
    }

    /// Opens a window that fills `monitor` with the screen's dashboard.
    fn open(&mut self, cx: &Ctx<'_>, w: &ScreenWindow, monitor: &MonitorHandle, name: &str) -> Result<(), String> {
        let owner = match &self.owner {
            Some(owner) => owner,
            None => {
                let proxy = cx.proxy.clone();
                self.away = false;
                self.owner.insert(Owner::new(move |heard| {
                    let _ = proxy.send_event(UserEvent::Screens(ScreenEvent::All(heard)));
                })?)
            }
        };
        let (proxy, screen) = (cx.proxy.clone(), w.id.clone());
        let window = Dashboard::open(owner, &w.id, &title(w), rect_of(monitor), move |told| {
            let _ = proxy.send_event(UserEvent::Screens(ScreenEvent::Window { screen: screen.clone(), told }));
        })?;
        window.away(self.away);
        log!("showing dashboard window {} on {name}", w.id);
        self.shown.push(Shown {
            window,
            screen: w.id.clone(),
            name: w.name.clone(),
            monitor: name.to_string(),
        });
        Ok(())
    }

    /// When [`Screens::sync`] should look at the monitors again.
    pub fn check_at(&self) -> Option<Instant> {
        self.check_at
    }

    /// Takes the service's list, when it gave one (the last one stays while it
    /// doesn't answer).
    pub fn set_list(&mut self, list: Option<&ScreenWindows>) {
        if let Some(list) = list {
            self.list = Some(list.clone());
        }
    }

    /// Brings the windows in line with the service's list, the remembered ones and
    /// the monitors there are: windows the service no longer has are closed and
    /// forgotten; a window whose monitor went away (Windows then moves it onto
    /// another) is closed until the monitor is back, while one moved by hand stays
    /// where it was put; remembered windows are shown where their monitor is.
    /// `cover`: windows also get the size of their monitor again (after its
    /// resolution changed). Returns whether `cx.places` changed.
    pub fn sync(&mut self, cx: &mut Ctx<'_>, cover: bool) -> bool {
        let handles = read_monitors(cx.target);
        self.monitors = handles.iter().map(|(m, _)| m.clone()).collect();
        let mut changed = false;
        if let Some(list) = &self.list {
            let listed = |id: &str| list.windows.iter().find(|w| w.id == id);
            let before = cx.places.len();
            cx.places.retain(|p| listed(&p.screen).is_some());
            changed |= cx.places.len() != before;
            self.shown.retain(|s| listed(&s.screen).is_some());
            for s in &mut self.shown {
                if let Some(w) = listed(&s.screen)
                    && w.name != s.name
                {
                    s.window.set_title(&title(w));
                    s.name = w.name.clone();
                }
                s.window.speak();
            }
        }
        self.shown.retain_mut(|s| {
            let now = s.window.monitor();
            if now.as_deref() == Some(s.monitor.as_str()) {
                return true;
            }
            match now {
                // Moved by hand (Windows key+Shift+arrow): it stays where it was put.
                Some(name) if handles.iter().any(|(m, _)| m.name == s.monitor) => {
                    log!("dashboard window {} was moved to {name}", s.screen);
                    s.monitor = name;
                    true
                }
                _ => {
                    log!("the monitor of dashboard window {} went away; it waits for it", s.screen);
                    false
                }
            }
        });
        for s in &self.shown {
            let Some(m) = handles.iter().find(|(m, _)| m.name == s.monitor) else {
                continue;
            };
            if let Some(p) = cx.places.iter_mut().find(|p| p.screen == s.screen)
                && (p.monitor.as_str(), p.width, p.height, p.monitor_id.as_str())
                    != (s.monitor.as_str(), m.0.width, m.0.height, m.0.id.as_str())
            {
                p.monitor.clone_from(&s.monitor);
                (p.width, p.height) = (m.0.width, m.0.height);
                p.monitor_id.clone_from(&m.0.id);
                changed = true;
            }
            if cover && !s.window.is_minimised() && s.window.place() != Some(rect_of(&m.1)) {
                s.window.fill(rect_of(&m.1));
            }
        }
        if let Some(list) = self.list.clone() {
            for place in cx.places.clone() {
                if self.shown.iter().any(|s| s.screen == place.screen) {
                    continue;
                }
                let Some(w) = list.windows.iter().find(|w| w.id == place.screen) else {
                    continue;
                };
                let Some(monitor) = screens::remembered_monitor(&self.monitors, &place).cloned() else {
                    continue;
                };
                let Some((_, handle)) = handles.iter().find(|(m, _)| m.name == monitor.name) else {
                    continue;
                };
                if let Err(e) = self.open(cx, w, handle, &monitor.name) {
                    // Not again every few seconds: the menu shows it anew.
                    log!("cannot show dashboard window {}: {e}", w.id);
                    cx.places.retain(|p| p.screen != place.screen);
                    changed = true;
                    continue;
                }
                // Found by its id under another number or size, or remembered before
                // there were ids: remembered as it is now.
                let now = ScreenPlace {
                    monitor: monitor.name.clone(),
                    width: monitor.width,
                    height: monitor.height,
                    monitor_id: monitor.id.clone(),
                    ..place.clone()
                };
                if now != place
                    && let Some(p) = cx.places.iter_mut().find(|p| p.screen == place.screen)
                {
                    *p = now;
                    changed = true;
                }
            }
        }
        self.look_again(cx.places);
        changed
    }

    /// Sets when to look at the monitors again: not at all without a window to show.
    fn look_again(&mut self, places: &[ScreenPlace]) {
        let busy = !places.is_empty() || !self.shown.is_empty();
        self.check_at = busy.then(|| Instant::now() + CHECK_EVERY);
        if !busy {
            self.owner = None;
        }
    }

    /// Shows a dashboard window on a monitor (the menu's choice), remembers it
    /// there, and has the service draw it at the monitor's size. Returns whether
    /// `cx.places` changed.
    pub fn show(&mut self, cx: &mut Ctx<'_>, screen: &str, monitor: &str) -> Result<bool, Why> {
        let handles = read_monitors(cx.target);
        let (m, handle) = handles
            .iter()
            .find(|(m, _)| m.name == monitor)
            .ok_or_else(|| Why::new(&messages::MONITOR_GONE, &[]))?;
        let list = self.list.as_ref().ok_or_else(|| Why::new(&messages::NO_ANSWER, &[]))?;
        let w = list
            .windows
            .iter()
            .find(|w| w.id == screen)
            .cloned()
            .ok_or_else(|| Why::new(&messages::WINDOW_GONE, &[]))?;
        let limits = list.limits;
        if let Some(s) = self.shown.iter_mut().find(|s| s.screen == screen) {
            if s.monitor != monitor {
                log!("moving dashboard window {screen} to {monitor}");
                s.window.fill(rect_of(handle));
                s.monitor = monitor.to_string();
            }
            if s.window.is_minimised() {
                s.window.restore();
            }
        } else {
            self.open(cx, &w, handle, monitor)?;
        }
        let place = ScreenPlace {
            screen: screen.to_string(),
            monitor: monitor.to_string(),
            width: m.width,
            height: m.height,
            monitor_id: m.id.clone(),
        };
        let changed = match cx.places.iter_mut().find(|p| p.screen == screen) {
            Some(p) if *p == place => false,
            Some(p) => {
                *p = place;
                true
            }
            None => {
                cx.places.push(place);
                true
            }
        };
        let (width, height) = screens::fit_size(m.width, m.height, &limits);
        if (width, height) != (w.width, w.height) {
            let _ = self.worker.send(Cmd::FitScreen {
                id: w.id.clone(),
                width,
                height,
            });
        }
        self.monitors = handles.into_iter().map(|(m, _)| m).collect();
        self.check_at = Some(Instant::now() + CHECK_EVERY);
        Ok(changed)
    }

    /// Closes a dashboard window and forgets it. Returns whether `places` changed.
    pub fn close(&mut self, screen: &str, places: &mut Vec<ScreenPlace>) -> bool {
        self.shown.retain(|s| s.screen != screen);
        let before = places.len();
        places.retain(|p| p.screen != screen);
        self.look_again(places);
        places.len() != before
    }

    /// Something happened to the windows: `None` when nothing changed for the app, else
    /// whether `cx.places` changed.
    pub fn event(&mut self, cx: &mut Ctx<'_>, event: ScreenEvent) -> Option<bool> {
        match event {
            // (One closed meanwhile is none any more.)
            ScreenEvent::Window { screen, .. } if !self.shown.iter().any(|s| s.screen == screen) => None,
            ScreenEvent::Window { screen, told: Told::Close } => {
                log!("dashboard window {screen} closed");
                Some(self.close(&screen, cx.places))
            }
            // Windows moves a window whose monitor went away onto another one.
            ScreenEvent::Window { told: Told::Moved, .. } => Some(self.sync(cx, false)),
            ScreenEvent::All(Heard::Displays) => Some(self.sync(cx, true)),
            ScreenEvent::All(Heard::Away(away)) => {
                self.away = away;
                for s in &self.shown {
                    s.window.away(away);
                }
                None
            }
        }
    }

    /// The service is there again: the windows don't wait to find out.
    pub fn retry(&self) {
        for s in &self.shown {
            s.window.retry();
        }
    }

    /// Closes every window (the app quits); they are shown again at its next start.
    pub fn close_all(&mut self) {
        self.shown.clear();
        self.owner = None;
        self.check_at = None;
    }
}
