//! Setup's window, a classic installer: the folder Candela goes in (with **Browse…**)
//! and a checkbox to install it for all users of the PC, with the terms in short under
//! them and whole behind **Terms…**, then the progress, then the result with **Open
//! Candela now**. What its pages say is in `page.rs`, in the
//! language of `words.rs`, and how large its boxes are in `layout.rs`. Windows builds
//! it from the template in `template.rs` and runs it as a modal dialog, which gives
//! the usual keyboard use (Tab, Enter, Esc, Alt+letter); the work runs on a thread of
//! its own (see `install.rs`), and a timer brings its progress here.

use super::dialog::{self, Icon};
use super::install::{self, Work};
use super::ruler::{self, Gdi};
use super::{Com, VERSION, picker, procs, shell};
use crate::elevation::why;
use crate::folder;
use crate::layout::*;
use crate::log::log;
use crate::page::{self, Done};
use crate::scope::{Found, Job};
use crate::stopping;
use crate::words::{Said, Text, paragraphs, say, setup, speaks, steps};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontIndirectW, DeleteObject, GetDC, GetObjectW, HFONT, HGDIOBJ, LOGFONTW, ReleaseDC, SelectObject,
};
use windows::Win32::System::Com::COINIT_MULTITHREADED;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    BCM_SETSHIELD, BST_CHECKED, EM_SETREADONLY, ICC_PROGRESS_CLASS, ICC_STANDARD_CLASSES,
    INITCOMMONCONTROLSEX, InitCommonControlsEx, PBM_SETMARQUEE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, DLGTEMPLATE, DialogBoxIndirectParamW, EndDialog, GWLP_USERDATA, GetClientRect,
    GetDlgItem, GetSystemMetrics, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, ICON_BIG, ICON_SMALL,
    IMAGE_ICON, KillTimer, LR_DEFAULTCOLOR, LoadImageW, PostMessageW, SM_CXICON, SM_CXSMICON, SM_CYICON,
    SM_CYSMICON, SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SendMessageW, SetTimer,
    SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow,
    WM_APP, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DPICHANGED, WM_GETFONT, WM_INITDIALOG, WM_SETFONT,
    WM_SETICON, WM_TIMER,
};
use windows::core::{HSTRING, PCWSTR};

/// The controls of each page.
const OPTIONS: [u16; 8] = [
    ID_FOLDER_LABEL,
    ID_FOLDER,
    ID_BROWSE,
    ID_ALL_USERS,
    ID_ALL_USERS_HELP,
    ID_NOTE,
    ID_TERMS_NOTE,
    ID_TERMS,
];
const WORKING: [u16; 2] = [ID_STATUS, ID_PROGRESS];
const FINISHED: [u16; 3] = [ID_RESULT, ID_LONG_RESULT, ID_OPEN];

/// `DM_SETDEFID`: which button Enter presses.
const DM_SETDEFID: u32 = 0x0401;
/// `WM_NEXTDLGCTL`: moves the focus the way a dialog wants it.
const WM_NEXTDLGCTL: u32 = 0x0028;
/// Posted after a DPI change, once Windows has scaled the dialog: the heading's own
/// font is made again from the dialog's, and the icon gets its size.
const WM_REFONT: u32 = WM_APP + 1;
const TIMER: usize = 1;

/// What the window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Options,
    /// The terms and the licence, read from the options and back to them.
    Terms,
    Working,
    Finished,
    Failed,
}

/// The window's state, for its dialog procedure.
struct Window {
    jobs: Vec<Job>,
    found: Found,
    /// This account's folder: its copy found, or where a new one goes.
    user_dir: Option<PathBuf>,
    /// Program Files' Candela folder.
    all_users_dir: Option<PathBuf>,
    /// Offer to open Candela at the end (not with `--no-start`).
    offer_open: bool,
    page: Page,
    job: Option<Job>,
    work: Option<Arc<Mutex<Work>>>,
    shown: Option<Text>,
    /// Where Candela ended up, for opening it.
    done_dir: Option<PathBuf>,
    /// Candela ran from it before Setup stopped it.
    done_ran: bool,
    succeeded: bool,
    /// The options' heading, while the terms have theirs there.
    heading: String,
    heading_font: HFONT,
}

