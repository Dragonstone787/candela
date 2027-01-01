//! The notifications layer: Candela's alerts and, if wanted, Windows' notifications,
//! as cards one under the other. A game hides Windows' own, so without it a pump
//! that stopped or a friend's message goes unseen.
//!
//! - **Alerts** (those that notify) show in full for the layer's `seconds` after
//!   they came on or another fan joined them. After that the name stays while they
//!   last ([`LayerShow::Always`]), or nothing does ([`LayerShow::OnChange`]). One
//!   about to turn the PC off counts down all the while.
//! - **Windows' notifications** ([`FromWindows`]) show for `seconds` after they came
//!   in. A thread fetches them once a second while a layer that wants them shows
//!   (`candela_osd::notifications`). They are private: kept in memory for these
//!   seconds only, never logged or given out, and previews and the page's pictures
//!   show made-up ones. Those Windows holds back come without its sound, so the
//!   layer can have one of its own (`sounds.rs`).
//! - **What a hotkey did** ([`super::note`]) is a card of the first such layer for a
//!   moment. While that layer doesn't show, it has a window of its own at the layer's
//!   place ([`apart`]).
//! - **Grave alerts** (a fan or pump stopped, a part critically hot, too much current
//!   in a power pin, and a countdown as long as it runs) show the same way while no
//!   layer shows them: the OSD off or hidden, the layer off or not over the program in
//!   front. For the first such layer's `seconds`, unless `grave_alerts` is off; never
//!   over a program in `block`, and not an alert whose rule doesn't notify. The
//!   alerts start the overlay for them ([`super::alert_apart`]); it ends with them.
//! - The oldest card is next to the edge of the screen the layer is placed by, so
//!   none moves while it is read because another came.

use super::block::{base_inks, clip};
use super::config::{FromWindows, LayerConfig, LayerKind, LayerShow, MAX_SECONDS, OsdConfig, TextStyle};
use super::{HELPER_IDLE_STOP, Helper, Want, group_look, look as look_of, main_group_of};
use crate::alerts::{Notice, PowerAction, words};
use crate::language::Lang;
use crate::state::{AppState, lock};
use candela_lcd::render::text::Font;
use candela_osd::notifications::{self, Listener, Note, Problem};
use candela_osd::{Align, Anchor, Block, Content, Direction, Ink, Member, Row, Scene, Stack, View};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// How often the thread asks for new ones of Windows' notifications, and after it
/// failed.
const LOOK: Duration = Duration::from_secs(1);
const LOOK_AGAIN: Duration = Duration::from_secs(10);
/// A layer counts as showing them this long after it last did.
const WANTED_FOR: Duration = Duration::from_secs(2);
/// How long one is kept (the longest a layer shows it), and how many at most.
const KEEP: Duration = Duration::from_secs(MAX_SECONDS as u64);
const MAX_KEPT: usize = 16;
/// The longest title and text of one, in characters.
const MAX_TITLE: usize = 120;
const MAX_TEXT: usize = 400;
/// Most cards at a time (at least one is for a notification), alerts in full among
/// them, and names of others.
const MAX_CARDS: usize = 4;
const MAX_IN_FULL: usize = 3;
const MAX_NAMES: usize = 6;
/// How long a note stays, and how long the overlay waits for another one.
pub(super) const NOTE_FOR: Duration = Duration::from_millis(1500);
pub(super) const NOTE_LINGER: Duration = Duration::from_secs(5);
/// The key of a note's card and of its own window (layer ids have no `:`), which
/// grave alerts share.
pub(super) const NOTE: &str = "note:hotkey";
/// The key of an alert's card.
const ALERT: &str = "alert:card";
/// Between two cards, in pixels at 100 %.
const GAP: f32 = 6.0;
/// A line's width at most, in text sizes (about 300 px in the standard style).
const LINE: f32 = 22.0;
/// The colours of an alert's name and of a countdown (the website's in the dark).
const WARN: [u8; 3] = [0xe2, 0xb0, 0x4a];
const DANGER: [u8; 3] = [0xf0, 0x7a, 0x76];

/// The layer's running parts, in [`super::OsdService`].
#[derive(Default)]
pub(super) struct Notifications {
    /// Windows' notifications of the last seconds and when they were seen, oldest
    /// first.
    arrived: Mutex<VecDeque<(Instant, Note)>>,
    /// The layers that show them, by id.
    wanted: Mutex<HashMap<String, Wanted>>,
    /// Why the last look found nothing to see.
    problem: Mutex<Option<Problem>>,
    /// What a hotkey did last, and when that was.
    pub(super) note: Mutex<Option<(String, Instant)>>,
    helper: Helper,
}

