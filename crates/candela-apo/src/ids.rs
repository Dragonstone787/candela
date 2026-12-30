//! Candela's audio plugin, for microphones and for outputs: its ids, its names, the
//! registry places it and the service share, and the status it reports. Generated
//! once and kept for good (docs/protocols/windows-capture-apo.md, section 13.5, and
//! windows-render-apo.md, section 13.5): a class id changed later would leave
//! devices that point at the old one.
//!
//! One copy for the plugin (`candela-apo`) and the service, which includes this
//! file (`candela-daemon/src/micfx_host`): the standard library and `serde_json`
//! only.

use serde_json::{Value, json};

/// The plugin's class for the endpoint slot, the slot Candela tries first
/// (section 2.3): once per microphone, before Windows splits the sound into
/// processing modes, raw streams included.
pub const ENDPOINT_CLASS: u128 = 0x1c45_155d_9cd4_4d87_ac98_8ccc_8fe0_cf1c;
/// The same class id as the registry writes it.
pub const ENDPOINT_CLASS_TEXT: &str = "{1c45155d-9cd4-4d87-ac98-8ccc8fe0cf1c}";
/// The plugin's class for the stream slot (the fallback where the endpoint slot
/// only lists the driver's effects, variant F): once per recording app, raw
/// streams not included.
pub const STREAM_CLASS: u128 = 0x7222_d0c8_6c8e_45cd_9cf5_494a_37d3_2b15;
/// The same class id as the registry writes it.
pub const STREAM_CLASS_TEXT: &str = "{7222d0c8-6c8e-45cd-9cf5-494a37d32b15}";

/// The effects the plugin lists to Windows (I Audio System Effects 2), each with
/// a GUID of Candela's own: none of them is one of Windows' effect types (section
/// 4.5).
pub const EFFECTS: [(u128, &str); 5] = [
    (0xd797_8f7e_946a_48da_9066_d5d3_8323_676e, "noise removal"),
    (0x61ea_5c51_fa85_426d_9d82_bdbf_02fa_46ea, "noise gate"),
    (0xca0b_82f8_62f8_4cb6_b63d_ae63_8c27_ae9d, "low cut and equaliser"),
    (0x57f3_32a5_ce21_45c0_bfd7_994c_18aa_b97d, "compressor"),
    (0x521d_69dd_4695_49c3_b42c_b645_4618_76bd, "limiter and gain"),
];

/// The endpoint class's name, in the class registration and the engine's list.
pub const ENDPOINT_NAME: &str = "Candela capture effects (endpoint)";
/// The stream class's name.
pub const STREAM_NAME: &str = "Candela capture effects (stream)";

/// The playback plugin's class for the endpoint slot, the slot Candela tries first
/// on an output (docs/protocols/windows-render-apo.md, sections 2.3 and 4.7):
/// once per output, after Windows has mixed every program's sound, in front of
/// the driver's own endpoint effects (section 2.4).
pub const RENDER_ENDPOINT_CLASS: u128 = 0xff71_2e07_1e74_449e_aeb7_d58c_a143_c2a9;
/// The same class id as the registry writes it.
pub const RENDER_ENDPOINT_CLASS_TEXT: &str = "{ff712e07-1e74-449e-aeb7-d58ca143c2a9}";
/// The playback plugin's class for the stream slot (the fallback): once per
/// program's stream, after the driver's own stream effects.
pub const RENDER_STREAM_CLASS: u128 = 0x3d7e_c840_fa12_416c_88dc_1bd4_a8ad_2637;
/// The same class id as the registry writes it.
pub const RENDER_STREAM_CLASS_TEXT: &str = "{3d7ec840-fa12-416c-88dc-1bd4a8ad2637}";
/// The effects the playback plugin lists, under GUIDs of Candela's own (section
/// 4.5 of the render description: not Microsoft's equaliser and compression
/// types, open question 15).
pub const RENDER_EFFECTS: [(u128, &str); 4] = [
    (0xd59b_84d7_55ac_46aa_a5a7_5f60_ac07_0cd1, "equaliser"),
    (0xef44_b5ac_9d2c_47d6_a9a9_7a9f_5968_d7f9, "compressor"),
    (0x55ea_5713_b7f8_4045_976f_3ac6_bf8f_21cd, "limiter"),
    (0x3620_e01d_28b4_4480_a559_e941_a2a5_6682, "gain"),
];
/// The playback classes' names (section 4.7).
pub const RENDER_ENDPOINT_NAME: &str = "Candela playback effects (endpoint)";
pub const RENDER_STREAM_NAME: &str = "Candela playback effects (stream)";
/// The copyright text in the engine's list (at most 255 characters).
pub const COPYRIGHT: &str = "Copyright 2026 Dragonstone787. Apache License 2.0.";
/// The plugin's version, in its status and the engine's list (1.0: the first).
pub const MAJOR_VERSION: u32 = 1;
pub const MINOR_VERSION: u32 = 0;

