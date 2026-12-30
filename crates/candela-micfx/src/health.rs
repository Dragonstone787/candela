//! What the effects' watch over noise removal finds (`engine::NoiseWatch`, with
//! the `engine` feature), in words the service can show without the engine:
//! where noise removal stands ([`Health`]), why it doesn't work ([`Problem`])
//! and the restarts made for it ([`Restart`]).

/// Where noise removal stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    /// Off in the settings.
    Off,
    /// On, and its remover is ready or warming up; it runs once sound comes.
    Starting,
    /// On, and its remover runs on the sound.
    Working,
    /// On, but it doesn't remove noise ([`NoiseReport::problem`] says why).
    NotWorking,
}

impl Health {
    pub fn id(self) -> &'static str {
        match self {
            Health::Off => "off",
            Health::Starting => "starting",
            Health::Working => "working",
            Health::NotWorking => "not_working",
        }
    }

    pub fn from_id(id: &str) -> Option<Health> {
        [Health::Off, Health::Starting, Health::Working, Health::NotWorking].into_iter().find(|h| h.id() == id)
    }
}

/// Why noise removal that is on doesn't work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// This build has no such remover.
    NotBuilt,
    /// The removers run at 48 kHz only.
    WrongRate,
    /// The remover's model didn't load.
    LoadFailed,
    /// The remover the settings ask for was never made.
    NotLoaded,
    /// The remover was ready but didn't run on the sound.
    NotCalled,
    /// The remover's output wasn't numbers.
    NotANumber,
    /// The remover put out silence while the microphone had sound.
    SilentOutput,
    /// The engine got no sound while the host said sound came.
    NoAudio,
    /// A host's: the effects failed (a panic, or a sample that wasn't a number
    /// left the chain) and the host passed the sound untouched.
    EffectsFailed,
}

impl Problem {
    pub const ALL: [Problem; 9] = [
        Problem::NotBuilt,
        Problem::WrongRate,
        Problem::LoadFailed,
        Problem::NotLoaded,
        Problem::NotCalled,
        Problem::NotANumber,
        Problem::SilentOutput,
        Problem::NoAudio,
        Problem::EffectsFailed,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Problem::NotBuilt => "not_built",
            Problem::WrongRate => "wrong_rate",
            Problem::LoadFailed => "load_failed",
            Problem::NotLoaded => "not_loaded",
            Problem::NotCalled => "not_called",
            Problem::NotANumber => "not_a_number",
            Problem::SilentOutput => "silent_output",
            Problem::NoAudio => "no_audio",
            Problem::EffectsFailed => "effects_failed",
        }
    }

    pub fn from_id(id: &str) -> Option<Problem> {
        Problem::ALL.into_iter().find(|p| p.id() == id)
    }

    /// In plain words, for the effects window.
    pub fn words(self) -> &'static str {
        match self {
            Problem::NotBuilt => "This build of Candela's audio plugin has no such noise remover",
            Problem::WrongRate => {
                "Noise removal runs at 48 kHz only, and this microphone runs at another rate: set it to 48000 Hz in \
                 Windows' sound settings (the microphone's Properties, Advanced)"
            }
            Problem::LoadFailed => "The noise remover's model didn't load",
            Problem::NotLoaded => "The noise remover the settings ask for wasn't made",
            Problem::NotCalled => "The noise remover was ready but didn't run on the sound",
            Problem::NotANumber => "The noise remover put out broken sound, so it was taken out",
            Problem::SilentOutput => "The noise remover put out silence while the microphone had sound, so it was taken out",
            Problem::NoAudio => "The effects stopped getting the microphone's sound while an app recorded it",
            Problem::EffectsFailed => "The effects failed and the microphone's sound passed untouched",
        }
    }

    /// Whether a restart can fix it.
    pub fn restartable(self) -> bool {
        !matches!(self, Problem::NotBuilt | Problem::WrongRate)
    }
}

/// A restart the watch made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Restart {
    /// When, as the host's clock gave it (milliseconds since 1970 in the
    /// plugin).
    pub at_ms: u64,
    pub problem: Problem,
}

/// What the watch found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoiseReport {
    pub health: Health,
    /// Why it doesn't work ([`Health::NotWorking`]).
    pub problem: Option<Problem>,
    /// Restarts since the watch began (the host's lock, in the plugin).
    pub restarts: u32,
    pub last_restart: Option<Restart>,
}

/// What the host should do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    /// The watch made a new remover and handed it to the engine.
    RebuiltRemover,
    /// The host should make a new engine with the same settings (and tell the
    /// watch, `NoiseWatch::engine_replaced`).
    RebuildEngine,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_problem_has_an_id_and_words() {
        for p in Problem::ALL {
            assert_eq!(Problem::from_id(p.id()), Some(p));
            assert!(p.words().len() > 20 && !p.words().ends_with('.'));
        }
        for h in [Health::Off, Health::Starting, Health::Working, Health::NotWorking] {
            assert_eq!(Health::from_id(h.id()), Some(h));
        }
    }
}
