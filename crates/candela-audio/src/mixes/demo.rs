//! The mixes in demo mode: pretend programs (a game, a music player, a browser
//! and Discord, which records the microphone and so can't join the stream mix,
//! nor can an output it plays on),
//! pretend session levels and meters that move like their sound, and the stream
//! mix played into the demo's pretended VB-CABLE when it goes there. Nothing is
//! captured and nothing on the PC changes.

use super::levels::Fader;
use super::{CableStatus, ChannelStatus, Engine, EngineStatus, Levels, MixesConfig, Program, RingStatus, Source, guard};
use std::collections::BTreeMap;
use std::time::Instant;

/// The demo's programs: program file, name, plays now, records the microphone.
pub const PROGRAMS: [(&str, &str, bool, bool); 4] = [
    ("aces.exe", "War Thunder", true, false),
    ("spotify.exe", "Spotify", true, false),
    ("firefox.exe", "Firefox", false, false),
    ("discord.exe", "Discord", true, true),
];

pub struct DemoEngine {
    start: Instant,
    cfg: MixesConfig,
    /// Pretend Windows session levels by program file.
    sessions: BTreeMap<String, f32>,
}

impl DemoEngine {
    pub fn new() -> DemoEngine {
        DemoEngine {
            start: Instant::now(),
            cfg: MixesConfig::default(),
            sessions: PROGRAMS.iter().map(|(exe, ..)| (exe.to_string(), 0.8)).collect(),
        }
    }

    fn recorders() -> Vec<String> {
        PROGRAMS.iter().filter(|p| p.3).map(|p| p.0.to_string()).collect()
    }

    /// The pretend program that keeps a whole output out of the stream mix:
    /// every program plays on the demo's outputs, Discord among them.
    fn recorder_on_output(recorders: &[String]) -> Option<&'static str> {
        let playing: Vec<&str> = PROGRAMS.iter().map(|p| p.0).collect();
        guard::recorder_on_output(&playing, recorders)
    }

    /// A channel's pretend sound level (peak, full scale 1) at `t` seconds.
    fn peak(source: &Source, t: f32) -> f32 {
        // A beat falling off between beats, with a little wobble.
        let beat = |bpm: f32, gain: f32, phase: f32| {
            let since = ((t + phase) * bpm / 60.0).fract();
            gain * (0.35 + 0.65 * (-since * 4.0).exp())
        };
        match source {
            Source::App { exe } => match exe.as_str() {
                "aces.exe" => beat(96.0, 0.7, 0.3) * (0.8 + 0.2 * (t * 3.1).sin().abs()),
                "spotify.exe" => beat(120.0, 0.6, 0.0),
                // Someone talking now and then.
                "discord.exe" if (t / 3.0).fract() < 0.45 => 0.5 * (0.6 + 0.4 * (t * 11.0).sin().abs()),
                // The browser plays nothing, nor Discord between words.
                _ => 0.0,
            },
            Source::Output { .. } => beat(120.0, 0.5, 0.1),
            Source::Input { .. } => {
                if (t / 4.0).fract() < 0.3 { 0.3 * (0.5 + 0.5 * (t * 9.0).sin().abs()) } else { 0.0 }
            }
        }
    }
}

impl Engine for DemoEngine {
    fn apply(&mut self, cfg: &MixesConfig) {
        for c in &cfg.channels {
            if let Source::App { exe } = &c.source {
                let level = super::levels::session_level(c.monitor, super::levels::Capture::Float);
                self.sessions.insert(exe.clone(), level);
            }
        }
        self.cfg = cfg.clone();
    }

    fn status(&mut self) -> EngineStatus {
        let recorders = Self::recorders();
        let cable = self.cfg.to_cable();
        let (_, recorded_name) = self.cfg.recorded();
        let channels = self
            .cfg
            .channels
            .iter()
            .map(|c| {
                let mut s = ChannelStatus { id: c.id.clone(), state: "running", ..ChannelStatus::default() };
                match &c.source {
                    Source::App { exe } => {
                        s.capture = Some("float32");
                        s.session_level = self.sessions.get(exe).copied();
                        if let Err(refusal) = guard::check_program(exe, &recorders) {
                            s.state = "held_back";
                            s.why = Some(refusal.message(&c.name, recorded_name));
                        } else if !PROGRAMS.iter().any(|p| p.0 == exe) {
                            s.state = "waiting";
                            s.why = Some(format!("{} isn't running", c.name));
                        }
                    }
                    Source::Input { id } => {
                        if let Err(refusal) = guard::check_input(id, &self.cfg.microphone).and(guard::check_cable(id, cable)) {
                            s.state = "held_back";
                            s.why = Some(refusal.message(&c.name, &self.cfg.microphone_name));
                        }
                    }
                    Source::Output { id } => {
                        if let Err(refusal) = guard::check_cable(id, cable) {
                            s.state = "held_back";
                            s.why = Some(refusal.message(&c.name, &self.cfg.microphone_name));
                        } else if let Some(program) = Self::recorder_on_output(&recorders) {
                            let name = PROGRAMS.iter().find(|p| p.0 == program).map_or(program, |p| p.1);
                            s.state = "held_back";
                            s.why = Some(guard::output_message(&c.name, name, &self.cfg.microphone_name));
                        }
                    }
                }
                if s.state == "running" {
                    s.fill_ms = 20.0;
                    s.ppm = 0.0;
                }
                s
            })
            .collect();
        let mic = !self.cfg.microphone.is_empty();
        // Into the cable no ring is written: the pretended plugin adds nothing.
        let ring_mic = mic && cable.is_none();
        let cable = cable.map(|_| CableStatus {
            state: "running",
            rate: Some(48_000),
            voice: if mic { "running" } else { "none" },
            lead_ms: 20.0,
            ..CableStatus::default()
        });
        let mic = ring_mic;
        EngineStatus {
            backend: "demo",
            app_capture: true,
            build: Some(26100),
            ring: RingStatus {
                route: if mic { "local" } else { "none" },
                name: mic.then(|| "Local\\CandelaMix.demo".to_string()),
                reading: mic,
                rate: mic.then_some(48_000),
                channels: mic.then_some(1),
                ..RingStatus::default()
            },
            channels,
            cable,
            ..EngineStatus::default()
        }
    }