/// Candela's own keys under `HKLM` (section 4.8).
pub const OWN_KEY: &str = r"SOFTWARE\Candela\CaptureEffects";
/// The live settings: one `REG_SZ` value per microphone, named after its endpoint
/// GUID, holding `candela_micfx::file::render`'s text. The service writes it as
/// the signed-in user (the interactive users may query, set and be notified, on
/// this key only); the plugin reads it.
pub const SETTINGS_KEY: &str = r"SOFTWARE\Candela\CaptureEffects\Settings";
/// What the plugin reports: one `REG_SZ` value per microphone, named after its
/// endpoint GUID, holding [`Status`] as JSON. The audio engine's account may set
/// values on this key only.
pub const STATUS_KEY: &str = r"SOFTWARE\Candela\CaptureEffects\Status";
/// The backups: one subkey per microphone (its endpoint GUID), and the
/// protected-mode value as Candela found it. Administrators and SYSTEM.
pub const BACKUP_KEY: &str = r"SOFTWARE\Candela\CaptureEffects\Backup";

/// The playback plugin's keys (section 4.8 of the render description), with the
/// same rights as the microphones' and one value per output, named after its
/// endpoint GUID. The record of the protected-mode value stays the microphones'
/// one ([`BACKUP_KEY`]): one record for both (section 3.4).
pub const RENDER_OWN_KEY: &str = r"SOFTWARE\Candela\RenderEffects";
/// An output's live settings: `candela_micfx::file::render_output`'s text; an
/// output whose effects are off is bypassed (section 6).
pub const RENDER_SETTINGS_KEY: &str = r"SOFTWARE\Candela\RenderEffects\Settings";
pub const RENDER_STATUS_KEY: &str = r"SOFTWARE\Candela\RenderEffects\Status";
pub const RENDER_BACKUP_KEY: &str = r"SOFTWARE\Candela\RenderEffects\Backup";

/// The longest settings value the plugin reads, in bytes: a settings file is
/// about 2 KB; anything far longer isn't one.
pub const MAX_SETTINGS_BYTES: usize = 64 * 1024;

/// The format the status names itself with.
pub const STATUS_FORMAT: &str = "candela-apo-status";
pub const STATUS_VERSION: u64 = 1;

/// The plugin's level: raised by hand, here and in [`LEVEL_MARK`], only when what
/// the plugin does changes (its effects, the noise removal, how it runs), never
/// for a release alone. A plugin of a lower level on a device counts as an older
/// version: the Audio page offers to renew it, and Setup renews it in an
/// installation for all users. Plugins from before the level (0.2.0-beta.3 and
/// older) have no mark and count as 0. `crates/candela-apo/plugin-level` keeps
/// a hash of the sources it was last checked against; its test says when to
/// look again (docs/develop/releasing.md).
pub const PLUGIN_LEVEL: u32 = 1;
/// The level as it stands in the plugin's file, for the service to read from a
/// DLL that never ran: [`LEVEL_PREFIX`], four digits, `;`.
pub const LEVEL_MARK: &str = "candela-apo-level:0001;";
pub const LEVEL_PREFIX: &str = "candela-apo-level:";