/// A layer that shows Windows' notifications: when it last did, and what one that
/// Windows holds back sounds like.
struct Wanted {
    at: Instant,
    sound: String,
    volume: u8,
}

impl Notifications {
    fn take(&self, new: impl IntoIterator<Item = Note>) {
        let mut arrived = lock(&self.arrived);
        arrived.retain(|(at, _)| at.elapsed() < KEEP);
        arrived.extend(new.into_iter().map(|n| (Instant::now(), n)));
        let over = arrived.len().saturating_sub(MAX_KEPT);
        arrived.drain(..over);
    }

    /// Whether a layer shows them now.
    fn are_wanted(&self) -> bool {
        let mut wanted = lock(&self.wanted);
        wanted.retain(|_, l| l.at.elapsed() < WANTED_FOR);
        !wanted.is_empty()
    }

    /// Those that came in within `last`.
    fn recent(&self, last: Duration, which: FromWindows) -> Vec<Note> {
        lock(&self.arrived)
            .iter()
            .filter(|(at, n)| at.elapsed() < last && (which == FromWindows::All || n.held_back))
            .map(|(_, n)| n.clone())
            .collect()
    }

    /// Keeps what a hotkey did, for the overlay to show.
    pub(super) fn say(&self, text: &str) {
        let font = Font::embedded();
        let text = clip(&in_font(text, &|c| font.can_draw(c)), MAX_TEXT);
        *lock(&self.note) = Some((text, Instant::now()));
    }

    /// What a hotkey did within `time`.
    pub(super) fn said(&self, time: Duration) -> Option<String> {
        lock(&self.note).as_ref().filter(|(_, at)| at.elapsed() < time).map(|(text, _)| text.clone())
    }

    /// Ends the thread. It isn't waited for: Windows may keep it waiting.
    pub(super) fn shutdown(&self) {
        self.helper.end();
    }

    /// For `GET /api/osd`: whether they can be seen here, never what they say.
    pub(super) fn view(&self, cfg: &OsdConfig) -> Value {
        let mut problem = lock(&self.problem).clone();
        let wanted = |l: &LayerConfig| l.kind == LayerKind::Notifications && l.windows != FromWindows::None;
        if candela_osd::SUPPORTED && cfg.layers.iter().any(wanted) {
            // Asked now: while the page is open nothing may show them, so the last
            // look can be long ago.
            problem = notifications::check().or(problem.filter(|p| matches!(p, Problem::Failed(_))));
        }
        json!({
            "supported": candela_osd::SUPPORTED,
            "denied": problem == Some(Problem::Denied),
            "off": problem == Some(Problem::Off),
            "problem": problem.map(|p| p.to_string()),
        })
    }
}

/* ───────────────────────── Windows' notifications ───────────────────────── */

/// Keeps looking for Windows' notifications: called each time layer `l` shows them.
fn watch(state: &Arc<AppState>, l: &LayerConfig) {
    let notifications = &state.osd.notifications;
    let wanted = Wanted { at: Instant::now(), sound: l.sound.clone(), volume: l.sound_volume };
    lock(&notifications.wanted).insert(l.id.clone(), wanted);
    // (Tests bring their own: what this PC allows or shows must not get between.)
    if candela_osd::SUPPORTED && !cfg!(test) {
        let weak = Arc::downgrade(state);
        notifications.helper.ensure("notifications", move |generation| look(&weak, generation));
    }
}

