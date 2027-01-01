//! Game integrations: live game values become signals, game moments become events.

use crate::scene::SceneSpec;
use crate::signals::Event;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::Duration;

/// Connection state of one game integration, shown in the UI.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GameStatus {
    /// Integration id, e.g. `"war_thunder"`.
    pub game: String,
    /// The game (or its telemetry endpoint) is reachable.
    pub running: bool,
    /// The player is in a match or mission, not in menus.
    pub in_match: bool,
    /// Short description, e.g. the current vehicle.
    pub detail: Option<String>,
    /// What the game's page shows besides its values, as each integration has
    /// it: War Thunder's is the aircraft flown with its speed limits, and where
    /// those come from (see `docs/develop/api/games.md`, `GET /api/games`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info: Option<serde_json::Value>,
}

/// Describes a signal a game publishes, for the UI's binding picker.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SignalDesc {
    pub name: String,
    pub description: String,
    pub unit: String,
    /// Typical range, used as the default binding input range.
    pub range: [f32; 2],
}

/// Describes an event a game emits, for the UI's reaction picker.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventDesc {
    pub name: String,
    pub description: String,
    /// The state the event starts, when it has one: the signal that is on
    /// (above 0.5) while it lasts, such as `wt.overspeed` for the event
    /// `wt.overspeed`. A reaction to the event can hold for it
    /// ([`crate::reactions::ReactionRule::hold`]). `None`: the event is a
    /// moment (a kill, a hit) with nothing that lasts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// What the event means for the lights, as its adapter says (one of
    /// [`MEANINGS`]); `None`: the web interface guesses it from the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meaning: Option<String>,
}

/// What an event can mean for the lights (an adapter's `meaning`): which looks the
/// web interface suggests for it.
pub const MEANINGS: &[&str] = &[
    "win", "good", "level", "hit", "hurt", "hurt_value", "low_health", "warn", "fire", "death", "loss", "start", "end", "other",
];

/// The result of one poll.
#[derive(Clone, Debug, Default)]
pub struct GameUpdate {
    pub status: GameStatus,
    /// Current values, e.g. `("wt.throttle", 0.85)`.
    pub signals: Vec<(String, f32)>,
    /// Things that happened since the last poll.
    pub events: Vec<Event>,
    /// Lines for the game log since the last poll: what the source saw and did
    /// (HUD messages and what became of them, battles starting and ending,
    /// connection problems), for people checking an integration.
    pub log: Vec<String>,
}

/// Troubleshooting details for the UI's adapter page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SourceDiagnostics {
    /// The most recent problem (connection refused, bad JSON, script exited, ...),
    /// cleared when the source works again.
    #[serde(default)]
    pub last_error: Option<String>,
    /// Recent log lines, oldest first, at most about 50 (script stderr, errors).
    #[serde(default)]
    pub log: Vec<String>,
    /// How often a script adapter has been restarted.
    #[serde(default)]
    pub restarts: u32,
    /// Seconds since data last arrived, if it ever did.
    #[serde(default)]
    pub last_data_age_s: Option<f64>,
}

/// A game integration, polled from its own thread.
pub trait GameSource: Send {
    /// Stable id, also the prefix of its signals and events (e.g. `"wt"`).
    fn id(&self) -> &str;
    fn display_name(&self) -> &str;
    fn signals(&self) -> Vec<SignalDesc>;
    fn events(&self) -> Vec<EventDesc>;
    /// How long to wait before polling again: short while in a match, long while
    /// the game is not running, so an idle integration costs almost nothing.
    fn poll_interval(&self, last: &GameStatus) -> Duration;
    /// Polls the game. Must not panic or hang; a game that is not running is
    /// reported through `status.running = false`, not as an error.
    fn poll(&mut self) -> GameUpdate;
    /// Whether [`GameSource::signals`] or [`GameSource::events`] give other lists than
    /// when this was asked last (asked after each poll).
    fn lists_changed(&mut self) -> bool {
        false
    }
    /// Troubleshooting details (errors, script stderr), shown on the adapters page.
    fn diagnostics(&self) -> SourceDiagnostics {
        SourceDiagnostics::default()
    }
}