/// The level marked in the bytes of a plugin's file; `None` for a file without
/// the mark (a plugin from before the level, which counts as 0).
pub fn level_in(bytes: &[u8]) -> Option<u32> {
    let prefix = LEVEL_PREFIX.as_bytes();
    bytes.windows(prefix.len() + 5).filter(|w| w.starts_with(prefix) && w[prefix.len() + 4] == b';').find_map(|w| {
        let digits = &w[prefix.len()..prefix.len() + 4];
        digits.iter().all(u8::is_ascii_digit).then(|| digits.iter().fold(0, |n, d| n * 10 + u32::from(d - b'0')))
    })
}

/// Which slot an instance of the plugin runs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// The endpoint slot (`FX,7` and `FX,15`).
    Endpoint,
    /// The stream slot (`FX,5` and `FX,13`).
    Stream,
}

impl Slot {
    pub const BOTH: [Slot; 2] = [Slot::Endpoint, Slot::Stream];

    /// The word the status and the service use.
    pub fn id(self) -> &'static str {
        match self {
            Slot::Endpoint => "endpoint",
            Slot::Stream => "stream",
        }
    }

    pub fn from_id(id: &str) -> Option<Slot> {
        match id {
            "endpoint" => Some(Slot::Endpoint),
            "stream" => Some(Slot::Stream),
            _ => None,
        }
    }
}

/// Which way the sound goes through an instance: a microphone's (capture) or an
/// output's (playback). Each has its two classes, its effects and its keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Capture,
    Render,
}

impl Flow {
    pub const BOTH: [Flow; 2] = [Flow::Capture, Flow::Render];

    /// The flow and slot of the class with id `class`, if it is one of Candela's
    /// four.
    pub fn of_class(class: u128) -> Option<(Flow, Slot)> {
        Flow::BOTH.into_iter().flat_map(|f| Slot::BOTH.map(|s| (f, s))).find(|(f, s)| f.class(*s) == class)
    }

    pub fn class(self, slot: Slot) -> u128 {
        match (self, slot) {
            (Flow::Capture, Slot::Endpoint) => ENDPOINT_CLASS,
            (Flow::Capture, Slot::Stream) => STREAM_CLASS,
            (Flow::Render, Slot::Endpoint) => RENDER_ENDPOINT_CLASS,
            (Flow::Render, Slot::Stream) => RENDER_STREAM_CLASS,
        }
    }

    pub fn class_text(self, slot: Slot) -> &'static str {
        match (self, slot) {
            (Flow::Capture, Slot::Endpoint) => ENDPOINT_CLASS_TEXT,
            (Flow::Capture, Slot::Stream) => STREAM_CLASS_TEXT,
            (Flow::Render, Slot::Endpoint) => RENDER_ENDPOINT_CLASS_TEXT,
            (Flow::Render, Slot::Stream) => RENDER_STREAM_CLASS_TEXT,
        }
    }

    pub fn name(self, slot: Slot) -> &'static str {
        match (self, slot) {
            (Flow::Capture, Slot::Endpoint) => ENDPOINT_NAME,
            (Flow::Capture, Slot::Stream) => STREAM_NAME,
            (Flow::Render, Slot::Endpoint) => RENDER_ENDPOINT_NAME,
            (Flow::Render, Slot::Stream) => RENDER_STREAM_NAME,
        }
    }

    /// The effects an instance lists to Windows.
    pub fn effects(self) -> &'static [(u128, &'static str)] {
        match self {
            Flow::Capture => &EFFECTS,
            Flow::Render => &RENDER_EFFECTS,
        }
    }

    pub fn own_key(self) -> &'static str {
        match self {
            Flow::Capture => OWN_KEY,
            Flow::Render => RENDER_OWN_KEY,
        }
    }

    pub fn settings_key(self) -> &'static str {
        match self {
            Flow::Capture => SETTINGS_KEY,
            Flow::Render => RENDER_SETTINGS_KEY,
        }
    }

    pub fn status_key(self) -> &'static str {
        match self {
            Flow::Capture => STATUS_KEY,
            Flow::Render => RENDER_STATUS_KEY,
        }
    }

    pub fn backup_key(self) -> &'static str {
        match self {
            Flow::Capture => BACKUP_KEY,
            Flow::Render => RENDER_BACKUP_KEY,
        }
    }

    /// The endpoint ids' prefix: `{0.0.1.00000000}.` for microphones,
    /// `{0.0.0.00000000}.` for outputs.
    pub fn prefix(self) -> &'static str {
        match self {
            Flow::Capture => "{0.0.1.00000000}.",
            Flow::Render => "{0.0.0.00000000}.",
        }
    }

    /// The word the service uses.
    pub fn id(self) -> &'static str {
        match self {
            Flow::Capture => "capture",
            Flow::Render => "render",
        }
    }
}

