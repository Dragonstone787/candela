//! The register as the API lists it: the games, with their signals and events as other
//! games have them, and the names of one game with how Candela shows each.

use super::known::{self, Known};
use super::{Game, Inner, Kind, Maker, MakerGames, Sends, full_name, kept, words};
use crate::corsair::{Look, Rank, own_names};
use candela_core::animation::Animation;
use candela_core::{EventDesc, SignalDesc};
use serde::Serialize;
use std::collections::BTreeMap;

/// One game, as `GET /api/games` lists it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GameView {
    pub id: String,
    /// Its title, else what it calls itself in words.
    pub name: String,
    pub maker: Maker,
    pub calls_itself: String,
    /// It is there now.
    pub running: bool,
    /// Its name as the lighting's status lists it, while it is there.
    pub app: Option<String>,
    pub steam_app: Option<u32>,
    pub program: Option<String>,
    /// When it was last heard; `None` for a known game that never was.
    pub seen: Option<String>,
    pub sends: Sends,
    pub signals: Vec<SignalDesc>,
    pub events: Vec<EventDesc>,
    pub values: BTreeMap<String, f32>,
}

/// One name of a game, as `GET /api/games/{id}/names` lists it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NameView {
    /// As the game spells it.
    pub name: String,
    /// Its full name: the event's and the signal's.
    pub event: String,
    pub label: String,
    pub kind: Kind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<[f32; 2]>,
    /// How often it was heard on this PC; 0 for one Candela only knows of.
    pub heard: u64,
    /// A state that is so now.
    pub on: bool,
    /// A value's number now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f32>,
    /// It is a surrounding: the time, a place, the weather.
    pub under: bool,
    /// How Candela shows it unless the user changes it; `None` when it shows nothing or
    /// the game sends its own colours.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub animation: Option<Animation>,
    /// The same as Candela's stage draws it, for a trial.
    #[serde(skip)]
    pub look: Option<Look>,
}

/// All names of one game.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NamesView {
    pub maker: Maker,
    pub calls_itself: String,
    pub seen: Option<String>,
    pub sends: Sends,
    pub names: Vec<NameView>,
}

/// How Candela shows a name of a game of this maker by itself.
pub fn look_of(maker: Maker, name: &str, kind: Kind, range: Option<[f32; 2]>) -> Option<Look> {
    match maker {
        Maker::Corsair => Look::of(name, kind == Kind::Event),
        Maker::SteelSeries => crate::gamesense::look_of(name, range),
        Maker::Asus => crate::aura::look_of(name),
    }
}

/// How a name of a game of this maker shows, as an animation to change or keep.
pub fn animation_of(maker: Maker, name: &str, kind: Kind, range: Option<[f32; 2]>) -> Option<Animation> {
    match maker {
        Maker::Corsair => Look::of(name, kind == Kind::Event).map(|l| l.animation()),
        Maker::SteelSeries => crate::gamesense::animation_of(name, range),
        Maker::Asus => crate::aura::animation_of(name),
    }
}

/// Whether a look is of what surrounds the player.
fn is_under(look: &Look) -> bool {
    matches!(look.rank, Rank::Time | Rank::Place | Rank::Weather)
}

