//! The server's side of Corsair's pipes.
//!
//! A game's library opens three pipes with fixed names (bootstrap) and greets with its
//! process id. The server makes three pipes for that game alone, answers with their
//! name, and serves the game's requests there, one reply each, until the game closes
//! them. What a game sets goes to the [`ChromaHub`]; a game that is gone leaves it.

use super::super::lock;
use super::Status;
use candela_core::LightingSdk;
use candela_games::chroma::{ChromaHub, GameApp, wire::clip};
use candela_games::corsair::{BOOTSTRAP, CALLBACK, IN, KeyboardLayout, Look, OUT, Says, Session, session_name, wire};
use candela_games::maker_games::{Maker, MakerGames, Said, Who};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::{JoinHandle, JoinSet};

/// Most games served at once.
pub(super) const MAX_GAMES: usize = 16;
/// Most connections kept that wait for a game's greeting, or only have to stay open.
const MAX_HELD: usize = 64;
/// Requests Candela doesn't know that are logged, per game.
const LOGGED_UNKNOWN: usize = 10;
/// Names of states and events that are logged, per game, each once. Far Cry 6 has 50.
const LOGGED_NAMES: usize = 100;

pub(super) const ICUE_RUNS: &str = "Corsair iCUE is running: games talk to it, not to Candela";
pub(super) const TAKEN: &str =
    "Another program already answers games in Corsair iCUE's place (one of iCUE's services, perhaps): Candela leaves it alone";

/// Which way a pipe goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Direction {
    FromGame,
    ToGame,
}

/// The server's end of a pipe, waiting for a game or connected to one.
pub(super) trait Pipe: AsyncRead + AsyncWrite + Unpin + Send + Sync + 'static {
    /// Waits until a game has opened it.
    fn opened(&self) -> impl Future<Output = io::Result<()>> + Send;
    /// The process that opened it, if that can be told.
    fn client(&self) -> Option<u32>;
}

/// Where pipes come from, and what else the server asks the system.
pub(super) trait Transport: Send + Sync + 'static {
    type Pipe: Pipe;
    /// Makes an instance of a pipe. With `first` it must be the only one of its name:
    /// `AddrInUse` when there is one already.
    fn listen(&self, name: &str, direction: Direction, first: bool) -> io::Result<Self::Pipe>;
    /// The file name of a process's program.
    fn program(&self, pid: u32) -> Option<String>;
    /// Whether iCUE runs, which these pipes belong to.
    fn icue_runs(&self) -> bool;
    /// The user's keyboard.
    fn keyboard(&self) -> KeyboardLayout;
}

#[derive(Clone, Copy)]
pub(super) struct Timing {
    /// Until the next try when the pipes can't be served, and between looks for iCUE.
    pub retry: Duration,
    /// How long a game may take for each step of connecting, and to read a reply.
    pub patience: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self { retry: Duration::from_secs(10), patience: Duration::from_secs(10) }
    }
}

/// The three bootstrap pipes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Door {
    In,
    Out,
    Callback,
}

/// A bootstrap connection to a game that says nothing on it.
struct Held<P> {
    door: Door,
    pid: Option<u32>,
    since: Instant,
    pipe: P,
}

/// The pipes made for one game.
struct GamePipes<P> {
    /// Their name, without the endings.
    name: String,
    input: P,
    output: P,
    callback: P,
}

pub(super) struct Server<T: Transport> {
    transport: T,
    hub: Arc<ChromaHub>,
    /// Where the games and what they say are noted, as games of their own.
    makers: Arc<MakerGames>,
    status: Arc<Mutex<Status>>,
    timing: Timing,
    held: Mutex<Vec<Held<T::Pipe>>>,
    /// Something was added to `held`.
    arrived: Notify,
    /// The connections of each game being served, by process.
    games: Mutex<HashMap<u32, usize>>,
    sessions: AtomicU64,
}

impl<T: Transport> Server<T> {
    pub(super) fn new(transport: T, hub: Arc<ChromaHub>, makers: Arc<MakerGames>, status: Arc<Mutex<Status>>, timing: Timing) -> Self {
        Self {
            transport,
            hub,
            makers,
            status,
            timing,
            held: Mutex::default(),
            arrived: Notify::new(),
            games: Mutex::default(),
            sessions: AtomicU64::new(1),
        }
    }

