//! The uninstaller's window, in the language of `words.rs`: a Windows task dialog (the standard dialog with a heading, text and
//! buttons) that steps through pages: the question, the progress, the result.
//!
//! The flow (installing or uninstalling) answers button clicks and, on a progress
//! page, a timer that fires five times a second. Pages are switched by posting
//! `TDM_NAVIGATE_PAGE`, so the dialog never calls back into the flow while the flow
//! is still answering. A button whose work needs administrator rights shows
//! Windows' shield.

use crate::elevation::why;
use crate::words::{Said, Text};
use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, S_FALSE, S_OK, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOG_COMMON_BUTTON_FLAGS, TASKDIALOG_FLAGS, TASKDIALOG_NOTIFICATIONS,
    TASKDIALOGCONFIG, TD_ERROR_ICON, TD_WARNING_ICON, TDE_CONTENT, TDF_CALLBACK_TIMER,
    TDF_SHOW_MARQUEE_PROGRESS_BAR, TDM_ENABLE_BUTTON, TDM_NAVIGATE_PAGE,
    TDM_SET_BUTTON_ELEVATION_REQUIRED_STATE, TDM_SET_ELEMENT_TEXT, TDM_SET_PROGRESS_BAR_MARQUEE,
    TDN_BUTTON_CLICKED, TDN_CREATED, TDN_NAVIGATED, TDN_TIMER, TDN_VERIFICATION_CLICKED,
    TaskDialogIndirect,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDCANCEL, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND,
    MessageBoxW, PostMessageW, SendMessageW,
};
use windows::core::{BOOL, HRESULT, HSTRING, PCWSTR, w};

/// The icon next to a page's heading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    /// Candela's own.
    App,
    Warning,
    Error,
}

/// One page of the dialog.
pub struct Page {
    pub instruction: Said,
    pub content: Said,
    pub icon: Icon,
    /// Buttons of the flow's own: (id, label), ids from 100.
    pub buttons: Vec<(i32, Text)>,
    /// The buttons that ask Windows for administrator rights: they show its shield.
    pub shield: Vec<i32>,
    /// Standard buttons (Cancel, Close).
    pub common: TASKDIALOG_COMMON_BUTTON_FLAGS,
    pub default_button: i32,
    /// A checkbox under the text.
    pub checkbox: Option<Text>,
    /// A progress page: a moving bar and the timer; nothing closes it.
    pub busy: bool,
}

impl Page {
    pub fn new(instruction: impl Into<Said>, content: impl Into<Said>) -> Self {
        Self {
            instruction: instruction.into(),
            content: content.into(),
            icon: Icon::App,
            buttons: Vec::new(),
            shield: Vec::new(),
            common: TASKDIALOG_COMMON_BUTTON_FLAGS(0),
            default_button: 0,
            checkbox: None,
            busy: false,
        }
    }
}

/// What the dialog does after a click or a timer tick.
pub enum Reply {
    Close,
    Go(Box<Page>),
}

/// The flow behind the pages.
pub trait Flow {
    fn clicked(&mut self, dialog: &Dialog<'_>, id: i32) -> Reply;
    /// On a progress page, five times a second.
    fn tick(&mut self, _dialog: &Dialog<'_>) -> Option<Reply> {
        None
    }
    fn checkbox(&mut self, _checked: bool) {}
}

/// The open dialog, as the flow sees it.
pub struct Dialog<'a> {
    hwnd: HWND,
    texts: &'a RefCell<Vec<HSTRING>>,
}

impl Dialog<'_> {
    /// The dialog's window (the owner of windows opened from it).
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// Replaces the page's text.
    pub fn set_content(&self, text: &Said) {
        let text = HSTRING::from(text.here());
        // SAFETY: the string is kept alive below for as long as the dialog runs.
        unsafe {
            SendMessageW(
                self.hwnd,
                TDM_SET_ELEMENT_TEXT.0 as u32,
                Some(WPARAM(TDE_CONTENT.0 as usize)),
                Some(LPARAM(text.as_ptr() as isize)),
            );
        }
        self.texts.borrow_mut().push(text);
    }
}

/// A page as the dialog reads it: the configuration and everything it points to.
struct Built {
    config: TASKDIALOGCONFIG,
    _buttons: Vec<TASKDIALOG_BUTTON>,
    _strings: Vec<HSTRING>,
}

struct Host<'f> {
    title: HSTRING,
    flow: RefCell<&'f mut dyn Flow>,
    /// Every page shown, kept until the dialog closes. Boxed: the dialog holds a
    /// pointer to each configuration, which must not move when the list grows.
    #[allow(clippy::vec_box)]
    pages: RefCell<Vec<Box<Built>>>,
    /// The current page is a progress page.
    busy: Cell<bool>,
    /// The current page's buttons with the shield.
    shield: RefCell<Vec<i32>>,
    texts: RefCell<Vec<HSTRING>>,
}

