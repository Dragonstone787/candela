//! Where each key sits on a full-size keyboard, in keys from its top left: the measure a
//! shape's sizes are given in. A key of a real keyboard is as wide as its name says here
//! (the space bar 6.25, the left Shift 2.25 or, on a European board, 1.25), and the
//! letters' places tell how long one key is on that keyboard. The form `keys` is drawn
//! from these places. `web/js/lib/shape-draw.js` has the same table.

/// Each key with a standard place: its name ([`crate::keys::place_of`]) and its
/// rectangle `[left, top, width, height]`, American layout. The European one differs
/// in four keys ([`place`]).
const PLACES: &[(&str, [f64; 4])] = &[
    ("Escape", [0.0, 0.0, 1.0, 1.0]),
    ("F1", [2.0, 0.0, 1.0, 1.0]),
    ("F2", [3.0, 0.0, 1.0, 1.0]),
    ("F3", [4.0, 0.0, 1.0, 1.0]),
    ("F4", [5.0, 0.0, 1.0, 1.0]),
    ("F5", [6.5, 0.0, 1.0, 1.0]),
    ("F6", [7.5, 0.0, 1.0, 1.0]),
    ("F7", [8.5, 0.0, 1.0, 1.0]),
    ("F8", [9.5, 0.0, 1.0, 1.0]),
    ("F9", [11.0, 0.0, 1.0, 1.0]),
    ("F10", [12.0, 0.0, 1.0, 1.0]),
    ("F11", [13.0, 0.0, 1.0, 1.0]),
    ("F12", [14.0, 0.0, 1.0, 1.0]),
    ("PrintScreen", [15.25, 0.0, 1.0, 1.0]),
    ("ScrollLock", [16.25, 0.0, 1.0, 1.0]),
    ("Pause", [17.25, 0.0, 1.0, 1.0]),
    ("Backquote", [0.0, 1.25, 1.0, 1.0]),
    ("Digit1", [1.0, 1.25, 1.0, 1.0]),
    ("Digit2", [2.0, 1.25, 1.0, 1.0]),
    ("Digit3", [3.0, 1.25, 1.0, 1.0]),
    ("Digit4", [4.0, 1.25, 1.0, 1.0]),
    ("Digit5", [5.0, 1.25, 1.0, 1.0]),
    ("Digit6", [6.0, 1.25, 1.0, 1.0]),
    ("Digit7", [7.0, 1.25, 1.0, 1.0]),
    ("Digit8", [8.0, 1.25, 1.0, 1.0]),
    ("Digit9", [9.0, 1.25, 1.0, 1.0]),
    ("Digit0", [10.0, 1.25, 1.0, 1.0]),
    ("Minus", [11.0, 1.25, 1.0, 1.0]),
    ("Equal", [12.0, 1.25, 1.0, 1.0]),
    ("Backspace", [13.0, 1.25, 2.0, 1.0]),
    ("Tab", [0.0, 2.25, 1.5, 1.0]),
    ("KeyQ", [1.5, 2.25, 1.0, 1.0]),
    ("KeyW", [2.5, 2.25, 1.0, 1.0]),
    ("KeyE", [3.5, 2.25, 1.0, 1.0]),
    ("KeyR", [4.5, 2.25, 1.0, 1.0]),
    ("KeyT", [5.5, 2.25, 1.0, 1.0]),
    ("KeyY", [6.5, 2.25, 1.0, 1.0]),
    ("KeyU", [7.5, 2.25, 1.0, 1.0]),
    ("KeyI", [8.5, 2.25, 1.0, 1.0]),
    ("KeyO", [9.5, 2.25, 1.0, 1.0]),
    ("KeyP", [10.5, 2.25, 1.0, 1.0]),
    ("BracketLeft", [11.5, 2.25, 1.0, 1.0]),
    ("BracketRight", [12.5, 2.25, 1.0, 1.0]),
    ("Backslash", [13.5, 2.25, 1.5, 1.0]),
    ("CapsLock", [0.0, 3.25, 1.75, 1.0]),
    ("KeyA", [1.75, 3.25, 1.0, 1.0]),
    ("KeyS", [2.75, 3.25, 1.0, 1.0]),
    ("KeyD", [3.75, 3.25, 1.0, 1.0]),
    ("KeyF", [4.75, 3.25, 1.0, 1.0]),
    ("KeyG", [5.75, 3.25, 1.0, 1.0]),
    ("KeyH", [6.75, 3.25, 1.0, 1.0]),
    ("KeyJ", [7.75, 3.25, 1.0, 1.0]),
    ("KeyK", [8.75, 3.25, 1.0, 1.0]),
    ("KeyL", [9.75, 3.25, 1.0, 1.0]),
    ("Semicolon", [10.75, 3.25, 1.0, 1.0]),
    ("Quote", [11.75, 3.25, 1.0, 1.0]),
    ("Enter", [12.75, 3.25, 2.25, 1.0]),
    ("ShiftLeft", [0.0, 4.25, 2.25, 1.0]),
    ("IntlBackslash", [1.25, 4.25, 1.0, 1.0]),
    ("KeyZ", [2.25, 4.25, 1.0, 1.0]),
    ("KeyX", [3.25, 4.25, 1.0, 1.0]),
    ("KeyC", [4.25, 4.25, 1.0, 1.0]),
    ("KeyV", [5.25, 4.25, 1.0, 1.0]),
    ("KeyB", [6.25, 4.25, 1.0, 1.0]),
    ("KeyN", [7.25, 4.25, 1.0, 1.0]),
    ("KeyM", [8.25, 4.25, 1.0, 1.0]),
    ("Comma", [9.25, 4.25, 1.0, 1.0]),
    ("Period", [10.25, 4.25, 1.0, 1.0]),
    ("Slash", [11.25, 4.25, 1.0, 1.0]),
    ("ShiftRight", [12.25, 4.25, 2.75, 1.0]),
    ("ControlLeft", [0.0, 5.25, 1.25, 1.0]),
    ("MetaLeft", [1.25, 5.25, 1.25, 1.0]),
    ("AltLeft", [2.5, 5.25, 1.25, 1.0]),
    ("Space", [3.75, 5.25, 6.25, 1.0]),
    ("AltRight", [10.0, 5.25, 1.25, 1.0]),
    ("MetaRight", [11.25, 5.25, 1.25, 1.0]),
    ("ContextMenu", [12.5, 5.25, 1.25, 1.0]),
    ("ControlRight", [13.75, 5.25, 1.25, 1.0]),
    ("Insert", [15.25, 1.25, 1.0, 1.0]),
    ("Home", [16.25, 1.25, 1.0, 1.0]),
    ("PageUp", [17.25, 1.25, 1.0, 1.0]),
    ("Delete", [15.25, 2.25, 1.0, 1.0]),
    ("End", [16.25, 2.25, 1.0, 1.0]),
    ("PageDown", [17.25, 2.25, 1.0, 1.0]),
    ("ArrowUp", [16.25, 4.25, 1.0, 1.0]),
    ("ArrowLeft", [15.25, 5.25, 1.0, 1.0]),
    ("ArrowDown", [16.25, 5.25, 1.0, 1.0]),
    ("ArrowRight", [17.25, 5.25, 1.0, 1.0]),
    ("NumLock", [18.5, 1.25, 1.0, 1.0]),
    ("NumpadDivide", [19.5, 1.25, 1.0, 1.0]),
    ("NumpadMultiply", [20.5, 1.25, 1.0, 1.0]),
    ("NumpadSubtract", [21.5, 1.25, 1.0, 1.0]),
    ("Numpad7", [18.5, 2.25, 1.0, 1.0]),
    ("Numpad8", [19.5, 2.25, 1.0, 1.0]),
    ("Numpad9", [20.5, 2.25, 1.0, 1.0]),
    ("NumpadAdd", [21.5, 2.25, 1.0, 2.0]),
    ("Numpad4", [18.5, 3.25, 1.0, 1.0]),
    ("Numpad5", [19.5, 3.25, 1.0, 1.0]),
    ("Numpad6", [20.5, 3.25, 1.0, 1.0]),
    ("Numpad1", [18.5, 4.25, 1.0, 1.0]),
    ("Numpad2", [19.5, 4.25, 1.0, 1.0]),
    ("Numpad3", [20.5, 4.25, 1.0, 1.0]),
    ("NumpadEnter", [21.5, 4.25, 1.0, 2.0]),
    ("Numpad0", [18.5, 5.25, 2.0, 1.0]),
    ("NumpadDecimal", [20.5, 5.25, 1.0, 1.0]),
];

