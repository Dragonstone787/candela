//! The Virtual cable module (VB-CABLE): VB-Audio's virtual audio cable, which
//! the stream mix can go into so it is a microphone of its own in OBS, Discord
//! and other programs (`mixes.rs`, the Mixer's "Where it goes").
//!
//! - **External.** Windows loads only virtual audio drivers that Microsoft
//!   signed; Candela has none. VB-CABLE is Microsoft-signed, but it is VB-Audio's
//!   (donationware, with its own terms): Candela never downloads it, ships it,
//!   runs its installer or looks for updates of it. The Modules page says
//!   "External install required" and links to VB-Audio's page; updates come
//!   from VB-Audio too.
//! - **Found, not installed.** Its entry is "installed" when Windows lists the
//!   cable's endpoints ([`candela_audio::cables`]: by the adapter's hardware id,
//!   its name, or the endpoints' names), with their names; other virtual cables
//!   found are listed too. Nothing is in the settings for it, and installing or
//!   removing it here is refused.
//! - **Looked at anew** whenever the Modules page or the Mixer asks, at most
//!   every [`FRESH`]: a cable installed or removed (devices changed) shows at
//!   the next look.
//! - Windows only; the demo pretends VB-CABLE is installed.

use crate::state::AppState;
use candela_audio::cables::{self, Cable, Found};
use serde_json::{Value, json};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The module's id on the Modules page.
pub const MODULE_ID: &str = "virtual_cable";
/// A look is kept this long.
const FRESH: Duration = Duration::from_secs(2);
/// What the Modules page says about it.
const ABOUT: &str = "Makes the Mixer's stream mix a microphone of its own: with VB-Audio's free VB-CABLE installed, Candela plays your voice (after its effects) and the channels at their stream levels into \"CABLE Input\", and OBS, Discord or any other program records them from \"CABLE Output\", while your real microphone stays as it is. VB-CABLE comes from VB-Audio, not Candela: it is VB-Audio's driver with VB-Audio's own terms (donationware), installed with VB-Audio's installer, and updates come from VB-Audio. Candela never downloads or installs it; it only finds it once it is there. Windows only.";
/// Why Candela can't bring a cable of its own, for `PUT`.
pub const REFUSED: &str = "VB-CABLE is installed with VB-Audio's own installer (https://vb-audio.com/Cable/), not by Candela; once it is installed, Candela finds it by itself";

/// The last look, and when it was taken.
static LAST: Mutex<Option<(Instant, Result<Found, String>)>> = Mutex::new(None);

/// Whether the module is offered here: on Windows, and in the demo (which
/// pretends one).
pub fn offered(s: &AppState) -> bool {
    cfg!(windows) || s.audio.demo_devices()
}

/// The virtual cables on this PC (the demo's pretended one in the demo),
/// looked at anew when the last look is older than [`FRESH`]. Blocks a moment.
pub fn found(s: &AppState) -> Result<Found, String> {
    if s.audio.demo_devices() {
        return Ok(cables::demo());
    }
    let mut last = crate::state::lock(&LAST);
    if let Some((at, found)) = last.as_ref()
        && at.elapsed() < FRESH
    {
        return found.clone();
    }
    let now = cables::find();
    if let Err(e) = &now {
        tracing::debug!("virtual cables: {e}");
    }
    *last = Some((Instant::now(), now.clone()));
    now
}

/// One cable for the page: its name, its ends and how it was recognised.
fn cable_view(c: &Cable) -> Value {
    json!({
        "name": c.name,
        "family": c.family,
        "playback": c.playback,
        "recording": c.recording,
        "complete": c.complete(),
        "matched_by": c.matched_by,
    })
}

/// The module as `GET /api/modules` lists it: an external one (`kind`
/// `external`), installed when VB-CABLE is found, with what was found.
pub fn module_view(found: &Result<Found, String>) -> Value {
    let (vb, others, error) = match found {
        Ok(f) => (f.vb_cable.as_ref(), f.others.as_slice(), None),
        Err(e) => (None, &[][..], Some(e.as_str())),
    };
    let state = match vb {
        Some(c) if c.complete() => "found",
        Some(_) => "incomplete",
        None => "not_installed",
    };
    json!({
        "id": MODULE_ID,
        "name": "Virtual cable (VB-CABLE)",
        "vendor": "VB-Audio",
        "about": ABOUT,
        "kind": "external",
        "category": "Audio",
        "built_in": false,
        "installed": vb.is_some(),
        "devices": [],
        "connected": [],
        "found": usize::from(vb.is_some()),
        "adds": [],
        "components": 0,
        "rules": [],
        "switches": [],
        "external": {
            "state": state,
            "url": cables::VB_CABLE_URL,
            "from": "VB-Audio",
            "gives": "The stream mix as a microphone of its own (\"CABLE Output\") in OBS, Discord and other programs.",
            "updates": "Updates come from VB-Audio's page; Candela doesn't look for them.",
            "cable": vb.map(cable_view),
            "others": others.iter().map(cable_view).collect::<Vec<_>>(),
            "error": error,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_says_whether_vb_cable_is_there() {
        let none = module_view(&Ok(Found::default()));
        assert_eq!((none["installed"].as_bool(), none["external"]["state"].as_str()), (Some(false), Some("not_installed")));
        assert_eq!(none["external"]["url"], "https://vb-audio.com/Cable/");
        assert_eq!(none["kind"], "external");
        let demo = module_view(&Ok(cables::demo()));
        assert_eq!((demo["installed"].as_bool(), demo["external"]["state"].as_str()), (Some(true), Some("found")));
        assert_eq!(demo["external"]["cable"]["playback"]["name"], "CABLE Input (VB-Audio Virtual Cable)");
        assert_eq!(demo["external"]["cable"]["recording"]["name"], "CABLE Output (VB-Audio Virtual Cable)");
        let failed = module_view(&Err("the sound devices can't be opened".into()));
        assert_eq!(failed["external"]["error"], "the sound devices can't be opened");
        assert_eq!(failed["installed"], false);
    }
}
