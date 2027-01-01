//! The hotkeys on Windows: the thread that registers the keys for itself
//! (`RegisterHotKey` without a window posts `WM_HOTKEY` to the thread's own queue) and
//! waits for them, what the user's keyboard layouts say about a key, and the mouse's
//! buttons as `GetAsyncKeyState` tells of them ([`super::mouse`]).

use super::heard;
use super::keyboards::{Keyboards, Typed};
use super::mouse::{self, Button, Buttons, Tick};
use super::press::{self, Presses};
use super::registered::{Keys, Registered};
use super::send::{self, Step, Typist};
use crate::state::AppState;
use candela_osd::Hotkey;
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, E_ACCESSDENIED, HANDLE, LPARAM, WPARAM};
use windows::Win32::Globalization::LCIDToLocaleName;
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, GetUserObjectInformationW, OpenInputDesktop, UOI_NAME,
};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, GetCurrentThreadId, SetWaitableTimer,
    TIMER_ALL_ACCESS, WaitForSingleObject,
};
use windows::core::PCWSTR;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayout, GetKeyboardLayoutList, HKL, HOT_KEY_MODIFIERS, INPUT, INPUT_0, INPUT_KEYBOARD,
    KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_CHAR, MAPVK_VK_TO_VSC,
    MAPVK_VK_TO_VSC_EX, MAPVK_VSC_TO_VK, SendInput, MOD_NOREPEAT, MapVirtualKeyExW, RegisterHotKey, ToUnicodeEx, UnregisterHotKey,
    VIRTUAL_KEY, VK_CONTROL, VK_LCONTROL, VK_LWIN, VK_MENU, VK_NUMLOCK, VK_RMENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, KillTimer, MSG, PM_NOREMOVE, PeekMessageW,
    PostThreadMessageW, SetTimer, WM_APP, WM_HOTKEY, WM_TIMER, WM_USER,
};

/// Look again at what is asked for.
const WM_RELOAD: u32 = WM_APP + 0x51;
/// Let go of the keys and end.
const WM_STOP: u32 = WM_APP + 0x52;
/// How often Num Lock is looked at while a hotkey is on a digit of the number pad.
const NUM_LOCK_LOOK: Duration = Duration::from_millis(500);

/// The running threads.
pub(super) struct Running {
    thread: u32,
    handle: JoinHandle<()>,
    presses: Arc<Presses>,
    /// What listens to the keyboards that tell of keys Windows doesn't know.
    heard: Option<heard::Running>,
    /// What looks at the mouse's buttons.
    mouse: Option<mouse::Running>,
}

/// Starts the thread, which registers the keys asked for now, and the one that does what
/// they are for.
pub(super) fn start(state: &Arc<AppState>) -> Result<Running, String> {
    let presses = press::start(state).map_err(|e| e.to_string())?;
    let heard = heard::start(state, &presses).inspect_err(|e| tracing::warn!("cannot listen to keyboards: {e}")).ok();
    let mouse = mouse::start(state, &presses, WinButtons, Timer10::tick)
        .inspect_err(|e| tracing::warn!("cannot look at the mouse's buttons: {e}"))
        .ok();
    let (ready, started) = mpsc::channel();
    let (state, on_thread) = (Arc::clone(state), Arc::clone(&presses));
    let spawned = std::thread::Builder::new().name("hotkeys".into()).spawn(move || run(&state, &on_thread, &ready));
    let handle = spawned.map_err(|e| e.to_string())?;
    let thread = started.recv_timeout(Duration::from_secs(2)).map_err(|_| "their thread didn't start".to_string())?;
    Ok(Running { thread, handle, presses, heard, mouse })
}

impl Running {
    /// Registers what is asked for now.
    pub(super) fn reload(&self) {
        self.post(WM_RELOAD);
    }

    /// Lets go of the keys. It waits for the thread that has them, not for an action that
    /// is still going on: that may wait for something the caller holds.
    pub(super) fn stop(self, state: &AppState) {
        self.post(WM_STOP);
        let _ = self.handle.join();
        if let Some(heard) = self.heard {
            heard.stop(state);
        }
        if let Some(mouse) = self.mouse {
            mouse.stop(state);
        }
        self.presses.close();
    }

    fn post(&self, message: u32) {
        // SAFETY: posts to the thread's own queue, made before it said it started.
        if let Err(e) = unsafe { PostThreadMessageW(self.thread, message, WPARAM(0), LPARAM(0)) } {
            tracing::warn!("hotkeys: cannot reach their thread: {}", e.message());
        }
    }
}

/// `RegisterHotKey` for the calling thread.
struct WinKeys;

