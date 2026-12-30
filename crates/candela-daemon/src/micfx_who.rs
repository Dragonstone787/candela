//! "Who hears this" on a microphone's page (`GET /api/micfx/listeners`, also
//! in docs/develop/api/microphone-tests.md): which programs record from the microphone now,
//! and whether their sound runs through Candela's effects or goes around them;
//! which programs record from another input instead (a chat program on Wave
//! Link's virtual microphone, say), and whether Candela's plugin is on that one
//! or could be; and which of the programs are chat programs, whose own voice
//! processing can then be turned off ([`CHAT_PROGRAMS`]).
//!
//! From facts the service reads, nothing guessed (docs/design/audio-apps.md,
//! "Who hears this", has what is known and what is only inferred):
//!
//! - **Who records**: Windows' active audio sessions on the capture endpoints
//!   (`candela_audio::apps::AppAudio::recordings`), Candela's own left out.
//! - **Through or around**: the plugin's own report on the microphone
//!   (`micfx_host::Host`). In the endpoint slot every shared-mode recording,
//!   raw ones included, goes through it (capture section 2.3): while it
//!   processes, every program recording from the microphone gets the effects.
//!   A program that records while the plugin reports no processing for
//!   [`GRACE_MS`] goes around it: exclusive mode, or a way past Windows' audio
//!   engine, which no effect reaches. In the stream slot one instance runs per
//!   recording that isn't raw (`streams`): fewer than the programs recording
//!   means some go around, which ones isn't known.
//! - **Elsewhere**: a program recording from another input is listed with
//!   that input, whether the plugin is on it (`added`), could be added
//!   (`can_add`: the add job's own checks, read without changing anything) or
//!   can't (`cannot_add`, with why). Whether Windows then runs the plugin there
//!   is only known once it is added.
//! - **Wave Link**: when Elgato's Wave Link records the microphone itself, a
//!   program on one of Wave Link's inputs gets what Wave Link got from the
//!   microphone (`via`), through the effects or around them as Wave Link's own
//!   recording does. Wave Link's inputs are known by their names ("Wave
//!   Link …"), as Windows lists them.

use crate::audio_apps::icons::Icon;
use crate::micfx::{self, Kind};
use crate::micfx_host;
use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiResult, Peer, St, blocking};
use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use candela_audio::AudioDevice;
use candela_audio::apps::{AppSound, Recording};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Chat programs, by program file: their own noise suppression, echo
/// cancellation and automatic gain can go off while Candela's effects run.
/// Kept short: the page only shows a hint for them.
pub const CHAT_PROGRAMS: &[&str] = &[
    "discord.exe",
    "discordptb.exe",
    "discordcanary.exe",
    "ms-teams.exe",
    "teams.exe",
    "zoom.exe",
    "slack.exe",
    "ts3client_win64.exe",
    "teamspeak.exe",
    "mumble.exe",
];

/// Elgato Wave Link's program files: Wave Link 3 (`Elgato.WaveLink.exe`, seen
/// in its package on the test PC) and the older ones (`WaveLink.exe`).
pub const WAVE_LINK: &[&str] = &["elgato.wavelink.exe", "wavelink.exe"];

/// How long a program records while the plugin reports nothing before it
/// counts as going around the effects: the plugin writes its report within
/// a second of a recording starting.
pub const GRACE_MS: u64 = 3000;

/// How long what was read about another input's plugin is believed.
const OTHERS_FOR: Duration = Duration::from_secs(10);

/// How a program's recording from the microphone stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Through {
    /// Through Candela's effects.
    Effects,
    /// The stream slot runs fewer instances than programs record: some go
    /// around, which ones isn't known.
    Some,
    /// Around the effects: it records while the plugin processes nothing.
    Around,
    /// It just started; the plugin's report is awaited.
    Checking,
    /// Candela's plugin isn't on the microphone.
    NoPlugin,
    /// The microphone's effects are off.
    EffectsOff,
    /// Off for a moment: Candela is measuring or making a comparison take.
    Paused,
    /// The plugin runs, but passes the sound untouched (a problem it reports).
    Passthrough,
}