    /// Serves games until `stop`, once `before` (an earlier server on the same pipes)
    /// has ended. While the pipes are iCUE's, or can't be made, tries again now and
    /// then. Every pipe is closed and every game let go when this returns.
    pub(super) async fn run(self: Arc<Self>, before: Option<JoinHandle<()>>, mut stop: watch::Receiver<bool>) {
        if let Some(before) = before {
            let _ = before.await;
        }
        let mut games = JoinSet::new();
        let mut logged = None;
        loop {
            let why = tokio::select! {
                biased;
                _ = stop.wait_for(|stop| *stop) => break,
                why = self.serve(&mut games) => why,
            };
            self.let_go(&mut games).await;
            if logged.as_ref() != Some(&why) {
                tracing::warn!("Games with Corsair's SDK: {why}");
            }
            *lock(&self.status) = Status { error: Some(why.clone()), ..Status::default() };
            logged = Some(why);
            tokio::select! {
                _ = stop.wait_for(|stop| *stop) => break,
                _ = tokio::time::sleep(self.timing.retry) => {}
            }
        }
        self.let_go(&mut games).await;
        tracing::info!("Games with Corsair's SDK: stopped");
    }

    async fn let_go(&self, games: &mut JoinSet<()>) {
        games.shutdown().await;
        lock(&self.held).clear();
    }

    /// Answers on the bootstrap pipes; returns why it can't, or can't any more.
    async fn serve(self: &Arc<Self>, games: &mut JoinSet<()>) -> String {
        if self.transport.icue_runs() {
            return ICUE_RUNS.into();
        }
        let first = |door: Door| self.transport.listen(&door.name(), door.direction(), true);
        let pipes = first(Door::In).and_then(|i| Ok((i, first(Door::Out)?, first(Door::Callback)?)));
        let (input, output, callback) = match pipes {
            Ok(pipes) => pipes,
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => return TAKEN.into(),
            Err(e) => return format!("Cannot make the pipes games look for: {e}"),
        };
        *lock(&self.status) = Status { listening: true, ..Status::default() };
        tracing::info!("Games with Corsair's SDK: answering in iCUE's place");
        let (tx, mut opened) = mpsc::channel(8);
        let lost = async {
            tokio::select! {
                e = self.accept(Door::In, input, &tx) => e,
                e = self.accept(Door::Out, output, &tx) => e,
                e = self.accept(Door::Callback, callback, &tx) => e,
            }
        };
        tokio::pin!(lost);
        let mut check = tokio::time::interval(self.timing.retry);
        loop {
            tokio::select! {
                e = &mut lost => return format!("Cannot make the pipes games look for: {e}"),
                Some((door, pipe)) = opened.recv() => match door {
                    Door::In if games.len() < MAX_GAMES => {
                        games.spawn(Arc::clone(self).game(pipe));
                    }
                    Door::In => tracing::debug!("Corsair SDK: turned a game away, {MAX_GAMES} are connected"),
                    Door::Out | Door::Callback => self.hold(door, pipe),
                },
                Some(ended) = games.join_next() => {
                    if let Err(e) = ended {
                        tracing::warn!("Corsair SDK: serving a game failed: {e}");
                    }
                }
                _ = check.tick() => {
                    if self.transport.icue_runs() {
                        return ICUE_RUNS.into();
                    }
                    self.sweep();
                }
            }
        }
    }

