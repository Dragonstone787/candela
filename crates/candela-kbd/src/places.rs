//! The places on a keyboard whose keys type a character: the ones that can be changed
//! over. A place is where a key sits, whatever is printed on it.

/// A place: its scan code (what the keyboard sends) and the name browsers give it
/// (`KeyboardEvent.code`), after the key a US keyboard has there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub scan: u8,
    pub code: &'static str,
}

const fn place(scan: u8, code: &'static str) -> Place {
    Place { scan, code }
}

/// Every place with a character key, row by row from the top left. The space bar isn't
/// one of them: nobody wants it moved.
pub const PLACES: &[Place] = &[
    place(0x29, "Backquote"),
    place(0x02, "Digit1"),
    place(0x03, "Digit2"),
    place(0x04, "Digit3"),
    place(0x05, "Digit4"),
    place(0x06, "Digit5"),
    place(0x07, "Digit6"),
    place(0x08, "Digit7"),
    place(0x09, "Digit8"),
    place(0x0A, "Digit9"),
    place(0x0B, "Digit0"),
    place(0x0C, "Minus"),
    place(0x0D, "Equal"),
    // Only on Japanese and Brazilian keyboards.
    place(0x7D, "IntlYen"),
    place(0x10, "KeyQ"),
    place(0x11, "KeyW"),
    place(0x12, "KeyE"),
    place(0x13, "KeyR"),
    place(0x14, "KeyT"),
    place(0x15, "KeyY"),
    place(0x16, "KeyU"),
    place(0x17, "KeyI"),
    place(0x18, "KeyO"),
    place(0x19, "KeyP"),
    place(0x1A, "BracketLeft"),
    place(0x1B, "BracketRight"),
    place(0x1E, "KeyA"),
    place(0x1F, "KeyS"),
    place(0x20, "KeyD"),
    place(0x21, "KeyF"),
    place(0x22, "KeyG"),
    place(0x23, "KeyH"),
    place(0x24, "KeyJ"),
    place(0x25, "KeyK"),
    place(0x26, "KeyL"),
    place(0x27, "Semicolon"),
    place(0x28, "Quote"),
    // Above Enter on American keyboards, left of it on European ones.
    place(0x2B, "Backslash"),
    // Between Shift and the bottom row, on European keyboards only.
    place(0x56, "IntlBackslash"),
    place(0x2C, "KeyZ"),
    place(0x2D, "KeyX"),
    place(0x2E, "KeyC"),
    place(0x2F, "KeyV"),
    place(0x30, "KeyB"),
    place(0x31, "KeyN"),
    place(0x32, "KeyM"),
    place(0x33, "Comma"),
    place(0x34, "Period"),
    place(0x35, "Slash"),
    // Only on Japanese and Brazilian keyboards.
    place(0x73, "IntlRo"),
];

/// The place with this scan code, or `None` when no character key sits there.
pub fn by_scan(scan: u8) -> Option<Place> {
    PLACES.iter().copied().find(|p| p.scan == scan)
}

/// The place a browser calls `code`, or `None` when no character key sits there.
pub fn by_code(code: &str) -> Option<Place> {
    PLACES.iter().copied().find(|p| p.code == code)
}