impl Through {
    pub fn id(self) -> &'static str {
        match self {
            Through::Effects => "effects",
            Through::Some => "some",
            Through::Around => "around",
            Through::Checking => "checking",
            Through::NoPlugin => "no_plugin",
            Through::EffectsOff => "effects_off",
            Through::Paused => "paused",
            Through::Passthrough => "passthrough",
        }
    }
}

/// Candela's plugin on another input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Other {
    Added,
    CanAdd,
    /// Why not, in words.
    CannotAdd(String),
    Unknown,
}

impl Other {
    fn id(&self) -> &'static str {
        match self {
            Other::Added => "added",
            Other::CanAdd => "can_add",
            Other::CannotAdd(_) => "cannot_add",
            Other::Unknown => "unknown",
        }
    }
}

/// What the view is made from.
pub struct Facts<'a> {
    pub microphone: &'a str,
    /// The microphone's effects are on.
    pub enabled: bool,
    /// Its effects are off for a moment (a measurement or a comparison take).
    pub bypassing: bool,
    /// The plugin on it, as `GET /api/micfx` has it (`micfx_host::Host`);
    /// `None` where the plugin can't run.
    pub plugin: Option<&'a Value>,
    /// The programs recording now, or why that isn't known.
    pub recordings: Result<&'a [Recording], &'a str>,
    /// The inputs listed, for their names.
    pub inputs: &'a [AudioDevice],
    /// The plugin on each other input that a program records from.
    pub others: &'a BTreeMap<String, Other>,
    /// Programs playing now (their program files): Wave Link plays its mixes.
    pub playing: &'a [String],
}

/// When each program was first seen recording from a microphone without the
/// plugin processing, by microphone and program file (ms since 1970).
pub type Since = BTreeMap<(String, String), u64>;

/// How the microphone's plugin stands for programs recording from it (`n` of
/// them), without the grace for a program that just started.
fn standing(f: &Facts, n: usize) -> Option<Through> {
    let flag = |p: &Value, key: &str| p.get(key).and_then(Value::as_bool) == Some(true);
    let Some(p) = f.plugin.filter(|p| flag(p, "added")) else {
        return Some(Through::NoPlugin);
    };
    if f.bypassing {
        return Some(Through::Paused);
    }
    if !f.enabled {
        return Some(Through::EffectsOff);
    }
    if !flag(p, "processing") {
        return None;
    }
    if flag(p, "passthrough") {
        return Some(Through::Passthrough);
    }
    if p.get("slot").and_then(Value::as_str) == Some("stream") {
        let streams = p.get("streams").and_then(Value::as_u64).unwrap_or(0) as usize;
        // An older plugin doesn't count: at least one runs.
        if streams > 0 && streams < n {
            return Some(Through::Some);
        }
    }
    Some(Through::Effects)
}

/// Whether `exe` is one of [`CHAT_PROGRAMS`].
pub fn is_chat(exe: &str) -> bool {
    CHAT_PROGRAMS.contains(&exe.to_ascii_lowercase().as_str())
}

/// Whether `exe` is Elgato's Wave Link ([`WAVE_LINK`]).
pub(crate) fn is_wave_link(exe: &str) -> bool {
    WAVE_LINK.contains(&exe.to_ascii_lowercase().as_str())
}

/// Whether input `name` is one of Wave Link's own (virtual) ones.
fn wave_link_input(name: &str) -> bool {
    name.to_ascii_lowercase().contains("wave link")
}

