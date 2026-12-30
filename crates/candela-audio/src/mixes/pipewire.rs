//! Linux: the mixes as PipeWire virtual devices (sections 3.9, 7.7 and 13.6 of
//! docs/protocols/windows-audio-mixes.md), without any privilege:
//!
//! - one virtual sink per channel (`candela.channel.<id>`, "Candela <name>"),
//!   which programs can pick or be moved to; its monitor carries what they play;
//! - the stream mix as a virtual microphone (`candela.mix.stream`, "Candela
//!   Stream Mix") that programs list as an input;
//! - Candela's mixer reading each channel sink's monitor, and real microphones,
//!   through streams that never fall back, reconnect or move by themselves;
//! - moving a program into a channel through the "default" metadata's
//!   `target.object`, and back to its previous target when it leaves.
//!
//! All of them are objects of Candela's own connection, never lingering
//! (`object.linger` is never set), so PipeWire removes them when Candela quits or
//! crashes. Candela never writes PipeWire's, pipewire-pulse's or WirePlumber's
//! configuration or state files, never sets the default devices, and gives its
//! nodes a priority below any hardware.
//!
//! What is built: the plan of those objects with their properties ([`plan`]),
//! written as PipeWire's SPA-JSON ([`spa_json`]), and the metadata moves
//! ([`move_stream`]). What isn't: the connection that would create them. The
//! description gives the objects and their properties, not the calls of
//! PipeWire's client library or a tool's command syntax to create them, and
//! Candela has no PipeWire binding yet; until that gap is filled (section 14 of
//! the description), the Linux engine creates nothing and says so.

use super::{ChannelStatus, Engine, EngineStatus, Levels, MixesConfig, Program, RingStatus, Source};
use serde::Serialize;

/// The prefix of every node Candela makes.
pub const NODE_PREFIX: &str = "candela.";
/// The stream mix's virtual microphone.
pub const STREAM_MIX_NODE: &str = "candela.mix.stream";
/// The session priority of Candela's nodes: below any hardware, so none becomes
/// a default by itself (3.9.5).
pub const PRIORITY: u32 = 1;
/// The metadata object WirePlumber watches for moves (3.9.3).
pub const METADATA: &str = "default";
/// The key that moves a stream there.
pub const TARGET_KEY: &str = "target.object";

/// One object of the plan, with its properties in order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Planned {
    /// `channel_sink`, `stream_mix_source` or `channel_capture`.
    pub kind: &'static str,
    /// The channel it belongs to (none for the stream mix).
    pub channel: Option<String>,
    pub props: Vec<(String, String)>,
}

