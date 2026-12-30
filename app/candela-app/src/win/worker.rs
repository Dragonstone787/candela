//! The worker thread: everything that talks to the service or waits for it
//! (polling its state, the menu's actions, starting and restarting it), so the
//! tray icon and the window never wait.

use super::app::{SignInFor, UserEvent};
use super::autostart;
use super::service::{self, program_dir};
use super::sys::{self, Com, Kind};
use crate::api::{Client, Profiles, ScreenWindows, Status, TrayValues};
use crate::config;
use crate::instance_file::Instance;
use crate::log::log;
use crate::model::{Busy, ServiceAutostart, ServiceView, lighting_turns_on, restart_wait, start_failed_quietly};
use crate::notices::Notified;
use crate::words::{self, Lang, Text, Why, menu, messages, under};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime};
use tao::event_loop::EventLoopProxy;

/// How often the menu's state is refreshed while nothing else asks for it (the
/// service does when an alert starts or ends: `Instance::listen`).
const POLL: Duration = Duration::from_secs(10);
/// How often while an alert counts down to a shutdown: the menu and the tooltip
/// show the time left.
const POLL_COUNTDOWN: Duration = Duration::from_secs(1);
/// How often a value drawn as the tray icon is refreshed, only while one is
/// (Settings → System → Tray icon).
const ICON_POLL: Duration = Duration::from_secs(3);
/// How long a starting service may take to answer.
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// How long the app waits at login for the login task to start the service.
const LOGIN_WAIT: Duration = Duration::from_secs(45);
/// How long a stopping service may take (it hands every device back first).
const STOP_TIMEOUT: Duration = Duration::from_secs(30);

/// What the UI asks the worker to do.
pub enum Cmd {
    /// Read the service's state now.
    Refresh,
    /// Make sure the service runs (start it if not), then report `Ready` or `Failed`.
    /// `at_login`: the app was started at login, when the login task may still be
    /// about to start the service.
    Ensure {
        at_login: bool,
    },
    ToggleLighting,
    ActivateProfile(String),
    /// Stop the service gracefully and start it again (or just start it).
    Restart,
    /// Stop the service gracefully, then quit the app.
    QuitAll,
    /// Cancel the countdown to a shutdown or sleep an alert started.
    CancelCountdown,
    /// Put the website's look back to Candela's own (a theme made it hard to use).
    ResetTheme,
    /// Every graphics card back to its stock clocks ("GPU to stock").
    GpuStock,
    /// Get a one-time ticket that signs a window or the browser in (see
    /// `api.rs`), and hand it back (`UserEvent::Ticket`).
    Ticket(SignInFor),
    /// Have the service draw a dashboard window (its id) at a monitor's size.
    FitScreen {
        id: String,
        width: u32,
        height: u32,
    },
}

/// Size and time of a file, to notice when an update replaced it.
type Fingerprint = (u64, Option<SystemTime>);

fn fingerprint(path: &Path) -> Option<Fingerprint> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()))
}

struct Worker {
    proxy: EventLoopProxy<UserEvent>,
    /// Where this account's service is (see [`config::service_endpoint`]).
    bind: String,
    /// The instance it answers as there (its id and the proof of its secret).
    instance: Option<Instance>,
    client: Option<Client>,
    view: ServiceView,
    /// This program and how it looked at start (see [`Worker::check_for_update`]).
    exe: Option<(PathBuf, Fingerprint)>,
    relaunch_asked: bool,
    /// When the state was last read in full.
    refreshed: Instant,
    /// The alerts that notify, as last seen (when they came on, when they were
    /// last on), on the clock that starts at `started`.
    notified: Notified,
    started: Instant,
}

/// Says what didn't work, and under it why.
fn failed(what: &Text, why: &str) {
    sys::message(under(words::speaks().of_text(what), why), Kind::Error);
}

/// Where the service's log is, for a message.
fn service_log() -> String {
    messages::service_log(words::speaks(), config::service_log_path().as_deref())
}

/// Starts the worker; returns the channel for its commands.
pub fn spawn(proxy: EventLoopProxy<UserEvent>) -> Sender<Cmd> {
    let (tx, rx) = mpsc::channel();
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| fingerprint(&p).map(|f| (p, f)));
    let mut worker = Worker {
        proxy,
        bind: String::new(),
        instance: None,
        client: None,
        view: ServiceView::default(),
        exe,
        relaunch_asked: false,
        refreshed: Instant::now(),
        notified: Notified::default(),
        started: Instant::now(),
    };
    worker.reload_endpoint();
    std::thread::Builder::new()
        .name("service".into())
        .spawn(move || worker.run(rx))
        .expect("starting the worker thread");
    tx
}