/// The answer for one microphone, at `now_ms`; `since` keeps when programs
/// were first seen around the effects (left with only those still so).
pub fn view(f: &Facts, since: &mut Since, now_ms: u64) -> Value {
    let name_of = |id: &str| f.inputs.iter().find(|d| d.id == id).map_or_else(|| id.to_string(), |d| d.name.clone());
    let recordings = match f.recordings {
        Ok(r) => r,
        Err(why) => {
            since.retain(|(mic, _), _| mic != f.microphone);
            return json!({ "microphone": f.microphone, "listed": false, "why": why, "programs": [], "elsewhere": [], "wavelink": null });
        }
    };
    let here: Vec<&Recording> = recordings.iter().filter(|r| r.input == f.microphone).collect();
    let state = standing(f, here.len());
    let mut programs = Vec::new();
    let mut seen = Vec::new();
    for r in &here {
        let key = (f.microphone.to_string(), r.exe.clone());
        let through = match state {
            Some(t) => t,
            None => {
                let first = *since.entry(key.clone()).or_insert(now_ms);
                seen.push(key);
                if now_ms.saturating_sub(first) >= GRACE_MS { Through::Around } else { Through::Checking }
            }
        };
        programs.push(json!({ "exe": r.exe, "name": r.name, "icon": null, "through": through.id(), "chat": is_chat(&r.exe) }));
    }
    since.retain(|k, _| k.0 != f.microphone || seen.contains(k));
    let wave = here.iter().find(|r| is_wave_link(&r.exe)).map(|r| {
        programs.iter().find(|p| p["exe"] == r.exe.as_str()).map(|p| p["through"].clone()).unwrap_or(Value::Null)
    });
    let wave_running = wave.is_some() || recordings.iter().any(|r| is_wave_link(&r.exe)) || f.playing.iter().any(|e| is_wave_link(e));
    let mut elsewhere = Vec::new();
    if f.enabled {
        for r in recordings.iter().filter(|r| r.input != f.microphone && !here.iter().any(|h| h.exe == r.exe) && !is_wave_link(&r.exe)) {
            let input = name_of(&r.input);
            let other = f.others.get(&r.input).cloned().unwrap_or(Other::Unknown);
            let why = match &other {
                Other::CannotAdd(why) => Value::String(why.clone()),
                _ => Value::Null,
            };
            let via = (wave.is_some() && wave_link_input(&input)).then_some("wavelink");
            elsewhere.push(json!({
                "exe": r.exe, "name": r.name, "icon": null, "chat": is_chat(&r.exe),
                "input": r.input, "input_name": input, "plugin": other.id(), "plugin_why": why, "via": via,
            }));
        }
    }
    json!({
        "microphone": f.microphone,
        "listed": true,
        "why": null,
        "programs": programs,
        "elsewhere": elsewhere,
        "wavelink": { "running": wave_running, "records": wave },
    })
}

/// When programs were first seen around the effects, for every microphone.
static SINCE: Mutex<Since> = Mutex::new(BTreeMap::new());
/// What was read of other inputs' plugins, and when.
static OTHERS: Mutex<BTreeMap<String, (Instant, Other)>> = Mutex::new(BTreeMap::new());

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Candela's plugin on input `id`: on it, could be added, or why not. Blocking
/// (registry values, read as the user), kept for [`OTHERS_FOR`].
fn other_plugin(state: &AppState, id: &str) -> Other {
    if let Some(demo) = &state.micfx_demo {
        return if demo.host(id, false, None).added { Other::Added } else { Other::CanAdd };
    }
    if let Some((at, o)) = OTHERS.lock().unwrap_or_else(PoisonError::into_inner).get(id)
        && at.elapsed() < OTHERS_FOR
    {
        return o.clone();
    }
    let o = match micfx::endpoint_of(Kind::Microphone, id) {
        _ if micfx_host::available().is_err() => Other::Unknown,
        None => Other::Unknown,
        Some(e) if micfx_host::added(&e) => Other::Added,
        Some(e) => match micfx_host::can_add(&e) {
            Ok(_) => Other::CanAdd,
            Err(code) => Other::CannotAdd(micfx_host::reason(code, micfx_host::ids::Flow::Capture)),
        },
    };
    OTHERS.lock().unwrap_or_else(PoisonError::into_inner).insert(id.to_string(), (Instant::now(), o.clone()));
    o
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/micfx/listeners", get(get_listeners))
}

#[derive(Deserialize)]
struct Asked {
    #[serde(default)]
    microphone: Option<String>,
}

