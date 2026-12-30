//! Keeps a capture running exactly while the scene needs one.

use crate::capture::{Capture, CaptureConfig, CaptureSource, CaptureState, CaptureStatus};
use candela_core::ScreenFrame;
use candela_core::screen::ScreenTarget;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

fn d_true() -> bool {
    true
}
fn d_max_fps() -> u32 {
    30
}

/// The `screen` settings: `{"enabled": true, "max_fps": 30}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenSettings {
    /// Allow screen capture at all. When off, screen-ambience layers hold their
    /// colours, then fade out.
    #[serde(default = "d_true")]
    pub enabled: bool,
    /// Most captured frames per second, 1..=60.
    #[serde(default = "d_max_fps")]
    pub max_fps: u32,
}

impl Default for ScreenSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_fps: d_max_fps(),
        }
    }
}

impl ScreenSettings {
    /// `max_fps` limited to 1..=60.
    pub fn fps(&self) -> f32 {
        self.max_fps.clamp(1, 60) as f32
    }
}

/// Starts, switches and stops the capture as the scene requires.
///
/// Call [`CaptureController::update`] once per render frame with
/// [`Engine::screen_request`](candela_core::Engine::screen_request) and pass the
/// result to [`Engine::set_screen_frame`](candela_core::Engine::set_screen_frame).
/// Nothing here blocks: starting spawns a thread, stopping only signals it.
pub struct CaptureController {
    settings: ScreenSettings,
    source: CaptureSource,
    capture: Option<Capture>,
}

impl CaptureController {
    /// Captures with the platform's native backend.
    pub fn new(settings: ScreenSettings) -> Self {
        Self::with_source(settings, CaptureSource::Native)
    }

    /// Captures from `source`, for example a [`TestPattern`](crate::TestPattern) in
    /// demo mode on platforms without a native backend.
    pub fn with_source(settings: ScreenSettings, source: CaptureSource) -> Self {
        Self {
            settings,
            source,
            capture: None,
        }
    }

    pub fn settings(&self) -> &ScreenSettings {
        &self.settings
    }

    /// Applies new settings from the next [`CaptureController::update`]: another
    /// frame rate restarts the capture, `enabled: false` stops it.
    pub fn set_settings(&mut self, settings: ScreenSettings) {
        self.settings = settings;
    }

    /// Where pictures come from. Clone it to list its monitors without holding
    /// the controller ([`CaptureSource::monitors`]).
    pub fn source(&self) -> &CaptureSource {
        &self.source
    }

    /// Switches the picture source; a running capture restarts.
    pub fn set_source(&mut self, source: CaptureSource) {
        self.source = source;
        self.capture = None;
    }

    /// `wanted` is the monitor the scene needs (`None`: no capture). Returns the
    /// latest picture, `None` while there is none.
    pub fn update(&mut self, wanted: Option<&ScreenTarget>) -> Option<Arc<ScreenFrame>> {
        let wanted = wanted.filter(|_| self.settings.enabled);
        let fps = self.settings.fps();
        let keep = matches!(
            (&self.capture, wanted),
            (Some(c), Some(target)) if c.target() == target && c.max_fps() == fps
        );
        if !keep {
            // Dropping the old capture stops it without waiting.
            self.capture = wanted.map(|target| {
                Capture::start(CaptureConfig {
                    target: target.clone(),
                    max_fps: fps,
                    source: self.source.clone(),
                })
            });
        }
        self.capture.as_ref().and_then(Capture::frame)
    }

    /// The `capture` object for `GET /api/screens`.
    pub fn status(&self) -> CaptureStatus {
        match &self.capture {
            Some(c) => c.status(),
            None if matches!(self.source, CaptureSource::Native) && !crate::native_supported() => {
                CaptureStatus {
                    state: CaptureState::Unsupported,
                    ..CaptureStatus::idle()
                }
            }
            None => CaptureStatus::idle(),
        }
    }

    /// Stops the capture and waits for its thread, for shutting down.
    pub fn shutdown(&mut self) {
        if let Some(capture) = self.capture.take() {
            capture.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TestPattern;
    use std::time::{Duration, Instant};

    #[test]
    fn settings_json_and_defaults() {
        let s: ScreenSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, ScreenSettings::default());
        assert_eq!(
            serde_json::to_value(&s).unwrap(),
            serde_json::json!({ "enabled": true, "max_fps": 30 })
        );
        let fast = ScreenSettings {
            max_fps: 500,
            ..s.clone()
        };
        assert_eq!(fast.fps(), 60.0);
        assert_eq!(ScreenSettings { max_fps: 0, ..s }.fps(), 1.0);
    }

    #[test]
    fn capture_runs_only_while_wanted_and_allowed() {
        let source = CaptureSource::TestPattern(TestPattern {
            width: 64,
            height: 36,
            ..TestPattern::edges()
        });
        let mut c = CaptureController::with_source(ScreenSettings::default(), source);
        assert_eq!(c.source().monitors()[0].name, "Test pattern");
        assert!(c.update(None).is_none());
        assert_eq!(c.status(), CaptureStatus::idle());

        let deadline = Instant::now() + Duration::from_secs(30);
        let zero = ScreenTarget::from(0);
        while c.update(Some(&zero)).is_none() {
            assert!(Instant::now() < deadline, "no picture");
            std::thread::sleep(Duration::from_millis(5));
        }
        let status = c.status();
        assert_eq!((status.active, status.screen), (true, Some(0)));
        assert_eq!(status.state, CaptureState::Ok);

        // Another screen restarts the capture on that screen.
        c.update(Some(&1.into()));
        assert_eq!(c.status().screen, Some(1));

        // Disabled in the settings: no capture even though the scene wants one.
        c.set_settings(ScreenSettings {
            enabled: false,
            max_fps: 30,
        });
        assert!(c.update(Some(&1.into())).is_none());
        assert_eq!(c.status().state, CaptureState::Idle);

        c.set_settings(ScreenSettings::default());
        c.update(Some(&zero));
        assert!(c.status().active);
        c.update(None);
        assert_eq!(c.status(), CaptureStatus::idle());
        c.shutdown();
    }
}
