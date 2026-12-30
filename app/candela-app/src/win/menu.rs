//! The tray icon's menu, in the app's language (`words/menu.rs`).

use crate::model::MenuView;
use crate::screens::ScreensMenu;
use crate::words::{Lang, menu as words};
use tray_icon::menu::{CheckMenuItem, Menu, MenuId, MenuItem, PredefinedMenuItem, Submenu};

/// What a menu item asks for.
pub enum Action {
    Open,
    Lighting,
    Profile(String),
    Autostart,
    Service,
    /// The website's look back to Candela's own.
    ResetTheme,
    /// Every graphics card back to its stock clocks ("GPU to stock").
    GpuStock,
    Quit,
    QuitAll,
    /// Cancel the countdown to a shutdown or sleep an alert started.
    CancelCountdown,
    /// Show a dashboard window (its screen id) on a monitor (Windows' name for it).
    ShowScreen {
        screen: String,
        monitor: String,
    },
    /// Close a dashboard window (its screen id).
    CloseScreen(String),
    /// The Devices page, where dashboard windows are added (Add a device) and changed.
    ScreensPage,
}

const PROFILE_PREFIX: &str = "profile:";
/// Dashboard windows' items: `screen:<window>:<monitor>` and `screen:<window>:close`
/// (positions in the submenu).
const SCREEN_PREFIX: &str = "screen:";

/// The menu and its items (cheap handles to the native ones).
pub struct TrayMenu {
    pub menu: Menu,
    /// The language its items are in.
    lang: Lang,
    open: MenuItem,
    lighting: CheckMenuItem,
    profiles: Submenu,
    profile_items: Vec<CheckMenuItem>,
    profile_names: Vec<String>,
    autostart: CheckMenuItem,
    service: MenuItem,
    reset_theme: MenuItem,
    gpu_stock: MenuItem,
    quit: MenuItem,
    quit_all: MenuItem,
    /// "Cancel the shutdown (0:45)" and a line under it, at the top while an alert
    /// counts down.
    cancel: MenuItem,
    cancel_line: PredefinedMenuItem,
    cancel_shown: bool,
    screens: Submenu,
    /// What the dashboard-window submenu shows (`None` until it was built).
    screens_view: Option<ScreensMenu>,
    /// Per dashboard window: its monitors' items and its "Close" item.
    screen_items: Vec<(Vec<CheckMenuItem>, MenuItem)>,
}

/// Menu texts treat `&` as the mark of a keyboard shortcut; `&&` is a plain one.
fn menu_text(s: &str) -> String {
    s.replace('&', "&&")
}

impl TrayMenu {
    pub fn new(lang: Lang) -> Self {
        let text = |t| menu_text(lang.of_text(t));
        let open = MenuItem::with_id("open", text(&words::OPEN), true, None);
        let lighting = CheckMenuItem::with_id("lighting", text(&words::LIGHTING), false, false, None);
        let profiles = Submenu::with_id("profiles", text(&words::PROFILES), false);
        let screens = Submenu::with_id("screens", text(&words::SCREENS), false);
        let autostart = CheckMenuItem::with_id("autostart", text(&words::AUTOSTART), false, false, None);
        let service = MenuItem::with_id("service", text(&words::RESTART), true, None);
        let reset_theme = MenuItem::with_id("reset-theme", text(&words::RESET_THEME), true, None);
        let gpu_stock = MenuItem::with_id("gpu-stock", text(&words::GPU_STOCK), true, None);
        let quit = MenuItem::with_id("quit", text(&words::QUIT), true, None);
        let quit_all = MenuItem::with_id("quit-all", text(&words::QUIT_ALL), false, None);
        // (Its text comes with the countdown.)
        let cancel = MenuItem::with_id("cancel-countdown", "", true, None);
        let menu = Menu::new();
        let _ = menu.append_items(&[
            &open,
            &PredefinedMenuItem::separator(),
            &lighting,
            &profiles,
            &screens,
            &PredefinedMenuItem::separator(),
            &autostart,
            &service,
            &reset_theme,
            &gpu_stock,
            &PredefinedMenuItem::separator(),
            &quit,
            &quit_all,
        ]);
        Self {
            menu,
            lang,
            open,
            lighting,
            profiles,
            profile_items: Vec::new(),
            profile_names: Vec::new(),
            autostart,
            service,
            reset_theme,
            gpu_stock,
            quit,
            quit_all,
            cancel,
            cancel_line: PredefinedMenuItem::separator(),
            cancel_shown: false,
            screens,
            screens_view: None,
            screen_items: Vec::new(),
        }
    }

    pub fn action(&self, id: &MenuId) -> Option<Action> {
        Some(match id.as_ref() {
            "open" => Action::Open,
            "lighting" => Action::Lighting,
            "autostart" => Action::Autostart,
            "service" => Action::Service,
            "reset-theme" => Action::ResetTheme,
            "gpu-stock" => Action::GpuStock,
            "quit" => Action::Quit,
            "quit-all" => Action::QuitAll,
            "cancel-countdown" => Action::CancelCountdown,
            "screens-page" => Action::ScreensPage,
            other if other.starts_with(SCREEN_PREFIX) => self.screen_action(other)?,
            other => {
                let index: usize = other.strip_prefix(PROFILE_PREFIX)?.parse().ok()?;
                Action::Profile(self.profile_names.get(index)?.clone())
            }
        })
    }

