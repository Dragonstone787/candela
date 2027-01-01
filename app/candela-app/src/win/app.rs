//! The event loop on the main thread: the tray icon with its menu, the window
//! that shows the control website in WebView2, and the dashboard windows
//! (`screens.rs`).

use super::autostart;
use super::menu::{Action, TrayMenu};
use super::notify::Notifier;
use super::screens::{Ctx, ScreenEvent, Screens};
use super::single::Instance;
use super::sys::{self, Com, Kind};
use super::webview::{self, Web};
use super::worker::{self, Cmd};
use crate::config::{self, Navigation};
use crate::crash::{self, Crashes, Failure, Recovery};
use crate::log::log;
use crate::model::{self, Autostart, ServiceView};
use crate::notices::{self, Notice};
use crate::paint::{self, Rgb};
use crate::settings::{self, AppSettings, WindowPlace};
use crate::tray_look::Look;
use crate::view::{self, Do, Holds, Load, Seen, Shows, View};
use crate::words::{self, messages, under};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use tao::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::platform::windows::{IconExtWindows, WindowExtWindows};
use tao::window::{Icon as WindowIcon, Window, WindowBuilder};
use tray_icon::menu::MenuEvent;
use tray_icon::{
    Icon as TrayImage, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};
use wry::{MemoryUsageLevel, NewWindowResponse, WebContext, WebViewBuilder, WebViewExtWindows};

/// How long after its start the app introduces its alerts (not in the rush of
/// signing in), and how soon it looks again when that isn't a quiet moment.
const INTRODUCE_AFTER: Duration = Duration::from_secs(60);
const INTRODUCE_AGAIN: Duration = Duration::from_secs(30);
/// The icon in the program's resources (see build.rs).
const ICON: u16 = 1;

/// Events for the main thread, from the tray, the menu and the other threads.
pub enum UserEvent {
    Tray(TrayIconEvent),
    Menu(MenuEvent),
    /// Another start of the app asks for the window.
    Show,
    /// The service's state now (boxed: the other events are small).
    Service(Box<ServiceView>),
    /// How Candela starts with Windows, as read now.
    Autostart(Autostart),
    /// The checkbox's change has finished (or failed): the state now.
    AutostartChanged(Autostart),
    /// The first-start setup has finished: the state now, and whether the service
    /// should be restarted (through its new login task, with administrator rights).
    SetupDone { state: Autostart, restart: bool },
    /// The service answers at this URL.
    Ready(String),
    /// The service could not be started. `quiet`: at login, nobody is waiting for it.
    Failed {
        message: String,
        quiet: bool,
    },
    /// An update replaced this program (the file at that path): restart into it.
    Relaunch(PathBuf),
    /// Alerts to tell of with a Windows notification.
    Notify(Vec<Notice>),
    /// Something happened to the dashboard windows.
    Screens(ScreenEvent),
    /// The page in the window says the service doesn't know it (its sign-in cookie is
    /// missing or old): sign it in again.
    SignInAsked,
    /// The worker's one-time ticket for a page to sign in with (`None`: there is
    /// none to be had; the page then opens unsigned and says how to sign in).
    Ticket { target: SignInFor, ticket: Option<String> },
    /// A notification was clicked: the window, on the alerts.
    ShowAlerts,
    /// A notification with a page of its own was clicked: the window, on it.
    ShowPage(String),
    /// The window needs its web view (again): built from the event loop, never
    /// inside a window's own message.
    BuildView,
    /// The web view is there. What came in while it was being built (the service's
    /// answer, mostly) has been heard before this.
    ViewBuilt,
    /// Part of a web view's browser engine failed: `what`, for the log.
    ViewFailed { view: u64, failure: Failure, what: String },
    /// The background of the website, as the page in the window paints it.
    PageColour(Rgb),
    /// What the page in the window would lose with its web view.
    PageHolds(Holds),
    Exit,
}

/// What a sign-in ticket is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInFor {
    /// The main window.
    Window,
    /// The default browser, when no window can be made.
    Browser,
}

/// How soon the page may ask again to be signed in: one that stays unsigned (no
/// token to be had) must not load again and again.
const SIGN_IN_GAP: Duration = Duration::from_secs(30);

pub struct Options {
    /// Started at login, or by the app an update replaced: only the tray icon, no
    /// window.
    pub autostart: bool,
    /// Started at login itself: the service's "Window at sign-in" setting applies.
    pub at_sign_in: bool,
}

struct MainWindow {
    // Declared first, so the web view is dropped before its window.
    /// `None` while nobody looks at the window for long (see [`View`]).
    webview: Option<Web>,
    window: Window,
    /// Whether the window is looked at, and what that means for its web view.
    view: View,
    shows: Shows,
    /// The colour under the page.
    colour: Rgb,
    /// When the window asked for its web view, until its page is there (for the log).
    opening: Option<Instant>,
    /// The service's version when the website was loaded into the window.
    site_version: Option<String>,
    /// A ticket to sign it in is on its way (see [`App::load_site_if_ready`]).
    signing_in: bool,
}

