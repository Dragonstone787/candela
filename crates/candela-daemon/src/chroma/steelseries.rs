//! Games with SteelSeries' GameSense: the service answers them in SteelSeries GG's
//! place (`candela_games::gamesense` has the answers). Games find the server by a file
//! in Windows' folder for all users' programs, which holds its address. SteelSeries GG
//! writes the same file, so Candela writes it only while GG doesn't run, and takes it
//! away again.

use super::lock;
use super::local::{Stand, Why, answers, runs};
use candela_games::chroma::ChromaHub;
use candela_games::chroma::served::{Reply, Sender};
use candela_games::files;
use candela_games::maker_games::MakerGames;
use candela_games::gamesense::{GameSense, MAX_BODY, announced, announcement};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// SteelSeries' software: today's, its lighting part, and the one before it.
const PROGRAMS: &[&str] = &["SteelSeriesGG.exe", "SteelSeriesEngine.exe", "SteelSeriesEngine3.exe"];
/// The largest file of an address read, in bytes.
const MAX_FILE: u64 = 64 * 1024;

pub(super) struct SteelSeries {
    games: GameSense,
    /// The file by which games find the server; `None` where there is no place for it.
    file: Option<PathBuf>,
    /// The address Candela wrote into it.
    own: Mutex<Option<SocketAddr>>,
    /// Its folder is Candela's own.
    made_folder: AtomicBool,
}

impl SteelSeries {
    pub(super) fn new(hub: &Arc<ChromaHub>, makers: &Arc<MakerGames>) -> Self {
        let mut s = Self::with_file(hub, place());
        s.games = s.games.with_register(Arc::clone(makers));
        s
    }

    fn with_file(hub: &Arc<ChromaHub>, file: Option<PathBuf>) -> Self {
        Self { games: GameSense::new(Arc::clone(hub)), file, own: Mutex::default(), made_folder: AtomicBool::new(false) }
    }

    /// The address in the file, if there is one.
    fn announced(&self) -> Option<SocketAddr> {
        announced(&files::read_text(self.file.as_ref()?, MAX_FILE).ok()?)
    }
}

/// Where SteelSeries' documentation has games look.
fn place() -> Option<PathBuf> {
    let programs = if cfg!(windows) { std::env::var_os("PROGRAMDATA") } else { None };
    Some(PathBuf::from(programs.filter(|p| !p.is_empty())?).join("SteelSeries").join("SteelSeries Engine 3").join("coreProps.json"))
}

impl Stand for SteelSeries {
    const NAME: &'static str = "SteelSeries";
    const MAX_BODY: usize = MAX_BODY;

    fn away(&self, own: Option<SocketAddr>) -> Option<Why> {
        if self.file.is_none() {
            return Some(Why::new("windows", "Games with SteelSeries' GameSense reach Candela only on Windows"));
        }
        if runs(PROGRAMS) {
            return Some(Why::new("maker", "SteelSeries GG is running: games talk to it, not to Candela"));
        }
        let theirs = self.announced().filter(|a| Some(*a) != own && answers(*a));
        theirs.map(|a| Why::new("taken", format!("Another program already answers games in SteelSeries GG's place, on {a}: Candela leaves it alone")))
    }

    fn listen(&self) -> Result<std::net::TcpListener, Why> {
        // Any free port: the file says which.
        std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| Why::new("other", format!("cannot listen for games: {e}")))
    }

    fn announce(&self, own: SocketAddr) -> Result<(), Why> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        if self.announced() == Some(own) {
            return Ok(());
        }
        if file.parent().is_some_and(|dir| !dir.exists()) {
            self.made_folder.store(true, Ordering::Relaxed);
        }
        *lock(&self.own) = Some(own);
        files::write(file, announcement(own).as_bytes())
            .map_err(|e| Why::new("other", format!("cannot write {}, by which games find Candela: {e}", file.display())))
    }

    fn withdraw(&self) {
        let Some(file) = &self.file else {
            return;
        };
        // SteelSeries' own, or another program's, stays.
        let ours = lock(&self.own).take();
        if ours.is_none() || self.announced() != ours {
            return;
        }
        if let Err(e) = files::remove(file) {
            tracing::warn!("cannot remove {}: {e}", file.display());
        }
        if self.made_folder.swap(false, Ordering::Relaxed) {
            // Both folders, as far as they are empty.
            for dir in file.ancestors().skip(1).take(2) {
                let _ = files::in_place(dir, |dir| std::fs::remove_dir(dir));
            }
        }
    }

    fn answer(&self, method: &str, path: &str, body: &[u8], sender: &Sender) -> Reply {
        self.games.request(method, path, body, sender, Instant::now())
    }

    fn expire(&self) {
        self.games.expire(Instant::now());
    }

    fn clear(&self) {
        self.games.clear();
    }

    fn playing(&self) -> usize {
        self.games.playing()
    }
}

#[cfg(test)]
mod tests;
