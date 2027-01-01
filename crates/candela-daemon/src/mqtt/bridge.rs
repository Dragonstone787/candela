//! The link's thread: connects to the broker, says it is online (the last will
//! says offline), tells Home Assistant what there is, sends what changed about
//! once a second, and carries out Home Assistant's commands through quick control
//! and the permissions. When the broker is slow or gone only this thread waits;
//! it connects again after a pause that grows to a minute, and that a connection
//! sets back only once it lasted a minute.

use super::conn::{Conn, Tls};
use super::ha::{Ha, Outbox, World};
use super::packet::{self, Connect, Packet, Will};
use super::{Control, LinkState, MqttConfig};
use crate::quick::{self, Action, Refused};
use crate::state::{AppState, lock};
use crate::supervise::Backoff;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// The keep-alive the link promises the broker.
const KEEP_ALIVE: Duration = Duration::from_secs(30);
/// A ping is sent when nothing went either way for this long.
const PING_AFTER: Duration = Duration::from_secs(20);
/// A ping unanswered for this long means the broker is gone.
const PING_WAIT: Duration = Duration::from_secs(10);
/// How long the broker may take to accept the connection.
const CONNACK_WAIT: Duration = Duration::from_secs(10);
/// How often the states are looked at.
const ROUND: Duration = Duration::from_secs(1);
/// Home Assistant (re)started: its discovery messages after this pause.
const AFTER_BIRTH: Duration = Duration::from_secs(1);
/// A connection that lasted this long sets the pause between tries back.
const STEADY: Duration = Duration::from_secs(60);
/// Short connections in a row that mean another PC uses this device id.
const SHORT_IN_A_ROW: u32 = 5;
/// What the setting says then.
pub(super) const SAME_ID: &str = "Another PC uses this device id: the broker ends one PC's connection when the other connects. Give each PC its own";

/// The pause between tries, by how long the connections last: one that was accepted
/// doesn't set it back until it lasted a minute, so two PCs with one device id don't
/// throw each other out about once a second.
pub(super) struct Pace {
    backoff: Backoff,
    short: u32,
}

impl Pace {
    pub(super) fn new() -> Self {
        Self { backoff: Backoff::new(Duration::from_secs(1), Duration::from_secs(60)), short: 0 }
    }

    /// A session ended after it was connected for `connected` (`None`: it never
    /// was): the pause before the next, and whether another PC seems to use the id.
    pub(super) fn ended(&mut self, connected: Option<Duration>) -> (Duration, bool) {
        match connected {
            Some(d) if d >= STEADY => {
                self.backoff.reset();
                self.short = 0;
            }
            Some(_) => self.short = self.short.saturating_add(1),
            None => self.short = 0,
        }
        (self.backoff.next(), self.short >= SHORT_IN_A_ROW)
    }
}

fn alive(state: &AppState, generation: u64) -> bool {
    !state.shutdown.load(Ordering::Relaxed) && state.mqtt.generation.load(Ordering::SeqCst) == generation
}

/// Sets the link's state, if this thread is still the link.
fn set(state: &AppState, generation: u64, f: impl FnOnce(&mut LinkState)) {
    if state.mqtt.generation.load(Ordering::SeqCst) == generation {
        f(&mut lock(&state.mqtt.status));
    }
}

/// Runs the link until the settings change or the service stops.
pub(super) fn run(state: &Arc<AppState>, generation: u64, cfg: &MqttConfig) {
    let mut pace = Pace::new();
    let mut said: Option<String> = None;
    while alive(state, generation) {
        set(state, generation, |s| {
            s.state = "connecting";
        });
        let mut connected = None;
        match session(state, generation, cfg, &mut connected) {
            Ok(()) => break,
            Err(e) => {
                let (wait, same_id) = pace.ended(connected.map(|t: Instant| t.elapsed()));
                let e = if same_id { format!("{SAME_ID} ({e})") } else { e };
                // Logged once, not every minute while the broker is away.
                if said.as_ref() != Some(&e) {
                    tracing::warn!("Home Assistant: {e}");
                    said = Some(e.clone());
                }
                set(state, generation, |s| {
                    s.state = "error";
                    s.error = Some(e);
                    s.since_s = None;
                    s.retry_s = Some(wait.as_secs());
                    s.entities.clear();
                });
                let until = Instant::now() + wait;
                state.shutdown.wait_while(until, || alive(state, generation));
            }
        }
    }
}

/// Carries out a command (already allowed by its topic, `Ha::command`): a profile that
/// changes fans or graphics cards only when Home Assistant may change the cooling.
pub(crate) fn carry_out(state: &Arc<AppState>, control: &Control, a: &Action) -> Result<(), String> {
    let run = if control.cooling { quick::run } else { quick::run_lighting };
    run(state, a).map(|_| ()).map_err(|e| match e {
        Refused::MoreThanLighting(m) => format!("{m}: Home Assistant may only change the lighting (Settings → Connections)"),
        e => e.to_string(),
    })
}

/// What a command from Home Assistant did, for Settings.
fn said(a: &Action) -> String {
    match a {
        Action::LightingOn => "Lighting on".into(),
        Action::LightingOff => "Lighting off".into(),
        Action::Brightness { value } => format!("Brightness {:.0} %", value * 100.0),
        Action::Profile { name } => format!("Profile {name:?}"),
        Action::Cooling { preset } => format!("Cooling profile {}", crate::fans::cooling::name(preset)),
        other => format!("{other:?}"),
    }
}