struct App {
    proxy: EventLoopProxy<UserEvent>,
    worker: Sender<Cmd>,
    instance: Option<Instance>,
    autostart_launch: bool,
    /// Started with Windows and the window not opened yet: once the service
    /// answers, its start-up setting says whether to open it.
    open_at_login_pending: bool,
    menu: TrayMenu,
    tray: Option<TrayIcon>,
    /// Windows notifications, once the tray icon is there.
    notifier: Option<Notifier>,
    /// When to introduce the alerts, until that is done (see [`App::introduce_alerts`]).
    introduce_at: Option<Instant>,
    tooltip: String,
    /// The value drawn as the icon and whether the taskbar was light, or `None`
    /// for Candela's own icon, how that looks, and the icon's side in pixels.
    icon_shown: (Option<(String, bool)>, Look, i32),
    window: Option<MainWindow>,
    /// The dashboard windows.
    screens: Screens,
    /// A page of the website to open the window on, once it loads (e.g. `#/devices`).
    open_hash: Option<String>,
    /// The page (`#…`) the window was on when it last had to load the website
    /// again (its engine closed, signed in again): it opens there.
    left_at: String,
    web_context: WebContext,
    settings: AppSettings,
    settings_path: Option<PathBuf>,
    /// Where the window was while neither maximised nor minimised.
    place: Option<WindowPlace>,
    service: ServiceView,
    autostart: Option<Autostart>,
    autostart_busy: bool,
    /// The control website's URL (shared with the window's navigation filter).
    site: Rc<RefCell<String>>,
    /// The service answered at `site`, last we heard.
    ready: bool,
    /// Why the service could not be started, for a window that has no web view yet
    /// to say it.
    failure: Option<String>,
    /// A web view could be built, so this PC can show the window.
    built_once: bool,
    /// How often the window's web view failed of late.
    crashes: Crashes,
    /// No window could be made: the website opens in Edge or the default browser.
    browser_fallback: bool,
    open_browser_when_ready: bool,
    last_refresh: Option<Instant>,
    last_autostart_query: Option<Instant>,
    relaunch: Option<PathBuf>,
    /// When the page last asked to be signed in again.
    sign_in_asked: Option<Instant>,
    exit: bool,
}

/// Runs the app until it quits.
pub fn run(options: Options, instance: Instance) -> ! {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let p = proxy.clone();
    TrayIconEvent::set_event_handler(Some(move |e| {
        let _ = p.send_event(UserEvent::Tray(e));
    }));
    let p = proxy.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        let _ = p.send_event(UserEvent::Menu(e));
    })));

    let settings_path = config::app_settings_path();
    let settings = settings_path
        .as_deref()
        .map(AppSettings::load)
        .unwrap_or_default();
    words::speak(words::first(settings.language.as_deref()));
    let worker = worker::spawn(proxy.clone());
    let (p, w) = (proxy.clone(), worker.clone());
    instance.listen(
        move || {
            let _ = p.send_event(UserEvent::Show);
        },
        move || {
            let _ = w.send(Cmd::Refresh);
        },
    );
    // The service should run while the app does (started at login, the login task
    // may still be on its way).
    let _ = worker.send(Cmd::Ensure {
        at_login: options.autostart,
    });
    query_autostart(proxy.clone());

    let site = config::ui_url(&config::service_endpoint().0);
    let screens = Screens::new(worker.clone());
    let mut app = App {
        proxy,
        worker,
        instance: Some(instance),
        autostart_launch: options.autostart,
        open_at_login_pending: options.at_sign_in,
        menu: TrayMenu::new(words::speaks()),
        tray: None,
        notifier: None,
        introduce_at: None,
        tooltip: String::new(),
        icon_shown: (None, Look::default(), 0),
        window: None,
        screens,
        open_hash: None,
        left_at: String::new(),
        web_context: WebContext::new(config::webview_data_dir()),
        place: settings.window,
        settings,
        settings_path,
        service: ServiceView::default(),
        autostart: None,
        autostart_busy: false,
        site: Rc::new(RefCell::new(site)),
        ready: false,
        failure: None,
        built_once: false,
        crashes: Crashes::default(),
        browser_fallback: false,
        open_browser_when_ready: false,
        last_refresh: None,
        last_autostart_query: Some(Instant::now()),
        relaunch: None,
        sign_in_asked: None,
        exit: false,
    };
    // Explorer keeps showing the icon it cached for the Start-menu entry or a
    // pinned taskbar button after an update changed it, until it is told to look
    // again: once per version.
    let version = env!("CANDELA_VERSION");
    if app.settings.icons_refreshed.as_deref() != Some(version) {
        sys::refresh_shell_icons();
        app.settings.icons_refreshed = Some(version.to_string());
        app.save_settings();
    }
    event_loop.run(move |event, target, control_flow| app.handle(event, target, control_flow))
}

/// Reads how Candela starts with Windows (on a thread: it asks the Task Scheduler).
fn query_autostart(proxy: EventLoopProxy<UserEvent>) {
    std::thread::spawn(move || {
        let _com = Com::init();
        let _ = proxy.send_event(UserEvent::Autostart(autostart::query()));
    });
}

/// A colour as tao and wry take it.
fn opaque([r, g, b]: Rgb) -> (u8, u8, u8, u8) {
    (r, g, b, 0xff)
}

/// Small and large window icons for the window's DPI, from the program's icon.
pub(super) fn set_window_icons(window: &Window) {
    let scale = window.scale_factor();
    let size = |base: f64| {
        let px = (base * scale).round() as u32;
        PhysicalSize::new(px, px)
    };
    if let Ok(icon) = WindowIcon::from_resource(ICON, Some(size(16.0))) {
        window.set_window_icon(Some(icon));
    }
    if let Ok(icon) = WindowIcon::from_resource(ICON, Some(size(32.0))) {
        window.set_taskbar_icon(Some(icon));
    }
}