impl Worker {
    fn run(mut self, rx: Receiver<Cmd>) {
        let _com = Com::init();
        self.refresh();
        loop {
            // While an alert counts down to a shutdown, the menu and the tooltip show
            // the time left: the state is read every second then.
            let counting = self
                .view
                .status
                .as_ref()
                .is_some_and(|s| s.alerts.countdown.is_some());
            let period = if counting { POLL_COUNTDOWN } else { POLL };
            let due = period.saturating_sub(self.refreshed.elapsed());
            let icon = self.view.status.as_ref().is_some_and(|s| s.tray.icon);
            match rx.recv_timeout(if icon { due.min(ICON_POLL) } else { due }) {
                Ok(cmd) => self.handle(cmd),
                Err(RecvTimeoutError::Timeout) if self.refreshed.elapsed() >= period => {
                    self.refresh();
                }
                // Between full reads, only the value drawn as the icon.
                Err(RecvTimeoutError::Timeout) => self.refresh_tray(),
                Err(RecvTimeoutError::Disconnected) => break,
            }
            self.check_for_update();
        }
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Refresh => {
                self.refresh();
            }
            Cmd::Ensure { at_login } => self.ensure(at_login),
            Cmd::ToggleLighting => self.toggle_lighting(),
            Cmd::ActivateProfile(name) => {
                if let Some(c) = &self.client
                    && let Err(e) = c.activate_profile(&name)
                {
                    log!("activating profile {name:?}: {e}");
                    let what = words::speaks().say(&messages::PROFILE_FAILED, &[("name", &name)]);
                    sys::message(under(&what, &e), Kind::Error);
                }
                self.refresh();
            }
            Cmd::Restart => self.restart(),
            Cmd::QuitAll => self.quit_all(),
            Cmd::CancelCountdown => {
                if let Some(c) = &self.client {
                    match c.cancel_countdown() {
                        Ok(_) => log!("the countdown of an alert was cancelled from the tray"),
                        Err(e) => {
                            log!("cancelling the countdown: {e}");
                            failed(&messages::COUNTDOWN_FAILED, &e);
                        }
                    }
                }
                self.refresh();
            }
            Cmd::ResetTheme => {
                if let Some(c) = &self.client {
                    match c.reset_theme() {
                        Ok(()) => log!("the theme was reset from the tray"),
                        Err(e) => {
                            log!("resetting the theme: {e}");
                            failed(&messages::THEME_FAILED, &e);
                        }
                    }
                }
            }
            Cmd::GpuStock => {
                // Without the service the command line does it: `candela gpu-stock`.
                let lang = words::speaks();
                let result = match &self.client {
                    Some(c) => c.gpu_stock().map_err(Why::from),
                    None => Err(Why::new(&menu::NOT_RUNNING, &[])),
                };
                match result {
                    Ok(cards) => {
                        let lines = |lang| cards.iter().map(|c| c.line(lang)).collect::<Vec<_>>();
                        log!("GPU to stock from the tray: {}", lines(Lang::En).join("; "));
                        let text = if cards.is_empty() {
                            lang.of_text(&messages::NO_CARD).to_string()
                        } else {
                            under(&format!("{}{}", lang.of_text(&menu::GPU_STOCK), lang.colon()), &lines(lang).join("\n"))
                        };
                        let all_ok = cards.iter().all(|c| c.ok);
                        sys::message(text, if all_ok { Kind::Info } else { Kind::Warning });
                    }
                    Err(e) => {
                        log!("GPU to stock from the tray: {e}");
                        failed(&messages::STOCK_FAILED, &under(&e.said, lang.of_text(&messages::STOCK_COMMAND)));
                    }
                }
            }
            Cmd::Ticket(target) => {
                // Without one the page opens all the same, and says how to sign in.
                let ticket = match &self.client {
                    Some(c) => c.ticket().inspect_err(|e| log!("signing the website in: {e}")).ok(),
                    None => None,
                };
                self.send(UserEvent::Ticket { target, ticket });
            }
            Cmd::FitScreen { id, width, height } => {
                if let Some(c) = &self.client
                    && let Err(e) = c.resize_window(&id, width, height)
                {
                    log!("drawing dashboard window {id} at {width} × {height}: {e}");
                }
                self.refresh();
            }
        }
    }

    fn send(&self, event: UserEvent) {
        let _ = self.proxy.send_event(event);
    }

    /// Reads again where this account's service is (a new start may listen on
    /// another port, with a new id); `true` when that changed.
    fn reload_endpoint(&mut self) -> bool {
        let (bind, instance) = config::service_endpoint();
        if bind == self.bind && instance == self.instance {
            return false;
        }
        log!(
            "service address: {bind}{}",
            if instance.is_some() { "" } else { " (its setting: no instance file)" }
        );
        self.client = Client::new(&bind, instance.clone());
        self.bind = bind;
        self.instance = instance;
        true
    }

    /// Whether this account's service runs (answering or not: it may be starting,
    /// or handing devices back): the process its instance file names. Another
    /// account's `candela.exe` doesn't count.
    fn own_service_running(&self) -> bool {
        config::service_instance().is_some_and(|i| service::service_pid_alive(i.pid))
    }

    fn publish(&mut self, view: ServiceView) {
        if view != self.view {
            self.view = view.clone();
            self.send(UserEvent::Service(Box::new(view)));
        }
    }

    fn set_busy(&mut self, busy: Option<Busy>) {
        let view = ServiceView {
            busy,
            ..self.view.clone()
        };
        self.publish(view);
    }

    /// This account's service's state, where it is now: `None` while it doesn't
    /// answer.
    fn read_state(&mut self) -> Option<(Status, Option<Profiles>, Option<ScreenWindows>)> {
        let read = |c: &Client| c.status().ok().map(|s| (s, c.profiles().ok(), c.windows().ok()));
        if let Some(state) = self.client.as_ref().and_then(read) {
            return Some(state);
        }
        // It may have started again since, elsewhere (see `reload_endpoint`).
        if self.reload_endpoint() {
            return self.client.as_ref().and_then(read);
        }
        None
    }

    /// Reads the service's state and tells the UI; true when it answers.
    fn refresh(&mut self) -> bool {
        self.refreshed = Instant::now();
        let (status, profiles, windows) = match self.read_state() {
            Some((s, p, w)) => (Some(s), p, w),
            None => (None, None, None),
        };
        let up = status.is_some();
        let tray = status.as_ref().and_then(|s| self.read_tray(s));
        let busy = self.view.busy;
        let view = ServiceView {
            status,
            profiles,
            busy,
            windows,
            tray,
        };
        // Every full read, also when nothing else changed: an alert may have ended
        // and come on again in between.
        let notices = self.notified.notices(&view, self.started.elapsed().as_secs_f64());
        self.publish(view);
        if !notices.is_empty() {
            self.send(UserEvent::Notify(notices));
        }
        up
    }

    /// The temperatures for the tray, when the service says one of them is on.
    fn read_tray(&self, status: &Status) -> Option<TrayValues> {
        if !status.tray.temps && !status.tray.icon {
            return None;
        }
        self.client.as_ref()?.tray().ok()
    }

    /// Reads the value drawn as the tray icon again (every few seconds while one
    /// is).
    fn refresh_tray(&mut self) {
        let Some(status) = self.view.status.clone() else {
            return;
        };
        let tray = self.read_tray(&status);
        let view = ServiceView {
            tray,
            ..self.view.clone()
        };
        self.publish(view);
    }

    /// Whether this account's service answers, wherever its instance file says it
    /// is now.
    fn answers(&mut self) -> bool {
        if self.client.as_ref().is_some_and(|c| c.status().is_ok()) {
            return true;
        }
        self.reload_endpoint() && self.client.as_ref().is_some_and(|c| c.status().is_ok())
    }

    /// Waits up to `timeout` for this account's service to appear or answer (after
    /// the login task was asked to start one).
    fn wait_for_process(&mut self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if self.own_service_running() || self.answers() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        false
    }

    /// Waits up to `timeout` for the service to answer.
    fn wait_until_up(&mut self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if self.answers() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    fn ready(&self) {
        self.send(UserEvent::Ready(config::ui_url(&self.bind)));
    }

    fn not_answering(&self) -> Why {
        messages::not_answering(&self.bind).and(&service_log())
    }

    /// Starts the service unless it runs or is starting already.
    fn start_service(&mut self, at_login: bool) -> Result<(), Why> {
        if self.own_service_running() {
            // Starting (the login task, an earlier start) or busy: never a second copy.
            return if self.wait_until_up(START_TIMEOUT) {
                Ok(())
            } else {
                Err(self.not_answering())
            };
        }
        if at_login && autostart::query().service != ServiceAutostart::Off {
            // Windows starts the service at login too; give it the time to.
            log!("waiting for the login task to start the service");
            let deadline = Instant::now() + LOGIN_WAIT;
            while Instant::now() < deadline {
                if self.answers() {
                    return Ok(());
                }
                if self.own_service_running() {
                    return if self.wait_until_up(START_TIMEOUT) {
                        Ok(())
                    } else {
                        Err(self.not_answering())
                    };
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            log!("the service did not start at login; starting it");
        }
        let dir = program_dir().ok_or_else(|| Why::new(&messages::NO_FOLDER, &[]))?;
        service::start(&dir, |timeout| self.wait_for_process(timeout))?;
        if self.wait_until_up(START_TIMEOUT) {
            log!("the service started");
            Ok(())
        } else {
            let seconds = START_TIMEOUT.as_secs().to_string();
            Err(Why::new(&messages::NOT_UP, &[("n", &seconds)]).and(&service_log()))
        }
    }

    fn ensure(&mut self, at_login: bool) {
        if self.refresh() {
            self.ready();
            return;
        }
        self.set_busy(Some(Busy::Starting));
        let result = self.start_service(at_login);
        self.set_busy(None);
        self.refresh();
        match result {
            Ok(()) => self.ready(),
            Err(e) => {
                log!("starting the service: {e}");
                let quiet = start_failed_quietly(at_login, self.own_service_running());
                self.send(UserEvent::Failed { message: e.said, quiet });
            }
        }
    }

    fn toggle_lighting(&mut self) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let result = client.status().and_then(|status| client.set_lighting(lighting_turns_on(status.brightness)));
        if let Err(e) = result {
            log!("lighting switch: {e}");
            failed(&messages::LIGHTING_FAILED, &e);
        }
        self.refresh();
    }

    fn restart(&mut self) {
        self.set_busy(Some(Busy::Restarting));
        if let Some(client) = self.client.clone()
            && client.status().is_ok()
        {
            // The process its instance file names (it answered with that id), or for
            // a service older than the file the one listening there.
            let pid = config::service_instance()
                .filter(|i| self.instance.as_ref().is_some_and(|mine| mine.id == i.id))
                .map(|i| i.pid)
                .or_else(|| service::listener_pid(client.addr()));
            log!("restarting the service (process {pid:?})");
            let stopping = match client.shutdown() {
                Ok(stopping) => stopping,
                Err(e) => {
                    log!("stopping the service: {e}");
                    self.set_busy(None);
                    self.refresh();
                    failed(&messages::RESTART_FAILED, &e);
                    return;
                }
            };
            // A screen's memory being written: the service ends once it is, and ending
            // it meanwhile would cut it off. Either way the app waits on and starts the
            // service as soon as the old one has ended.
            let wait = restart_wait(stopping, STOP_TIMEOUT);
            if let Some(writing) = wait.writing {
                log!("the service waits for a screen's memory to be written, up to {} s", writing.as_secs());
                sys::message(messages::restarts_after_write(writing).said, Kind::Info);
            }
            if !service::wait_for_exit(pid, wait.advice_after) {
                log!("the service did not stop within {} s; waiting on", wait.advice_after.as_secs());
                sys::message(messages::not_stopped(wait.advice_after.as_secs()).said, Kind::Error);
                if !service::wait_for_exit(pid, wait.give_up_after - wait.advice_after) {
                    log!("the service did not stop");
                    self.set_busy(None);
                    self.refresh();
                    return;
                }
            }
        }
        self.reload_endpoint();
        let result = self.start_service(false);
        self.set_busy(None);
        self.refresh();
        match result {
            Ok(()) => self.ready(),
            Err(e) => {
                log!("starting the service: {e}");
                self.send(UserEvent::Failed {
                    message: e.said,
                    quiet: false,
                });
            }
        }
    }

    fn quit_all(&mut self) {
        if let Some(client) = &self.client {
            match client.shutdown() {
                Ok(_) => log!("asked the service to stop"),
                Err(e) if client.status().is_ok() => {
                    log!("stopping the service: {e}");
                    sys::message_and_wait(&under(words::speaks().of_text(&messages::KEEPS_RUNNING), &e), Kind::Warning);
                }
                Err(_) => {}
            }
        }
        self.send(UserEvent::Exit);
    }

    /// Notices when an update replaced this program's file (the service's updater
    /// renames the running copy to `*.old`); the UI then restarts into it.
    fn check_for_update(&mut self) {
        if self.relaunch_asked {
            return;
        }
        let Some((path, was)) = &self.exe else {
            return;
        };
        if let Some(now) = fingerprint(path)
            && now != *was
        {
            log!("{} was replaced by an update", path.display());
            self.relaunch_asked = true;
            self.send(UserEvent::Relaunch(path.clone()));
        }
    }
}