/// What one instance of the plugin reports for its device, written to the
/// `Status` key from its own threads (never from the processing call), and read
/// by the service.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    /// The plugin's version (Candela's).
    pub plugin: String,
    /// The microphone's endpoint GUID, in braces.
    pub endpoint: String,
    pub slot: Slot,
    /// `initialized` (made and initialized for a stream, not locked yet),
    /// `processing` (locked: the effects run), `passthrough` (locked, but the
    /// sound passes untouched: see `error`), `bypassed` (an output's, locked,
    /// and its effects switched off: the sound passes untouched) or `stopped`
    /// (unlocked).
    pub state: String,
    /// The format of the last lock: its samples, `float32` (the only kind the
    /// plugin takes; "" from older builds), rate in Hz and channels.
    pub sample_format: String,
    pub rate: u32,
    pub channels: u32,
    /// The delay the plugin adds, the effects' own included, in milliseconds.
    pub latency_ms: f64,
    /// Blocks that went out unprocessed because the effects weren't ready in
    /// time (the plugin then passes the sound, at the same delay), or, on an
    /// output, because of a fault (passed untouched).
    pub fallbacks: u64,
    /// Blocks the processing call has had since the lock (0 from older builds):
    /// the setup's check waits for it to go up.
    pub blocks: u64,
    /// Instances of this slot locked on this device in the audio engine now
    /// (0 from older builds, and once stopped): 1 in the endpoint slot whatever
    /// the number of recording apps; in the stream slot one per app's stream
    /// that isn't raw.
    pub streams: u64,
    /// The noise remover: `off`, `light`, `strong`, `wrong_rate`, `not_built` or
    /// `failed`.
    pub noise: String,
    /// Locks since the engine loaded the plugin.
    pub locks: u64,
    /// When the last block passed through, in milliseconds since 1970 (0: none).
    pub last_block_ms: u64,
    /// When this was written, in milliseconds since 1970.
    pub written_ms: u64,
    /// The last problem, in words ("" for none).
    pub error: String,
    /// A microphone's loudest sample as it arrived, before any effect, since the
    /// last write, in dB below full scale (`None`: silence, an output, or an
    /// older build).
    pub input_peak_db: Option<f64>,
    /// The input gain a microphone's effects run now, in dB: the one set, or
    /// the automatic level's (`None`: an output, nothing processed yet, or an
    /// older build).
    pub input_gain_db: Option<f64>,
    /// A microphone's samples that arrived at full scale since the lock: the
    /// sound clipped before Candela had it (0 from older builds).
    pub clipped: u64,
    /// When the last of those arrived, in milliseconds since 1970 (0: none).
    pub clipped_ms: u64,
    /// The stream mix on a microphone (empty on an output, and from older builds).
    pub mix: MixStatus,
    /// Whether a microphone's noise removal really works (empty on an output,
    /// and from older builds).
    pub noise_health: NoiseHealth,
}

/// Whether a microphone's noise removal really works, as the plugin's watch
/// (`candela_micfx::NoiseWatch`) found it, and its restarts since the lock.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoiseHealth {
    /// `off`, `starting`, `working` or `not_working` (a `candela_micfx::Health`'s
    /// id); "" from older builds.
    pub state: String,
    /// Why it doesn't work: a `candela_micfx::Problem`'s id ("" for none).
    pub problem: String,
    /// Restarts of the noise remover or the effects since the lock.
    pub restarts: u64,
    /// The last restart: when, in milliseconds since 1970 (0: none), and the
    /// problem it was for (an id as above).
    pub restart_ms: u64,
    pub restart_problem: String,
}