impl App {
    fn handle(
        &mut self,
        event: Event<'_, UserEvent>,
        target: &EventLoopWindowTarget<UserEvent>,
        control_flow: &mut ControlFlow,
    ) {
        match event {
            Event::NewEvents(StartCause::Init) => self.start(target),
            Event::UserEvent(e) => self.user_event(e, target),
            Event::WindowEvent { event, .. } => self.window_event(event),
            Event::LoopDestroyed => {
                self.save_settings();
                // The process ends right after this event: take the tray icon away
                // now, or it lingers until the mouse passes over it (Setup and
                // signing out close the app this way).
                self.tray = None;
            }
            _ => {}
        }
        if self.exit {
            *control_flow = ControlFlow::Exit;
            return;
        }
        if self.screens.check_at().is_some_and(|at| Instant::now() >= at) {
            self.sync_screens(target, true);
        }
        if self.introduce_at.is_some_and(|at| Instant::now() >= at) {
            self.introduce_alerts();
        }
        if let Some(w) = &mut self.window {
            let step = w.view.due(w.shows == Shows::Website, Instant::now());
            self.act(step);
        }
        let view_at = self.window.as_ref().and_then(|w| w.view.due_at());
        let next = [view_at, self.screens.check_at(), self.introduce_at];
        *control_flow = match next.into_iter().flatten().min() {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        };
    }

    fn start(&mut self, target: &EventLoopWindowTarget<UserEvent>) {
        let mut builder = TrayIconBuilder::new()
            .with_id("candela")
            .with_tooltip("Candela")
            .with_menu(Box::new(self.menu.menu.clone()))
            .with_menu_on_left_click(false);
        match TrayImage::from_resource(ICON, None) {
            Ok(icon) => builder = builder.with_icon(icon),
            Err(e) => log!("cannot load the tray icon: {e}"),
        }
        match builder.build() {
            Ok(tray) => self.tray = Some(tray),
            Err(e) => log!("cannot create the tray icon: {e}"),
        }
        self.notifier = Some(Notifier::new(self.proxy.clone()));
        if !self.settings.alerts_introduced {
            self.introduce_at = Some(Instant::now() + INTRODUCE_AFTER);
        }
        self.tooltip = "Candela".into();
        self.update_menu();
        if !self.autostart_launch {
            self.show_window(target);
        }
    }

