//! The whole server over pairs of byte streams in place of the pipes.

use super::server::{Direction, ICUE_RUNS, MAX_GAMES, Pipe, TAKEN, Timing, Transport};
use super::*;
use candela_core::{ChromaDevice, LightingSdk, Rgb};
use candela_games::corsair::{BOOTSTRAP, KeyboardLayout, wire};
use std::collections::HashMap;
use std::io;
use std::pin::Pin;
use std::sync::Weak;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf};
use tokio::sync::watch;

const TIMING: Timing = Timing { retry: Duration::from_millis(20), patience: Duration::from_millis(400) };

/// The client's end of an instance nobody has opened, and where to say who did.
type Waiting = (DuplexStream, watch::Sender<Option<u32>>);

/// The pipes of a PC: every instance by name, and those waiting for a client.
#[derive(Default)]
struct Pc {
    instances: Mutex<HashMap<String, Vec<Weak<()>>>>,
    waiting: Mutex<HashMap<String, Vec<Waiting>>>,
    icue: AtomicBool,
}

#[derive(Clone, Default)]
struct Fake(Arc<Pc>);

struct FakePipe {
    stream: DuplexStream,
    client: watch::Receiver<Option<u32>>,
    _instance: Arc<()>,
}

impl Transport for Fake {
    type Pipe = FakePipe;

    fn listen(&self, name: &str, _: Direction, first: bool) -> io::Result<FakePipe> {
        let mut all = lock(&self.0.instances);
        let of_name = all.entry(name.into()).or_default();
        of_name.retain(|i| i.strong_count() > 0);
        if first && !of_name.is_empty() {
            return Err(io::ErrorKind::AddrInUse.into());
        }
        let instance = Arc::new(());
        of_name.push(Arc::downgrade(&instance));
        let (stream, theirs) = tokio::io::duplex(4096);
        let (opened, client) = watch::channel(None);
        lock(&self.0.waiting).entry(name.into()).or_default().push((theirs, opened));
        Ok(FakePipe { stream, client, _instance: instance })
    }

    fn program(&self, pid: u32) -> Option<String> {
        Some(format!("game{pid}.exe"))
    }

    fn icue_runs(&self) -> bool {
        self.0.icue.load(Ordering::Relaxed)
    }

    fn keyboard(&self) -> KeyboardLayout {
        KeyboardLayout::default()
    }
}

impl Fake {
    /// Opens a pipe as process `pid` does, waiting for a free instance.
    async fn open(&self, name: &str, pid: u32) -> DuplexStream {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            {
                let mut waiting = lock(&self.0.waiting);
                let of_name = waiting.entry(name.into()).or_default();
                of_name.retain(|(_, opened)| !opened.is_closed());
                if !of_name.is_empty() {
                    let (stream, opened) = of_name.remove(0);
                    let _ = opened.send(Some(pid));
                    return stream;
                }
            }
            assert!(Instant::now() < deadline, "no pipe {name}");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    /// How many instances of any pipe there are.
    fn count(&self) -> usize {
        lock(&self.0.instances).values().flatten().filter(|i| i.strong_count() > 0).count()
    }
}

impl Pipe for FakePipe {
    async fn opened(&self) -> io::Result<()> {
        let mut client = self.client.clone();
        client.wait_for(Option::is_some).await.map(|_| ()).map_err(io::Error::other)
    }