/// Shows the window and does what it is asked; `Ok(true)` when Candela was
/// installed.
pub fn run(
    jobs: Vec<Job>,
    found: Found,
    user_dir: Option<PathBuf>,
    all_users_dir: Option<PathBuf>,
    offer_open: bool,
) -> Result<bool, String> {
    let ways = page::ways(VERSION, &jobs, &found, user_dir.as_deref(), all_users_dir.as_deref());
    let template = layout(&Gdi::new(), speaks(), &ways).template(&here(&setup::TITLE));
    let mut window = Window {
        jobs,
        found,
        user_dir,
        all_users_dir,
        offer_open,
        page: Page::Options,
        job: None,
        work: None,
        shown: None,
        done_dir: None,
        done_ran: false,
        succeeded: false,
        heading: String::new(),
        heading_font: HFONT::default(),
    };
    // SAFETY: the template and the window's state outlive the modal dialog, which
    // reaches the state only through the pointer handed over here.
    unsafe {
        let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES | ICC_PROGRESS_CLASS,
        });
        let instance = GetModuleHandleW(None).map_err(|e| why(&e))?;
        let ended = DialogBoxIndirectParamW(
            Some(HINSTANCE(instance.0)),
            template.as_ptr().cast::<DLGTEMPLATE>(),
            None,
            Some(procedure),
            LPARAM(&mut window as *mut Window as isize),
        );
        if ended == -1 {
            return Err(why(&windows::core::Error::from_thread()));
        }
    }
    Ok(window.succeeded)
}

/// The dialog procedure: hands each message to the window's state.
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    // SAFETY: the pointer is the `Window` that `run` keeps alive for as long as the
    // dialog runs; the dialog calls this procedure on its own thread only.
    unsafe {
        if msg == WM_INITDIALOG {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, lparam.0);
            let window = &mut *(lparam.0 as *mut Window);
            window.init(hwnd);
            return 0; // the focus is set
        }
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Window;
        if ptr.is_null() {
            return 0;
        }
        let window = &mut *ptr;
        match msg {
            WM_COMMAND => {
                let (id, code) = ((wparam.0 & 0xFFFF) as u16, (wparam.0 >> 16) as u32);
                window.command(hwnd, id, code);
                1
            }
            WM_TIMER if wparam.0 == TIMER => {
                window.tick(hwnd);
                1
            }
            WM_CLOSE => {
                window.cancel(hwnd);
                1
            }
            WM_DPICHANGED => {
                let _ = PostMessageW(Some(hwnd), WM_REFONT, WPARAM(0), LPARAM(0));
                0 // Windows scales the dialog
            }
            WM_REFONT => {
                window.fit_heading(hwnd);
                1
            }
            WM_DESTROY => {
                if !window.heading_font.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(window.heading_font.0));
                    window.heading_font = HFONT::default();
                }
                0
            }
            _ => 0,
        }
    }
}

// Small helpers on the dialog's controls.

fn item(hwnd: HWND, id: u16) -> HWND {
    // SAFETY: a lookup in the dialog; a missing control gives a null handle, which
    // the calls below ignore.
    unsafe { GetDlgItem(Some(hwnd), i32::from(id)).unwrap_or_default() }
}

fn set_text(hwnd: HWND, id: u16, text: &str) {
    // SAFETY: a control of the dialog and a string that outlives the call.
    unsafe {
        let _ = SetWindowTextW(item(hwnd, id), &HSTRING::from(text));
    }
}

/// `text` in the window's language.
fn here(text: &Text) -> String {
    say(text).here()
}

/// Whether `text` fits the control `id` as it wraps it.
fn fits(hwnd: HWND, id: u16, text: &str) -> bool {
    let control = item(hwnd, id);
    let mut room = RECT::default();
    // SAFETY: the control's own size, font and DC, which gets its font back before it
    // is released.
    unsafe {
        let dc = GetDC(Some(control));
        if dc.is_invalid() || GetClientRect(control, &mut room).is_err() {
            return true;
        }
        let font = SendMessageW(control, WM_GETFONT, None, None);
        let before = SelectObject(dc, HGDIOBJ(font.0 as *mut _));
        let size = ruler::wrapped(dc, text, room.right);
        SelectObject(dc, before);
        ReleaseDC(Some(control), dc);
        size.cx <= room.right && size.cy <= room.bottom
    }
}

