//! A look at how many graphics handles (`D3DKMT_HANDLE`) the service has, once a minute
//! on Windows. A process can have 2^24 of them. A library that leaves one behind at
//! every call uses them up in hours or days, and from then on everything graphical in
//! the service fails until it is started again: NVIDIA's I²C calls did that, which run
//! in a process of their own since ([`candela_smbus::card_bus`]). The next one of the
//! kind is in the log long before it breaks anything, and the number is in the problem
//! report.

use candela_sensors::GRAPHICS_HANDLES_MAX;
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(60);
/// Said in the log from here on: a service in order has a few hundred.
const MANY: u32 = GRAPHICS_HANDLES_MAX / 4;

/// Says it once.
#[derive(Default)]
struct Watch {
    said: bool,
}

impl Watch {
    /// Whether to warn: the first time there are many.
    fn look(&mut self, handles: u32) -> bool {
        let warn = handles >= MANY && !self.said;
        self.said |= warn;
        warn
    }
}

/// Starts looking (nothing where the system has no such handles).
pub fn watch() {
    if !cfg!(windows) {
        return;
    }
    let spawned = std::thread::Builder::new().name("graphics-handles".into()).spawn(|| {
        let mut watch = Watch::default();
        loop {
            std::thread::sleep(EVERY);
            if let Some(n) = candela_sensors::graphics_handles()
                && watch.look(n)
            {
                tracing::warn!(
                    "Candela has {n} graphics handles open, of {GRAPHICS_HANDLES_MAX} a program can have: something \
                     leaves them behind. Before they run out, restart Candela; please report this (Settings, Expert, \
                     Problem report)."
                );
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("the graphics handles aren't watched: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_warns_once_at_a_quarter() {
        let mut watch = Watch::default();
        assert_eq!(MANY, 4_194_304);
        assert!(!watch.look(300));
        assert!(!watch.look(MANY - 1));
        assert!(watch.look(MANY));
        assert!(!watch.look(MANY + 100_000));
    }
}