impl Planned {
    pub fn prop(&self, key: &str) -> Option<&str> {
        self.props.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
}

/// A channel sink's node name.
pub fn sink_name(channel: &str) -> String {
    format!("candela.channel.{channel}")
}

fn props(pairs: &[(&str, String)]) -> Vec<(String, String)> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

/// The objects the mixes in `cfg` need: a sink and the mixer's capture of its
/// monitor per program or output channel, a capture of each input device, and
/// the stream mix's virtual microphone.
pub fn plan(cfg: &MixesConfig) -> Vec<Planned> {
    let mut out = Vec::new();
    for c in &cfg.channels {
        match &c.source {
            // A program goes into the channel's own sink; so does an output's
            // sound, through the same sink (PipeWire links it there).
            Source::App { .. } | Source::Output { .. } => {
                let sink = sink_name(&c.id);
                out.push(Planned {
                    kind: "channel_sink",
                    channel: Some(c.id.clone()),
                    props: props(&[
                        ("factory.name", "support.null-audio-sink".into()),
                        ("media.class", "Audio/Sink".into()),
                        ("node.name", sink.clone()),
                        ("node.description", format!("Candela {}", c.name)),
                        ("audio.position", "[ FL FR ]".into()),
                        ("node.virtual", "true".into()),
                        ("priority.session", PRIORITY.to_string()),
                    ]),
                });
                out.push(capture(&c.id, &sink, true));
            }
            Source::Input { id } => out.push(capture(&c.id, id, false)),
        }
    }
    out.push(Planned {
        kind: "stream_mix_source",
        channel: None,
        props: props(&[
            ("media.class", "Audio/Source".into()),
            ("node.name", STREAM_MIX_NODE.into()),
            ("node.description", "Candela Stream Mix".into()),
            ("audio.position", "[ FL FR ]".into()),
            ("node.virtual", "true".into()),
            ("priority.session", PRIORITY.to_string()),
        ]),
    });
    out
}

/// The mixer's capture stream of `target`: a channel sink's monitor (`sink`) or
/// a microphone's node. It never falls back, reconnects or moves, so a missing
/// target can't feed the wrong sound in (3.9.1).
fn capture(channel: &str, target: &str, sink: bool) -> Planned {
    let mut p = vec![];
    if sink {
        p.push(("stream.capture.sink", "true".to_string()));
    }
    p.extend([
        ("target.object", target.to_string()),
        ("node.dont-fallback", "true".into()),
        ("node.dont-reconnect", "true".into()),
        ("node.dont-move", "true".into()),
    ]);
    Planned { kind: "channel_capture", channel: Some(channel.to_string()), props: props(&p) }
}

/// Properties as PipeWire's SPA-JSON object: `{ key = value ... }`, values
/// quoted where they hold spaces or other separators (arrays stay as they are).
pub fn spa_json(props: &[(String, String)]) -> String {
    let mut out = String::from("{");
    for (k, v) in props {
        out.push(' ');
        out.push_str(k);
        out.push_str(" = ");
        let plain = !v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric() || "._-/:".contains(c));
        if plain || (v.starts_with('[') && v.ends_with(']')) {
            out.push_str(v);
        } else {
            out.push('"');
            for c in v.chars() {
                if c == '"' || c == '\\' {
                    out.push('\\');
                }
                out.push(c);
            }
            out.push('"');
        }
    }
    out.push_str(" }");
    out
}

/// A change of the "default" metadata: moving stream node `subject` to `value`
/// (a node name), or, with `None`, removing the key (back to where WirePlumber
/// would put it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    pub subject: u32,
    pub key: &'static str,
    pub value: Option<String>,
}

/// Moves stream node `subject` into channel `channel`'s sink.
pub fn move_stream(subject: u32, channel: &str) -> Move {
    Move { subject, key: TARGET_KEY, value: Some(sink_name(channel)) }
}

/// Moves it back to `previous` (its target before Candela moved it), or removes
/// the key when it had none (7.7 step 3).
pub fn move_back(subject: u32, previous: Option<&str>) -> Move {
    Move { subject, key: TARGET_KEY, value: previous.map(str::to_string) }
}

/// What the Linux engine says: the plan, and that nothing is created yet.
const NOT_BUILT: &str = "Candela can't create PipeWire devices yet: the mixes are planned (a virtual output per \
                         channel and a \"Candela Stream Mix\" microphone) but nothing is created";

/// The Linux engine: keeps the plan for the status; creates nothing (see the
/// module notes).
#[derive(Default)]
pub struct PlanEngine {
    cfg: MixesConfig,
}

impl PlanEngine {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn new() -> PlanEngine {
        PlanEngine::default()
    }
}

impl Engine for PlanEngine {
    fn apply(&mut self, cfg: &MixesConfig) {
        if *cfg != self.cfg && !cfg.channels.is_empty() {
            for object in plan(cfg) {
                tracing::debug!("audio mixes: PipeWire plan: {} {:?}", object.kind, spa_json(&object.props));
            }
        }
        self.cfg = cfg.clone();
    }

    fn status(&mut self) -> EngineStatus {
        EngineStatus {
            backend: "pipewire",
            problem: Some(NOT_BUILT.to_string()),
            ring: RingStatus { route: "none", ..RingStatus::default() },
            channels: self
                .cfg
                .channels
                .iter()
                .map(|c| ChannelStatus {
                    id: c.id.clone(),
                    state: "unsupported",
                    why: Some(NOT_BUILT.to_string()),
                    ..ChannelStatus::default()
                })
                .collect(),
            pipewire: Some(plan(&self.cfg)),
            ..EngineStatus::default()
        }
    }

    fn levels(&mut self) -> Levels {
        Levels::default()
    }

    fn programs(&mut self) -> Vec<Program> {
        Vec::new()
    }

    fn monitor_now(&mut self, _exe: &str) -> Option<super::Fader> {
        None
    }