fn text_of(hwnd: HWND, id: u16) -> String {
    let control = item(hwnd, id);
    // SAFETY: a buffer of the length the control reports, plus its terminating zero.
    unsafe {
        let len = GetWindowTextLengthW(control).max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        let got = GetWindowTextW(control, &mut buf).max(0) as usize;
        String::from_utf16_lossy(&buf[..got.min(len)])
    }
}

fn show(hwnd: HWND, ids: &[u16], visible: bool) {
    for &id in ids {
        // SAFETY: controls of the dialog.
        unsafe {
            let _ = ShowWindow(item(hwnd, id), if visible { SW_SHOW } else { SW_HIDE });
        }
    }
}

fn enable(hwnd: HWND, id: u16, on: bool) {
    // SAFETY: a control of the dialog.
    unsafe {
        let _ = EnableWindow(item(hwnd, id), on);
    }
}

fn send(hwnd: HWND, id: u16, msg: u32, wparam: usize, lparam: isize) -> isize {
    // SAFETY: a message the control understands, with plain values.
    unsafe { SendMessageW(item(hwnd, id), msg, Some(WPARAM(wparam)), Some(LPARAM(lparam))).0 }
}

fn checked(hwnd: HWND, id: u16) -> bool {
    send(hwnd, id, BM_GETCHECK, 0, 0) == BST_CHECKED.0 as isize
}

fn check(hwnd: HWND, id: u16, on: bool) {
    send(hwnd, id, BM_SETCHECK, usize::from(on), 0);
}

/// Makes `id` the button that Enter presses, and gives it the focus.
fn default_button(hwnd: HWND, id: u16) {
    // SAFETY: dialog messages with plain values.
    unsafe {
        SendMessageW(hwnd, DM_SETDEFID, Some(WPARAM(usize::from(id))), None);
        SendMessageW(hwnd, WM_NEXTDLGCTL, Some(WPARAM(item(hwnd, id).0 as usize)), Some(LPARAM(1)));
    }
}

impl Window {
    fn has(&self, job: Job) -> bool {
        self.jobs.contains(&job)
    }

    fn all_users_job(&self) -> Option<Job> {
        self.jobs.iter().copied().find(|j| matches!(j, Job::AllUsers { .. }))
    }

    fn init(&mut self, hwnd: HWND) {
        // SAFETY: the program's own icon (resource 1) at the two sizes Windows uses.
        unsafe {
            if let Ok(instance) = GetModuleHandleW(None) {
                for (which, cx, cy) in [(ICON_SMALL, SM_CXSMICON, SM_CYSMICON), (ICON_BIG, SM_CXICON, SM_CYICON)] {
                    if let Ok(icon) = LoadImageW(
                        Some(HINSTANCE(instance.0)),
                        PCWSTR(std::ptr::without_provenance(1)),
                        IMAGE_ICON,
                        GetSystemMetrics(cx),
                        GetSystemMetrics(cy),
                        LR_DEFAULTCOLOR,
                    ) {
                        SendMessageW(hwnd, WM_SETICON, Some(WPARAM(which as usize)), Some(LPARAM(icon.0 as isize)));
                    }
                }
            }
        }
        self.fit_heading(hwnd);
        show(hwnd, &WORKING, false);
        show(hwnd, &FINISHED, false);
        show(hwnd, &[ID_TERMS_TEXT], false);
        // The checkbox: a choice when both ways fit; otherwise it shows the only one.
        if self.all_users_job().is_some() && !self.has(Job::User) {
            check(hwnd, ID_ALL_USERS, true);
            enable(hwnd, ID_ALL_USERS, false);
        }
        self.show_options(hwnd);
        if let Some(dir) = &self.user_dir {
            set_text(hwnd, ID_FOLDER, &dir.to_string_lossy());
        }
        self.apply_scope(hwnd);
        default_button(hwnd, IDOK);
    }

    /// The options' controls; the checkbox only where Candela can be installed for all users.
    fn show_options(&self, hwnd: HWND) {
        show(hwnd, &OPTIONS, true);
        if self.all_users_job().is_none() {
            show(hwnd, &[ID_ALL_USERS, ID_ALL_USERS_HELP], false);
        }
    }

