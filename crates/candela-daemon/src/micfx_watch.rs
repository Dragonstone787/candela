//! A message when a microphone's effects dropped off, through the tray app (as the
//! alerts' notifications), which opens the microphone's page on a click.
//!
//! - **When it looks**: a while after the service starts, after a wake, and when a
//!   device came (Windows' device-change notification, `hotplug.rs`); not in
//!   between, and never by polling the plugin. Only where Candela's audio plugin
//!   can run (Windows), while the Audio effects module is installed, and only at
//!   the connected microphones whose effects are on.
//! - **What it tells** ([`Cause`]): Windows lists the microphone under a new id
//!   (its settings follow it then, [`crate::micfx`]'s `follow_new_ids`, but the
//!   plugin has to go on it again); Windows took the plugin off it (a driver or
//!   Windows update); its "Audio enhancements" are off; an older plugin runs on it
//!   (Candela was updated, and Setup couldn't renew the plugin: an installation
//!   for one user). Never that nothing came from the plugin since Windows
//!   started: that is so after every start until a program records.
//! - **Once per cause**: a microphone's notice stays in the status (`notices` of
//!   `GET /api/status`) while the cause lasts, under an id that names it; the tray
//!   app shows each id once. A new cause is a new notice; a cause gone, or the
//!   plugin's job done on the microphone, ends it. Kept in memory: a new start of
//!   the service may tell a cause again.

use crate::language::{Lang, Text};
use crate::micfx::{self, Kind};
use crate::micfx_host;
use crate::state::{AppState, lock};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Why a microphone's effects dropped off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// Windows lists it under a new id: its settings followed, the plugin didn't.
    NewId,
    /// Windows took the plugin off it (a driver or Windows update).
    Removed,
    /// Its "Audio enhancements" are off in Windows' sound settings.
    EnhancementsOff,
    /// An older plugin runs on it (Candela was updated since it went on).
    Outdated,
}

const TITLE_OFF: Text = [
    "The microphone's effects are off",
    "Die Effekte des Mikrofons sind aus",
    "Les effets du micro sont coupés",
    "Los efectos del micrófono están desactivados",
    "Os efeitos do microfone estão desligados",
];
const TITLE_OLD: Text = [
    "The microphone's effects are from an older version",
    "Die Effekte des Mikrofons stammen von einer älteren Version",
    "Les effets du micro viennent d’une version plus ancienne",
    "Los efectos del micrófono son de una versión anterior",
    "Os efeitos do microfone são de uma versão anterior",
];
const NEW_ID: Text = [
    "Windows lists {name} as a new device. Its settings came along; the effects need to go on it again.",
    "Windows führt {name} als neues Gerät. Die Einstellungen sind mitgekommen; die Effekte müssen wieder darauf.",
    "Windows voit {name} comme un nouvel appareil. Ses réglages ont suivi ; les effets doivent y être remis.",
    "Windows muestra {name} como un dispositivo nuevo. Sus ajustes lo siguieron; hay que volver a poner los efectos.",
    "O Windows mostra {name} como um dispositivo novo. As configurações vieram junto; os efeitos precisam ser colocados de novo.",
];
const REMOVED: Text = [
    "Windows took them off {name}; a driver or Windows update does that. They need to go on it again.",
    "Windows hat sie von {name} entfernt; das macht ein Treiber- oder Windows-Update. Sie müssen wieder darauf.",
    "Windows les a retirés de {name} ; une mise à jour de pilote ou de Windows fait cela. Ils doivent y être remis.",
    "Windows los quitó de {name}; lo hace una actualización de controlador o de Windows. Hay que volver a ponerlos.",
    "O Windows os tirou de {name}; uma atualização de driver ou do Windows faz isso. Eles precisam ser colocados de novo.",
];
const ENHANCEMENTS_OFF: Text = [
    "“Audio enhancements” are off for {name} in Windows’ sound settings, so Windows runs none of its effects.",
    "„Audioverbesserungen“ sind für {name} in den Soundeinstellungen von Windows aus, daher führt Windows keine seiner Effekte aus.",
    "Les « Améliorations audio » de {name} sont désactivées dans les paramètres son de Windows : Windows n’exécute aucun de ses effets.",
    "Las «Mejoras de audio» de {name} están desactivadas en la configuración de sonido de Windows, así que Windows no ejecuta ninguno de sus efectos.",
    "As “Melhorias de áudio” de {name} estão desligadas nas configurações de som do Windows, então o Windows não executa nenhum dos seus efeitos.",
];
const OUTDATED: Text = [
    "An older version of Candela’s plugin runs on {name}. Its page renews it.",
    "Auf {name} läuft eine ältere Version von Candelas Plugin. Seine Seite erneuert sie.",
    "Une version plus ancienne du plugin de Candela tourne sur {name}. Sa page la renouvelle.",
    "En {name} funciona una versión anterior del plugin de Candela. Su página lo renueva.",
    "Uma versão mais antiga do plugin do Candela roda em {name}. A página dele a renova.",
];

