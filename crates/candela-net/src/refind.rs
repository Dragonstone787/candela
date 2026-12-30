//! A light that got another address (a new DHCP lease) is found again by its id.

use crate::light::{NetKind, NetLight};
use crate::{Found, SERVICES, found, govee, lifx, mdns, read, twinkly, wiz, yeelight};
use std::time::Duration;

/// Starts in a row that fail before the network is searched for the light.
const AFTER: u32 = 5;
/// How long that search listens.
const WAIT: Duration = Duration::from_secs(2);

type Search = dyn Fn(NetKind) -> Vec<Found> + Send;

/// Counts a light's failed starts and searches for it once: a light that is just
/// off isn't searched for again until it has run.
pub(crate) struct Refind {
    starts: u32,
    search: Box<Search>,
    /// Where lights of its kind answer that only its token could tell apart.
    maybe: Vec<String>,
}

impl Refind {
    pub fn new() -> Self {
        Self::with(search)
    }

    pub fn with(search: impl Fn(NetKind) -> Vec<Found> + Send + 'static) -> Self {
        Self {
            starts: 0,
            search: Box::new(search),
            maybe: Vec::new(),
        }
    }

    /// A start begins. After [`AFTER`] failed ones the light is searched for; true:
    /// it answers at another address, which `light` has now.
    pub fn starting(&mut self, light: &mut NetLight) -> bool {
        self.starts = self.starts.saturating_add(1);
        if self.starts != AFTER + 1 {
            return false;
        }
        let found = (self.search)(light.kind);
        if light.token.is_some() {
            self.maybe = found
                .iter()
                .filter(|f| f.id.is_none() && f.host != light.host)
                .map(|f| f.host.clone())
                .collect();
        }
        let Some((host, port)) = locate(light, found) else {
            return false;
        };
        tracing::info!("{:?} moved from {:?} to {host:?}", light.name, light.host);
        light.host = host;
        light.port = port;
        true
    }

    /// The light runs.
    pub fn started(&mut self) {
        self.starts = 0;
        self.maybe.clear();
    }

    /// For the error of a light that doesn't answer: where it may be now, for the
    /// user to decide.
    pub fn hint(&self) -> String {
        if self.maybe.is_empty() {
            return String::new();
        }
        format!(
            "; one like it answers at {:?}: if it is this light, add it again with that address",
            self.maybe.join(", ")
        )
    }
}

/// Lights of `kind` that answer now.
fn search(kind: NetKind) -> Vec<Found> {
    match SERVICES.iter().find(|(k, _)| *k == kind) {
        Some((_, service)) => mdns::browse(service, WAIT, mdns::Target::default())
            .iter()
            .map(|i| found(kind, i))
            .collect(),
        None if kind == NetKind::Lifx => lifx::discover(WAIT).found,
        None if kind == NetKind::Twinkly => twinkly::discover(WAIT).found,
        None if kind == NetKind::Yeelight => yeelight::discover(WAIT).found,
        None if kind == NetKind::Wiz => wiz::discover(WAIT).found,
        None => govee::discover(WAIT)
            .unwrap_or_default()
            .into_iter()
            .map(govee::found)
            .collect(),
    }
}

/// Where `light` is among `found`, when that isn't where it was. Kinds whose search
/// doesn't tell the id are asked for it, but only those without a token (Elgato): any
/// program on the network can announce a light, and a Nanoleaf's token would go to it
/// in plain text. (A Hue bridge's id can be announced falsely too, but its key only
/// goes to the bridge whose certificate Candela knows.)
fn locate(light: &NetLight, found: Vec<Found>) -> Option<(String, Option<u16>)> {
    found
        .into_iter()
        .map(|f| {
            // Their own searches never name a port.
            let port = if matches!(
                light.kind,
                NetKind::Govee | NetKind::Lifx | NetKind::Twinkly | NetKind::Wiz
            ) {
                light.port
            } else {
                f.port
            };
            (f.host, port, f.id)
        })
        .filter(|(host, port, _)| (host, port) != (&light.host, &light.port))
        .find(|(host, port, id)| match id {
            Some(id) => *id == light.id,
            None if light.token.is_some() => false,
            None => read(light.kind, host, *port, None)
                .is_ok_and(|l| l.id == light.id),
        })
        .map(|(host, port, _)| (host, port))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Layout;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn light() -> NetLight {
        NetLight {
            id: "wled:aabbcc".into(),
            kind: NetKind::Wled,
            host: "192.0.2.10".into(),
            port: None,
            name: "Desk".into(),
            model: String::new(),
            firmware: None,
            token: None,
            layout: Layout::default(),
            hue: None,
        }
    }

    fn at(host: &str, id: &str) -> Found {
        Found {
            kind: NetKind::Wled,
            host: host.into(),
            port: None,
            name: "Desk".into(),
            model: String::new(),
            id: Some(id.into()),
        }
    }

    #[test]
    fn a_light_that_is_off_is_searched_for_once() {
        let searches = Arc::new(AtomicU32::new(0));
        let n = Arc::clone(&searches);
        // Another light, and this one still where it was.
        let mut r = Refind::with(move |_| {
            n.fetch_add(1, Ordering::SeqCst);
            vec![
                at("192.0.2.11", "wled:other"),
                at("192.0.2.10", "wled:aabbcc"),
            ]
        });
        let mut l = light();
        for _ in 0..AFTER {
            assert!(!r.starting(&mut l));
        }
        assert_eq!(searches.load(Ordering::SeqCst), 0);
        for _ in 0..50 {
            assert!(!r.starting(&mut l));
        }
        assert_eq!(searches.load(Ordering::SeqCst), 1);
        assert_eq!(l, light());
        // It ran again since: a new run of failures searches again.
        r.started();
        for _ in 0..50 {
            r.starting(&mut l);
        }
        assert_eq!(searches.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_light_that_moved_is_found_by_its_id() {
        let mut r = Refind::with(|_| {
            vec![
                at("192.0.2.11", "wled:other"),
                at("192.0.2.12", "wled:aabbcc"),
            ]
        });
        let mut l = light();
        for _ in 0..AFTER {
            assert!(!r.starting(&mut l));
        }
        assert!(r.starting(&mut l));
        assert_eq!(l.host, "192.0.2.12");
    }
}