/// `GET /api/micfx/listeners?microphone=<id>` (this PC only, with the module
/// installed): who records from that microphone now, through its effects or
/// around them, and who records from another input instead.
async fn get_listeners(State(s): St, peer: Option<Peer>, Query(q): Query<Asked>) -> ApiResult {
    micfx::gate(&s, peer)?;
    let id = q
        .microphone
        .filter(|m| micfx::valid_id(m))
        .ok_or_else(|| ApiError::bad("micfx.microphone is missing: the id of a microphone, as the sound devices list it"))?;
    let listed = micfx::listed(&s).await?;
    let plugin = micfx::microphone_plugin(&s, &id).await?;
    let st = Arc::clone(&s);
    let view = blocking(move || {
        let (enabled, bypassing) = (lock(&st.config).micfx.get(&id).is_some_and(|m| m.enabled), micfx::bypassing(&st, &id));
        let recordings = st.audio_apps.recordings();
        let playing: Vec<String> = st.audio_apps.playing();
        let mut others = BTreeMap::new();
        if let Ok(list) = &recordings {
            for r in list.iter().filter(|r| r.input != id) {
                if !others.contains_key(&r.input) {
                    others.insert(r.input.clone(), other_plugin(&st, &r.input));
                }
            }
        }
        let inputs = listed.as_ref().map(|snap| snap.list.inputs.clone()).unwrap_or_default();
        let facts = Facts {
            microphone: &id,
            enabled,
            bypassing,
            plugin: plugin.as_ref(),
            recordings: recordings.as_deref().map_err(String::as_str),
            inputs: &inputs,
            others: &others,
            playing: &playing,
        };
        let mut v = view(&facts, &mut SINCE.lock().unwrap_or_else(PoisonError::into_inner), now_ms());
        // Each program's own icon, as the Mixer shows it (Windows reads it from
        // the program's file).
        if let Ok(list) = &recordings {
            for key in ["programs", "elsewhere"] {
                if let Some(rows) = v.get_mut(key).and_then(Value::as_array_mut) {
                    for row in rows {
                        let Some(exe) = row["exe"].as_str().map(str::to_string) else { continue };
                        let handles = list.iter().filter(|r| r.exe == exe).flat_map(|r| r.handles.clone()).collect();
                        let icon = st.audio_apps.icon_of(&AppSound {
                            exe: exe.clone(),
                            name: String::new(),
                            playing: false,
                            volume: 0.0,
                            muted: false,
                            plays_on: Vec::new(),
                            chosen: None,
                            handles,
                        });
                        row["icon"] = icon_path(&exe, icon.as_ref());
                    }
                }
            }
        }
        v
    })
    .await?;
    Ok(Json(view))
}