impl Host<'_> {
    fn build(&self, page: &Page) -> Box<Built> {
        let mut strings: Vec<HSTRING> = Vec::new();
        let mut keep = |text: &Said| {
            let s = HSTRING::from(text.here());
            let p = PCWSTR(s.as_ptr());
            strings.push(s);
            p
        };
        let instruction = keep(&page.instruction);
        let content = keep(&page.content);
        let checkbox = match &page.checkbox {
            Some(text) => keep(&(*text).into()),
            None => PCWSTR::null(),
        };
        let buttons: Vec<TASKDIALOG_BUTTON> = page
            .buttons
            .iter()
            .map(|(id, label)| TASKDIALOG_BUTTON {
                nButtonID: *id,
                pszButtonText: keep(&(*label).into()),
            })
            .collect();
        let mut flags = TASKDIALOG_FLAGS(0);
        if page.busy {
            flags |= TDF_SHOW_MARQUEE_PROGRESS_BAR | TDF_CALLBACK_TIMER;
        }
        // SAFETY: this program's own module handle.
        let instance = unsafe { GetModuleHandleW(PCWSTR::null()) }
            .map(|m| HINSTANCE(m.0))
            .unwrap_or_default();
        let mut config = TASKDIALOGCONFIG {
            cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
            hInstance: instance,
            dwFlags: flags,
            dwCommonButtons: page.common,
            pszWindowTitle: PCWSTR(self.title.as_ptr()),
            pszMainInstruction: instruction,
            pszContent: content,
            cButtons: buttons.len() as u32,
            pButtons: buttons.as_ptr(),
            nDefaultButton: page.default_button,
            pszVerificationText: checkbox,
            pfCallback: Some(callback),
            lpCallbackData: self as *const Host as isize,
            ..Default::default()
        };
        // The icon resource 1 (Candela's) of this program (MAKEINTRESOURCE(1)), or a
        // standard one.
        config.Anonymous1.pszMainIcon = match page.icon {
            Icon::App => PCWSTR(std::ptr::without_provenance(1)),
            Icon::Warning => TD_WARNING_ICON,
            Icon::Error => TD_ERROR_ICON,
        };
        Box::new(Built {
            config,
            _buttons: buttons,
            _strings: strings,
        })
    }

    /// Switches to `page` once the current notification has been answered.
    fn navigate(&self, hwnd: HWND, page: &Page) {
        let built = self.build(page);
        let config = &built.config as *const TASKDIALOGCONFIG;
        self.pages.borrow_mut().push(built);
        self.busy.set(page.busy);
        *self.shield.borrow_mut() = page.shield.clone();
        // SAFETY: the configuration stays alive in `pages` until the dialog closes.
        let _ = unsafe {
            PostMessageW(
                Some(hwnd),
                TDM_NAVIGATE_PAGE.0 as u32,
                WPARAM(0),
                LPARAM(config as isize),
            )
        };
    }

    fn reply(&self, hwnd: HWND, reply: Reply) -> HRESULT {
        match reply {
            Reply::Close => S_OK,
            Reply::Go(page) => {
                self.navigate(hwnd, &page);
                S_FALSE
            }
        }
    }
}

unsafe extern "system" fn callback(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    _lparam: LPARAM,
    data: isize,
) -> HRESULT {
    // SAFETY: `data` is the Host that `run` keeps alive while the dialog is open;
    // only shared references to it are made.
    let host = unsafe { &*(data as *const Host) };
    let dialog = Dialog {
        hwnd,
        texts: &host.texts,
    };
    match TASKDIALOG_NOTIFICATIONS(msg as i32) {
        TDN_CREATED | TDN_NAVIGATED => {
            let shield = host.shield.borrow().clone();
            // SAFETY: messages to the dialog's own window.
            unsafe {
                if host.busy.get() {
                    SendMessageW(
                        hwnd,
                        TDM_SET_PROGRESS_BAR_MARQUEE.0 as u32,
                        Some(WPARAM(1)),
                        Some(LPARAM(30)),
                    );
                    SendMessageW(
                        hwnd,
                        TDM_ENABLE_BUTTON.0 as u32,
                        Some(WPARAM(IDCANCEL.0 as usize)),
                        Some(LPARAM(0)),
                    );
                }
                for id in shield {
                    SendMessageW(
                        hwnd,
                        TDM_SET_BUTTON_ELEVATION_REQUIRED_STATE.0 as u32,
                        Some(WPARAM(id as usize)),
                        Some(LPARAM(1)),
                    );
                }
            }
            S_OK
        }
        TDN_BUTTON_CLICKED => {
            if host.busy.get() {
                // Working: neither the button nor the window's X nor Esc closes it.
                return S_FALSE;
            }
            let Ok(mut flow) = host.flow.try_borrow_mut() else {
                return S_FALSE;
            };
            let reply = flow.clicked(&dialog, wparam.0 as i32);
            drop(flow);
            host.reply(hwnd, reply)
        }
        // Only progress pages ask for the timer, but a dialog may keep it running
        // after switching pages.
        TDN_TIMER if host.busy.get() => {
            let Ok(mut flow) = host.flow.try_borrow_mut() else {
                return S_OK;
            };
            let reply = flow.tick(&dialog);
            drop(flow);
            if let Some(Reply::Go(page)) = reply {
                host.navigate(hwnd, &page);
            }
            S_OK
        }
        TDN_VERIFICATION_CLICKED => {
            if let Ok(mut flow) = host.flow.try_borrow_mut() {
                flow.checkbox(wparam.0 != 0);
            }
            S_OK
        }
        _ => S_OK,
    }
}