    /// The heading's font (the dialog's, larger and semibold) and the size of the icon
    /// beside it, for the scaling the window has now.
    fn fit_heading(&mut self, hwnd: HWND) {
        // SAFETY: the dialog's font is read into a LOGFONTW of the right size; the new
        // font replaces the old one, which is then deleted.
        unsafe {
            let base = SendMessageW(hwnd, WM_GETFONT, None, None);
            let mut lf = LOGFONTW::default();
            if base.0 == 0
                || GetObjectW(HGDIOBJ(base.0 as *mut _), size_of::<LOGFONTW>() as i32, Some((&mut lf as *mut LOGFONTW).cast())) == 0
            {
                return;
            }
            // The icon stays square: 32 pixels where the font has 12. (When the scaling
            // changes, Windows stretches the dialog's boxes by the font's width and height.)
            let side = lf.lfHeight.abs() * 32 / 12;
            let _ = SetWindowPos(item(hwnd, ID_ICON), None, 0, 0, side, side, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            lf.lfHeight = lf.lfHeight * HEADING.0 / HEADING.1;
            lf.lfWeight = HEADING_WEIGHT;
            let font = CreateFontIndirectW(&lf);
            if font.is_invalid() {
                return;
            }
            SendMessageW(item(hwnd, ID_HEADING), WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            if !self.heading_font.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.heading_font.0));
            }
            self.heading_font = font;
        }
    }

    /// The options page for the checkbox's state: the folder, the heading, the note
    /// and the button.
    fn apply_scope(&mut self, hwnd: HWND) {
        let all = checked(hwnd, ID_ALL_USERS) && self.all_users_job().is_some();
        let dir = if all { &self.all_users_dir } else { &self.user_dir };
        if let Some(dir) = dir {
            set_text(hwnd, ID_FOLDER, &dir.to_string_lossy());
        }
        let options = page::options(VERSION, all, &self.found);
        set_text(hwnd, ID_HEADING, &options.heading.here());
        set_text(hwnd, ID_FOLDER_LABEL, &here(&options.label));
        set_text(hwnd, IDOK, &options.button.here());
        set_text(hwnd, ID_NOTE, &options.note.here());
        send(hwnd, ID_FOLDER, EM_SETREADONLY, usize::from(!options.editable), 0);
        enable(hwnd, ID_BROWSE, options.editable);
        // Windows' shield: this button asks for administrator rights.
        send(hwnd, IDOK, BCM_SETSHIELD, 0, isize::from(all));
    }

    fn command(&mut self, hwnd: HWND, id: u16, code: u32) {
        if code != 0 {
            return; // BN_CLICKED only (the edit's notifications are not needed)
        }
        match (self.page, id) {
            (Page::Options, ID_ALL_USERS) => {
                // Just ticked: the box still shows the folder typed for this account,
                // which comes back when it is unticked.
                if checked(hwnd, ID_ALL_USERS) && self.found.user.is_none() {
                    let typed = text_of(hwnd, ID_FOLDER);
                    if !typed.trim().is_empty() {
                        self.user_dir = Some(PathBuf::from(typed.trim()));
                    }
                }
                self.apply_scope(hwnd);
            }
            (Page::Options, ID_BROWSE) => self.browse(hwnd),
            (Page::Options, ID_TERMS) => self.terms(hwnd),
            (Page::Terms, IDOK | IDCANCEL) => self.back(hwnd),
            (Page::Options, IDOK) => self.begin(hwnd),
            (Page::Finished, IDOK) => self.finish(hwnd),
            (_, IDCANCEL) => self.cancel(hwnd),
            _ => {}
        }
    }

    /// The terms and the licence, to read before installing.
    fn terms(&mut self, hwnd: HWND) {
        self.page = Page::Terms;
        self.heading = text_of(hwnd, ID_HEADING);
        set_text(hwnd, ID_HEADING, &here(&setup::TERMS_HEADING));
        // An edit control starts a line at "\r\n" only.
        set_text(hwnd, ID_TERMS_TEXT, &page::terms(speaks()).replace('\n', "\r\n"));
        set_text(hwnd, IDCANCEL, &here(&setup::BACK));
        // The focus first: a control that has it takes it along when it is hidden.
        default_button(hwnd, IDCANCEL);
        show(hwnd, &OPTIONS, false);
        show(hwnd, &[IDOK], false);
        show(hwnd, &[ID_TERMS_TEXT], true);
    }

    /// From the terms back to the options, as they were left.
    fn back(&mut self, hwnd: HWND) {
        self.page = Page::Options;
        set_text(hwnd, ID_HEADING, &self.heading);
        set_text(hwnd, IDCANCEL, &here(&setup::CANCEL));
        show(hwnd, &[ID_TERMS_TEXT], false);
        self.show_options(hwnd);
        show(hwnd, &[IDOK], true);
        default_button(hwnd, IDOK);
    }

    fn browse(&mut self, hwnd: HWND) {
        let start = PathBuf::from(text_of(hwnd, ID_FOLDER).trim());
        match picker::pick_folder(hwnd, &start) {
            Ok(Some(picked)) => {
                let dir = folder::from_picked(&picked);
                if let Err(e) = install::check_dir(&dir) {
                    dialog::message(Some(hwnd), &e, Icon::Warning);
                    return;
                }
                set_text(hwnd, ID_FOLDER, &dir.to_string_lossy());
                self.user_dir = Some(dir);
            }
            Ok(None) => {}
            Err(e) => dialog::message(
                Some(hwnd),
                &say(&setup::NO_FOLDER_DIALOG).with("why", e),
                Icon::Error,
            ),
        }
    }

    /// Install: checks the choice, then starts the work and shows its progress.
    fn begin(&mut self, hwnd: HWND) {
        let job = if checked(hwnd, ID_ALL_USERS) {
            match self.all_users_job() {
                Some(job) => job,
                None => return,
            }
        } else {
            if !self.has(Job::User) {
                return;
            }
            if self.found.user.is_none() {
                let typed = text_of(hwnd, ID_FOLDER);
                let typed = typed.trim();
                if typed.is_empty() {
                    dialog::message(Some(hwnd), &setup::TYPE_A_FOLDER.into(), Icon::Warning);
                    return;
                }
                // The same rule as for a folder picked with Browse: a folder with
                // other files in it gets a "Candela" folder for Candela's.
                let dir = folder::from_picked(Path::new(typed));
                if dir != Path::new(typed) {
                    set_text(hwnd, ID_FOLDER, &dir.to_string_lossy());
                }
                self.user_dir = Some(dir);
            }
            if let Some(dir) = &self.user_dir
                && let Err(e) = install::check_dir(dir)
            {
                dialog::message(Some(hwnd), &e, Icon::Warning);
                return;
            }
            Job::User
        };
        // The copies the job would stop: nothing while a device gets new firmware, and
        // Install stays there to try again.
        let stops = match job {
            Job::User => vec![self.user_dir.as_deref()],
            Job::AllUsers { move_from_user } => {
                vec![self.all_users_dir.as_deref(), self.user_dir.as_deref().filter(|_| move_from_user)]
            }
        };
        if let Some(refusal) = procs::firmware_refusal(&stops.into_iter().flatten().collect::<Vec<_>>()) {
            dialog::message(Some(hwnd), &refusal, Icon::Warning);
            return;
        }
        set_text(hwnd, ID_HEADING, &here(&page::working(job, &self.found)));
        set_text(hwnd, ID_STATUS, &here(&steps::GETTING_READY));
        show(hwnd, &OPTIONS, false);
        show(hwnd, &WORKING, true);
        send(hwnd, ID_PROGRESS, PBM_SETMARQUEE, 1, 30);
        // Nothing to press while it works: it can't be stopped halfway.
        enable(hwnd, IDOK, false);
        enable(hwnd, IDCANCEL, false);
        self.page = Page::Working;
        self.job = Some(job);

        let work = Arc::new(Mutex::new(Work::default()));
        self.work = Some(Arc::clone(&work));
        let (user_dir, all_users_dir) = (self.user_dir.clone(), self.all_users_dir.clone());
        let owner = hwnd.0 as isize;
        std::thread::spawn(move || {
            let _com = Com::init(COINIT_MULTITHREADED);
            let set = |step: &Text| work.lock().unwrap_or_else(|e| e.into_inner()).status = Some(*step);
            let owner = Some(HWND(owner as *mut _));
            // The app starts from the last page, if its box stays ticked.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                install::run_job(job, user_dir.as_deref(), all_users_dir.as_deref(), false, owner, &set)
            }))
            .unwrap_or_else(|_| Err(setup::STOPPED.into()));
            if let Err(e) = &result {
                log!("failed: {e}");
            }
            work.lock().unwrap_or_else(|e| e.into_inner()).result = Some(result);
        });
        // SAFETY: a timer on this dialog, killed when the work is done.
        unsafe {
            SetTimer(Some(hwnd), TIMER, 150, None);
        }
    }

    /// Several times a second while working: the step being done, then the result.
    fn tick(&mut self, hwnd: HWND) {
        let Some(shared) = self.work.clone() else {
            return;
        };
        let mut work = shared.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(result) = work.result.take() {
            self.work = None;
            drop(work);
            // SAFETY: the timer started in `begin`.
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER);
            }
            send(hwnd, ID_PROGRESS, PBM_SETMARQUEE, 0, 0);
            match result {
                Ok(done) => self.finished(hwnd, &done),
                Err(e) => self.failed(hwnd, &e),
            }
            return;
        }
        if let Some(step) = work.status
            && work.status != self.shown
        {
            self.shown = work.status;
            set_text(hwnd, ID_STATUS, &here(&step));
        }
    }

    fn finished(&mut self, hwnd: HWND, done: &Done) {
        self.succeeded = true;
        self.page = Page::Finished;
        self.done_dir = Some(done.dir.clone());
        self.done_ran = done.ran;
        let can_open = self.offer_open && !shell::elevated_by_prompt();
        set_text(hwnd, ID_HEADING, &here(&done.heading));
        self.result(hwnd, &page::finished(VERSION, done, can_open));
        show(hwnd, &[ID_OPEN], can_open);
        check(hwnd, ID_OPEN, can_open);
        set_text(hwnd, IDOK, &here(&setup::FINISH));
        send(hwnd, IDOK, BCM_SETSHIELD, 0, 0);
        enable(hwnd, IDOK, true);
        show(hwnd, &[IDCANCEL], false);
        default_button(hwnd, IDOK);
    }

    /// Shows how it ended, in the box with a scroll bar when it is longer than the
    /// plain one.
    fn result(&mut self, hwnd: HWND, text: &Said) {
        let text = text.here();
        show(hwnd, &WORKING, false);
        let id = if fits(hwnd, ID_RESULT, &text) { ID_RESULT } else { ID_LONG_RESULT };
        // An edit control starts a line at "\r\n" only.
        set_text(hwnd, id, &if id == ID_RESULT { text } else { text.replace('\n', "\r\n") });
        show(hwnd, &[id], true);
    }

    fn failed(&mut self, hwnd: HWND, error: &Said) {
        self.page = Page::Failed;
        let all_users = matches!(self.job, Some(Job::AllUsers { .. }));
        let logs = install::logs(self.all_users_dir.as_deref().filter(|_| all_users));
        set_text(hwnd, ID_HEADING, &here(&setup::NOT_INSTALLED));
        self.result(hwnd, &page::failed(error, &logs));
        show(hwnd, &[IDOK], false);
        set_text(hwnd, IDCANCEL, &here(&setup::CLOSE));
        enable(hwnd, IDCANCEL, true);
        default_button(hwnd, IDCANCEL);
    }

    /// Finish: opens Candela if its box is ticked, then closes.
    fn finish(&mut self, hwnd: HWND) {
        if let Some(dir) = &self.done_dir {
            // Unticked, the Candela that ran before still comes back, in the tray.
            let how = stopping::restart(true, self.done_ran, checked(hwnd, ID_OPEN), !self.offer_open);
            let mut notes = Vec::new();
            if !install::start_app(dir, how, &|_| {}, &mut notes) && !notes.is_empty() {
                dialog::message(Some(hwnd), &paragraphs(notes), Icon::Warning);
            }
        }
        // SAFETY: ends this modal dialog.
        unsafe {
            let _ = EndDialog(hwnd, 1);
        }
    }

    /// Cancel, Close or the window's ×: not while working.
    fn cancel(&mut self, hwnd: HWND) {
        if self.page == Page::Working {
            return;
        }
        if self.page == Page::Finished {
            self.finish(hwnd);
            return;
        }
        // SAFETY: ends this modal dialog.
        unsafe {
            let _ = EndDialog(hwnd, 0);
        }
    }
}
