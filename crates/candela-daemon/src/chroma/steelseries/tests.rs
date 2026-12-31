use super::super::local::Local;
use super::super::local::tests::{ask, start, state, until};
use super::*;
use candela_core::Rgb;
use serde_json::json;

/// A folder of its own for each test, gone with it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("candela-gamesense-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Its real path: on Windows links are refused with administrator rights.
        Self(std::fs::canonicalize(&dir).unwrap())
    }

    fn file(&self) -> PathBuf {
        self.0.join("SteelSeries").join("SteelSeries Engine 3").join("coreProps.json")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn a_game_finds_it_and_lights_the_devices() {
    let folder = Folder::new("found");
    let hub = Arc::new(ChromaHub::new());
    let mut local = Local::default();
    start(&mut local, SteelSeries::with_file(&hub, Some(folder.file())));
    until("listening", || state(&local).0).await;
    let address = announced(&std::fs::read_to_string(folder.file()).unwrap()).unwrap();
    assert!(address.ip().is_loopback());
    let post = |path: &str, body| ask("POST", format!("http://{address}{path}"), Some(body), false);
    let handlers = json!([{ "device-type": "rgb-1-zone", "zone": "one", "mode": "color", "color": { "red": 1, "green": 2, "blue": 3 } }]);
    assert_eq!(post("/bind_game_event", json!({ "game": "TEST", "event": "HIT", "handlers": handlers })).await.0, 200);
    assert_eq!(post("/game_event", json!({ "game": "TEST", "event": "HIT", "data": { "value": 1 } })).await, (200, "{}".into()));
    let frame = hub.current(None, &|_| false).expect("the game lights the devices");
    assert_eq!((frame.app.as_str(), frame.rest().unwrap().at(0, 0)), ("Test", Rgb::new(1, 2, 3)));
    assert_eq!(local.status(true)["clients"], 1);
    // Off, nothing of it is left: neither the lighting nor the file and its folders.
    local.stop();
    assert!(hub.current(None, &|_| false).is_none());
    assert!(!folder.file().exists() && !folder.0.join("SteelSeries").exists());
    assert!(folder.0.exists());
}

#[tokio::test]
async fn another_programs_file_stays() {
    let folder = Folder::new("taken");
    std::fs::create_dir_all(folder.file().parent().unwrap()).unwrap();
    // A server that is SteelSeries' own, as far as Candela can tell.
    let theirs = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let file = announcement(theirs.local_addr().unwrap());
    let app = axum::Router::new().fallback(|| async { "theirs" });
    let server = tokio::spawn(async move { axum::serve(theirs, app).await });
    std::fs::write(folder.file(), &file).unwrap();
    let hub = Arc::new(ChromaHub::new());
    let mut local = Local::default();
    start(&mut local, SteelSeries::with_file(&hub, Some(folder.file())));
    until("the other program is seen", || state(&local) == (false, Some("taken".into()))).await;
    assert_eq!(std::fs::read_to_string(folder.file()).unwrap(), file);
    // It ends, and leaves its file behind.
    server.abort();
    until("listening", || state(&local).0).await;
    assert_ne!(std::fs::read_to_string(folder.file()).unwrap(), file);
    // SteelSeries' software writes its own over Candela's: that one isn't taken away.
    std::fs::write(folder.file(), &file).unwrap();
    local.stop();
    // Candela's task may have written its own again before it stopped.
    let left = std::fs::read_to_string(folder.file());
    assert!(left.as_ref().is_ok_and(|left| *left == file) || left.is_err(), "{left:?}");
    assert!(folder.file().parent().unwrap().exists(), "a folder that was there before");
}

#[tokio::test]
async fn elsewhere_than_on_windows_it_says_so() {
    let hub = Arc::new(ChromaHub::new());
    let mut local = Local::default();
    start(&mut local, SteelSeries::with_file(&hub, None));
    until("said", || state(&local) == (false, Some("windows".into()))).await;
    local.stop();
    assert_eq!(place().is_some(), cfg!(windows));
}