/// The client id: `candela-<node>`, at most 23 characters as MQTT 3.1.1 asks. A
/// longer one is cut, and ends in a few digits made from the whole node id: two
/// PCs whose names start alike still get ids of their own. (A broker ends a
/// client's connection when another connects under its id, so two PCs with one id
/// would keep throwing each other out.)
pub(super) fn client_id(node: &str) -> String {
    const MAX: usize = 23;
    let full = format!("candela-{node}");
    if full.chars().count() <= MAX {
        return full;
    }
    // FNV-1a over the node id: the same on every start.
    let hash = node.bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    let tail = format!("-{:05x}", hash & 0xf_ffff);
    let head: String = full.chars().take(MAX - tail.len()).collect();
    format!("{head}{tail}")
}

/// One connection, until it breaks (`Err`) or the link stops (`Ok`).
/// `connected`: when the broker accepted it.
fn session(state: &Arc<AppState>, generation: u64, cfg: &MqttConfig, connected: &mut Option<Instant>) -> Result<(), String> {
    let node = cfg.node();
    let ha = Ha::new(cfg, &node, &cfg.device_name());
    let availability = ha.topics.availability();
    let ca_file = (!cfg.ca_file.trim().is_empty()).then(|| std::path::Path::new(cfg.ca_file.trim()));
    let mut conn = Conn::open(cfg.host.trim(), cfg.port, cfg.tls.then_some(Tls { ca_file }))?;
    let username = (!cfg.username.is_empty()).then_some(cfg.username.as_str());
    conn.send(&packet::connect(&Connect {
        client_id: &client_id(&node),
        keep_alive_s: KEEP_ALIVE.as_secs() as u16,
        username,
        password: username.and(cfg.password.as_deref()),
        will: Some(Will { topic: &availability, payload: b"offline", retain: true }),
    }))?;
    let deadline = Instant::now() + CONNACK_WAIT;
    'accepted: loop {
        if !alive(state, generation) {
            let _ = conn.send(&packet::disconnect());
            return Ok(());
        }
        for p in conn.poll()? {
            if let Packet::ConnAck { code } = p {
                if code != 0 {
                    return Err(packet::refusal(code));
                }
                break 'accepted;
            }
        }
        if Instant::now() > deadline {
            return Err("the broker didn't answer".into());
        }
    }
    *connected = Some(Instant::now());
    conn.send(&packet::subscribe(1, &ha.subscriptions(&cfg.control)))?;
    conn.send(&packet::publish(&availability, b"online", true))?;
    tracing::info!("Home Assistant: connected to {:?}, port {}", cfg.host.trim(), cfg.port);
    let connected = state.now_s();
    set(state, generation, |s| {
        s.state = "connected";
        s.error = None;
        s.retry_s = None;
        s.since_s = Some(connected);
    });
    let interval = Duration::from_secs(u64::from(cfg.interval_s));
    let mut outbox = Outbox::after(lock(&state.mqtt.published).clone());
    let mut next_round = Instant::now();
    let mut rediscover: Option<Instant> = None;
    let mut ping_sent: Option<Instant> = None;
    loop {
        if !alive(state, generation) {
            // A goodbye: the broker drops the will, so "offline" is said here.
            let _ = conn.send(&packet::publish(&availability, b"offline", true));
            let _ = conn.send(&packet::disconnect());
            return Ok(());
        }
        for p in conn.poll()? {
            match p {
                Packet::Publish { topic, payload, qos, id, retain } => {
                    if qos > 0
                        && let Some(id) = id
                    {
                        conn.send(&packet::puback(id))?;
                    }
                    if topic == ha.topics.birth() {
                        if payload == b"online" {
                            rediscover = Some(Instant::now() + AFTER_BIRTH);
                        }
                        continue;
                    }
                    let Some(asked) = ha.command(&cfg.control, &topic, &payload) else {
                        continue;
                    };
                    // A command the broker kept (someone published it with
                    // "retain") comes again at every connect: carried out, the
                    // lights would go off, or the profile change, at each start of
                    // the PC. Only commands sent now count.
                    if retain {
                        tracing::debug!("Home Assistant: a command kept by the broker on {topic:?} is ignored");
                        continue;
                    }
                    let done = asked.and_then(|a| carry_out(state, &cfg.control, &a).map(|()| a));
                    let note = match &done {
                        Ok(a) => said(a),
                        Err(e) => {
                            tracing::info!("Home Assistant: {e}");
                            e.clone()
                        }
                    };
                    set(state, generation, |s| s.last_command = Some(note));
                    // Its new state at once.
                    next_round = Instant::now();
                }
                Packet::PingResp => ping_sent = None,
                Packet::SubAck { codes, .. } if codes.contains(&0x80) => {
                    tracing::warn!("Home Assistant: the broker refused a subscription; commands may not arrive");
                }
                _ => {}
            }
        }
        let now = Instant::now();
        if let Some(sent) = ping_sent {
            if now.duration_since(sent) > PING_WAIT {
                return Err("the broker stopped answering".into());
            }
        } else if now.duration_since(conn.last_sent) >= PING_AFTER || now.duration_since(conn.last_heard) >= PING_AFTER {
            conn.send(&packet::pingreq())?;
            ping_sent = Some(now);
        }
        if rediscover.is_some_and(|t| now >= t) {
            rediscover = None;
            outbox.reset();
            next_round = now;
        }
        if now >= next_round {
            next_round = now + ROUND;
            let world = World::read(state, cfg);
            let entities = ha.entities(&cfg.control, &world);
            for (topic, payload) in outbox.round(&entities, interval, now) {
                conn.send(&packet::publish(&topic, payload.as_bytes(), false))?;
            }
            let names: Vec<String> = entities.into_iter().map(|e| e.name).collect();
            set(state, generation, |s| s.entities = names);
            if alive(state, generation) {
                *lock(&state.mqtt.published) = outbox.topics();
            }
        }
    }
}
