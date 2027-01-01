//! Games with ASUS' Aura Ready Game SDK: the service answers them in the place of
//! ASUS' GameSDK service (`candela_games::aura` has the answers), on its fixed port.

use super::local::{Stand, Why, answers, runs};
use super::running_pids;
use candela_games::aura::film::{Film, Picture, Reel};
use candela_games::aura::{Aura, MAX_BODY, PORT};
use candela_games::chroma::ChromaHub;
use candela_games::chroma::served::{Reply, Sender};
use candela_games::files;
use candela_games::maker_games::MakerGames;
use candela_lcd::picture::{self, Limits};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The program of ASUS' GameSDK service, a part of Armoury Crate.
const PROGRAMS: &[&str] = &["GameSDK.exe"];
/// How long a picture shows that isn't a moving one.
const STILL: Duration = Duration::from_secs(1);
/// The largest picture read, and most pictures in it: they show on a few lights.
const LIMITS: Limits = Limits {
    max_bytes: 8 << 20,
    max_side: 4096,
    max_pixels: 4 << 20,
    max_gif_pixels: 2 << 20,
    max_frames: 500,
    still_side: 512,
    animation_side: 128,
    animation_pixels: 8 << 20,
};

pub(super) struct Asus {
    games: Aura,
    port: u16,
}

impl Asus {
    pub(super) fn new(hub: &Arc<ChromaHub>, makers: &Arc<MakerGames>) -> Self {
        let mut asus = Self::on_port(hub, PORT);
        asus.games = asus.games.with_register(Arc::clone(makers));
        asus
    }

    fn on_port(hub: &Arc<ChromaHub>, port: u16) -> Self {
        Self { games: Aura::new(Arc::clone(hub), Box::new(load)), port }
    }
}

/// Reads a game's moving picture, and the one for everything but keyboards that may be
/// beside it.
fn load(path: &str) -> Option<Film> {
    let main = read(Path::new(path))?;
    let (dir, name) = path.rsplit_once(['\\', '/'])?;
    let beside = format!("{dir}{}1Zone_{name}", &path[dir.len()..=dir.len()]);
    let rest = read(Path::new(&beside));
    Some(Film { keys: reel(&main, Film::KEYS), rest: reel(rest.as_ref().unwrap_or(&main), Film::REST) })
}

fn read(path: &Path) -> Option<picture::Picture> {
    let bytes = files::read_regular(path, LIMITS.max_bytes as u64).ok()?;
    picture::decode(&bytes, &LIMITS).ok()
}

fn reel(picture: &picture::Picture, (cols, rows): (u32, u32)) -> Reel {
    let small = picture.resized(cols, rows);
    let one = |i: usize| Picture {
        lasts: if small.is_animated() { small.delay(i) } else { STILL },
        pixels: small.frame_rgba(i).chunks_exact(4).map(|p| (candela_core::Rgb::new(p[0], p[1], p[2]), p[3])).collect(),
    };
    Reel { pictures: (0..small.frame_count()).map(one).collect() }
}

impl Stand for Asus {
    const NAME: &'static str = "ASUS";
    const MAX_BODY: usize = MAX_BODY;

    fn away(&self, own: Option<SocketAddr>) -> Option<Why> {
        if runs(PROGRAMS) {
            return Some(Why::new("maker", "ASUS' GameSDK service is running: games talk to it, not to Candela"));
        }
        // On Windows a second program may take a port that another one has for all
        // addresses, so look first.
        let taken = own.is_none() && answers(SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)));
        taken.then(|| self.taken())
    }

    fn listen(&self) -> Result<std::net::TcpListener, Why> {
        std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, self.port)).map_err(|e| match e.kind() {
            std::io::ErrorKind::AddrInUse => self.taken(),
            _ => Why::new("other", format!("cannot listen on 127.0.0.1:{}: {e}", self.port)),
        })
    }

    fn announce(&self, _own: SocketAddr) -> Result<(), Why> {
        Ok(())
    }

    fn answer(&self, method: &str, path: &str, body: &[u8], sender: &Sender) -> Reply {
        self.games.request(method, path, body, sender, Instant::now())
    }

    fn expire(&self) {
        let running = running_pids();
        self.games.expire(Instant::now(), |pid| running.as_ref().is_none_or(|r| r.contains(&pid)));
    }

    fn clear(&self) {
        self.games.clear();
    }

    fn playing(&self) -> usize {
        self.games.playing()
    }
}

impl Asus {
    fn taken(&self) -> Why {
        Why::new("taken", format!("another program already answers on port {}, ASUS' (its Aura software?); Candela leaves it alone", self.port))
    }
}

#[cfg(test)]
mod tests;