impl Keys for WinKeys {
    fn register(&mut self, number: i32, key: &Hotkey, repeat: bool) -> bool {
        let mut mods = HOT_KEY_MODIFIERS(key.modifiers());
        if !repeat {
            mods |= MOD_NOREPEAT;
        }
        // SAFETY: registers a key for this thread (no window).
        let done = unsafe { RegisterHotKey(None, number, mods, key.vk) };
        if let Err(e) = &done {
            tracing::debug!("hotkeys: cannot register {key}: {}", e.message());
        }
        done.is_ok()
    }

    fn unregister(&mut self, number: i32) {
        // SAFETY: a key this thread registered.
        let _ = unsafe { UnregisterHotKey(None, number) };
    }

    fn num_lock(&self) -> bool {
        // SAFETY: a plain call. The lowest bit says a lock key is on; this thread reads its
        // messages, so it is told of a change made in another program too.
        unsafe { GetKeyState(i32::from(VK_NUMLOCK.0)) & 1 != 0 }
    }
}

/// A timer of the calling thread, which gets `WM_TIMER` until it is dropped.
struct Timer(usize);

impl Timer {
    fn after(time: Duration) -> Timer {
        let ms = u32::try_from(time.as_millis()).unwrap_or(u32::MAX).max(1);
        // SAFETY: a timer of this thread, without a window or a function to call.
        Timer(unsafe { SetTimer(None, 0, ms, None) })
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        // SAFETY: this thread's own timer.
        let _ = unsafe { KillTimer(None, self.0) };
    }
}

fn run(state: &Arc<AppState>, presses: &Arc<Presses>, ready: &mpsc::Sender<u32>) {
    let mut msg = MSG::default();
    // SAFETY: a local MSG. Makes this thread's message queue, so nothing posted
    // to it once it said it started is lost.
    unsafe {
        let _ = PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE);
    }
    // SAFETY: no arguments.
    let _ = ready.send(unsafe { GetCurrentThreadId() });
    let mut keys = WinKeys;
    let mut registered = Registered::default();
    let mut look = |registered: &mut Registered| super::reload(state, registered, &mut keys).map(Timer::after);
    // Num Lock as the keys were registered by, and what looks at it, while a digit of the
    // number pad is among them.
    let digits = |registered: &Registered| registered.has_digit().then(|| Timer::after(NUM_LOCK_LOOK));
    let mut num_lock = WinKeys.num_lock();
    let mut again = look(&mut registered);
    let mut pad = digits(&registered);
    loop {
        // SAFETY: a local MSG; this thread's own queue.
        let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        // WM_QUIT (0) or an error (-1).
        if got.0 <= 0 {
            break;
        }
        match msg.message {
            WM_HOTKEY => {
                let number = i32::try_from(msg.wParam.0).unwrap_or(-1);
                // Not when it is Candela's own key press, with what the user holds besides.
                if let Some(press) = registered.get(number).filter(|p| !send::from_candela(state, &p.key)) {
                    press::pressed(state, presses, press.clone(), is_down);
                }
            }
            WM_TIMER if pad.as_ref().is_some_and(|t| t.0 == msg.wParam.0) && WinKeys.num_lock() == num_lock => {}
            WM_RELOAD | WM_TIMER => {
                num_lock = WinKeys.num_lock();
                drop((again.take(), pad.take()));
                again = look(&mut registered);
                pad = digits(&registered);
            }
            WM_STOP => break,
            _ => {}
        }
    }
    registered.sync(&[], &mut WinKeys);
}

/// Whether the key with this code is held down now.
fn code_is_down(vk: i32) -> bool {
    // SAFETY: a plain call. The top bit says it is down, so the number is negative.
    unsafe { GetAsyncKeyState(vk) < 0 }
}

/// Whether the key is held down now.
fn is_down(_: &AppState, key: &Hotkey) -> bool {
    i32::try_from(key.vk).is_ok_and(code_is_down)
}

/// The mouse's three buttons, as Windows tells of them. Swapped left and right buttons
/// change nothing here: Windows swaps only those two.
struct WinButtons;

impl Buttons for WinButtons {
    fn buttons(&mut self) -> [Button; 3] {
        mouse::BUTTONS.map(|vk| {
            // SAFETY: a plain call. The top bit: it is down; the lowest: it was pressed since
            // the last call (which another program may have had instead, then it is missed).
            let state = unsafe { GetAsyncKeyState(i32::try_from(vk).unwrap_or(0)) };
            Button { down: state < 0, since: state & 1 != 0 }
        })
    }

    fn modifiers(&mut self) -> Hotkey {
        modifiers()
    }
}

/// A high-resolution waitable timer of the thread's own that waits about
/// [`mouse::LOOK`]; the system's timer resolution stays as it is. Without one (Windows
/// before 10 1803) a plain sleep.
struct Timer10(HANDLE);