/// A rectangle `[left, top, right, bottom]` in keys.
pub type Rect = [f64; 4];

/// The rectangles of key `code` on a full-size keyboard, `iso` for the European one: one,
/// or two for its high Enter. `None` for a key with no standard place (media keys, F13 …).
pub fn place(code: &str, iso: bool) -> Option<Vec<Rect>> {
    let r = |x: f64, y: f64, w: f64, h: f64| vec![[x, y, x + w, y + h]];
    if iso {
        match code {
            // Two rows high, its upper half a quarter of a key wider to the left.
            "Enter" => return Some(vec![[13.5, 2.25, 15.0, 3.25], [13.75, 3.25, 15.0, 4.25]]),
            "Backslash" => return Some(r(12.75, 3.25, 1.0, 1.0)),
            "ShiftLeft" => return Some(r(0.0, 4.25, 1.25, 1.0)),
            _ => {}
        }
    }
    PLACES.iter().find(|(c, _)| *c == code).map(|(_, [x, y, w, h])| r(*x, *y, *w, *h))
}

/// The same around the middle of the key's light, as a key of a real keyboard counts:
/// its middle is where its light is. A high European Enter's light sits in the middle
/// of its lower, narrower part.
pub fn around_light(code: &str, iso: bool) -> Option<Vec<Rect>> {
    if iso && code == "Enter" {
        return Some(vec![[-0.625, -1.0, 0.625, 1.0], [-0.875, -1.0, -0.625, 0.0]]);
    }
    let rects = place(code, iso)?;
    let [x0, y0, x1, y1] = rects[0];
    let (hw, hh) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
    Some(vec![[-hw, -hh, hw, hh]])
}

/// The middle of key `code` on a full-size American keyboard, for measuring how long a
/// key is on a real one.
pub fn middle(code: &str) -> Option<[f64; 2]> {
    let [x0, y0, x1, y1] = place(code, false)?[0];
    Some([(x0 + x1) / 2.0, (y0 + y1) / 2.0])
}

/// Whether the key is a letter or a digit of the main block: their places are the same
/// on every keyboard, whatever its size.
pub fn is_letter(code: &str) -> bool {
    code.strip_prefix("Key").is_some_and(|l| l.len() == 1) || code.strip_prefix("Digit").is_some_and(|d| d.len() == 1)
}

/// Every key with a standard place.
pub fn codes() -> impl Iterator<Item = &'static str> {
    PLACES.iter().map(|(c, _)| *c)
}
