//! What a light's driver found changed that the settings are to keep: a new
//! address (`refind`), or a Hue area with other channels. The service listens with
//! [`when_changed`]; the device opened from the new settings shows the note left
//! for it once.

use crate::light::NetLight;
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

type Changed = Box<dyn Fn(&NetLight) + Send + Sync>;
static CHANGED: OnceLock<Changed> = OnceLock::new();
/// By light id: what the next device of that light says once.
static NOTES: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

/// Has `f` told about every light whose driver found it changed, with the light as
/// it is now. Once per program; a second call is ignored.
pub fn when_changed(f: impl Fn(&NetLight) + Send + Sync + 'static) {
    let _ = CHANGED.set(Box::new(f));
}

/// Tells the settings about `light`; false when nobody listens (tests, tools).
pub(crate) fn tell(light: &NetLight) -> bool {
    CHANGED.get().map(|f| f(light)).is_some()
}

/// Leaves `note` for the next device of the light `id`.
pub(crate) fn leave_note(id: &str, note: String) {
    NOTES.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string(), note);
}

/// The note left for the light `id`, taken.
pub(crate) fn take_note(id: &str) -> Option<String> {
    NOTES.lock().unwrap_or_else(|e| e.into_inner()).remove(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_is_taken_once() {
        leave_note("test:once", "The area has 5 channels now, 4 before.".into());
        assert_eq!(take_note("test:once").as_deref(), Some("The area has 5 channels now, 4 before."));
        assert_eq!(take_note("test:once"), None);
    }
}