/// The stream mix on a microphone (docs/protocols/windows-audio-mixes.md,
/// section 10.4), as the plugin's mix thread and processing call report it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MixStatus {
    /// Which way the plugin reached the service's ring (section 3.8.3):
    /// `session` (step 1: the service's ring in the user's session), `engine`
    /// (step 2: a ring the plugin made, opened by the service), `none` (neither:
    /// the microphone passes untouched; `error` says why), or "" (not tried).
    pub route: String,
    /// The last error opening or making the ring, Windows' code first.
    pub error: String,
    /// A mix is being added to the microphone now.
    pub mixing: bool,
    /// Processing calls that found too few mixed frames, and resynchronisations.
    pub underruns: u64,
    pub jumps: u64,
    /// The audio engine's token as the mix thread read it once (open question 6
    /// of the description): integrity level, AppContainer, restricted, user and
    /// enabled privileges, in words.
    pub engine: String,
}

impl Status {
    /// As written to the `Status` key.
    pub fn to_json(&self) -> String {
        json!({
            "format": STATUS_FORMAT,
            "version": STATUS_VERSION,
            "plugin": self.plugin,
            "endpoint": self.endpoint,
            "slot": self.slot.id(),
            "state": self.state,
            "sample_format": self.sample_format,
            "rate": self.rate,
            "channels": self.channels,
            "latency_ms": (self.latency_ms * 10.0).round() / 10.0,
            "fallbacks": self.fallbacks,
            "blocks": self.blocks,
            "streams": self.streams,
            "noise": self.noise,
            "locks": self.locks,
            "last_block_ms": self.last_block_ms,
            "written_ms": self.written_ms,
            "error": self.error,
            "input_peak_db": self.input_peak_db.map(|p| (p * 10.0).round() / 10.0),
            "input_gain_db": self.input_gain_db.map(|g| (g * 10.0).round() / 10.0),
            "clipped": self.clipped,
            "clipped_ms": self.clipped_ms,
            "mix": {
                "route": self.mix.route,
                "error": self.mix.error,
                "mixing": self.mix.mixing,
                "underruns": self.mix.underruns,
                "jumps": self.mix.jumps,
                "engine": self.mix.engine,
            },
            "noise_health": {
                "state": self.noise_health.state,
                "problem": self.noise_health.problem,
                "restarts": self.noise_health.restarts,
                "restart_ms": self.noise_health.restart_ms,
                "restart_problem": self.noise_health.restart_problem,
            },
        })
        .to_string()
    }

    /// Read back from the `Status` key; `None` for anything else. Text that
    /// doesn't fit is left out, not trusted.
    pub fn parse(text: &str) -> Option<Status> {
        if text.len() > MAX_SETTINGS_BYTES {
            return None;
        }
        let v: Value = serde_json::from_str(text).ok()?;
        if v.get("format")?.as_str()? != STATUS_FORMAT || v.get("version")?.as_u64()? != STATUS_VERSION {
            return None;
        }
        let text = |key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().chars().take(200).collect::<String>();
        let number = |key: &str| v.get(key).and_then(Value::as_u64).unwrap_or_default();
        Some(Status {
            plugin: text("plugin"),
            endpoint: text("endpoint"),
            slot: Slot::from_id(v.get("slot")?.as_str()?)?,
            state: text("state"),
            sample_format: text("sample_format"),
            rate: u32::try_from(number("rate")).unwrap_or_default(),
            channels: u32::try_from(number("channels")).unwrap_or_default(),
            latency_ms: v.get("latency_ms").and_then(Value::as_f64).filter(|l| l.is_finite()).unwrap_or_default(),
            fallbacks: number("fallbacks"),
            blocks: number("blocks"),
            streams: number("streams"),
            noise: text("noise"),
            locks: number("locks"),
            last_block_ms: number("last_block_ms"),
            written_ms: number("written_ms"),
            error: text("error"),
            input_peak_db: v.get("input_peak_db").and_then(Value::as_f64).filter(|p| p.is_finite()),
            input_gain_db: v.get("input_gain_db").and_then(Value::as_f64).filter(|g| g.is_finite()),
            clipped: number("clipped"),
            clipped_ms: number("clipped_ms"),
            mix: v.get("mix").map(mix_status).unwrap_or_default(),
            noise_health: v.get("noise_health").map(noise_health).unwrap_or_default(),
        })
    }
}