/// The thread: looks while a layer shows them, then forgets them.
fn look(weak: &Weak<AppState>, generation: u64) {
    let mut listener = Listener::new();
    let font = Font::embedded();
    let mut idle_since: Option<Instant> = None;
    loop {
        let Some(state) = weak.upgrade() else {
            return;
        };
        let notifications = &state.osd.notifications;
        let current =
            || !state.shutdown.load(Ordering::Relaxed) && notifications.helper.is_current(generation);
        if !current() {
            return;
        }
        if notifications.are_wanted() {
            idle_since = None;
        } else if idle_since.get_or_insert_with(Instant::now).elapsed() >= HELPER_IDLE_STOP {
            lock(&notifications.arrived).clear();
            return;
        }
        let looked = listener.poll();
        let wait = if looked.is_ok() { LOOK } else { LOOK_AGAIN };
        let problem = match looked {
            Ok(new) => {
                let lang = Lang::of_screen(&lock(&state.config));
                take(&state, new.into_iter().map(|n| readable(n, &|c| font.can_draw(c), lang)).collect());
                None
            }
            Err(p) => Some(p),
        };
        let before = std::mem::replace(&mut *lock(&notifications.problem), problem.clone());
        if let Some(p) = problem.filter(|p| Some(p) != before.as_ref()) {
            tracing::warn!("on-screen display: {p}");
        }
        let deadline = Instant::now() + wait;
        while current() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Hands `new` ones to the layers that show them, with the layers' sounds if Windows
/// holds one back (it is silent then).
fn take(state: &AppState, new: Vec<Note>) {
    let notifications = &state.osd.notifications;
    if new.iter().any(|n| n.held_back) {
        for layer in lock(&notifications.wanted).values() {
            state.sounds.play(&layer.sound, layer.volume);
        }
    }
    notifications.take(new);
}

/// `note` as the OSD can show it: only what can be drawn (`can`: its font or the
/// PC's, never an emoji), cut to a card's length. What is in a script no font on
/// the PC has says no more than that it came.
fn readable(note: Note, can: &impl Fn(char) -> bool, lang: Lang) -> Note {
    let title = clip(&drawable(&note.title, can), MAX_TITLE);
    let text = clip(&drawable(&note.text, can), MAX_TEXT);
    let nothing = title.is_empty() && text.is_empty();
    Note {
        app: clip(&drawable(&note.app, can), MAX_TITLE),
        title: if nothing { lang.of_text(&words::NEW_NOTE).into() } else { title },
        text,
        held_back: note.held_back,
    }
}

/// The lines of `text` without what can't be drawn (an emoji); nothing when that
/// is most of its letters.
fn drawable(text: &str, can: &impl Fn(char) -> bool) -> String {
    let (known, lost): (Vec<char>, Vec<char>) =
        text.chars().filter(|c| c.is_alphabetic()).partition(|c| can(*c));
    if lost.len() > known.len() { String::new() } else { in_font(text, can) }
}

/// The lines of `text` without what can't be drawn.
fn in_font(text: &str, can: &impl Fn(char) -> bool) -> String {
    let line = |l: &str| {
        let kept: String = l.chars().filter(|c| c.is_whitespace() || can(*c)).collect();
        kept.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    text.lines().map(line).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

/* ───────────────────────── Cards ───────────────────────── */

/// The cards of layer `l` now, `None` without any. A preview has made-up ones, a
/// picture always something.
pub(super) fn scene(state: &Arc<AppState>, cfg: &OsdConfig, l: &LayerConfig, want: Want) -> Option<Scene> {
    let lang = Lang::of_screen(&lock(&state.config));
    let looks = Looks::of(&cfg.style, lang);
    let mut cards = match want {
        Want::Overlay { force: false } => cards(state, l, &looks),
        _ => samples(l, &looks),
    };
    if cards.is_empty() && matches!(want, Want::Picture { .. }) {
        let nothing = Content::Note(lang.of_text(&words::NOTHING_CHOSEN).into());
        cards.push(("", Block { rows: vec![Row::new("", nothing)], ..Block::default() }));
    }
    let mut members: Vec<Member> = cards.into_iter().map(|(key, b)| Member::layer(key, b, 1.0, 1.0, cfg.backdrop_of(l))).collect();
    if matches!(want, Want::Overlay { .. }) && layer_for_notes(cfg).is_some_and(|first| first.id == l.id) {
        let note = state.osd.notifications.said(NOTE_FOR);
        members.extend(note.map(|text| note_card(cfg, l, &text)));
    }
    if members.is_empty() {
        return None;
    }
    Some(Scene { members, stack: stack(cfg, l) })
}

/// How the cards of layer `l` lie: the oldest next to the edge it is placed by.
fn stack(cfg: &OsdConfig, l: &LayerConfig) -> Stack {
    let anchor = main_group_of(cfg, l).map_or(l.anchor, |g| g.anchor);
    let up = matches!(anchor, Anchor::BottomLeft | Anchor::Bottom | Anchor::BottomRight);
    Stack {
        direction: if up { Direction::Up } else { Direction::Down },
        gap: GAP,
        align: Align::Start,
        fill: true,
        backdrop: None,
    }
}

/// The layer whose cards a note joins: the first that is on, else the first there is.
fn layer_for_notes(cfg: &OsdConfig) -> Option<&LayerConfig> {
    let mut layers = cfg.layers.iter().filter(|l| l.kind == LayerKind::Notifications);
    let first = layers.clone().next();
    layers.find(|l| l.enabled).or(first)
}

fn note_card(cfg: &OsdConfig, l: &LayerConfig, text: &str) -> Member {
    Member::layer(NOTE, Looks::of(&cfg.style, Lang::En).said(text), 1.0, 1.0, cfg.backdrop_of(l))
}

/// The grave alerts and the note in a window of their own, those none of the `shown`
/// has: the OSD is off or hidden, or the layer for them is off or not for the program
/// in front. At that layer's place, or the standard one's.
pub(super) fn apart(state: &AppState, cfg: &OsdConfig, shown: &[View]) -> Option<View> {
    fn has(scene: &Scene, key: &str) -> bool {
        scene.members.iter().any(|m| m.key == key || m.group.as_ref().is_some_and(|g| has(g, key)))
    }
    let standard = LayerConfig::notifications();
    let l = layer_for_notes(cfg).unwrap_or(&standard);
    let shows = |key: &str| shown.iter().any(|v| has(&v.scene, key));
    let mut members: Vec<Member> = Vec::new();
    if !shows(ALERT) {
        let looks = Looks::of(&cfg.style, Lang::of_screen(&lock(&state.config)));
        let cards = alert_cards(grave(state, cfg, l), seconds(l), false, &looks);
        members.extend(cards.into_iter().map(|b| Member::layer(ALERT, b, 1.0, 1.0, cfg.backdrop_of(l))));
    }
    if let Some(text) = state.osd.notifications.said(NOTE_FOR).filter(|_| !shows(NOTE)) {
        members.push(note_card(cfg, l, &text));
    }
    if members.is_empty() {
        return None;
    }
    Some(View {
        key: NOTE.into(),
        scene: Scene { members, stack: stack(cfg, l) },
        look: main_group_of(cfg, l).map_or_else(|| look_of(l), group_look),
    })
}

fn seconds(l: &LayerConfig) -> Duration {
    Duration::from_secs(u64::from(l.seconds))
}

/// The alerts of a grave kind to show apart now, for layer `l`'s seconds (a countdown
/// as long as it runs): none while `grave_alerts` is off.
fn grave(state: &AppState, cfg: &OsdConfig, l: &LayerConfig) -> Vec<Notice> {
    if !cfg.grave_alerts {
        return Vec::new();
    }
    let fresh = seconds(l);
    let mut alerts = crate::alerts::on_screen(state);
    alerts.retain(|a| a.grave && (a.countdown.is_some() || a.age < fresh));
    alerts
}

/// Whether a grave alert is to be shown now, so the overlay must run.
pub(super) fn grave_wanted(state: &AppState, cfg: &OsdConfig) -> bool {
    let standard = LayerConfig::notifications();
    !grave(state, cfg, layer_for_notes(cfg).unwrap_or(&standard)).is_empty()
}

/// The cards of layer `l` now, each with its key: alerts' and notifications'.
fn cards(state: &Arc<AppState>, l: &LayerConfig, looks: &Looks) -> Vec<(&'static str, Block)> {
    let fresh = seconds(l);
    let alerts = if l.alerts { crate::alerts::on_screen(state) } else { Vec::new() };
    let mut cards: Vec<(&str, Block)> =
        alert_cards(alerts, fresh, l.show == LayerShow::Always, looks).into_iter().map(|b| (ALERT, b)).collect();
    if l.windows != FromWindows::None {
        watch(state, l);
        let notes = state.osd.notifications.recent(fresh, l.windows);
        // The latest, when there isn't room for all.
        let room = MAX_CARDS.saturating_sub(cards.len()).max(1);
        cards.extend(notes.iter().skip(notes.len().saturating_sub(room)).map(|n| ("", looks.note(n))));
    }
    cards
}

/// The cards of `alerts` (oldest first): the one counting down, the names of those
/// that last (`names`) and of more than fit in full, then the news in full.
fn alert_cards(alerts: Vec<Notice>, fresh: Duration, names: bool, looks: &Looks) -> Vec<Block> {
    let (last, others): (Vec<Notice>, Vec<Notice>) = alerts.into_iter().partition(|a| a.countdown.is_some());
    let (mut news, old): (Vec<Notice>, Vec<Notice>) = others.into_iter().partition(|a| a.age < fresh);
    let mut named: Vec<Notice> = old.into_iter().filter(|a| names && a.lasted.is_none()).collect();
    named.extend(news.drain(..news.len().saturating_sub(MAX_IN_FULL)));
    let mut cards: Vec<Block> = last.iter().map(|a| looks.alert(a)).collect();
    if !named.is_empty() {
        cards.push(looks.names(&named));
    }
    cards.extend(news.iter().map(|a| looks.alert(a)));
    cards
}

/// What a preview and the page's pictures show: one of each kind the layer has.
fn samples(l: &LayerConfig, looks: &Looks) -> Vec<(&'static str, Block)> {
    let say = |text| looks.lang.of_text(text);
    let alert = Notice {
        name: say(&words::STOPPED).into(),
        text: looks.lang.say(&words::STANDS, &[("fans", say(&words::SAMPLE_FAN))]),
        age: Duration::ZERO,
        lasted: None,
        countdown: None,
        grave: true,
    };
    let note = Note {
        app: "Chat".into(),
        title: "Alex".into(),
        text: say(&words::SAMPLE_NOTE).into(),
        held_back: true,
    };
    let mut cards = Vec::new();
    cards.extend(l.alerts.then(|| ("", looks.alert(&alert))));
    cards.extend((l.windows != FromWindows::None).then(|| ("", looks.note(&note))));
    cards
}

/// How the cards' texts look, from the text style, and the language of Candela's own.
struct Looks {
    lang: Lang,
    /// The program a notification is from.
    small: Ink,
    title: Ink,
    text: Ink,
}

impl Looks {
    fn of(style: &TextStyle, lang: Lang) -> Self {
        let inks = base_inks(style);
        let size = |of_value: f32| (inks.value.size * of_value).max(inks.label.size);
        Self {
            lang,
            small: inks.label,
            title: Ink { size: size(0.85), bold: true, ..inks.value },
            text: Ink { size: size(0.8), ..inks.value },
        }
    }

    /// `text` over at most `lines` lines; no row without any.
    fn row(&self, text: &str, ink: Ink, lines: u8) -> Option<Row> {
        let content = Content::Paragraph { text: text.into(), ink, width: LINE * self.text.size, lines };
        (!text.trim().is_empty()).then(|| Row::new("", content))
    }

    fn card<const N: usize>(rows: [Option<Row>; N]) -> Block {
        Block { rows: rows.into_iter().flatten().collect(), ..Block::default() }
    }

    /// A notification: its program, title and text.
    fn note(&self, n: &Note) -> Block {
        Self::card([
            self.row(&n.app, self.small, 1),
            self.row(&n.title, self.title, 2),
            self.row(&n.text, self.text, 3),
        ])
    }

    /// An alert in full: its name (or the countdown) and what happened.
    fn alert(&self, a: &Notice) -> Block {
        let lang = self.lang;
        let Some((action, left)) = a.countdown else {
            let time = |d: Duration| words::seconds(lang, d.as_secs().max(1) as f64);
            let lasted = a.lasted.map(|d| lang.say(&words::LASTED, &[("time", &time(d))]));
            let said: Vec<&str> = [Some(a.text.as_str()), lasted.as_deref()]
                .into_iter()
                .flatten()
                .filter(|t| !t.is_empty())
                .collect();
            return Self::card([
                self.row(&a.name, Ink { color: WARN, ..self.title }, 2),
                self.row(&said.join("; "), self.text, 4),
            ]);
        };
        let head = if action == PowerAction::Suspend { words::SLEEP_HEAD } else { words::SHUTDOWN_HEAD };
        let head = lang.say(&head, &[("time", &words::seconds(lang, left.as_secs_f64().ceil()))]);
        let named = || lang.say(&words::NAMED, &[("name", &a.name), ("text", &a.text)]);
        let why = if a.text.is_empty() { a.name.clone() } else { named() };
        Self::card([
            self.row(&head, Ink { color: DANGER, ..self.title }, 2),
            self.row(&why, self.text, 4),
            self.row(lang.of_text(if action == PowerAction::Suspend { &words::SAVE_WORK } else { &words::SAVE_WORK_SHUTDOWN }), self.small, 2),
        ])
    }

    /// What a hotkey did.
    fn said(&self, text: &str) -> Block {
        Self::card([self.row(text, self.title, 4)])
    }

    /// Alerts by name, a line each.
    fn names(&self, alerts: &[Notice]) -> Block {
        let ink = Ink { color: WARN, size: self.small.size, bold: true };
        let more = alerts.len().saturating_sub(MAX_NAMES);
        let names = alerts.iter().skip(more).filter_map(|a| self.row(&a.name, ink, 1));
        let said = || self.lang.say(&words::MORE, &[("n", &more.to_string())]);
        let rest = (more > 0).then(|| self.row(&said(), self.small, 1)).flatten();
        Block { rows: names.chain(rest).collect(), ..Block::default() }
    }
}

#[cfg(test)]
mod tests;