    /// Puts the items that always say the same into `lang`; [`TrayMenu::apply`] and
    /// [`TrayMenu::apply_screens`] do the others.
    fn speak(&mut self, lang: Lang) {
        if lang == self.lang {
            return;
        }
        self.lang = lang;
        let text = |t| menu_text(lang.of_text(t));
        self.open.set_text(text(&words::OPEN));
        self.lighting.set_text(text(&words::LIGHTING));
        self.profiles.set_text(text(&words::PROFILES));
        self.screens.set_text(text(&words::SCREENS));
        self.autostart.set_text(text(&words::AUTOSTART));
        self.reset_theme.set_text(text(&words::RESET_THEME));
        self.gpu_stock.set_text(text(&words::GPU_STOCK));
        self.quit.set_text(text(&words::QUIT));
        self.quit_all.set_text(text(&words::QUIT_ALL));
    }

    /// Shows `view`. (Also undoes the check mark a click toggled on its own, until
    /// the service confirms the change.)
    pub fn apply(&mut self, view: &MenuView) {
        self.speak(view.lang);
        self.lighting.set_enabled(view.lighting.is_some());
        self.lighting.set_checked(view.lighting.unwrap_or(false));

        let names: Vec<String> = view.profiles.iter().map(|(n, _)| n.clone()).collect();
        if names != self.profile_names {
            for item in self.profile_items.drain(..) {
                let _ = self.profiles.remove(&item);
            }
            for (i, (name, active)) in view.profiles.iter().enumerate() {
                let item = CheckMenuItem::with_id(
                    format!("{PROFILE_PREFIX}{i}"),
                    menu_text(name),
                    true,
                    *active,
                    None,
                );
                let _ = self.profiles.append(&item);
                self.profile_items.push(item);
            }
            self.profile_names = names;
        } else {
            for (item, (_, active)) in self.profile_items.iter().zip(&view.profiles) {
                item.set_checked(*active);
            }
        }
        self.profiles.set_enabled(view.profiles_enabled);

        self.autostart.set_checked(view.autostart_checked);
        self.autostart.set_enabled(view.autostart_enabled);
        self.service.set_text(view.service_text);
        self.service.set_enabled(view.service_enabled);
        self.quit_all.set_enabled(view.quit_all_enabled);

        match &view.cancel {
            Some(text) => {
                self.cancel.set_text(menu_text(text));
                if !self.cancel_shown {
                    let _ = self.menu.insert_items(&[&self.cancel, &self.cancel_line], 0);
                    self.cancel_shown = true;
                }
            }
            None if self.cancel_shown => {
                let _ = self.menu.remove(&self.cancel);
                let _ = self.menu.remove(&self.cancel_line);
                self.cancel_shown = false;
            }
            None => {}
        }
    }

    fn screen_action(&self, id: &str) -> Option<Action> {
        let (window, item) = id.strip_prefix(SCREEN_PREFIX)?.split_once(':')?;
        let entry = self.screens_view.as_ref()?.windows.get(window.parse::<usize>().ok()?)?;
        if item == "close" {
            return Some(Action::CloseScreen(entry.id.clone()));
        }
        let monitor = entry.monitors.get(item.parse::<usize>().ok()?)?;
        Some(Action::ShowScreen {
            screen: entry.id.clone(),
            monitor: monitor.name.clone(),
        })
    }

    /// Shows the dashboard-window submenu: built anew when its items change,
    /// else only check marks (a click toggles them on its own) and greyed items.
    pub fn apply_screens(&mut self, view: &ScreensMenu) {
        if self.screens_view.as_ref().is_some_and(|v| v.same_items(view)) {
            for ((monitors, close), w) in self.screen_items.iter().zip(&view.windows) {
                for (item, m) in monitors.iter().zip(&w.monitors) {
                    item.set_checked(m.checked);
                }
                close.set_enabled(w.open);
            }
        } else {
            while self.screens.remove_at(0).is_some() {}
            self.screen_items.clear();
            for (i, w) in view.windows.iter().enumerate() {
                let sub = Submenu::with_id(format!("{SCREEN_PREFIX}{i}"), menu_text(&w.name), true);
                let mut monitors = Vec::new();
                for (j, m) in w.monitors.iter().enumerate() {
                    let item = CheckMenuItem::with_id(
                        format!("{SCREEN_PREFIX}{i}:{j}"),
                        menu_text(&m.label),
                        true,
                        m.checked,
                        None,
                    );
                    let _ = sub.append(&item);
                    monitors.push(item);
                }
                if let Some(waiting) = &w.waiting_for {
                    let waits = MenuItem::new(menu_text(waiting), false, None);
                    let _ = sub.append(&waits);
                }
                let close = MenuItem::with_id(
                    format!("{SCREEN_PREFIX}{i}:close"),
                    menu_text(view.lang.of_text(&words::CLOSE_WINDOW)),
                    w.open,
                    None,
                );
                let _ = sub.append_items(&[&PredefinedMenuItem::separator(), &close]);
                let _ = self.screens.append(&sub);
                self.screen_items.push((monitors, close));
            }
            if !view.windows.is_empty() {
                let _ = self.screens.append(&PredefinedMenuItem::separator());
            }
            let page = MenuItem::with_id("screens-page", view.page_label(), true, None);
            let _ = self.screens.append(&page);
        }
        self.screens.set_enabled(view.enabled);
        self.screens_view = Some(view.clone());
    }
}