/// The names a scene shows its own way, for the games that light through a maker's
/// program: there a rule takes the place of how Candela shows a name ([`names_taken`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NamesTaken {
    /// The events and signals the scene's rules name exactly (no patterns), switched
    /// on or off: one that is off leaves the name dark.
    pub taken: HashSet<String>,
    /// Those of them whose rule draws beneath what the game lights itself.
    pub under: HashSet<String>,
    /// A switched-on rule is drawn beneath what a game lights itself (as
    /// [`crate::engine::Engine::draws_under`] says): the games must leave the lights they
    /// have nothing for as they are, so that it shows there.
    pub draws_under: bool,
}

/// What a scene's rules take over: each reaction's event and the state it holds for, and
/// each game effect's signal or event. A pattern (`"wt.*"`, `"*"`) takes nothing over:
/// it reacts to everything of a game, beside what the game shows itself.
pub fn names_taken(scene: &SceneSpec) -> NamesTaken {
    use crate::game_effects::When;
    let mut out = NamesTaken::default();
    let exact = |name: &str| !name.is_empty() && !name.contains('*');
    for effect in &scene.game_effects {
        let name = match &effect.when {
            When::Value { signal, .. } | When::Change { signal, .. } => signal,
            When::Event { event, .. } => event,
        };
        if exact(name) {
            out.taken.insert(name.clone());
            if effect.under {
                out.under.insert(name.clone());
            }
        }
        out.draws_under |= effect.enabled && effect.under;
    }
    for rule in &scene.reactions {
        out.draws_under |= rule.enabled && rule.under;
        for name in std::iter::once(rule.event.as_str()).chain(rule.hold.as_deref()).filter(|n| exact(n)) {
            out.taken.insert(name.to_string());
            if rule.under {
                out.under.insert(name.to_string());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reactions::{ReactionRule, ReactionSpec};
    use crate::Rgb;

    fn rule(event: &str, hold: Option<&str>, enabled: bool) -> ReactionRule {
        ReactionRule {
            enabled,
            event: event.into(),
            effect: ReactionSpec::Flash { color: Rgb::new(255, 0, 0), duration_ms: 300 },
            devices: None,
            scale_by_value: false,
            hold: hold.map(Into::into),
            under: false,
        }
    }

    #[test]
    fn a_scene_takes_over_the_names_its_rules_name_exactly_switched_on_or_off() {
        let scene = SceneSpec {
            reactions: vec![
                ReactionRule { under: true, ..rule("icue_farcry6.fc6_spotted", None, true) },
                rule("icue_farcry6.fc6_combat", Some("icue_farcry6.fc6_in_combat"), false),
                rule("icue_farcry6.*", None, true),
                ReactionRule { under: true, ..rule("*", None, false) },
                rule("*", None, true),
                rule("", None, true),
            ],
            ..SceneSpec::default()
        };
        let names = names_taken(&scene);
        let mut taken: Vec<&str> = names.taken.iter().map(String::as_str).collect();
        taken.sort_unstable();
        assert_eq!(taken, ["icue_farcry6.fc6_combat", "icue_farcry6.fc6_in_combat", "icue_farcry6.fc6_spotted"]);
        assert_eq!(names.under, HashSet::from(["icue_farcry6.fc6_spotted".to_string()]));
        assert!(names.draws_under);
        let off = SceneSpec { reactions: vec![ReactionRule { under: true, ..rule("*", None, false) }], ..SceneSpec::default() };
        assert!(!names_taken(&off).draws_under, "only one switched on draws");
        let effects = serde_json::json!({ "game_effects": [
            { "when": { "type": "value", "signal": "steelseries_demoracer.health" }, "levels": [ { "from": 0 } ] },
            { "when": { "type": "event", "event": "icue_farcry6.fc_melee" }, "levels": [ { "from": 1 } ], "under": true },
        ] });
        let names = names_taken(&serde_json::from_value(effects).unwrap());
        let mut taken: Vec<&str> = names.taken.iter().map(String::as_str).collect();
        taken.sort_unstable();
        assert_eq!(taken, ["icue_farcry6.fc_melee", "steelseries_demoracer.health"]);
        assert!(names.draws_under && names.under.contains("icue_farcry6.fc_melee"));
        assert_eq!(names_taken(&SceneSpec::default()), NamesTaken::default());
    }
}