/// A program's icon's address, as `GET /api/audio/apps` gives it.
fn icon_path(exe: &str, icon: Option<&Icon>) -> Value {
    icon.map_or(Value::Null, |i| json!(format!("/api/audio/apps/{}/icon?v={}", crate::audio_apps::icons::path_part(exe), i.key)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIC: &str = "{0.0.1.00000000}.{aaaaaaaa-0000-4000-8000-000000000001}";
    const CHAT: &str = "{0.0.1.00000000}.{aaaaaaaa-0000-4000-8000-000000000002}";

    fn rec(exe: &str, input: &str) -> Recording {
        Recording { exe: exe.into(), name: exe.trim_end_matches(".exe").into(), input: input.into(), handles: vec![] }
    }

    fn input(id: &str, name: &str) -> AudioDevice {
        AudioDevice { id: id.into(), name: name.into(), default: false, hardware: Default::default() }
    }

    fn plugin(slot: &str, processing: bool, streams: u64) -> Value {
        json!({ "state": "running", "added": true, "slot": slot, "processing": processing, "passthrough": false, "streams": streams })
    }

    struct Case {
        enabled: bool,
        bypassing: bool,
        plugin: Option<Value>,
        recordings: Vec<Recording>,
        others: BTreeMap<String, Other>,
    }

    impl Case {
        fn new(plugin: Option<Value>, recordings: Vec<Recording>) -> Case {
            Case { enabled: true, bypassing: false, plugin, recordings, others: BTreeMap::new() }
        }

        fn view(&self, since: &mut Since, now: u64) -> Value {
            let inputs = [input(MIC, "Mic In (Elgato Wave:3)"), input(CHAT, "Wave Link Chat (Elgato Wave Link)")];
            let f = Facts {
                microphone: MIC,
                enabled: self.enabled,
                bypassing: self.bypassing,
                plugin: self.plugin.as_ref(),
                recordings: Ok(&self.recordings),
                inputs: &inputs,
                others: &self.others,
                playing: &[],
            };
            view(&f, since, now)
        }
    }

    fn through(v: &Value) -> Vec<(String, String)> {
        v["programs"].as_array().unwrap().iter().map(|p| (p["exe"].as_str().unwrap().to_string(), p["through"].as_str().unwrap().to_string())).collect()
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn programs_recording_through_the_endpoint_slot_get_the_effects() {
        let c = Case::new(Some(plugin("endpoint", true, 1)), vec![rec("discord.exe", MIC), rec("obs64.exe", MIC)]);
        let v = c.view(&mut Since::new(), 1000);
        assert_eq!(through(&v), pairs(&[("discord.exe", "effects"), ("obs64.exe", "effects")]));
        assert_eq!(v["programs"][0]["chat"], true);
        assert_eq!(v["programs"][1]["chat"], false);
        assert_eq!(v["listed"], true);
        assert_eq!(v["elsewhere"], json!([]));
    }

    #[test]
    fn a_program_recording_while_the_plugin_processes_nothing_goes_around_after_the_grace() {
        let c = Case::new(Some(plugin("endpoint", false, 0)), vec![rec("discord.exe", MIC)]);
        let mut since = Since::new();
        assert_eq!(through(&c.view(&mut since, 10_000)), pairs(&[("discord.exe", "checking")]));
        assert_eq!(through(&c.view(&mut since, 10_000 + GRACE_MS - 1)), pairs(&[("discord.exe", "checking")]));
        assert_eq!(through(&c.view(&mut since, 10_000 + GRACE_MS)), pairs(&[("discord.exe", "around")]));
        // Processing again: through, and the clock starts over next time.
        let on = Case::new(Some(plugin("endpoint", true, 1)), vec![rec("discord.exe", MIC)]);
        assert_eq!(through(&on.view(&mut since, 20_000)), pairs(&[("discord.exe", "effects")]));
        assert!(since.is_empty());
        assert_eq!(through(&c.view(&mut since, 30_000)), pairs(&[("discord.exe", "checking")]));
        // A program that stops recording is forgotten.
        Case::new(Some(plugin("endpoint", false, 0)), vec![]).view(&mut since, 31_000);
        assert!(since.is_empty());
    }

    #[test]
    fn the_stream_slot_with_fewer_instances_than_programs_says_some() {
        let both = vec![rec("discord.exe", MIC), rec("obs64.exe", MIC)];
        let c = Case::new(Some(plugin("stream", true, 1)), both.clone());
        assert_eq!(through(&c.view(&mut Since::new(), 0)), pairs(&[("discord.exe", "some"), ("obs64.exe", "some")]));
        let c = Case::new(Some(plugin("stream", true, 2)), both.clone());
        assert_eq!(through(&c.view(&mut Since::new(), 0)), pairs(&[("discord.exe", "effects"), ("obs64.exe", "effects")]));
        // An older plugin that doesn't count.
        let c = Case::new(Some(plugin("stream", true, 0)), both);
        assert_eq!(through(&c.view(&mut Since::new(), 0))[0].1, "effects");
    }

    #[test]
    fn without_the_plugin_with_the_effects_off_or_paused_it_is_said() {
        let r = vec![rec("discord.exe", MIC)];
        let c = Case::new(None, r.clone());
        assert_eq!(through(&c.view(&mut Since::new(), 0))[0].1, "no_plugin");
        let c = Case::new(Some(json!({ "state": "not_added", "added": false })), r.clone());
        assert_eq!(through(&c.view(&mut Since::new(), 0))[0].1, "no_plugin");
        let mut c = Case::new(Some(plugin("endpoint", true, 1)), r.clone());
        c.enabled = false;
        assert_eq!(through(&c.view(&mut Since::new(), 0))[0].1, "effects_off");
        let mut c = Case::new(Some(plugin("endpoint", false, 0)), r.clone());
        c.bypassing = true;
        assert_eq!(through(&c.view(&mut Since::new(), 0))[0].1, "paused");
        let mut p = plugin("endpoint", true, 1);
        p["passthrough"] = json!(true);
        let c = Case::new(Some(p), r);
        assert_eq!(through(&c.view(&mut Since::new(), 0))[0].1, "passthrough");
    }

    #[test]
    fn a_program_on_another_input_is_listed_with_that_inputs_plugin() {
        let mut c = Case::new(Some(plugin("endpoint", true, 1)), vec![rec("discord.exe", CHAT)]);
        c.others.insert(CHAT.into(), Other::CannotAdd("no effects key".into()));
        let v = c.view(&mut Since::new(), 0);
        assert_eq!(v["programs"], json!([]));
        let e = &v["elsewhere"][0];
        assert_eq!((e["exe"].as_str(), e["input"].as_str(), e["input_name"].as_str()), (Some("discord.exe"), Some(CHAT), Some("Wave Link Chat (Elgato Wave Link)")));
        assert_eq!((e["plugin"].as_str(), e["plugin_why"].as_str()), (Some("cannot_add"), Some("no effects key")));
        assert_eq!(e["via"], Value::Null, "Wave Link doesn't record the microphone here");
        assert_eq!(e["chat"], true);
        // Only while the microphone's effects are on.
        c.enabled = false;
        assert_eq!(c.view(&mut Since::new(), 0)["elsewhere"], json!([]));
        // A program recording from both is listed once, with this microphone.
        let c = Case::new(Some(plugin("endpoint", true, 1)), vec![rec("discord.exe", MIC), rec("discord.exe", CHAT)]);
        let v = c.view(&mut Since::new(), 0);
        assert_eq!((v["programs"].as_array().unwrap().len(), v["elsewhere"].as_array().unwrap().len()), (1, 0));
    }

    #[test]
    fn behind_wave_link_a_program_gets_what_wave_link_records() {
        let mut c = Case::new(Some(plugin("endpoint", true, 1)), vec![rec("elgato.wavelink.exe", MIC), rec("discord.exe", CHAT)]);
        c.others.insert(CHAT.into(), Other::CanAdd);
        let v = c.view(&mut Since::new(), 0);
        assert_eq!(v["wavelink"], json!({ "running": true, "records": "effects" }));
        assert_eq!(v["elsewhere"][0]["via"], "wavelink");
        assert_eq!(v["elsewhere"][0]["plugin"], "can_add");
        // Wave Link itself isn't listed as recording elsewhere.
        let c = Case::new(Some(plugin("endpoint", true, 1)), vec![rec("elgato.wavelink.exe", CHAT)]);
        let v = c.view(&mut Since::new(), 0);
        assert_eq!(v["elsewhere"], json!([]));
        assert_eq!(v["wavelink"], json!({ "running": true, "records": null }));
    }

    #[test]
    fn when_the_recordings_cant_be_listed_it_says_why() {
        let inputs = [];
        let others = BTreeMap::new();
        let f = Facts {
            microphone: MIC,
            enabled: true,
            bypassing: false,
            plugin: None,
            recordings: Err("which programs record isn't known on linux yet"),
            inputs: &inputs,
            others: &others,
            playing: &[],
        };
        let v = view(&f, &mut Since::new(), 0);
        assert_eq!((v["listed"].as_bool(), v["why"].as_str()), (Some(false), Some("which programs record isn't known on linux yet")));
    }

    #[test]
    fn chat_programs_are_known_by_their_file() {
        assert!(is_chat("Discord.exe") && is_chat("ms-teams.exe"));
        assert!(!is_chat("obs64.exe"));
        assert!(CHAT_PROGRAMS.len() <= 12, "kept short");
        assert!(CHAT_PROGRAMS.iter().chain(WAVE_LINK).all(|e| e.ends_with(".exe") && *e == e.to_ascii_lowercase()));
    }
}