    /// Hands over each game that opens a bootstrap pipe; returns why it stopped.
    async fn accept(&self, door: Door, first: T::Pipe, to: &mpsc::Sender<(Door, T::Pipe)>) -> io::Error {
        let mut waiting = first;
        loop {
            let opened = waiting.opened().await;
            // The next instance before the last one goes: a name without any would be
            // free for another program, and a game would find nothing.
            let next = match self.transport.listen(&door.name(), door.direction(), false) {
                Ok(next) => next,
                Err(e) => return e,
            };
            let pipe = std::mem::replace(&mut waiting, next);
            match opened {
                Ok(()) => {
                    let _ = to.send((door, pipe)).await;
                }
                // A game that was gone again at once.
                Err(e) => {
                    tracing::debug!("Corsair SDK: {e}");
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }
        }
    }

    fn hold(&self, door: Door, pipe: T::Pipe) {
        let mut held = lock(&self.held);
        if held.len() >= MAX_HELD {
            held.remove(0);
        }
        held.push(Held { door, pid: pipe.client(), since: Instant::now(), pipe });
        drop(held);
        self.arrived.notify_waiters();
    }

    /// Closes held connections whose game never greeted.
    fn sweep(&self) {
        let games = lock(&self.games);
        lock(&self.held).retain(|h| h.since.elapsed() < self.timing.patience || h.pid.is_some_and(|p| games.contains_key(&p)));
    }

    /// The bootstrap "out" connection of the game `pid`, which may open it after it
    /// greets. One whose process can't be told is anyone's.
    async fn way_back(&self, pid: u32) -> T::Pipe {
        loop {
            let arrived = self.arrived.notified();
            {
                let mut held = lock(&self.held);
                let of = |pid| move |h: &Held<_>| h.door == Door::Out && h.pid == pid;
                if let Some(i) = held.iter().rposition(of(Some(pid))).or_else(|| held.iter().rposition(of(None))) {
                    return held.remove(i).pipe;
                }
            }
            arrived.await;
        }
    }

    async fn patiently<R>(&self, step: impl Future<Output = io::Result<R>>) -> io::Result<R> {
        tokio::time::timeout(self.timing.patience, step).await.unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
    }

    async fn game(self: Arc<Self>, hello: T::Pipe) {
        if let Err(e) = self.serve_game(hello).await {
            tracing::debug!("Corsair SDK: a game's connection ended: {e}");
        }
    }

    /// One game, from its greeting on `hello` until it closes its pipes.
    async fn serve_game(&self, mut hello: T::Pipe) -> io::Result<()> {
        let greeting = self.patiently(read_message(&mut hello)).await?;
        let said = greeting.as_deref().and_then(wire::greeting);
        let said = said.ok_or_else(|| io::Error::other("no greeting"))?;
        // Windows knows better than the game who it is.
        let pid = hello.client().unwrap_or(said);
        let GamePipes { name, input, output, callback } = self.pipes_for(pid)?;
        let mut back = self.patiently(async { Ok(self.way_back(pid).await) }).await?;
        self.patiently(send(&mut back, &name)).await?;
        self.patiently(async { tokio::try_join!(input.opened(), output.opened()) }).await?;
        // Kept until here: closing them earlier could lose the name on its way.
        drop((hello, back));
        let _playing = self.enter(pid);
        tokio::select! {
            ended = self.requests(pid, input, output) => ended,
            // Nothing is sent on the callback pipe; it only has to be there.
            never = async {
                let _ = callback.opened().await;
                std::future::pending().await
            } => never,
        }
    }

    /// Makes the pipes of one game, under a name nobody uses.
    fn pipes_for(&self, pid: u32) -> io::Result<GamePipes<T::Pipe>> {
        let mut tries = 0;
        loop {
            let name = session_name(pid, self.sessions.fetch_add(1, Ordering::Relaxed));
            let make = |ending, direction| self.transport.listen(&format!("{name}{ending}"), direction, true);
            let pipes = make(IN, Direction::FromGame)
                .and_then(|i| Ok((i, make(OUT, Direction::ToGame)?, make(CALLBACK, Direction::ToGame)?)));
            match pipes {
                Ok((input, output, callback)) => return Ok(GamePipes { name, input, output, callback }),
                Err(e) if e.kind() == io::ErrorKind::AddrInUse && tries < 8 => tries += 1,
                Err(e) => return Err(e),
            }
        }
    }

    /// Answers a game's requests in order until it is gone.
    async fn requests(&self, pid: u32, mut input: T::Pipe, mut output: T::Pipe) -> io::Result<()> {
        let exe = self.transport.program(pid).unwrap_or_default();
        let mut session = Session::new(self.transport.keyboard());
        let mut version = None;
        let mut unknown = 0;
        let mut names = HashSet::new();
        // What the register knows the game by, once it has said something.
        let mut known_as: Option<String> = None;
        let ended = loop {
            let request = match read_message(&mut input).await {
                Ok(Some(request)) => request,
                Ok(None) => break Ok(()),
                Err(e) => break Err(e),
            };
            let answer = session.handle(&request);
            // First the reply, which the game's thread waits for.
            if let Err(e) = self.patiently(send(&mut output, &answer.reply)).await {
                break Err(e);
            }
            let app = GameApp { source: LightingSdk::Corsair, pid, title: session.game(), exe: &exe };
            let colours = answer.show.as_ref().is_some_and(|grids| !grids.is_empty());
            if let Some(grids) = answer.show {
                self.hub.show(&app, grids, Instant::now());
            }
            if colours || answer.says.is_some() {
                known_as = self.tell(&app, answer.says.as_ref(), known_as);
            }
            if let Some(says) = answer.says {
                self.hub.hear(&app, &says, Instant::now());
                // What a game says is written down nowhere else: for its first run, and
                // for a name Candela could show better.
                if let Some(name) = says.name().filter(|n| names.len() < LOGGED_NAMES && !names.contains(*n)) {
                    tracing::info!(
                        "Corsair SDK: {exe:?} says {:?}{}",
                        clip(name, 80),
                        if Look::knows(name) { "" } else { ", for which Candela has no lighting" }
                    );
                    names.insert(name.to_string());
                }
            }
            if session.library_version() != version {
                version = session.library_version();
                tracing::info!("Corsair SDK: {exe:?} (process {pid}) connected, its library's protocol is {version:?}");
            }
            if let Some(name) = answer.unknown.filter(|_| unknown < LOGGED_UNKNOWN) {
                unknown += 1;
                tracing::info!("Corsair SDK: {exe:?} asks for {:?}, which Candela doesn't know", clip(&name, 80));
            }
        };
        if let Some(name) = known_as {
            self.makers.leave(Maker::Corsair, &name);
        }
        ended
    }

    /// Tells the register what a game said (`None`: it set colours). A game is known by
    /// the name it gives itself, else by its program's. Returns the name it is known by
    /// now; one it was known by before leaves.
    fn tell(&self, app: &GameApp<'_>, says: Option<&Says>, before: Option<String>) -> Option<String> {
        let program = app.exe.rsplit_once('.').map_or(app.exe, |(name, _)| name);
        let calls_itself = if app.title.trim().is_empty() { program } else { app.title };
        if calls_itself.trim().is_empty() {
            return before;
        }
        if let Some(before) = before.filter(|b| b != calls_itself) {
            self.makers.leave(Maker::Corsair, &before);
        }
        // As the lighting's status lists it.
        let listed = if app.title.trim().is_empty() { app.exe.trim() } else { app.title.trim() };
        let who = Who { maker: Maker::Corsair, calls_itself, title: "", app: listed };
        let said = match says {
            None => Some(Said::Colours),
            Some(Says::State(name)) => Some(Said::State(name)),
            Some(Says::StateOver(name)) => Some(Said::StateOver(name)),
            Some(Says::Event(name)) => Some(Said::Event(name, None)),
            Some(Says::StatesOver) => Some(Said::StatesOver),
            Some(Says::Nothing) => Some(Said::Nothing),
            Some(Says::EventsOver) => None,
        };
        if let Some(said) = said {
            self.makers.hear(&who, &said, Instant::now());
        }
        Some(calls_itself.to_string())
    }

    /// Counts a connection of the game until the guard drops.
    fn enter(&self, pid: u32) -> Playing<'_, T> {
        let mut games = lock(&self.games);
        *games.entry(pid).or_default() += 1;
        self.count(&games);
        Playing { server: self, pid }
    }