    fn client(&self) -> Option<u32> {
        *self.client.borrow()
    }
}

impl AsyncRead for FakePipe {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for FakePipe {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

/// Reads a message as Corsair's library does.
async fn read(from: &mut DuplexStream) -> String {
    let mut length = [0; 4];
    from.read_exact(&mut length).await.unwrap();
    let mut body = vec![0; u32::from_le_bytes(length) as usize];
    from.read_exact(&mut body).await.unwrap();
    assert_eq!(body.pop(), Some(0));
    String::from_utf8(body).unwrap()
}

/// A game's end of its own pipes.
struct Game {
    to: DuplexStream,
    from: DuplexStream,
    _callback: DuplexStream,
}

impl Game {
    /// Connects as process `pid`, the bootstrap pipes in the order `out_first` or not.
    async fn connect(pc: &Fake, pid: u32, out_first: bool) -> Self {
        let name = |ending: &str| format!("{BOOTSTRAP}{ending}");
        let greet = async {
            let mut hello = pc.open(&name("_in"), pid).await;
            hello.write_all(&wire::encode(&format!(":pid:{pid}"))).await.unwrap();
            hello
        };
        let (mut back, _hello);
        if out_first {
            back = pc.open(&name("_out"), pid).await;
            _hello = greet.await;
        } else {
            _hello = greet.await;
            back = pc.open(&name("_out"), pid).await;
        }
        let _early = pc.open(&name("_callback"), pid).await;
        let own = read(&mut back).await;
        assert!(own.starts_with(&format!(r"\\.\pipe\CandelaCue\{pid}-")), "{own}");
        Self {
            _callback: pc.open(&format!("{own}_callback"), pid).await,
            from: pc.open(&format!("{own}_out"), pid).await,
            to: pc.open(&format!("{own}_in"), pid).await,
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        let request = json!({ "method": method, "params": params }).to_string();
        self.to.write_all(&wire::encode(&request)).await.unwrap();
        serde_json::from_str(&read(&mut self.from).await).unwrap()
    }

    async fn set(&mut self, colors: &str) {
        let v = self.call("CorsairSetLedsColors", json!({ "ledsColors": colors })).await;
        assert_eq!(v, json!({ "errorCode": 0, "result": true }));
    }
}

async fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "not in time: {what}");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

fn start(pc: &Fake) -> (Corsair, Arc<ChromaHub>) {
    let (mut corsair, hub) = (Corsair::default(), Arc::new(ChromaHub::new()));
    corsair.start(pc.clone(), &hub, &Arc::default(), TIMING);
    (corsair, hub)
}

fn esc(hub: &ChromaHub) -> Option<Rgb> {
    Some(hub.current(None, &|_| false)?.grid(ChromaDevice::Keyboard)?.at(0, 1))
}

#[tokio::test]
async fn a_game_connects_lights_the_devices_and_leaves() {
    let pc = Fake::default();
    let (mut corsair, hub) = start(&pc);
    let mut game = Game::connect(&pc, 41, true).await;
    until("one client", || corsair.status(true)["clients"] == 1).await;
    assert_eq!(corsair.status(true), json!({ "enabled": true, "listening": true, "error": null, "reason": null, "clients": 1 }));

    let v = game.call("CorsiarHandshakeMethod", json!({ "sdkProtocolVersion": 10 })).await;
    assert_eq!(v["serverProtocolVersion"], 16);
    until("the app", || !hub.status(None, &|_| false, Instant::now()).is_empty()).await;
    let app = hub.status(None, &|_| false, Instant::now()).remove(0);
    assert_eq!((app.name.as_str(), app.source, app.pid), ("game41.exe", Some(LightingSdk::Corsair), Some(41)));

    assert_eq!(game.call("CorsairGetDeviceCount", Value::Null).await["result"], 3);
    assert!(game.call("CorsairGetLedPositions", Value::Null).await["result"].as_array().unwrap().len() > 100);
    game.set("1,255,0,0#64,1,1,1").await;
    until("red", || esc(&hub) == Some(Rgb::new(255, 0, 0))).await;
    for i in 0..200 {
        game.set(&format!("1,0,{i},0")).await;
    }
    until("the newest", || esc(&hub) == Some(Rgb::new(0, 199, 0))).await;

    // Requests in one go, and one in pieces: a reply each, in order.
    let mut bytes = wire::encode("{nonsense");
    bytes.extend([0; 4]);
    bytes.extend(wire::encode(r#"{"method":"CorsairGetDeviceCount"}"#));
    for piece in bytes.chunks(7) {
        game.to.write_all(piece).await.unwrap();
        tokio::task::yield_now().await;
    }
    assert_eq!(read(&mut game.from).await, r#"{"errorCode":5,"result":false}"#);
    assert_eq!(read(&mut game.from).await, r#"{"errorCode":0,"result":3}"#);

    drop(game);
    until("the app is gone", || hub.status(None, &|_| false, Instant::now()).is_empty()).await;
    assert_eq!(corsair.status(true)["clients"], 0);
    // Only the bootstrap pipes are left.
    until("its pipes are closed", || pc.count() == 3).await;

    // Off: everything closes.
    corsair.stop();
    corsair.ended.take().unwrap().await.unwrap();
    assert_eq!(pc.count(), 0);
}

/// A game with Corsair's game state SDK (Far Cry 6, say) sends names instead of colours.
#[tokio::test]
async fn a_game_that_only_says_what_happens() {
    let pc = Fake::default();
    let (_corsair, hub) = start(&pc);
    let mut game = Game::connect(&pc, 42, true).await;
    let v = game.call("CgSdkPerfromProtocolHandshake", json!({ "gameSdkProtocolVersion": "1" })).await;
    assert_eq!(v["serverProtocolVersion"], 1);
    assert_eq!(game.call("CgSdkRequestControl", Value::Null).await["result"], true);
    for (method, name) in [("CgSdkSetGame", "FarCry6"), ("CgSdkSetState", "SDKL_StaticBlue"), ("CgSdkSetEvent", "METE_Guitar")] {
        let v = game.call(method, json!({ "name": name })).await;
        assert_eq!(v, json!({ "result": true, "errorCode": 0 }), "{method}");
    }
    until("blue", || esc(&hub).is_some_and(|c| c.b > 200)).await;
    let app = hub.status(None, &|_| false, Instant::now()).remove(0);
    assert_eq!((app.name.as_str(), app.exe.as_str(), app.source), ("FarCry6", "game42.exe", Some(LightingSdk::Corsair)));
    until("the last name", || {
        hub.status(None, &|_| false, Instant::now())[0].last_event.as_deref() == Some("METE_Guitar")
    })
    .await;
    game.call("CgSdkReleaseControl", Value::Null).await;
    until("the user's own lighting", || esc(&hub).is_none()).await;
    drop(game);
    until("the app is gone", || hub.status(None, &|_| false, Instant::now()).is_empty()).await;
}

#[tokio::test]
async fn several_games_and_a_game_that_connects_twice() {
    let pc = Fake::default();
    let (corsair, hub) = start(&pc);
    let (mut a, mut b) = tokio::join!(Game::connect(&pc, 1, true), Game::connect(&pc, 2, false));
    a.set("1,255,0,0").await;
    b.set("1,0,255,0").await;
    until("two apps", || hub.status(None, &|_| false, Instant::now()).len() == 2).await;
    let shown = |pid: u32| hub.current(Some(pid), &|_| false).unwrap().grid(ChromaDevice::Keyboard).unwrap().at(0, 1);
    until("each its own", || (shown(1), shown(2)) == (Rgb::new(255, 0, 0), Rgb::new(0, 255, 0))).await;

    // The same process again; the first connection's end takes nothing from it.
    let mut again = Game::connect(&pc, 1, true).await;
    again.set("1,0,0,255").await;
    drop(a);
    until("two connections", || corsair.status(true)["clients"] == 2).await;
    assert_eq!(shown(1), Rgb::new(0, 0, 255));
    drop(again);
    until("one app", || hub.status(None, &|_| false, Instant::now()).len() == 1).await;
}

#[tokio::test]
async fn bad_games_are_let_go_and_good_ones_still_served() {
    let pc = Fake::default();
    let (corsair, hub) = start(&pc);
    let door = format!("{BOOTSTRAP}_in");
    // Silent ones, in greater number than there is room for, and one with nonsense.
    let mut silent = Vec::new();
    for pid in 100..100 + MAX_GAMES as u32 + 4 {
        silent.push(pc.open(&door, pid).await);
    }
    pc.open(&door, 99).await.write_all(&wire::encode("hello")).await.unwrap();
    until("their time is up", || pc.count() == 3).await;

    // One that sends more than a message may have.
    let mut game = Game::connect(&pc, 5, true).await;
    game.set("1,255,0,0").await;
    game.to.write_all(&[0xFF; 8]).await.unwrap();
    until("it is gone", || corsair.status(true)["clients"] == 0).await;
    assert!(hub.status(None, &|_| false, Instant::now()).is_empty());

    let mut game = Game::connect(&pc, 6, false).await;
    game.set("1,255,0,0").await;
    until("served", || esc(&hub).is_some()).await;
}

#[tokio::test]
async fn icue_comes_first() {
    let pc = Fake::default();
    // Something has the pipes.
    let taken = pc.listen(&format!("{BOOTSTRAP}_callback"), Direction::ToGame, true).unwrap();
    let (corsair, hub) = start(&pc);
    let error = |text: &'static str| {
        let status = corsair.status(true);
        status["error"] == text && status["listening"] == false && status["clients"] == 0
    };
    until("the pipes are taken", || error(TAKEN)).await;
    assert_eq!(corsair.status(true)["reason"], "other");
    pc.0.icue.store(true, Ordering::Relaxed);
    until("iCUE runs", || error(ICUE_RUNS)).await;
    assert_eq!(corsair.status(true)["reason"], "icue");
    drop(taken);
    pc.0.icue.store(false, Ordering::Relaxed);
    let mut game = Game::connect(&pc, 7, true).await;
    game.set("1,255,0,0").await;
    until("served now", || esc(&hub).is_some()).await;
    assert_eq!(corsair.status(true)["error"], Value::Null);

    // iCUE starts: Candela lets go of everything.
    pc.0.icue.store(true, Ordering::Relaxed);
    until("iCUE runs again", || error(ICUE_RUNS)).await;
    assert!(hub.status(None, &|_| false, Instant::now()).is_empty());
    assert_eq!(pc.count(), 0);
}

/// Off and on again at once: the new server waits for the old one's pipes.
#[tokio::test]
async fn off_and_on_again() {
    let pc = Fake::default();
    let (mut corsair, hub) = start(&pc);
    let mut old = Game::connect(&pc, 8, true).await;
    old.set("1,255,0,0").await;
    corsair.stop();
    assert_eq!(corsair.status(false), json!({ "enabled": false, "listening": false, "error": null, "reason": null, "clients": 0 }));
    corsair.start(pc.clone(), &hub, &Arc::default(), TIMING);
    until("listening", || {
        assert_eq!(corsair.status(true)["error"], Value::Null, "it saw its own pipes as another's");
        corsair.status(true)["listening"] == true
    })
    .await;
    assert!(hub.status(None, &|_| false, Instant::now()).is_empty(), "the old game is gone");
    let mut new = Game::connect(&pc, 8, true).await;
    new.set("1,0,255,0").await;
    until("the new one", || esc(&hub) == Some(Rgb::new(0, 255, 0))).await;
}

/// Not a check but a tool: serves the real pipes for as many seconds as
/// `CANDELA_CORSAIR_SECONDS` says (60 if unset) and prints what goes over them, for
/// trying games and Corsair's own library on a Windows PC without the service:
/// `candela.exe --ignored --nocapture serve_the_real_pipes`.
/// The whole way: a pretended game says what happens over the pipes, it is a game of its
/// own on the bus and in the list, it lights a keyboard, and once the profile reacts to
/// its one look that look is the profile's and the PC's own lighting shows.
#[tokio::test]
async fn a_game_that_says_what_happens_is_a_game_of_its_own_from_the_pipes_to_the_keys() {
    use crate::state::lock;
    use candela_core::DeviceKind;
    use candela_core::signals::SignalBus;
    let app = crate::web::tests::TestApp::made("maker-games-pipes", |_| {});
    let s = &app.state;
    lock(&s.config).games.corsair.enabled = true;
    let lighting = lock(&s.config).games.game_lighting();
    s.chroma.apply(&lighting);
    let pc = Fake::default();
    let mut corsair = Corsair::default();
    corsair.start(pc.clone(), &s.chroma.hub, &s.chroma.makers, TIMING);

    let mut game = Game::connect(&pc, 43, true).await;
    game.call("CgSdkPerfromProtocolHandshake", json!({ "gameSdkProtocolVersion": "1" })).await;
    game.call("CgSdkRequestControl", Value::Null).await;
    for (method, name) in [("CgSdkSetGame", "FarCry6"), ("CgSdkSetState", "SDKL_StaticBlue"), ("CgSdkSetEvent", "FC6_Spotted")] {
        assert_eq!(game.call(method, json!({ "name": name })).await["result"], true, "{method}");
    }
    until("blue", || esc(&s.chroma.hub).is_some_and(|c| c.b > 200)).await;

    // On the bus, under the game's own id.
    crate::chroma::makers::sync(s);
    assert_eq!(lock(&s.signals).get("icue_farcry6.sdkl_staticblue"), Some(1.0));
    let events: Vec<String> = lock(&s.pending_events).iter().map(|e| e.name.clone()).collect();
    assert!(events.iter().any(|e| e == "icue_farcry6.fc6_spotted"), "{events:?}");
    // In the list, running, with its names.
    crate::chroma::makers::list(s);
    let (_, games) = app.call("GET", "/api/games", None, &[]).await;
    let far_cry = games["games"].as_array().unwrap().iter().find(|g| g["id"] == "icue_farcry6").cloned().expect("listed");
    assert_eq!((&far_cry["maker"], &far_cry["status"]["running"]), (&json!("corsair"), &json!(true)), "{far_cry}");
    let (_, names) = app.call("GET", "/api/games/icue_farcry6/names", None, &[]).await;
    assert!(names["names"].as_array().unwrap().iter().any(|n| n["event"] == "icue_farcry6.sdkl_staticblue" && n["on"] == true), "{names}");

    // The keyboard shows it.
    let keyboard = |chroma| {
        let mut engine = lock(&s.engine);
        engine.set_chroma(chroma);
        // Long enough for the change over to the game's lighting to be done.
        engine.render(s.now_s(), 10.0, &SignalBus::new());
        let index = engine.devices().iter().position(|d| d.kind == DeviceKind::Keyboard).expect("the demo has a keyboard");
        let mut out = Vec::new();
        engine.device_frame(index, &mut out);
        (engine.chroma_frame().is_some(), out)
    };
    let (shown, keys) = keyboard(s.chroma.current_frame());
    assert!(shown && keys.iter().any(|c| c.b > 200 && c.r < 60), "{keys:?}");

    // The profile reacts to the blue: the game's look for it is gone, and with the moment
    // over the game lights nothing, so the PC's own lighting shows.
    let scene = json!({ "reactions": [ { "event": "icue_farcry6.sdkl_staticblue", "effect": { "type": "flash", "color": "#ff0000" } } ] });
    lock(&s.engine).set_scene(serde_json::from_value(scene).unwrap()).unwrap();
    crate::chroma::makers::take_over(s, &mut None);
    until("the game's own look is out", || s.chroma.current_frame().is_none()).await;
    let (shown, _) = keyboard(s.chroma.current_frame());
    assert!(!shown, "nothing of the game's over the PC's lighting");
    // It still says it: the profile's reaction has its event.
    assert_eq!(game.call("CgSdkSetState", json!({ "name": "SDKL_StaticBlue" })).await["result"], true);
    assert!(s.chroma.current_frame().is_none());

    game.call("CgSdkReleaseControl", Value::Null).await;
    drop(game);
    corsair.stop();
    corsair.ended.take().unwrap().await.unwrap();
}

#[cfg(windows)]
mod real {
    use super::super::win::Pipes;
    use super::*;
    use tokio::net::windows::named_pipe::NamedPipeServer;

    /// The real pipes, saying what they do.
    struct Loud;

    struct LoudPipe {
        pipe: NamedPipeServer,
        /// The end of its name.
        name: String,
    }

    fn say(name: &str, what: &str, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes);
        println!("{name} {what} {} bytes: {}", bytes.len(), text.chars().take(700).collect::<String>().escape_debug());
    }

    impl Transport for Loud {
        type Pipe = LoudPipe;

        fn listen(&self, name: &str, direction: Direction, first: bool) -> io::Result<LoudPipe> {
            let pipe = Pipes.listen(name, direction, first).inspect_err(|e| println!("{name}: {e}"))?;
            Ok(LoudPipe { pipe, name: name.rsplit('\\').next().unwrap_or(name).into() })
        }
        fn program(&self, pid: u32) -> Option<String> {
            Pipes.program(pid)
        }
        fn icue_runs(&self) -> bool {
            Pipes.icue_runs()
        }
        fn keyboard(&self) -> KeyboardLayout {
            Pipes.keyboard()
        }
    }

    impl Pipe for LoudPipe {
        async fn opened(&self) -> io::Result<()> {
            let opened = self.pipe.opened().await;
            println!("{} opened by process {:?}: {opened:?}", self.name, self.pipe.client());
            opened
        }
        fn client(&self) -> Option<u32> {
            self.pipe.client()
        }
    }

    impl AsyncRead for LoudPipe {
        fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
            let before = buf.filled().len();
            let read = Pin::new(&mut self.pipe).poll_read(cx, buf);
            match &read {
                Poll::Ready(Ok(())) if buf.filled().len() > before + 4 => say(&self.name, "<-", &buf.filled()[before..]),
                Poll::Ready(Err(e)) => println!("{} read: {e}", self.name),
                _ => {}
            }
            read
        }
    }

    impl AsyncWrite for LoudPipe {
        fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
            let written = Pin::new(&mut self.pipe).poll_write(cx, buf);
            match &written {
                Poll::Ready(Ok(n)) => say(&self.name, "->", &buf[..*n]),
                Poll::Ready(Err(e)) => println!("{} write: {e}", self.name),
                Poll::Pending => {}
            }
            written
        }
        fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.pipe).poll_flush(cx)
        }
        fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.pipe).poll_shutdown(cx)
        }
    }

    /// The lit cells of what the hub shows, by device.
    fn lit(hub: &ChromaHub) -> String {
        let Some(frame) = hub.current(None, &|_| false) else { return "nothing".into() };
        let of = |device: &ChromaDevice| {
            let grid = frame.grid(*device)?;
            let cells = grid.cells().iter().enumerate().filter(|(_, c)| **c != Rgb::default());
            let cols = usize::from(grid.cols());
            let cells = cells.map(|(i, c)| format!("({},{})={:02X}{:02X}{:02X}", i / cols, i % cols, c.r, c.g, c.b));
            Some(format!("{device:?} {}x{cols} {}", grid.rows(), cells.collect::<Vec<_>>().join(" ")))
        };
        ChromaDevice::ALL.iter().filter_map(of).collect::<Vec<_>>().join("; ")
    }

    #[tokio::test]
    #[ignore = "serves the real pipes of this PC for a while; for trying things by hand"]
    async fn serve_the_real_pipes() {
        let _ = tracing_subscriber::fmt().with_max_level(tracing::Level::DEBUG).with_ansi(false).with_writer(io::stdout).try_init();
        let seconds = std::env::var("CANDELA_CORSAIR_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
        let (mut corsair, hub) = (Corsair::default(), Arc::new(ChromaHub::new()));
        corsair.start(Loud, &hub, &Arc::default(), Timing::default());
        let mut last = String::new();
        for _ in 0..seconds {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let apps: Vec<_> = hub.status(None, &|_| false, Instant::now()).into_iter().map(|a| (a.name, a.pid)).collect();
            let now = format!("STATUS {} apps {apps:?} HUB {}", corsair.status(true), lit(&hub));
            if now != last {
                println!("{now}");
                last = now;
            }
        }
        corsair.stop();
        corsair.ended.take().unwrap().await.unwrap();
    }
}