impl Cause {
    /// Its word in the notice's id.
    fn word(self) -> &'static str {
        match self {
            Cause::NewId => "new_id",
            Cause::Removed => "removed",
            Cause::EnhancementsOff => "enhancements_off",
            Cause::Outdated => "outdated",
        }
    }

    fn title(self) -> &'static Text {
        if self == Cause::Outdated { &TITLE_OLD } else { &TITLE_OFF }
    }

    fn text(self) -> &'static Text {
        match self {
            Cause::NewId => &NEW_ID,
            Cause::Removed => &REMOVED,
            Cause::EnhancementsOff => &ENHANCEMENTS_OFF,
            Cause::Outdated => &OUTDATED,
        }
    }
}

/// What one look saw of a connected microphone whose effects are on.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub id: String,
    pub name: String,
    /// Its settings followed it to this id at this look.
    pub moved: bool,
    /// The plugin's state on it (`micfx_host::Host`): on it, why it isn't
    /// loaded (`cause`), an older one.
    pub added: bool,
    pub why: Option<&'static str>,
    pub outdated: bool,
}

/// Why microphone's effects dropped off, from what a look saw (`followed`: its
/// settings followed it to a new id since the plugin was last on it). None for
/// nothing since Windows started (`not_reported`), and none for a plugin that
/// was never on it.
pub fn cause(followed: bool, added: bool, why: Option<&str>, outdated: bool) -> Option<Cause> {
    if !added {
        return followed.then_some(Cause::NewId);
    }
    match why {
        Some("removed") => Some(Cause::Removed),
        Some("switched_off") => Some(Cause::EnhancementsOff),
        _ if outdated => Some(Cause::Outdated),
        _ => None,
    }
}

/// A microphone's notice.
#[derive(Clone, Debug, PartialEq)]
struct Dropped {
    cause: Cause,
    name: String,
    since: Instant,
}

/// The causes seen, by microphone.
#[derive(Debug, Default)]
pub struct Drops {
    /// The microphones whose settings followed a new id, until the plugin is on
    /// them again.
    followed: BTreeSet<String>,
    now: BTreeMap<String, Dropped>,
}

impl Drops {
    /// One look's result (`at`): each microphone's cause now. One with the same
    /// cause as before keeps its notice; a microphone without (or not looked at:
    /// not connected, its effects off) has none.
    pub fn update(&mut self, looks: &[Look], at: Instant) {
        let mut now = BTreeMap::new();
        for l in looks {
            if l.moved {
                self.followed.insert(l.id.clone());
            }
            if l.added {
                self.followed.remove(&l.id);
            }
            let Some(cause) = cause(self.followed.contains(&l.id), l.added, l.why, l.outdated) else {
                continue;
            };
            let since = self.now.get(&l.id).filter(|d| d.cause == cause).map_or(at, |d| d.since);
            now.insert(l.id.clone(), Dropped { cause, name: l.name.clone(), since });
        }
        self.followed.retain(|id| looks.iter().any(|l| l.id == *id));
        self.now = now;
    }

    /// Microphone `id`'s notice ends: the plugin's job on it was done. The next
    /// look tells again what is still wrong.
    pub fn forget(&mut self, id: &str) {
        self.now.remove(id);
        self.followed.remove(id);
    }

    pub fn clear(&mut self) {
        *self = Drops::default();
    }

    /// The notices for the status, in `lang`, at `now`.
    pub fn view(&self, lang: Lang, now: Instant) -> Value {
        let list: Vec<Value> = self
            .now
            .iter()
            .map(|(id, d)| {
                json!({
                    "id": format!("micfx:{}:{}", d.cause.word(), short(id)),
                    "title": lang.of_text(d.cause.title()),
                    "text": lang.say(d.cause.text(), &[("name", &d.name)]),
                    "page": page(id),
                    "since_s": now.saturating_duration_since(d.since).as_secs(),
                })
            })
            .collect();
        json!(list)
    }
}