    fn count(&self, games: &HashMap<u32, usize>) {
        lock(&self.status).clients = games.values().sum();
    }
}

/// A game being served. With the last connection of its process it leaves the hub.
struct Playing<'a, T: Transport> {
    server: &'a Server<T>,
    pid: u32,
}

impl<T: Transport> Drop for Playing<'_, T> {
    fn drop(&mut self) {
        let Self { server, pid } = self;
        let mut games = lock(&server.games);
        let left = games.get(pid).map_or(0, |n| n - 1);
        if left > 0 {
            games.insert(*pid, left);
        } else {
            games.remove(pid);
            lock(&server.held).retain(|h| h.pid != Some(*pid));
            server.hub.leave(LightingSdk::Corsair, *pid);
        }
        server.count(&games);
    }
}

impl Door {
    fn name(self) -> String {
        let ending = match self {
            Door::In => IN,
            Door::Out => OUT,
            Door::Callback => CALLBACK,
        };
        format!("{BOOTSTRAP}{ending}")
    }

    fn direction(self) -> Direction {
        match self {
            Door::In => Direction::FromGame,
            Door::Out | Door::Callback => Direction::ToGame,
        }
    }
}

/// The next message; `None` when the other side is gone.
async fn read_message(from: &mut (impl AsyncRead + Unpin)) -> io::Result<Option<String>> {
    loop {
        let mut length = [0; wire::LENGTH];
        match from.read_exact(&mut length).await {
            Ok(_) => {}
            Err(e) if matches!(e.kind(), io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe) => return Ok(None),
            Err(e) => return Err(e),
        }
        let len = wire::body_len(length).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if len > 0 {
            let mut body = vec![0; len];
            from.read_exact(&mut body).await?;
            return Ok(Some(wire::text(&body).into_owned()));
        }
    }
}

async fn send(to: &mut (impl AsyncWrite + Unpin), text: &str) -> io::Result<()> {
    to.write_all(&wire::encode(text)).await?;
    to.flush().await
}