impl MakerGames {
    /// The games: those heard, and the known ones that `here` says are on this PC.
    pub fn list(&self, here: &dyn Fn(&Known) -> bool) -> Vec<GameView> {
        let inner = self.lock();
        let mut out: Vec<GameView> = inner.games.iter().map(|g| inner.view(g)).collect();
        for k in known::KNOWN {
            let id = k.id();
            if here(k) && !out.iter().any(|g| g.id == id) {
                out.push(inner.view(&blank(k)));
            }
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    /// One game by its id: heard, or known.
    pub fn game_view(&self, id: &str) -> Option<GameView> {
        let inner = self.lock();
        match inner.games.iter().find(|g| g.id() == id) {
            Some(g) => Some(inner.view(g)),
            None => known::by_id(id).map(|k| inner.view(&blank(k))),
        }
    }

    /// The names of one game, heard or known; `None` for a game that is neither.
    pub fn names(&self, id: &str) -> Option<NamesView> {
        let inner = self.lock();
        let kept = inner.games.iter().find(|g| g.id() == id);
        let blank_one = kept.is_none().then(|| known::by_id(id).map(blank)).flatten();
        let g = kept.or(blank_one.as_ref())?;
        Some(NamesView {
            maker: g.maker,
            calls_itself: g.calls_itself.clone(),
            seen: (g.seen > 0).then(|| kept::rfc3339(g.seen)),
            sends: g.sends,
            names: names_of(g, true),
        })
    }
}

/// A known game before it was heard.
fn blank(k: &Known) -> Game {
    Game {
        maker: k.maker,
        calls_itself: k.calls_itself.to_string(),
        title: String::new(),
        seen: 0,
        sends: Sends::Names,
        names: Vec::new(),
        live: None,
    }
}

/// A game's names: those heard, then those of its own Candela has looks for. The games
/// list is made every second and shows no looks: without `looks` none is worked out.
fn names_of(g: &Game, looks: bool) -> Vec<NameView> {
    let id = g.id();
    let mut out: Vec<NameView> = Vec::new();
    let value = |full: &str| g.live.as_ref().and_then(|l| l.values.get(full).copied());
    for n in &g.names {
        let Some(event) = full_name(&id, &n.name) else { continue };
        let own = looks && g.sends != Sends::Colours;
        let look = if own { look_of(g.maker, &n.name, n.kind, n.range) } else { None };
        let animation = if own { animation_of(g.maker, &n.name, n.kind, n.range) } else { None };
        out.push(NameView {
            animation,
            label: words::label(&n.name),
            kind: n.kind,
            range: (n.kind == Kind::Value).then(|| n.range.unwrap_or([0.0, 100.0])),
            heard: n.heard,
            on: n.kind == Kind::State && value(&event).is_some_and(|v| v > 0.5),
            value: if n.kind == Kind::Value { value(&event) } else { None },
            under: look.as_ref().is_some_and(is_under),
            look,
            name: n.name.clone(),
            event,
        });
    }
    if let Some(k) = known::by_id(&id) {
        for name in own_names().filter(|n| k.owns(n)) {
            let Some(event) = full_name(&id, name) else { continue };
            if out.iter().any(|n| n.event == event) {
                continue;
            }
            let look = Look::of(name, false);
            // What lasts is a state; what happens and is over, an event.
            let kind = match look.map(|l| l.rank) {
                Some(Rank::Cue | Rank::Alert | Rank::Hurt | Rank::Result) => Kind::Event,
                _ => Kind::State,
            };
            out.push(NameView {
                name: name.to_string(),
                event,
                label: words::label(name),
                kind,
                range: None,
                heard: 0,
                on: false,
                value: None,
                under: look.as_ref().is_some_and(is_under),
                animation: look.filter(|_| looks).map(|l| l.animation()),
                look,
            });
        }
    }
    out
}

impl Inner {
    fn view(&self, g: &Game) -> GameView {
        let id = g.id();
        let k = known::by_id(&id);
        let title = if !g.title.is_empty() {
            g.title.clone()
        } else {
            k.and_then(|k| k.title).map_or_else(|| words::title(&g.calls_itself), str::to_string)
        };
        let names = names_of(g, false);
        let signals = names
            .iter()
            .filter(|n| n.kind != Kind::Event)
            .map(|n| SignalDesc {
                name: n.event.clone(),
                description: n.label.clone(),
                unit: String::new(),
                range: n.range.unwrap_or([0.0, 1.0]),
            })
            .collect();
        let events = names
            .iter()
            .filter(|n| n.kind != Kind::Value)
            .map(|n| EventDesc {
                name: n.event.clone(),
                description: n.label.clone(),
                state: (n.kind == Kind::State).then(|| n.event.clone()),
                meaning: None,
            })
            .collect();
        GameView {
            name: title,
            maker: g.maker,
            calls_itself: g.calls_itself.clone(),
            running: g.live.is_some(),
            app: g.live.as_ref().map(|l| l.app.clone()),
            steam_app: k.and_then(|k| k.steam_app),
            program: k.and_then(|k| k.program).map(str::to_string),
            seen: (g.seen > 0).then(|| kept::rfc3339(g.seen)),
            sends: g.sends,
            signals,
            events,
            values: g.live.as_ref().map(|l| l.values.clone()).unwrap_or_default(),
            id,
        }
    }
}