/// A microphone's id, shorter: the part Windows makes unique (an endpoint's
/// GUID), so a notice's id fits the 64 characters of Windows' toast tag.
fn short(id: &str) -> &str {
    id.rsplit_once("}.").map_or(id, |(_, guid)| guid)
}

/// The microphone's page on the website (`deviceHref` in `web/js/lib/audio.js`).
fn page(id: &str) -> String {
    let mut out = String::from("#/audio/devices/");
    for b in id.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

static DROPS: Mutex<Drops> = Mutex::new(Drops { followed: BTreeSet::new(), now: BTreeMap::new() });
/// Wakes so far ([`woke`]).
static WAKES: AtomicU64 = AtomicU64::new(0);

fn drops() -> std::sync::MutexGuard<'static, Drops> {
    DROPS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How long after the service starts it looks first: Windows Audio and the
/// sound devices settle.
const AT_START: Duration = Duration::from_secs(20);
/// After a wake.
const AFTER_WAKE: Duration = Duration::from_secs(15);
/// After a device came (more coming meanwhile push it back).
const AFTER_CHANGE: Duration = Duration::from_secs(5);
/// How often the thread checks whether one of these happened.
const TICK: Duration = Duration::from_secs(2);
/// A look that found the sound devices not listed yet is tried again this
/// often, and this many times.
const RETRY: Duration = Duration::from_secs(10);
const TRIES: u32 = 3;

/// The PC woke up (`session_events::resumed`): a look a moment later.
pub fn woke() {
    WAKES.fetch_add(1, Ordering::SeqCst);
}

/// Microphone `id`'s notice ends (the plugin's job on it was done).
pub fn forget(id: &str) {
    drops().forget(id);
}

/// The notices for `GET /api/status` (`notices`), in the screen's language;
/// none while the module isn't installed.
pub fn notices(state: &AppState) -> Value {
    let cfg = lock(&state.config);
    if !micfx::enabled(&cfg) {
        return json!([]);
    }
    let lang = Lang::of_screen(&cfg);
    drop(cfg);
    drops().view(lang, Instant::now())
}

/// Starts the looks where the plugin can run (Windows); nothing elsewhere.
pub fn start(state: &Arc<AppState>) {
    if micfx_host::available().is_err() {
        return;
    }
    let st = Arc::downgrade(state);
    let spawned = std::thread::Builder::new().name("micfx-watch".into()).spawn(move || {
        let mut due = Some((Instant::now() + AT_START, TRIES));
        let mut changes = crate::hotplug::changes().0;
        let mut wakes = WAKES.load(Ordering::SeqCst);
        loop {
            std::thread::sleep(TICK);
            let (c, w) = (crate::hotplug::changes().0, WAKES.load(Ordering::SeqCst));
            if w != wakes {
                due = Some((Instant::now() + AFTER_WAKE, TRIES));
            } else if c != changes {
                due = Some((Instant::now() + AFTER_CHANGE, TRIES));
            }
            (changes, wakes) = (c, w);
            let Some((at, tries)) = due else { continue };
            if Instant::now() < at {
                continue;
            }
            let Some(state) = st.upgrade() else { return };
            due = (!look(&state) && tries > 1).then(|| (Instant::now() + RETRY, tries - 1));
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("audio effects: {e}");
    }
}

/// One look at the connected microphones whose effects are on (settings that
/// follow a new id move now); false when the sound devices weren't listed yet.
fn look(state: &Arc<AppState>) -> bool {
    if !micfx::enabled(&lock(&state.config)) {
        drops().clear();
        return true;
    }
    let Some(snap) = state.audio.devices(false) else {
        return false;
    };
    let moved = micfx::follow_moved(state, &snap);
    let watched: Vec<(String, String)> = {
        let cfg = lock(&state.config);
        snap.list
            .inputs
            .iter()
            .filter(|d| cfg.micfx.get(&d.id).is_some_and(|m| m.enabled))
            .map(|d| (d.id.clone(), d.name.clone()))
            .collect()
    };
    let looks: Vec<Look> = watched
        .into_iter()
        .filter_map(|(id, name)| {
            let e = micfx::endpoint_of(Kind::Microphone, &id)?;
            let h = micfx_host::host(&micfx_host::observe(&e), micfx_host::last_result(&id).as_ref());
            let moved = moved.iter().any(|(output, m)| !output && *m == id);
            Some(Look { id, name, moved, added: h.added, why: h.cause, outdated: h.outdated })
        })
        .collect();
    let mut d = drops();
    d.update(&looks, Instant::now());
    let told: Vec<String> = d.now.iter().map(|(id, d)| format!("{id:?}: {}", d.cause.word())).collect();
    if !told.is_empty() {
        tracing::info!("audio effects dropped off: {}", told.join(", "));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIC: &str = "{0.0.1.00000000}.{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}";

    fn look(id: &str, added: bool, why: Option<&'static str>) -> Look {
        Look { id: id.into(), name: "Microphone (Wave:3)".into(), moved: false, added, why, outdated: false }
    }

    #[test]
    fn only_a_real_drop_has_a_cause() {
        assert_eq!(cause(false, true, Some("removed"), false), Some(Cause::Removed));
        assert_eq!(cause(false, true, Some("switched_off"), true), Some(Cause::EnhancementsOff));
        assert_eq!(cause(false, true, None, true), Some(Cause::Outdated));
        assert_eq!(cause(true, false, None, false), Some(Cause::NewId));
        // Nothing since Windows started: so after every start until a program
        // records; no fault.
        assert_eq!(cause(false, true, Some("not_reported"), false), None);
        assert_eq!(cause(false, true, None, false), None);
        // A plugin never put on it isn't a drop.
        assert_eq!(cause(false, false, None, false), None);
    }

    #[test]
    fn each_cause_brings_one_notice_that_opens_the_microphones_page() {
        let mut d = Drops::default();
        let t0 = Instant::now();
        // Nothing since Windows started: no notice.
        d.update(&[look(MIC, true, Some("not_reported"))], t0);
        assert_eq!(d.view(Lang::En, t0), json!([]));
        // Enhancements off: one notice, which stays the same at the next looks.
        d.update(&[look(MIC, true, Some("switched_off"))], t0);
        let v = d.view(Lang::En, t0 + Duration::from_secs(30));
        assert_eq!(v.as_array().unwrap().len(), 1);
        let n = &v[0];
        assert_eq!(n["id"], "micfx:enhancements_off:{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}");
        assert!(n["id"].as_str().unwrap().len() <= 64);
        assert_eq!(n["title"], "The microphone's effects are off");
        assert!(n["text"].as_str().unwrap().contains("are off for Microphone (Wave:3)"), "{n}");
        assert_eq!(n["page"], "#/audio/devices/%7B0.0.1.00000000%7D.%7B5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58%7D");
        assert_eq!(n["since_s"], 30);
        d.update(&[look(MIC, true, Some("switched_off"))], t0 + Duration::from_secs(60));
        assert_eq!(d.view(Lang::En, t0 + Duration::from_secs(90))[0]["since_s"], 90, "the same notice");
        // In the screen's language.
        assert_eq!(d.view(Lang::De, t0)[0]["title"], "Die Effekte des Mikrofons sind aus");
        // Another cause: another notice. Fixed: none.
        d.update(&[look(MIC, true, Some("removed"))], t0);
        assert_eq!(d.view(Lang::En, t0)[0]["id"], "micfx:removed:{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}");
        d.update(&[look(MIC, true, None)], t0);
        assert_eq!(d.view(Lang::En, t0), json!([]));
        // An older plugin.
        d.update(&[Look { outdated: true, ..look(MIC, true, None) }], t0);
        assert_eq!(d.view(Lang::En, t0)[0]["title"], "The microphone's effects are from an older version");
        // Not looked at (not connected, or its effects off): none.
        d.update(&[], t0);
        assert_eq!(d.view(Lang::En, t0), json!([]));
    }

    #[test]
    fn a_microphone_under_a_new_id_is_told_until_the_plugin_is_on_it_again() {
        let mut d = Drops::default();
        let t0 = Instant::now();
        d.update(&[Look { moved: true, ..look("new", false, None) }], t0);
        assert_eq!(d.now["new"].cause, Cause::NewId);
        // The next look no longer sees it move, and still tells it.
        d.update(&[look("new", false, None)], t0 + Duration::from_secs(5));
        assert_eq!((d.now["new"].cause, d.now["new"].since), (Cause::NewId, t0));
        // The plugin's job done: it ends at once, and for good once it's on.
        d.forget("new");
        assert!(d.now.is_empty());
        d.update(&[look("new", false, None)], t0);
        assert!(d.now.is_empty(), "forgotten with it");
        d.update(&[Look { moved: true, ..look("new", false, None) }], t0);
        d.update(&[look("new", true, None)], t0);
        assert!(d.now.is_empty() && d.followed.is_empty());
    }
}