/// Shows the dialog with `first` and runs `flow` until a page closes it.
pub fn run(title: &Said, first: &Page, flow: &mut dyn Flow) -> Result<(), String> {
    let host = Host {
        title: HSTRING::from(title.here()),
        flow: RefCell::new(flow),
        pages: RefCell::new(Vec::new()),
        busy: Cell::new(first.busy),
        shield: RefCell::new(first.shield.clone()),
        texts: RefCell::new(Vec::new()),
    };
    let built = host.build(first);
    let config = &built.config as *const TASKDIALOGCONFIG;
    host.pages.borrow_mut().push(built);
    // The flow hears of the checkbox from the callback, but Windows greys it out when
    // the call has no place for its last state.
    let mut ticked = BOOL::default();
    // SAFETY: the configuration, the host and `ticked` outlive the call, which returns
    // when the dialog closes.
    unsafe { TaskDialogIndirect(config, None, None, Some(&mut ticked)) }.map_err(|e| why(&e))
}

/// A plain message box (for problems before or without the dialog).
pub fn message(owner: Option<HWND>, text: &Said, icon: Icon) {
    let style = MB_OK
        | MB_SETFOREGROUND
        | match icon {
            Icon::App => MB_ICONINFORMATION,
            Icon::Warning => MB_ICONWARNING,
            Icon::Error => MB_ICONERROR,
        };
    // SAFETY: plain MessageBoxW with valid strings.
    unsafe { MessageBoxW(owner, &HSTRING::from(text.here()), w!("Candela"), style) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::uninstall as words;
    use std::time::Duration;
    use windows::Win32::UI::Controls::{TDCBF_CANCEL_BUTTON, TDM_CLICK_BUTTON, TDM_CLICK_VERIFICATION};
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

    const TITLE: &str = "Candela's test of the uninstaller's checkbox";
    const GO: i32 = 100;

    #[derive(Default)]
    struct Heard {
        checkbox: Vec<bool>,
        clicked: Vec<i32>,
    }

    impl Flow for Heard {
        fn clicked(&mut self, _dialog: &Dialog<'_>, id: i32) -> Reply {
            self.clicked.push(id);
            Reply::Close
        }
        fn checkbox(&mut self, checked: bool) {
            self.checkbox.push(checked);
        }
    }

    /// Windows' own dialog, with messages for the clicks.
    #[test]
    fn the_checkbox_can_be_ticked() {
        let mut page = Page::new(words::QUESTION, words::GONE_TEXT);
        page.checkbox = Some(words::REMOVE_SETTINGS);
        page.buttons = vec![(GO, words::UNINSTALL)];
        page.common = TDCBF_CANCEL_BUTTON;
        let clicks = std::thread::spawn(|| {
            // SAFETY: looks for this test's own window and posts it two messages.
            unsafe {
                let window = (0..100).find_map(|_| {
                    std::thread::sleep(Duration::from_millis(100));
                    FindWindowW(w!("#32770"), &HSTRING::from(TITLE)).ok()
                });
                for (message, id) in [(TDM_CLICK_VERIFICATION, 1), (TDM_CLICK_BUTTON, GO as usize)] {
                    let _ = PostMessageW(window, message.0 as u32, WPARAM(id), LPARAM(0));
                }
            }
        });
        let mut heard = Heard::default();
        run(&TITLE.to_string().into(), &page, &mut heard).unwrap();
        clicks.join().unwrap();
        assert_eq!(heard.checkbox, [true]);
        assert_eq!(heard.clicked, [GO]);
    }
}