impl Timer10 {
    fn tick() -> Tick {
        // SAFETY: an unnamed timer with all access, closed in Drop.
        let made = unsafe { CreateWaitableTimerExW(None, PCWSTR::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0) };
        match made {
            Ok(handle) => {
                let timer = Timer10(handle);
                Box::new(move || timer.wait())
            }
            Err(_) => Box::new(|| std::thread::sleep(mouse::LOOK)),
        }
    }

    fn wait(&self) {
        let due = -i64::try_from(mouse::LOOK.as_nanos() / 100).unwrap_or(100_000);
        // SAFETY: our timer, once and relative; then waited for on this thread.
        let set = unsafe { SetWaitableTimer(self.0, &due, 0, None, None, false) };
        if set.is_ok() {
            // SAFETY: our own handle. Never longer than 100 ms, so that stopping can't hang on it.
            unsafe { WaitForSingleObject(self.0, 100) };
        } else {
            std::thread::sleep(mouse::LOOK);
        }
    }
}

impl Drop for Timer10 {
    fn drop(&mut self) {
        // SAFETY: our handle, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Presses keys for the program in front, as the keyboard would.
#[derive(Default)]
#[cfg_attr(test, allow(dead_code))]
pub(super) struct WinTypist;

/// A step as Windows takes it. Besides the key's code its place on the keyboard: some games
/// go by that alone.
#[cfg_attr(test, allow(dead_code))]
fn input((vk, down): Step) -> INPUT {
    // SAFETY: a layout Windows just named.
    let mapped = unsafe { MapVirtualKeyExW(vk, MAPVK_VK_TO_VSC_EX, Some(in_use())) };
    // The arrows and others share their place with the numeric pad's keys, but for the mark.
    let (scan, extended) = send::place(vk, mapped);
    let mut flags = KEYBD_EVENT_FLAGS::default();
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    let ki = KEYBDINPUT {
        wVk: VIRTUAL_KEY(u16::try_from(vk).unwrap_or(0)),
        wScan: scan,
        dwFlags: flags,
        ..KEYBDINPUT::default()
    };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
}

impl Typist for WinTypist {
    fn held(&self) -> Vec<u32> {
        let all = [send::CTRL, send::ALT, send::SHIFT, send::WIN].concat();
        all.into_iter().filter(|vk| i32::try_from(*vk).is_ok_and(code_is_down)).collect()
    }

    fn send(&self, steps: &[Step]) -> bool {
        let inputs: Vec<INPUT> = steps.iter().copied().map(input).collect();
        let size = i32::try_from(size_of::<INPUT>()).unwrap_or(0);
        // SAFETY: a list of keyboard inputs, and the size of one.
        let taken = unsafe { SendInput(&inputs, size) };
        usize::try_from(taken).is_ok_and(|n| n == inputs.len())
    }

    fn own_desktop(&self) -> bool {
        own_desktop()
    }

    fn is_down(&self, code: u32) -> bool {
        i32::try_from(code).is_ok_and(code_is_down)
    }
}

/// Whether the desktop that gets the input is the user's, which is called "Default". The
/// permission prompt and the lock screen have one of their own, which Windows doesn't open
/// for a program of the user's. (The window in front doesn't tell: the lock screen's picture
/// is one on the user's desktop.) Any other error says nothing about it.
#[cfg_attr(test, allow(dead_code))]
fn own_desktop() -> bool {
    // SAFETY: a plain call; the handle is closed below.
    let desktop = match unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) } {
        Ok(desktop) => desktop,
        Err(e) => return e.code() != E_ACCESSDENIED,
    };
    let mut name = [0u16; 32];
    // SAFETY: the buffer is as long as it says.
    let named = unsafe {
        GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            u32::try_from(size_of_val(&name)).unwrap_or(0),
            None,
        )
    };
    // SAFETY: opened above, and used no more.
    let _ = unsafe { CloseDesktop(desktop) };
    let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
    named.is_err() || String::from_utf16_lossy(&name[..end]).eq_ignore_ascii_case("Default")
}

/// The modifiers that are held now, without a key.
pub(super) fn modifiers() -> Hotkey {
    let down = |key: VIRTUAL_KEY| code_is_down(i32::from(key.0));
    Hotkey { ctrl: down(VK_CONTROL), alt: down(VK_MENU), shift: down(VK_SHIFT), win: down(VK_LWIN) || down(VK_RWIN), ..Hotkey::NONE }
}

/// The user's keyboard layouts, as Windows has them.
pub(super) struct Layouts;

/// The layout of the window in front: the page's, while it waits for a key.
fn in_use() -> HKL {
    // SAFETY: plain calls; without a window, or for a console's, there is no layout to
    // get, and this thread's own is the user's first.
    unsafe {
        let layout = GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), None));
        if layout.is_invalid() { GetKeyboardLayout(0) } else { layout }
    }
}