/// The stream mix's part of a status, read as untrusted as the rest.
fn mix_status(v: &Value) -> MixStatus {
    let text = |key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().chars().take(300).collect::<String>();
    let number = |key: &str| v.get(key).and_then(Value::as_u64).unwrap_or_default();
    MixStatus {
        route: text("route"),
        error: text("error"),
        mixing: v.get("mixing").and_then(Value::as_bool).unwrap_or_default(),
        underruns: number("underruns"),
        jumps: number("jumps"),
        engine: text("engine"),
    }
}

/// The noise removal's part of a status, read as untrusted as the rest: its
/// words are ids, so anything that isn't one is left out.
fn noise_health(v: &Value) -> NoiseHealth {
    let id = |key: &str| {
        let t = v.get(key).and_then(Value::as_str).unwrap_or_default();
        if t.len() <= 40 && t.chars().all(|c| c.is_ascii_lowercase() || c == '_') { t.to_string() } else { String::new() }
    };
    let number = |key: &str| v.get(key).and_then(Value::as_u64).unwrap_or_default();
    NoiseHealth {
        state: id("state"),
        problem: id("problem"),
        restarts: number("restarts"),
        restart_ms: number("restart_ms"),
        restart_problem: id("restart_problem"),
    }
}

/// A GUID in the registry's form: lower case, in braces.
pub fn guid_text(guid: u128) -> String {
    let b = guid.to_be_bytes();
    let hex = |range: std::ops::Range<usize>| b.get(range).unwrap_or_default().iter().map(|x| format!("{x:02x}")).collect::<String>();
    format!("{{{}-{}-{}-{}-{}}}", hex(0..4), hex(4..6), hex(6..8), hex(8..10), hex(10..16))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_class_ids_are_written_as_their_numbers() {
        for flow in Flow::BOTH {
            for slot in Slot::BOTH {
                assert_eq!(guid_text(flow.class(slot)), flow.class_text(slot));
                assert_eq!(Flow::of_class(flow.class(slot)), Some((flow, slot)));
                assert!(flow.name(slot).chars().count() <= 255);
            }
        }
        assert_eq!(Flow::of_class(0), None);
        let mut all: Vec<u128> = EFFECTS.iter().chain(&RENDER_EFFECTS).map(|e| e.0).collect();
        all.extend(Flow::BOTH.into_iter().flat_map(|f| Slot::BOTH.map(|s| f.class(s))));
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 13, "every id is Candela's own and different");
        // None is one of Windows' effect types (6f64adXX-8211-11e2-8c70-2c27d7f001fa).
        assert!(EFFECTS.iter().chain(&RENDER_EFFECTS).all(|e| !guid_text(e.0).ends_with("-8211-11e2-8c70-2c27d7f001fa}")));
        assert!(COPYRIGHT.chars().count() <= 255);
        // The names the render description gives (section 4.7), and its keys (4.8).
        assert_eq!(Flow::Render.name(Slot::Endpoint), "Candela playback effects (endpoint)");
        assert_eq!(Flow::Render.name(Slot::Stream), "Candela playback effects (stream)");
        assert_eq!(Flow::Render.settings_key(), r"SOFTWARE\Candela\RenderEffects\Settings");
        assert_eq!(Flow::Render.status_key(), r"SOFTWARE\Candela\RenderEffects\Status");
        assert_eq!(Flow::Render.backup_key(), r"SOFTWARE\Candela\RenderEffects\Backup");
        for flow in Flow::BOTH {
            for key in [flow.settings_key(), flow.status_key(), flow.backup_key()] {
                assert!(key.starts_with(&format!(r"{}\", flow.own_key())));
            }
        }
    }

    #[test]
    fn the_plugins_level_reads_back_from_its_mark() {
        assert_eq!(LEVEL_MARK, format!("{LEVEL_PREFIX}{PLUGIN_LEVEL:04};"), "raise PLUGIN_LEVEL and LEVEL_MARK together");
        let file = [b"MZ\0\0candela-apo-status\0".as_slice(), LEVEL_MARK.as_bytes(), b"\0rest"].concat();
        assert_eq!(level_in(&file), Some(PLUGIN_LEVEL));
        assert_eq!(level_in(b"MZ candela-apo-level:0012; x"), Some(12));
        // A plugin from before the level, and marks that aren't one.
        assert_eq!(level_in(b"MZ\0\0candela-apo-status\0"), None);
        assert_eq!(level_in(b"candela-apo-level:12;"), None);
        assert_eq!(level_in(b"candela-apo-level:00x2;candela-apo-level:0003;"), Some(3));
        assert_eq!(level_in(b""), None);
    }

    #[test]
    fn a_status_reads_back_as_written() {
        let status = Status {
            plugin: "0.1.19".into(),
            endpoint: "{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}".into(),
            slot: Slot::Endpoint,
            state: "processing".into(),
            sample_format: "float32".into(),
            rate: 48000,
            channels: 2,
            latency_ms: 54.04,
            fallbacks: 3,
            blocks: 1200,
            streams: 2,
            noise: "strong".into(),
            locks: 2,
            last_block_ms: 1_765_700_000_000,
            written_ms: 1_765_700_000_500,
            error: String::new(),
            input_peak_db: Some(-0.04),
            input_gain_db: Some(12.34),
            clipped: 480,
            clipped_ms: 1_765_699_999_000,
            mix: MixStatus {
                route: "session".into(),
                error: String::new(),
                mixing: true,
                underruns: 2,
                jumps: 1,
                engine: "integrity 0x4000; app container no; restricted no; user S-1-5-19; privileges ChangeNotify".into(),
            },
            noise_health: NoiseHealth {
                state: "not_working".into(),
                problem: "silent_output".into(),
                restarts: 2,
                restart_ms: 1_765_699_999_500,
                restart_problem: "silent_output".into(),
            },
        };
        let back = Status::parse(&status.to_json()).unwrap();
        assert_eq!(back, Status { latency_ms: 54.0, input_peak_db: Some(-0.0), input_gain_db: Some(12.3), ..status.clone() });
        let silent = Status { input_peak_db: None, ..status };
        assert_eq!(Status::parse(&silent.to_json()).unwrap().input_peak_db, None);
        assert_eq!(Status::parse("{}"), None);
        assert_eq!(Status::parse(r#"{"format":"candela-apo-status","version":2,"slot":"endpoint"}"#), None);
        assert_eq!(Status::parse("not json"), None);
        let odd = Status::parse(r#"{"format":"candela-apo-status","version":1,"slot":"stream","rate":-5,"latency_ms":"x"}"#).unwrap();
        assert_eq!((odd.slot, odd.rate, odd.latency_ms), (Slot::Stream, 0, 0.0));
        // An older build's status, without the format, the block count, the
        // input's meter and the mix.
        assert_eq!((odd.sample_format.as_str(), odd.blocks, odd.streams), ("", 0, 0));
        assert_eq!((odd.input_peak_db, odd.input_gain_db, odd.clipped, odd.clipped_ms), (None, None, 0, 0));
        assert_eq!(odd.mix, MixStatus::default());
        assert_eq!(odd.noise_health, NoiseHealth::default());
        // Words that aren't ids are left out.
        let wrong = Status::parse(r#"{"format":"candela-apo-status","version":1,"slot":"stream","noise_health":{"state":"<b>","restarts":3}}"#).unwrap();
        assert_eq!((wrong.noise_health.state.as_str(), wrong.noise_health.restarts), ("", 3));
    }
}
