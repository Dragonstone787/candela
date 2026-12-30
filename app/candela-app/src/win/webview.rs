//! What the windows need of their web views beyond wry: hearing when part of the
//! browser engine fails, the page's address after that, and closing a web view
//! whose window stays.

use super::app::UserEvent;
use crate::crash::{self, Failure};
use crate::log::log;
use std::cell::RefCell;
use std::ops::Deref;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use tao::event_loop::EventLoopProxy;
use tao::platform::windows::WindowExtWindows;
use tao::window::Window;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_REASON,
    GetAvailableCoreWebView2BrowserVersionString, ICoreWebView2,
    ICoreWebView2ProcessFailedEventArgs, ICoreWebView2ProcessFailedEventArgs2,
};
use webview2_com::{ProcessFailedEventHandler, SourceChangedEventHandler, take_pwstr};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, FindWindowExW};
use windows::core::{Interface, PCWSTR, PWSTR, w};
use wry::{WebView, WebViewBuilder, WebViewExtWindows};

/// The version of this PC's WebView2 Runtime; an error where there is none.
pub fn runtime() -> Result<String, String> {
    let mut version = PWSTR::null();
    // SAFETY: a plain query; the text it gives is freed by `take_pwstr`.
    unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut version) }
        .map_err(|e| format!("no WebView2 Runtime: {e}"))?;
    match take_pwstr(version) {
        version if version.is_empty() => Err("no WebView2 Runtime".into()),
        version => Ok(version),
    }
}

/// A window's web view. Its failures come as [`UserEvent::ViewFailed`] with its
/// `id`: nothing may be built or closed inside WebView2's own calls.
pub struct Web {
    view: WebView,
    /// Tells this web view's events from those of one it replaced.
    pub id: u64,
    /// The page's address, as it last changed.
    address: Rc<RefCell<String>>,
}

impl Deref for Web {
    type Target = WebView;

    fn deref(&self) -> &WebView {
        &self.view
    }
}

impl Web {
    /// Builds the web view in `window`.
    pub fn build(builder: WebViewBuilder<'_>, window: &Window, proxy: &EventLoopProxy<UserEvent>) -> Result<Self, String> {
        static IDS: AtomicU64 = AtomicU64::new(1);
        let view = builder.build(window).map_err(|e| {
            remove_containers(window);
            e.to_string()
        })?;
        let web = Self {
            view,
            id: IDS.fetch_add(1, Ordering::Relaxed),
            address: Rc::default(),
        };
        if let Err(e) = web.listen(proxy) {
            // It works; a failure would leave it empty.
            log!("cannot hear of a web view's failures: {e}");
        }
        Ok(web)
    }

    fn listen(&self, proxy: &EventLoopProxy<UserEvent>) -> windows::core::Result<()> {
        let view = self.view.webview();
        let mut token = 0i64;
        let address = Rc::clone(&self.address);
        let moved = SourceChangedEventHandler::create(Box::new(move |view, _| {
            if let Some(view) = view {
                *address.borrow_mut() = source(&view)?;
            }
            Ok(())
        }));
        let (proxy, id) = (proxy.clone(), self.id);
        let failed = ProcessFailedEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                let (failure, what) = read(&args)?;
                let _ = proxy.send_event(UserEvent::ViewFailed { view: id, failure, what });
            }
            Ok(())
        }));
        // SAFETY: handlers for the life of this web view, called on this thread.
        unsafe {
            view.add_ProcessFailed(&failed, &mut token)?;
            view.add_SourceChanged(&moved, &mut token)
        }
    }

    /// Where its page is, or was: a web view whose browser process ended can't say
    /// it any more.
    pub fn address(&self) -> String {
        match source(&self.view.webview()) {
            Ok(now) if !now.is_empty() => now,
            _ => self.address.borrow().clone(),
        }
    }

    /// Closes it; its window stays. (wry leaves the empty child window it put the
    /// web view in, as it counts on the window itself going.)
    pub fn close(self, window: &Window) {
        drop(self);
        remove_containers(window);
    }
}

fn source(view: &ICoreWebView2) -> windows::core::Result<String> {
    let mut address = PWSTR::null();
    // SAFETY: a plain getter; the text it gives is freed by `take_pwstr`.
    unsafe { view.Source(&mut address)? };
    Ok(take_pwstr(address))
}

/// What failed, and its line for the log.
fn read(args: &ICoreWebView2ProcessFailedEventArgs) -> windows::core::Result<(Failure, String)> {
    let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
    // SAFETY: plain getters; the text one gives is freed by `take_pwstr`.
    unsafe { args.ProcessFailedKind(&mut kind)? };
    let (mut reason, mut exit_code, mut process) = (None, None, String::new());
    // Runtimes since 2021 say more.
    if let Ok(more) = args.cast::<ICoreWebView2ProcessFailedEventArgs2>() {
        let mut why = COREWEBVIEW2_PROCESS_FAILED_REASON::default();
        let mut code = 0;
        let mut name = PWSTR::null();
        // SAFETY: as above.
        unsafe {
            reason = more.Reason(&mut why).is_ok().then_some(why.0);
            exit_code = more.ExitCode(&mut code).is_ok().then_some(code);
            if more.ProcessDescription(&mut name).is_ok() {
                process = take_pwstr(name);
            }
        }
    }
    Ok((Failure::of(kind.0), crash::describe(kind.0, reason, exit_code, &process)))
}

/// Takes the child windows wry makes for web views out of `window`.
fn remove_containers(window: &Window) {
    let parent = HWND(window.hwnd() as _);
    // SAFETY: plain calls for a window of this thread and its children; a child that
    // can't be destroyed ends the loop.
    unsafe {
        while let Ok(child) = FindWindowExW(Some(parent), None, w!("WRY_WEBVIEW"), PCWSTR::null()) {
            if child.is_invalid() || DestroyWindow(child).is_err() {
                break;
            }
        }
    }
}