    fn stop(&mut self) {
        self.cfg = MixesConfig::default();
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Channel, Fader};
    use super::*;

    fn cfg() -> MixesConfig {
        let ch = |id: &str, name: &str, source| Channel {
            id: id.into(),
            name: name.into(),
            source,
            stream: Fader::default(),
            monitor: Fader::default(),
        };
        MixesConfig {
            microphone: "alsa_input.usb-mic".into(),
            microphone_name: "USB Mic".into(),
            channels: vec![
                ch("music", "Music", Source::App { exe: "spotify".into() }),
                ch("line", "Line In", Source::Input { id: "alsa_input.pci-line".into() }),
            ],
            ..MixesConfig::default()
        }
    }

    #[test]
    fn the_plan_has_the_descriptions_properties() {
        let p = plan(&cfg());
        let kinds: Vec<&str> = p.iter().map(|o| o.kind).collect();
        assert_eq!(kinds, ["channel_sink", "channel_capture", "channel_capture", "stream_mix_source"]);
        // 13.6: the channel sink.
        let sink = &p[0];
        assert_eq!(sink.prop("factory.name"), Some("support.null-audio-sink"));
        assert_eq!(sink.prop("media.class"), Some("Audio/Sink"));
        assert_eq!(sink.prop("node.name"), Some("candela.channel.music"));
        assert_eq!(sink.prop("node.description"), Some("Candela Music"));
        assert_eq!(sink.prop("audio.position"), Some("[ FL FR ]"));
        assert_eq!(sink.prop("node.virtual"), Some("true"));
        assert_eq!(sink.prop("priority.session"), Some("1"));
        // The mixer's capture of it.
        let cap = &p[1];
        assert_eq!(cap.prop("stream.capture.sink"), Some("true"));
        assert_eq!(cap.prop("target.object"), Some("candela.channel.music"));
        for key in ["node.dont-fallback", "node.dont-reconnect", "node.dont-move"] {
            assert_eq!(cap.prop(key), Some("true"), "{key}");
        }
        // An input device is read directly, never through a sink.
        assert_eq!(p[2].prop("target.object"), Some("alsa_input.pci-line"));
        assert_eq!(p[2].prop("stream.capture.sink"), None);
        // The stream mix's microphone.
        let mix = &p[3];
        assert_eq!(mix.prop("media.class"), Some("Audio/Source"));
        assert_eq!(mix.prop("node.name"), Some("candela.mix.stream"));
        assert_eq!(mix.prop("node.description"), Some("Candela Stream Mix"));
        // Never lingering, never a default.
        for o in &p {
            assert_eq!(o.prop("object.linger"), None);
            assert!(o.props.iter().all(|(k, _)| !k.starts_with("default.")));
        }
    }

    #[test]
    fn properties_are_written_as_spa_json() {
        let p = plan(&cfg());
        assert_eq!(
            spa_json(&p[0].props),
            "{ factory.name = support.null-audio-sink media.class = Audio/Sink node.name = candela.channel.music \
             node.description = \"Candela Music\" audio.position = [ FL FR ] node.virtual = true priority.session = 1 }"
        );
        let odd = vec![("node.description".to_string(), "Candela \"Q\\A\"".to_string())];
        assert_eq!(spa_json(&odd), r#"{ node.description = "Candela \"Q\\A\"" }"#);
    }

    #[test]
    fn programs_are_moved_by_metadata_and_back() {
        assert_eq!(
            move_stream(87, "music"),
            Move { subject: 87, key: "target.object", value: Some("candela.channel.music".into()) }
        );
        assert_eq!(move_back(87, Some("alsa_output.usb-headset")).value.as_deref(), Some("alsa_output.usb-headset"));
        assert_eq!(move_back(87, None).value, None, "no earlier target: the key goes");
    }

    #[test]
    fn the_linux_engine_creates_nothing_and_says_so() {
        let mut e = PlanEngine::new();
        e.apply(&cfg());
        let s = e.status();
        assert_eq!((s.backend, s.ring.route), ("pipewire", "none"));
        assert!(s.problem.is_some());
        assert_eq!(s.pipewire.as_ref().map(Vec::len), Some(4));
        assert!(s.channels.iter().all(|c| c.state == "unsupported"));
    }
}
