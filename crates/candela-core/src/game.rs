//! Game integrations: live game values become signals, game moments become events.

use crate::signals::Event;
use serde::{Deserialize, Serialize};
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
}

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