/// Every layout in the user's list.
fn all() -> Vec<HKL> {
    // SAFETY: the first call asks for the count only, the second fills the list.
    unsafe {
        let count = usize::try_from(GetKeyboardLayoutList(None)).unwrap_or(0);
        let mut list = vec![HKL::default(); count];
        let filled = usize::try_from(GetKeyboardLayoutList(Some(&mut list))).unwrap_or(0);
        list.truncate(filled);
        list
    }
}

/// The tag of the language a layout is listed under (`de-DE`), empty for one without.
fn language(layout: HKL) -> String {
    let mut name = [0u16; 85];
    let number = layout.0 as usize as u32 & 0xFFFF;
    // SAFETY: a buffer of the length the call is given.
    let len = unsafe { LCIDToLocaleName(number, Some(&mut name), 0) };
    // With the zero at its end.
    usize::try_from(len - 1).map_or_else(|_| String::new(), |len| String::from_utf16_lossy(&name[..len]))
}

/// The tag of the language of the layout in use (`de-DE`), empty for one without.
pub(crate) fn language_in_use() -> String {
    language(in_use())
}

/// A sign as it stands on a key: a capital, where the letter has one of its own.
fn on_key(sign: char) -> String {
    let mut capital = sign.to_uppercase();
    match (capital.next(), capital.next()) {
        (Some(one), None) => one.to_string(),
        // The German ß would be two.
        _ => sign.to_string(),
    }
}

impl Keyboards for Layouts {
    fn key_at(&self, scan: u8) -> Option<u32> {
        // SAFETY: a layout Windows just named.
        let vk = unsafe { MapVirtualKeyExW(u32::from(scan), MAPVK_VSC_TO_VK, Some(in_use())) };
        (vk != 0).then_some(vk)
    }

    fn label(&self, vk: u32) -> Option<String> {
        // SAFETY: a layout Windows just named.
        let sign = unsafe { MapVirtualKeyExW(vk, MAPVK_VK_TO_CHAR, Some(in_use())) };
        // The top bit marks an accent that waits for the next letter.
        char::from_u32(sign & 0xFFFF).filter(|c| !c.is_control() && !c.is_whitespace()).map(on_key)
    }

    fn with_altgr(&self, vk: u32, shift: bool) -> Vec<Typed> {
        /// Leaves the accents that wait as they are (Windows 10 1607 and newer).
        const CHANGE_NOTHING: u32 = 4;
        let mut down = [0u8; 256];
        for key in [VK_CONTROL, VK_LCONTROL, VK_MENU, VK_RMENU] {
            down[usize::from(key.0)] = 0x80;
        }
        if shift {
            down[usize::from(VK_SHIFT.0)] = 0x80;
        }
        let mut out: Vec<Typed> = Vec::new();
        for layout in all() {
            let mut typed = [0u16; 8];
            // SAFETY: a layout Windows just listed, and buffers of the size the calls take.
            let count = unsafe {
                let scan = MapVirtualKeyExW(vk, MAPVK_VK_TO_VSC, Some(layout));
                ToUnicodeEx(vk, scan, &down, &mut typed, CHANGE_NOTHING, Some(layout))
            };
            // Negative: an accent, which is there on its own.
            let count = if count < 0 { 1 } else { usize::try_from(count).unwrap_or(0).min(typed.len()) };
            let text = String::from_utf16_lossy(&typed[..count]);
            let one = Typed { text, language: language(layout) };
            if !one.text.is_empty() && !one.text.chars().any(char::is_control) && !out.contains(&one) {
                out.push(one);
            }
        }
        out
    }

    fn is_free(&self, key: &Hotkey) -> bool {
        /// The highest number a program may use, so none of a hotkey's.
        const FOR_A_LOOK: i32 = 0xBFFF;
        let free = WinKeys.register(FOR_A_LOOK, key, false);
        if free {
            WinKeys.unregister(FOR_A_LOOK);
        }
        free
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_stand_on_keys_as_capitals() {
        assert_eq!(['ö', 'ß', '+', 'é'].map(on_key), ["Ö", "ß", "+", "É"]);
    }

    /// Whatever keyboards the PC has: asking changes nothing.
    #[test]
    fn this_pcs_layouts_say_what_their_keys_are() {
        // Q's place has a letter on every keyboard, and the comma key a sign.
        let letter = Layouts.key_at(0x10).unwrap();
        assert!((0x41..=0x5A).contains(&letter), "{letter:#x}");
        assert!(Layouts.label(0xBC).is_some_and(|sign| !sign.is_empty()));
        // Without a desktop, as over SSH, Windows has no list of them.
        assert!(all().iter().all(|l| language(*l).len() >= 2));
        for vk in 0x30..0x5B {
            let typed = [false, true].map(|shift| Layouts.with_altgr(vk, shift)).concat();
            assert!(typed.iter().all(|t| !t.text.is_empty()), "{typed:?}");
        }
    }
}