    fn levels(&mut self) -> Levels {
        let t = self.start.elapsed().as_secs_f32();
        let recorders = Self::recorders();
        let mut levels = Levels::default();
        let mut sum = 0.0f32;
        for c in &self.cfg.channels {
            let peak = Self::peak(&c.source, t);
            levels.channels.insert(c.id.clone(), crate::meter(peak));
            let cable = self.cfg.to_cable();
            let held = match &c.source {
                Source::App { exe } => guard::check_program(exe, &recorders).is_err(),
                Source::Input { id } => guard::check_input(id, &self.cfg.microphone).and(guard::check_cable(id, cable)).is_err(),
                Source::Output { id } => guard::check_cable(id, cable).is_err() || Self::recorder_on_output(&recorders).is_some(),
            };
            if !held {
                sum += peak * c.stream.gain();
            }
        }
        // Into the cable the voice is in the mix too; out of the microphone the
        // mix goes nowhere without one.
        if self.cfg.to_cable().is_some() && !self.cfg.microphone.is_empty() {
            sum += Self::peak(&Source::Input { id: self.cfg.microphone.clone() }, t);
        }
        let out = self.cfg.to_cable().is_some() || !self.cfg.microphone.is_empty();
        levels.mix = if out { crate::meter(sum.min(super::mixer::LIMIT)) } else { 0.0 };
        levels
    }

    fn programs(&mut self) -> Vec<Program> {
        PROGRAMS
            .iter()
            .map(|(exe, name, playing, records)| Program {
                exe: exe.to_string(),
                name: name.to_string(),
                playing: *playing,
                records_microphone: *records,
            })
            .collect()
    }

    fn monitor_now(&mut self, exe: &str) -> Option<Fader> {
        self.sessions.get(exe).map(|&level| super::levels::monitor_from_session(level, false))
    }

    fn stop(&mut self) {
        self.cfg = MixesConfig::default();
    }
}

#[cfg(test)]
mod tests {
    use super::super::Channel;
    use super::*;

    fn channel(id: &str, source: Source) -> Channel {
        Channel { id: id.into(), name: id.into(), source, stream: Fader::default(), monitor: Fader::new(0.5, false) }
    }

    #[test]
    fn the_demo_moves_meters_and_holds_discord_back() {
        let mut demo = DemoEngine::new();
        let cfg = MixesConfig {
            microphone: "demo-in-mic".into(),
            microphone_name: "Microphone (USB Audio Device)".into(),
            channels: vec![
                channel("game", Source::App { exe: "aces.exe".into() }),
                channel("chat", Source::App { exe: "discord.exe".into() }),
                channel("mic", Source::Input { id: "demo-in-mic".into() }),
                channel("Headphones", Source::Output { id: "demo-out".into() }),
            ],
            ..MixesConfig::default()
        };
        demo.apply(&cfg);
        let s = demo.status();
        assert_eq!((s.backend, s.ring.route, s.ring.reading), ("demo", "local", true));
        let states: Vec<&str> = s.channels.iter().map(|c| c.state).collect();
        assert_eq!(states, ["running", "held_back", "held_back", "held_back"]);
        let why = s.channels[3].why.as_deref().unwrap();
        assert!(why.contains("Discord plays on Headphones and records Microphone (USB Audio Device)"), "{why}");
        assert!(s.channels[1].why.as_deref().unwrap().contains("records Microphone (USB Audio Device)"));
        assert_eq!(s.channels[0].session_level, Some(0.5), "the monitor level is the session level");
        let levels = demo.levels();
        assert!(levels.channels["game"] > 0.0 && levels.mix > 0.0, "{levels:?}");
        assert_eq!(demo.programs().iter().filter(|p| p.records_microphone).count(), 1);
        assert_eq!(demo.monitor_now("spotify.exe"), Some(Fader::new(0.8, false)));
        assert!(s.cable.is_none());
        demo.stop();
        assert!(demo.status().channels.is_empty());
    }

    #[test]
    fn into_the_cable_no_ring_is_written_and_its_ends_are_held_back() {
        let mut demo = DemoEngine::new();
        let cfg = MixesConfig {
            microphone: "demo-in-mic".into(),
            microphone_name: "Microphone (USB Audio Device)".into(),
            channels: vec![
                channel("game", Source::App { exe: "aces.exe".into() }),
                channel("loop", Source::Output { id: "demo-out-cable".into() }),
            ],
            output: super::super::Output::Cable,
            cable: Some(super::super::CableChoice {
                name: "VB-CABLE".into(),
                playback: "demo-out-cable".into(),
                playback_name: "CABLE Input (VB-Audio Virtual Cable)".into(),
                recording: "demo-in-cable".into(),
                recording_name: "CABLE Output (VB-Audio Virtual Cable)".into(),
            }),
        };
        demo.apply(&cfg);
        let s = demo.status();
        assert_eq!((s.ring.route, s.ring.reading), ("none", false));
        let cable = s.cable.unwrap();
        assert_eq!((cable.state, cable.voice), ("running", "running"));
        let states: Vec<&str> = s.channels.iter().map(|c| c.state).collect();
        assert_eq!(states, ["running", "held_back"]);
        assert!(demo.levels().mix > 0.0);
    }
}
