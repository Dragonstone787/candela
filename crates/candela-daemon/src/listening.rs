//! Where the website listens when the address saved in the settings ("Website
//! address", `bind`) can't be had at the start: a typing error, an address this PC
//! doesn't have (yet: Wi-Fi after the sign-in, another one from the router), or a port
//! another program holds. Candela then listens on this PC only (`127.0.0.1`, the same
//! port, else the next free ones) and runs everything else, and the page and the tray
//! say so. It doesn't look for the chosen address again: the next start does.
//! An address given with `--bind` stays strict.

use crate::language::{Lang, Text};
use serde_json::{Value, json};
use std::net::{SocketAddr, TcpListener};
use std::sync::OnceLock;
use std::time::Instant;

/// The address that couldn't be had, why, and where Candela listens instead.
#[derive(Clone, Debug)]
pub struct Fallback {
    pub wanted: String,
    pub why: String,
    pub on: SocketAddr,
    at: Instant,
}

/// The port of the default address (`127.0.0.1:7733`), for an address without one.
const DEFAULT_PORT: u16 = 7733;

/// This run's, when it had to.
static FALLBACK: OnceLock<Fallback> = OnceLock::new();

/// Listens at `bind`, as [`crate::instance::listen`] does; when `saved` (the address
/// comes from the settings, not `--bind`) and it can't be had, on `127.0.0.1` with
/// the same port or the next free ones.
pub fn listen(bind: &str, strict: bool, saved: bool) -> anyhow::Result<(TcpListener, Option<Fallback>)> {
    let e = match crate::instance::listen(bind, strict) {
        Ok(listener) => return Ok((listener, None)),
        Err(e) if !saved => return Err(e),
        Err(e) => e,
    };
    let port = bind.parse::<SocketAddr>().map_or(DEFAULT_PORT, |a| a.port());
    let listener = crate::instance::listen(&format!("127.0.0.1:{port}"), false)?;
    let fallback = Fallback { wanted: bind.to_string(), why: format!("{e:#}"), on: listener.local_addr()?, at: Instant::now() };
    tracing::warn!(
        "the website address {:?} can't be used ({:?}): Candela listens on {:?} instead, on this PC only",
        fallback.wanted,
        fallback.why,
        fallback.on
    );
    Ok((listener, Some(fallback)))
}

/// Keeps this run's fallback for [`status`] and [`notices`].
pub fn remember(fallback: Option<Fallback>) {
    if let Some(f) = fallback {
        let _ = FALLBACK.set(f);
    }
}

/// For `/api/status` (`listening`): `null`, or the address that couldn't be had, why,
/// and where Candela listens instead.
pub fn status() -> Value {
    FALLBACK.get().map_or(Value::Null, |f| json!({ "wanted": f.wanted, "why": f.why, "on": f.on.to_string() }))
}

const TITLE: Text = [
    "Candela listens on this PC only",
    "Candela ist nur auf diesem PC erreichbar",
    "Candela n’écoute que sur ce PC",
    "Candela solo escucha en este PC",
    "O Candela só escuta neste PC",
];
const TEXT: Text = [
    "The website address {wanted} can’t be used now. Fans, lights and alerts run as usual.",
    "Die Website-Adresse {wanted} geht gerade nicht. Lüfter, Licht und Alarme laufen wie gewohnt.",
    "L’adresse du site {wanted} n’est pas utilisable pour l’instant. Ventilateurs, éclairage et alertes fonctionnent normalement.",
    "La dirección del sitio {wanted} no se puede usar ahora. Ventiladores, luces y alertas funcionan como siempre.",
    "O endereço do site {wanted} não pode ser usado agora. Ventoinhas, luzes e alertas funcionam normalmente.",
];

/// The tray's notice of it (`notices` in `/api/status`), in `lang`.
pub fn notices(lang: Lang) -> Vec<Value> {
    FALLBACK.get().map_or_else(Vec::new, |f| vec![notice(f, lang)])
}

fn notice(f: &Fallback, lang: Lang) -> Value {
    json!({
        "id": "listening:this-pc",
        "title": lang.of_text(&TITLE),
        "text": lang.say(&TEXT, &[("wanted", &f.wanted)]),
        "page": "#/settings/connections/bind",
        "since_s": f.at.elapsed().as_secs(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A saved address this PC can't have: this PC only, on the same port when it is free.
    /// The same from `--bind` stays an error.
    #[test]
    fn a_saved_address_that_cant_be_had_gives_way_to_this_pc() {
        let taken = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = taken.local_addr().unwrap().port();
        let wanted = format!("127.0.0.1:{port}");
        assert!(listen(&wanted, true, false).is_err(), "--bind is strict");
        let (listener, fallback) = listen(&wanted, true, true).unwrap();
        let f = fallback.unwrap();
        let on = listener.local_addr().unwrap();
        assert!(on.ip().is_loopback() && on.port() > port && on == f.on, "{on}");
        assert_eq!(f.wanted, wanted);
        // 192.0.2.0/24 is no address of any PC.
        let (listener, fallback) = listen("192.0.2.9:0", true, true).unwrap();
        assert!(listener.local_addr().unwrap().ip().is_loopback() && fallback.is_some());
        let n = notice(&fallback.unwrap(), Lang::De);
        assert!(n["text"].as_str().unwrap().contains("192.0.2.9:0") && n["page"] == "#/settings/connections/bind", "{n}");
        // One that can be had: no fallback.
        let (_, none) = listen("127.0.0.1:0", true, true).unwrap();
        assert!(none.is_none());
    }
}