    fn user_event(&mut self, event: UserEvent, target: &EventLoopWindowTarget<UserEvent>) {
        match event {
            UserEvent::Tray(TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }) => self.show_window(target),
            // The pointer is on the icon: freshen the menu before it opens.
            UserEvent::Tray(TrayIconEvent::Enter { .. }) => {
                self.refresh_soon();
                self.sync_screens(target, false);
            }
            UserEvent::Tray(_) => {}
            UserEvent::Menu(e) => self.menu_event(&e, target),
            UserEvent::Show => self.show_window(target),
            UserEvent::Service(view) => {
                let up = view.status.is_some() && view.busy.is_none();
                // Started with Windows: the window too, when Settings → System says so.
                if self.open_at_login_pending && let Some(status) = &view.status {
                    self.open_at_login_pending = false;
                    if status.open_window {
                        self.show_window(target);
                    }
                }
                // An alert started counting down to a shutdown or sleep: the window
                // shows the countdown, with the button that cancels it.
                let countdown = model::countdown_started(&self.service, &view);
                self.service = *view;
                self.follow_language();
                if up && !self.ready {
                    self.screens.retry();
                }
                self.ready = up;
                self.screens.set_list(self.service.windows.as_ref());
                self.sync_screens(target, false);
                self.load_site_if_ready();
                self.follow_service_version();
                if countdown {
                    log!("an alert counts down to a shutdown or sleep: showing the window");
                    self.show_window(target);
                }
            }
            UserEvent::Autostart(state) => {
                self.autostart = Some(state);
                self.update_menu();
                self.offer_setup(state);
            }
            UserEvent::SetupDone { state, restart } => {
                self.autostart = Some(state);
                self.autostart_busy = false;
                self.update_menu();
                if restart {
                    // Through the login task now: with administrator rights.
                    self.send(Cmd::Restart);
                }
            }
            UserEvent::AutostartChanged(state) => {
                self.autostart = Some(state);
                self.autostart_busy = false;
                self.update_menu();
            }
            UserEvent::Ready(url) => {
                if *self.site.borrow() != url {
                    *self.site.borrow_mut() = url;
                    if let Some(w) = &mut self.window {
                        w.shows = Shows::Nothing;
                    }
                }
                self.ready = true;
                self.failure = None;
                self.screens.retry();
                self.load_site_if_ready();
            }
            UserEvent::Failed { message, quiet } => self.start_failed(&message, quiet),
            UserEvent::Relaunch(path) => {
                if self.window.as_ref().is_some_and(|w| w.window.is_visible()) {
                    // Not while someone uses the window: when it is closed.
                    self.relaunch = Some(path);
                } else {
                    self.relaunch_into(path);
                }
            }
            UserEvent::Notify(list) => {
                if let Some(notifier) = &mut self.notifier {
                    for notice in &list {
                        notifier.show(notice, self.tray.as_ref());
                    }
                }
            }
            UserEvent::Screens(event) => {
                let mut cx = Ctx {
                    target,
                    places: &mut self.settings.screen_windows,
                    proxy: &self.proxy,
                };
                if let Some(changed) = self.screens.event(&mut cx, event) {
                    if changed {
                        self.save_settings();
                    }
                    self.update_menu();
                }
            }
            UserEvent::ShowAlerts => self.show_page(target, notices::ALERTS_PAGE),
            UserEvent::ShowPage(page) => self.show_page(target, &page),
            UserEvent::BuildView => {
                if let Err(e) = self.build_view() {
                    if self.built_once {
                        // The engine may need another moment after a crash.
                        log!("cannot build the window's web view again: {e}");
                        self.recover(Failure::Browser);
                    } else {
                        self.no_window(&e);
                    }
                }
            }
            UserEvent::ViewBuilt => {
                // (Not when the service's answer has it loading already.)
                if self.window.as_ref().is_some_and(|w| w.shows == Shows::Nothing && !w.signing_in) {
                    self.load_view();
                }
            }
            UserEvent::ViewFailed { view, failure, what } => self.view_failed(view, failure, &what),
            UserEvent::PageColour(colour) => self.page_colour(colour),
            UserEvent::PageHolds(holds) => {
                if let Some(w) = &mut self.window {
                    let step = w.view.answered(holds, Instant::now());
                    if step == Do::Nothing && holds != Holds::Nothing {
                        log!("the window's page stays in memory: {holds:?}");
                    }
                    self.act(step);
                }
            }
            UserEvent::SignInAsked => self.sign_in_again(),
            UserEvent::Ticket { target: what, ticket } => self.signed_in(what, ticket.as_deref()),
            UserEvent::Exit => self.quit(),
        }
    }

    fn menu_event(&mut self, event: &MenuEvent, target: &EventLoopWindowTarget<UserEvent>) {
        let Some(action) = self.menu.action(event.id()) else {
            return;
        };
        match action {
            Action::Open => self.show_window(target),
            Action::Lighting => self.send(Cmd::ToggleLighting),
            Action::Profile(name) => self.send(Cmd::ActivateProfile(name)),
            Action::Autostart => self.toggle_autostart(),
            Action::Service => self.send(Cmd::Restart),
            Action::ResetTheme => self.send(Cmd::ResetTheme),
            Action::GpuStock => self.send(Cmd::GpuStock),
            Action::Quit => self.quit(),
            Action::QuitAll => self.send(Cmd::QuitAll),
            Action::CancelCountdown => self.send(Cmd::CancelCountdown),
            Action::ShowScreen { screen, monitor } => self.show_screen(target, &screen, &monitor),
            Action::CloseScreen(screen) => {
                if self.screens.close(&screen, &mut self.settings.screen_windows) {
                    self.save_settings();
                }
            }
            Action::ScreensPage => self.show_page(target, "#/devices"),
        }
        // A click toggles check marks on its own; show the real state until the
        // service confirms the change.
        self.update_menu();
    }

    fn send(&self, cmd: Cmd) {
        let _ = self.worker.send(cmd);
    }

    fn refresh_soon(&mut self) {
        if self
            .last_refresh
            .is_none_or(|t| t.elapsed() > Duration::from_secs(2))
        {
            self.last_refresh = Some(Instant::now());
            self.send(Cmd::Refresh);
        }
        // Start-with-Windows can also change outside the app (`candela install`,
        // Task Manager's Startup apps).
        if !self.autostart_busy
            && self
                .last_autostart_query
                .is_none_or(|t| t.elapsed() > Duration::from_secs(30))
        {
            self.last_autostart_query = Some(Instant::now());
            query_autostart(self.proxy.clone());
        }
    }

    fn update_menu(&mut self) {
        let view = model::menu_view(&self.service, self.autostart, self.autostart_busy, words::speaks());
        self.menu.apply(&view);
        self.menu.apply_screens(&self.screens.menu(&self.settings.screen_windows));
        let tooltip = model::tooltip(&self.service, words::speaks());
        if tooltip != self.tooltip
            && let Some(tray) = &self.tray
        {
            let _ = tray.set_tooltip(Some(&tooltip));
            self.tooltip = tooltip;
        }
        self.update_icon();
    }

    /// The app speaks the language the service says, from now on and while none answers.
    fn follow_language(&mut self) {
        let Some(lang) = self.service.status.as_ref().and_then(|s| s.alerts.language) else {
            return;
        };
        words::speak(lang);
        if self.settings.language.as_deref() != Some(lang.tag()) {
            self.settings.language = Some(lang.tag().to_string());
            self.save_settings();
        }
    }

    /// Draws the value Settings → System chose as the icon, or puts Candela's icon
    /// back (no value, the service down, or the setting off), as things are (`tray_look.rs`).
    fn update_icon(&mut self) {
        let Some(tray) = &self.tray else {
            return;
        };
        let look = model::icon_look(&self.service);
        // The side too: after a change of the scaling, the icon is drawn again at its new size.
        let side = super::tray_value::side();
        let want = (model::icon_text(&self.service).map(|t| (t.to_string(), sys::light_taskbar())), look, side);
        if want == self.icon_shown {
            return;
        }
        let pixels = u32::try_from(side).ok().map(|s| (s, s));
        let icon = want
            .0
            .as_ref()
            .and_then(|(text, light)| super::tray_value::icon(text, *light, look.dot))
            .or_else(|| (look != Look::default()).then(|| super::tray_value::own_icon(ICON, look)).flatten())
            .or_else(|| TrayImage::from_resource(ICON, pixels).ok());
        if let Err(e) = tray.set_icon(icon) {
            log!("cannot change the tray icon: {e}");
        }
        self.icon_shown = want;
    }

    /// The first time the app is opened while Candela doesn't start with Windows,
    /// offers to set that up (the service with administrator rights, which RAM
    /// lighting needs, and this app in the tray), once. Then restarts the service
    /// through its new login task, so it has those rights right away.
    fn offer_setup(&mut self, state: Autostart) {
        if state.enabled() || self.settings.setup_offered || self.autostart_launch || self.autostart_busy {
            return;
        }
        self.settings.setup_offered = true;
        self.save_settings();
        self.autostart_busy = true;
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            // Administrator rights only where Candela can have them (an
            // administrator's account, a folder only administrators can change).
            let refusal = super::service::program_dir().and_then(|d| autostart::admin_refusal(&d));
            let yes = sys::ask(&messages::ask_setup(words::speaks(), refusal.as_ref().map(|why| why.said.as_str())));
            let _com = Com::init();
            let (state, restart) = if yes {
                match autostart::change(true, refusal.is_some()) {
                    Ok(state) => (state, state.service == model::ServiceAutostart::Task),
                    Err(e) => {
                        log!("first-start setup: {e}");
                        sys::message(under(words::speaks().of_text(&messages::SETUP_FAILED), &e.said), Kind::Error);
                        (autostart::query(), false)
                    }
                }
            } else {
                (autostart::query(), false)
            };
            let _ = proxy.send_event(UserEvent::SetupDone { state, restart });
        });
    }

    /// Shows the alerts' introduction (`notices::introduction`) once, in a quiet
    /// moment, unless Windows has asked already whether alerts may show in Do Not
    /// Disturb. Turned off in Windows' settings: at the app's next start, maybe.
    fn introduce_alerts(&mut self) {
        self.introduce_at = None;
        let Some(notifier) = self.notifier.as_mut().filter(|n| n.to_be_asked()) else {
            return;
        };
        // Not while Candela asks something itself (`offer_setup`), nor without a
        // service that could alert.
        let status = self.service.status.as_ref().filter(|_| !self.autostart_busy && sys::quiet_moment());
        if status.is_none() {
            self.introduce_at = Some(Instant::now() + INTRODUCE_AGAIN);
            return;
        }
        if notifier.show_toast(&notices::introduction(words::speaks())) {
            self.settings.alerts_introduced = true;
            self.save_settings();
        }
    }

    fn toggle_autostart(&mut self) {
        let Some(current) = self.autostart else {
            return;
        };
        if self.autostart_busy {
            return;
        }
        self.autostart_busy = true;
        let proxy = self.proxy.clone();
        autostart::change_in_background(!current.enabled(), move |state| {
            let _ = proxy.send_event(UserEvent::AutostartChanged(state));
        });
    }

    /// Opens the window, or brings it to the front. A new one shows at once, in the
    /// website's colour; its web view is built after that.
    fn show_window(&mut self, target: &EventLoopWindowTarget<UserEvent>) {
        if self.window.is_none() && !self.browser_fallback {
            // Without WebView2 on this PC no window flashes up before the browser.
            match webview::runtime().and_then(|_| self.create_window(target)) {
                Ok(w) => self.window = Some(w),
                Err(e) => return self.no_window(&e),
            }
        }
        if self.browser_fallback {
            self.open_in_browser();
        } else if let Some(w) = &self.window {
            w.window.set_visible(true);
            if w.window.is_minimized() {
                w.window.set_minimized(false);
            }
            w.window.set_focus();
            // Wakes the web view, or asks for one (and for the service).
            self.track_place();
            let Some(webview) = self.window.as_ref().and_then(|w| w.webview.as_ref()) else {
                return;
            };
            let _ = webview.focus();
        }
        // Starts the service if it isn't running; `Ready` then loads the website.
        self.send(Cmd::Ensure { at_login: false });
    }

    /// This PC can't show the window: the website opens in a browser, now and from
    /// now on.
    fn no_window(&mut self, why: &str) {
        log!("cannot create the window ({why}); the website opens in a browser instead");
        self.window = None;
        self.browser_fallback = true;
        self.open_in_browser();
        self.send(Cmd::Ensure { at_login: false });
    }

    /// Opens the website in the browser, once the service answers.
    fn open_in_browser(&mut self) {
        if self.ready {
            self.send(Cmd::Ticket(SignInFor::Browser));
        } else {
            self.open_browser_when_ready = true;
        }
    }

    /// The colour to open the window in: the website's, as last seen.
    fn background(&self) -> Rgb {
        self.settings.backgrounds.of(sys::dark_theme())
    }

    /// The page in the window has painted its background (first of all when it
    /// opens, then when its theme changes).
    fn page_colour(&mut self, colour: Rgb) {
        if let Some(w) = &mut self.window {
            if let Some(since) = w.opening.take() {
                log!("the window's page was there after {} ms", since.elapsed().as_millis());
            }
            if w.colour != colour {
                w.colour = colour;
                // Its edge while it is sized, and between two pages.
                w.window.set_background_color(Some(opaque(colour)));
                if let Some(webview) = &w.webview {
                    let _ = webview.set_background_color(opaque(colour));
                }
            }
        }
        if self.settings.backgrounds.saw(sys::dark_theme(), colour) {
            self.save_settings();
        }
    }

    /// Does what the window's [`View`] says about its web view.
    fn act(&mut self, step: Do) {
        let Some(w) = &mut self.window else {
            return;
        };
        match step {
            Do::Nothing => {}
            Do::Build => {
                w.opening = Some(Instant::now());
                // Painted now: building the web view keeps this thread busy.
                w.colour = self.settings.backgrounds.of(sys::dark_theme());
                w.window.set_background_color(Some(opaque(w.colour)));
                // What it will show goes by how the service is now, not how it was:
                // the worker looks while the web view is built.
                self.ready = false;
                self.failure = None;
                self.send(Cmd::Ensure { at_login: false });
                let _ = self.proxy.send_event(UserEvent::BuildView);
            }
            // A hidden page stops the live preview, which spares the service the
            // work.
            Do::Wake | Do::Rest => {
                let awake = step == Do::Wake;
                if let Some(webview) = &w.webview {
                    let _ = webview.set_visible(awake);
                    let _ = webview.set_memory_usage_level(match awake {
                        true => MemoryUsageLevel::Normal,
                        false => MemoryUsageLevel::Low,
                    });
                }
            }
            Do::Ask => {
                let proxy = self.proxy.clone();
                let asked = w.webview.as_ref().map(|webview| {
                    webview.evaluate_script_with_callback(view::HOLDS_SCRIPT, move |answer| {
                        let _ = proxy.send_event(UserEvent::PageHolds(Holds::read(&answer)));
                    })
                });
                // Without an answer the page counts as holding nothing.
                if let Some(Err(e)) = asked {
                    log!("cannot ask the page what it holds: {e}");
                }
            }
            Do::FreeView => {
                log!("closing the minimised window's web view to free its memory");
                self.remember_page();
                self.drop_view();
            }
            Do::FreeWindow => {
                log!("closing the hidden window to free its memory");
                self.remember_page();
                self.window = None;
            }
        }
    }

    /// Closes the window's web view; the window stays.
    fn drop_view(&mut self) {
        let Some(w) = &mut self.window else {
            return;
        };
        if let Some(webview) = w.webview.take() {
            webview.close(&w.window);
        }
        w.shows = Shows::Nothing;
        w.site_version = None;
        w.signing_in = false;
    }

    /// Part of a web view's browser engine failed: the window's, unless it was replaced
    /// meanwhile.
    fn view_failed(&mut self, view: u64, failure: Failure, what: &str) {
        if self.window.as_ref().and_then(|w| w.webview.as_ref()).is_some_and(|web| web.id == view) {
            log!("the window's web view: {what}");
            self.recover(failure);
        }
    }

    /// Gets the window back after its web view failed, on the page it was on.
    fn recover(&mut self, failure: Failure) {
        let Some(w) = &mut self.window else {
            return;
        };
        if !w.view.is_open() {
            // Nobody sees it: it is built again when the window is opened.
            if matches!(failure, Failure::Browser | Failure::Page) {
                let step = w.view.free();
                self.act(step);
            }
            return;
        }
        match self.crashes.failed(failure, Instant::now()) {
            Recovery::Nothing => {}
            Recovery::Reload => {
                let reloaded = w.shows == Shows::Website && w.webview.as_ref().is_some_and(|web| web.reload().is_ok());
                if reloaded {
                    log!("loading the window's page again");
                } else {
                    self.build_again();
                }
            }
            Recovery::Rebuild => self.build_again(),
            Recovery::GiveUp => {
                log!("the window's web view keeps failing: closing the window");
                self.hide_window();
                self.window = None;
                // The page may be what fails.
                self.left_at.clear();
                sys::message(messages::gave_up(words::speaks(), config::app_log_path().as_deref()), Kind::Error);
            }
        }
    }

    /// Closes the open window's failed web view and builds a new one in a moment.
    fn build_again(&mut self) {
        log!("building the window's web view again");
        self.remember_page();
        self.drop_view();
        if let Some(w) = &mut self.window {
            w.view.build_again(Instant::now() + crash::REBUILD_AFTER);
        }
    }

    /// The window, still hidden and without its web view.
    fn create_window(
        &mut self,
        target: &EventLoopWindowTarget<UserEvent>,
    ) -> Result<MainWindow, String> {
        let colour = self.background();
        let saved = self.settings.window;
        let monitor = target.primary_monitor();
        let scale = monitor.as_ref().map_or(1.0, |m| m.scale_factor());
        let screen = monitor
            .as_ref()
            .map_or(PhysicalSize::new(1920, 1080), |m| m.size())
            .to_logical::<f64>(scale);
        let wanted = saved.map_or(settings::DEFAULT_SIZE, |p| (p.width, p.height));
        let mut size = settings::clamp_size(wanted, (screen.width * 0.95, screen.height * 0.9));
        let monitors: Vec<(i32, i32, i32, i32)> = target
            .available_monitors()
            .map(|m| {
                (
                    m.position().x,
                    m.position().y,
                    m.size().width as i32,
                    m.size().height as i32,
                )
            })
            .collect();
        let width_px = (size.0 * scale) as i32;
        let place = match saved {
            Some(p) if settings::title_bar_visible((p.x, p.y), width_px, &monitors) => Some((p.x, p.y)),
            _ => sys::work_area().map(|area| {
                let (place, fits) = settings::first_place(wanted, area, scale);
                size = fits;
                place
            }),
        };
        let mut builder = WindowBuilder::new()
            .with_title("Candela")
            .with_visible(false)
            .with_inner_size(LogicalSize::new(size.0, size.1))
            .with_min_inner_size(LogicalSize::new(settings::MIN_SIZE.0, settings::MIN_SIZE.1))
            .with_background_color(opaque(colour))
            .with_maximized(saved.is_some_and(|p| p.maximized));
        if let Some((x, y)) = place {
            builder = builder.with_position(PhysicalPosition::new(x, y));
        }
        let window = builder.build(target).map_err(|e| e.to_string())?;
        set_window_icons(&window);
        self.place = saved.map(|p| WindowPlace {
            maximized: false,
            ..p
        });
        Ok(MainWindow {
            webview: None,
            window,
            view: View::new(),
            shows: Shows::Nothing,
            colour,
            opening: None,
            site_version: None,
            signing_in: false,
        })
    }

    /// Builds the window's web view, when its [`View`] still wants one. It shows the
    /// window's colour until something is loaded ([`UserEvent::ViewBuilt`]).
    fn build_view(&mut self) -> Result<(), String> {
        let Some(w) = &mut self.window else {
            return Ok(());
        };
        if !w.view.start_build() {
            return Ok(());
        }
        let site = Rc::clone(&self.site);
        let worker = self.worker.clone();
        let proxy = self.proxy.clone();
        let builder = WebViewBuilder::new_with_web_context(&mut self.web_context)
            .with_background_color(opaque(w.colour))
            .with_focused(w.window.is_focused())
            .with_devtools(cfg!(debug_assertions))
            .with_navigation_handler(move |url| match config::navigation(&url, &site.borrow()) {
                Navigation::Allow => true,
                Navigation::External => {
                    sys::open_external(&url);
                    false
                }
                Navigation::Block => {
                    log!("blocked a navigation to {url}");
                    false
                }
            })
            .with_new_window_req_handler(|url, _| {
                if config::is_web_link(&url) {
                    sys::open_external(&url);
                }
                NewWindowResponse::Deny
            })
            .with_ipc_handler(move |request| match request.body().as_str() {
                "retry" => {
                    let _ = worker.send(Cmd::Ensure { at_login: false });
                }
                // The website: the service doesn't know this window (a new token,
                // a fresh browser profile).
                "sign-in" => {
                    let _ = proxy.send_event(UserEvent::SignInAsked);
                }
                text => {
                    if let Some(colour) = paint::message(text) {
                        let _ = proxy.send_event(UserEvent::PageColour(colour));
                    }
                }
            });
        w.webview = Some(Web::build(builder, &w.window, &self.proxy)?);
        w.view.built();
        self.built_once = true;
        if let Some(since) = w.opening {
            log!("the window's web view was built after {} ms", since.elapsed().as_millis());
        }
        let _ = self.proxy.send_event(UserEvent::ViewBuilt);
        Ok(())
    }

    /// Has a web view that doesn't show the website show what there is: the
    /// website, "Starting…", or why the service didn't start.
    fn load_view(&mut self) {
        let signed_in = self.settings.signed_in_at.as_ref() == Some(&*self.site.borrow());
        let load = view::load(self.ready, signed_in, self.failure.is_some());
        let Some(w) = &mut self.window else {
            return;
        };
        let Some(webview) = &w.webview else {
            return;
        };
        let failure = match load {
            Load::Website => return self.load_site(None),
            // `App::signed_in` loads it.
            Load::SignIn => {
                w.signing_in = true;
                return self.send(Cmd::Ticket(SignInFor::Window));
            }
            Load::Starting => None,
            Load::Failed => self.failure.as_deref(),
        };
        w.shows = Shows::Starting;
        if let Err(e) = webview.load_html(&crate::starting::page(w.colour, failure, words::speaks())) {
            log!("cannot show how the service starts in the window: {e}");
        }
    }

    /// Loads the website into the window, on the page asked for or else the one the
    /// window was on; signed in with `ticket`, if there is one.
    fn load_site(&mut self, ticket: Option<&str>) {
        let Some(w) = &mut self.window else {
            return;
        };
        let Some(webview) = &w.webview else {
            return;
        };
        let site = self.site.borrow().clone();
        let hash = self.open_hash.take().unwrap_or_else(|| self.left_at.clone());
        match webview.load_url(&config::signed_in_url(&site, ticket, &hash)) {
            Ok(()) => {
                w.shows = Shows::Website;
                w.site_version = self.service.status.as_ref().map(|s| s.version.clone());
            }
            Err(e) => log!("cannot load {site}: {e}"),
        }
    }

    /// Opens the window on a page of the website (e.g. `#/devices`).
    fn show_page(&mut self, target: &EventLoopWindowTarget<UserEvent>, hash: &str) {
        match self.window.as_ref().map(|w| (&w.webview, w.shows == Shows::Website)) {
            Some((Some(webview), true)) => {
                if let Err(e) = webview.evaluate_script(&format!("location.hash = '{hash}';")) {
                    log!("cannot open {hash}: {e}");
                }
            }
            _ => self.open_hash = Some(hash.to_string()),
        }
        self.show_window(target);
    }

    /// Brings the dashboard windows in line (see [`Screens::sync`]).
    fn sync_screens(&mut self, target: &EventLoopWindowTarget<UserEvent>, cover: bool) {
        let mut cx = Ctx {
            target,
            places: &mut self.settings.screen_windows,
            proxy: &self.proxy,
        };
        if self.screens.sync(&mut cx, cover) {
            self.save_settings();
        }
        self.update_menu();
    }

    /// Shows a dashboard window on a monitor (the menu's choice).
    fn show_screen(&mut self, target: &EventLoopWindowTarget<UserEvent>, screen: &str, monitor: &str) {
        let mut cx = Ctx {
            target,
            places: &mut self.settings.screen_windows,
            proxy: &self.proxy,
        };
        match self.screens.show(&mut cx, screen, monitor) {
            Ok(changed) => {
                if changed {
                    self.save_settings();
                }
            }
            Err(e) => {
                log!("cannot show dashboard window {screen} on {monitor}: {e}");
                sys::message(under(words::speaks().of_text(&messages::DASHBOARD_FAILED), &e.said), Kind::Error);
            }
        }
    }

    /// Loads the website into the window (or the fallback browser) once the
    /// service answers. The browser, and a window whose cookie isn't known to hold,
    /// sign in through a one-time ticket the worker asks for (see
    /// [`App::signed_in`]).
    fn load_site_if_ready(&mut self) {
        if !self.ready {
            return;
        }
        if let Some(w) = &self.window
            && w.shows != Shows::Website
            && !w.signing_in
        {
            self.load_view();
        }
        if self.open_browser_when_ready {
            self.open_browser_when_ready = false;
            let _ = self.worker.send(Cmd::Ticket(SignInFor::Browser));
        }
    }

    /// The page asked to be signed in again (see [`SIGN_IN_GAP`]): the worker gets a
    /// ticket, and [`App::signed_in`] loads the page through it, on the same route.
    fn sign_in_again(&mut self) {
        self.remember_signed_in(false);
        if self.sign_in_asked.is_some_and(|at| at.elapsed() < SIGN_IN_GAP) {
            return;
        }
        self.sign_in_asked = Some(Instant::now());
        log!("the website says it isn't signed in: signing it in again");
        self.remember_page();
        let Some(w) = &mut self.window else {
            return;
        };
        w.signing_in = true;
        self.send(Cmd::Ticket(SignInFor::Window));
    }

    /// Whether the web view's cookie holds at the website's address.
    fn remember_signed_in(&mut self, holds: bool) {
        let at = holds.then(|| self.site.borrow().clone());
        if self.settings.signed_in_at != at {
            self.settings.signed_in_at = at;
            self.save_settings();
        }
    }

    /// Keeps the page the window shows, for when the website loads again.
    fn remember_page(&mut self) {
        if let Some(webview) = self.window.as_ref().and_then(|w| w.webview.as_ref())
            && let Some(page) = config::page_of(&webview.address(), &self.site.borrow())
        {
            self.left_at = page.to_string();
        }
    }

    /// Loads a page signed in with `ticket` (its link sets the cookie, then goes
    /// on to the page), or without one when there is none: the website then says
    /// how to sign in.
    fn signed_in(&mut self, what: SignInFor, ticket: Option<&str>) {
        if ticket.is_some() && what != SignInFor::Browser {
            self.remember_signed_in(true);
        }
        let site = self.site.borrow().clone();
        match what {
            SignInFor::Window => {
                if let Some(w) = &mut self.window {
                    w.signing_in = false;
                }
                // Its web view may have gone meanwhile (minimised for long), and the
                // service too: `Ready` loads the website then.
                if ticket.is_some() || self.ready {
                    self.load_site(ticket);
                }
            }
            SignInFor::Browser => {
                let hash = self.open_hash.take().unwrap_or_default();
                sys::open_browser_window(&config::signed_in_url(&site, ticket, &hash));
            }
        }
    }

    /// After an update the service answers as another version: the website in the
    /// window reloads (the website's own check does too; this also covers a window
    /// hidden while the service restarted, and websites of versions without it).
    fn follow_service_version(&mut self) {
        let now = self.service.status.as_ref().map(|s| s.version.clone());
        let Some(w) = &mut self.window else {
            return;
        };
        let (Some(webview), true) = (&w.webview, w.shows == Shows::Website) else {
            return;
        };
        if let Some(script) = model::version_changed_script(w.site_version.as_deref(), now.as_deref()) {
            log!("the service is version {} now: reloading the website", now.as_deref().unwrap_or("?"));
            match webview.evaluate_script(&script) {
                Ok(()) => w.site_version = now,
                Err(e) => log!("cannot reload the website: {e}"),
            }
        } else if w.site_version.is_none() {
            w.site_version = now;
        }
    }

    fn start_failed(&mut self, message: &str, quiet: bool) {
        self.ready = false;
        self.open_browser_when_ready = false;
        self.failure = Some(message.to_string());
        match &self.window {
            // A page of its own: a script run now could miss a page still loading. (A
            // web view still being built says it once it is there; a minimised window
            // whose web view was closed says nothing, so the message does.)
            Some(w) if w.shows != Shows::Website && (w.webview.is_some() || w.view.is_open()) => self.load_view(),
            _ if !quiet => {
                let what = format!("{}.", words::speaks().of_text(&messages::NOT_STARTED));
                sys::message(under(&what, message), Kind::Error);
            }
            _ => {}
        }
    }

    fn window_event(&mut self, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.hide_window(),
            WindowEvent::Resized(_) | WindowEvent::Moved(_) => self.track_place(),
            WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(w) = &self.window {
                    set_window_icons(&w.window);
                }
                self.update_icon();
            }
            _ => {}
        }
    }

    /// Follows the window's normal place, and whether it is open or minimised.
    fn track_place(&mut self) {
        let Some(w) = &mut self.window else {
            return;
        };
        let seen = Seen::of(w.window.is_visible(), w.window.is_minimized());
        let step = w.view.look(seen, Instant::now());
        self.act(step);
        let Some(w) = self.window.as_ref().filter(|w| seen == Seen::Open && !sys::maximised(w.window.hwnd())) else {
            return;
        };
        let size = w
            .window
            .inner_size()
            .to_logical::<f64>(w.window.scale_factor());
        if let Ok(pos) = w.window.outer_position() {
            self.place = Some(WindowPlace {
                x: pos.x,
                y: pos.y,
                width: size.width,
                height: size.height,
                maximized: false,
            });
        }
    }

    /// Closing the window only hides it: the app stays in the tray.
    fn hide_window(&mut self) {
        let Some(w) = &mut self.window else {
            return;
        };
        let maximized = w.window.is_maximized();
        w.window.set_visible(false);
        let step = w.view.look(Seen::Closed, Instant::now());
        self.act(step);
        if let Some(place) = self.place {
            self.settings.window = Some(WindowPlace { maximized, ..place });
        }
        self.save_settings();
        if let Some(path) = self.relaunch.take() {
            self.relaunch_into(path);
        }
    }

    fn save_settings(&self) {
        if let Some(path) = &self.settings_path
            && let Err(e) = self.settings.save(path)
        {
            log!("cannot save {}: {e}", path.display());
        }
    }

    /// Quits the app; the service keeps running (or is stopping, after "Quit Candela").
    fn quit(&mut self) {
        // Quitting wins over a pending restart into an updated copy.
        self.relaunch = None;
        if self.window.as_ref().is_some_and(|w| w.window.is_visible()) {
            self.hide_window();
        }
        log!("quitting");
        self.screens.close_all();
        self.window = None;
        self.tray = None;
        self.exit = true;
    }

    /// Starts the updated program in our place.
    fn relaunch_into(&mut self, exe: PathBuf) {
        log!("restarting into the updated {}", exe.display());
        if let Some(instance) = &mut self.instance {
            instance.release();
        }
        match std::process::Command::new(&exe).args(model::RELAUNCH_ARGS).spawn() {
            Ok(_) => {
                self.screens.close_all();
                self.window = None;
                self.tray = None;
                self.exit = true;
            }
            Err(e) => {
                log!(
                    "cannot start {}: {e}; this copy keeps running",
                    exe.display()
                );
                self.instance = Instance::acquire();
            }
        }
    }
}
