//! The effects behind the pipe: one `candela_micfx::Engine` per channel (up to
//! two), and the settings the service writes for the microphone.

use crate::ids::MAX_SETTINGS_BYTES;
use crate::pipe::Effects;
use candela_micfx::{Engine, NoiseMode, NoiseStatus, Settings};

impl Effects for Engine {
    fn process(&mut self, samples: &mut [f32]) {
        Engine::process(self, samples);
    }
}

/// The settings in the service's value for the microphone with endpoint GUID
/// `endpoint` (in braces): `candela_micfx::file`'s text, read as untrusted (any
/// signed-in user may write the key), its numbers checked into their limits by
/// `file::parse`. A microphone whose effects are off gets [`Settings::off`]: the
/// sound passes, at the same delay.
pub fn settings_from(text: &str, endpoint: &str) -> Result<Settings, String> {
    if text.len() > MAX_SETTINGS_BYTES {
        return Err(format!("the settings are too long ({} bytes)", text.len()));
    }
    let file = candela_micfx::file::parse(text)?;
    if !file.device.to_ascii_lowercase().ends_with(&endpoint.to_ascii_lowercase()) {
        return Err("the settings name another microphone".to_string());
    }
    Ok(if file.enabled { file.settings } else { Settings::off() })
}

/// The noise remover's state, in the status's words.
pub fn noise_word(status: NoiseStatus) -> &'static str {
    match status {
        NoiseStatus::Off | NoiseStatus::Running(NoiseMode::Off) => "off",
        NoiseStatus::Running(NoiseMode::Light) => "light",
        NoiseStatus::Running(NoiseMode::Strong) => "strong",
        NoiseStatus::WrongRate => "wrong_rate",
        NoiseStatus::NotBuilt => "not_built",
        NoiseStatus::Failed => "failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipe::{Layout, Step, pipe};
    use candela_micfx::Preset;

    const ENDPOINT: &str = "{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}";
    const ID: &str = "{0.0.1.00000000}.{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}";

    #[test]
    fn the_services_settings_are_read_for_their_microphone_only() {
        let broadcast = Preset::Broadcast.settings();
        let text = candela_micfx::file::render(ID, "Wave:3", true, &broadcast);
        assert_eq!(settings_from(&text, ENDPOINT), Ok(broadcast));
        assert_eq!(settings_from(&text, &ENDPOINT.to_ascii_uppercase()), Ok(broadcast), "GUIDs ignore case");
        let off = candela_micfx::file::render(ID, "Wave:3", false, &broadcast);
        assert_eq!(settings_from(&off, ENDPOINT), Ok(Settings::off()));
        assert!(settings_from(&text, "{7f3b2c10-5d4e-4a96-8b1c-9e0d2f4a6c83}").is_err());
        assert!(settings_from("{\"format\":\"something else\"}", ENDPOINT).is_err());
        assert!(settings_from(&" ".repeat(MAX_SETTINGS_BYTES + 1), ENDPOINT).is_err());
        assert!(settings_from("", ENDPOINT).is_err());
    }

    #[test]
    fn the_real_effects_run_through_the_pipe_at_the_reported_delay() {
        let rate = 48000;
        let (mut engine, mut handle) = Engine::new(rate, &Settings::off()).unwrap();
        handle.set(&Preset::Broadcast.settings());
        let layout = Layout { rate, channels: 1, max_frames: 480, engine_latency: Engine::latency_at(rate) };
        let (mut front, mut back) = pipe(layout);
        let mut effects = [engine];
        let mut loud = 0.0f32;
        for round in 0..200u64 {
            let mut b: Vec<f32> = (0..480).map(|f| ((round * 480 + f) as f32 * 0.05).sin() * 0.3).collect();
            let allocated = crate::counting::counted(|| front.run(&mut b));
            assert_eq!(allocated, 0);
            assert!(b.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
            loud = loud.max(b.iter().fold(0.0, |m, v| m.max(v.abs())));
            while let Step::Worked(_) = back.step(&mut effects) {}
        }
        assert!(loud > 0.01, "the sound comes through");
        assert_eq!(front.shared().fallbacks.load(std::sync::atomic::Ordering::Relaxed), 0);
        engine = std::mem::replace(&mut effects[0], Engine::new(rate, &Settings::off()).unwrap().0);
        assert_eq!(engine.latency(), layout.engine_latency);
        // The test's chain has no noise remover (the dev-dependency's features),
        // unless the effects crate's own features are on in the same build
        // (`--all-features`): then Broadcast's DeepFilterNet runs.
        let word = noise_word(handle.status().noise);
        assert!(word == "not_built" || word == "strong", "{word}");
    }
}
