use super::super::local::Local;
use super::super::local::tests::{ask, start, state, until};
use super::*;
use candela_core::Rgb;
use serde_json::json;

fn free_port() -> u16 {
    std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port()
}

#[tokio::test]
async fn a_game_lights_the_devices() {
    let hub = Arc::new(ChromaHub::new());
    let port = free_port();
    let mut local = Local::default();
    start(&mut local, Asus::on_port(&hub, port));
    until("listening", || state(&local).0).await;
    let to = |path: &str| format!("http://127.0.0.1:{port}/AuraSDK{path}");
    let done = (200, r#"{"result":"0"}"#.to_string());
    assert_eq!(ask("POST", to(""), Some(json!({ "category": "SDK" })), false).await, done);
    let red = json!({ "data": [{ "device": "Motherboard", "range": "all", "color": "255", "apply": "true" }] });
    assert_eq!(ask("PUT", to("/AuraDevice"), Some(red), false).await, done);
    assert_eq!(hub.current(None, &|_| false).unwrap().rest().unwrap().at(4, 4), Rgb::new(255, 0, 0));
    // A second Candela, say: it finds the first and leaves it alone.
    let mut second = Local::default();
    start(&mut second, Asus::on_port(&hub, port));
    until("the first is seen", || state(&second) == (false, Some("taken".into()))).await;
    assert_eq!(ask("DELETE", to(""), None, false).await, done);
    assert!(hub.current(None, &|_| false).is_none());
    local.stop();
    until("the second takes over", || state(&second).0).await;
    second.stop();
}

#[test]
fn moving_pictures_from_files() {
    let dir = std::env::temp_dir().join(format!("candela-aura-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // Links are refused with administrator rights, so the folder's real path.
    let dir = std::fs::canonicalize(&dir).unwrap();
    let gif = |name: &str, colors: &[[u8; 4]]| {
        let frames = colors.iter().map(|c| (c.repeat(32 * 32), Duration::from_millis(200))).collect();
        let picture = picture::Picture::animation(32, 32, frames).unwrap();
        std::fs::write(dir.join(name), picture::encode(&picture, picture::Format::Gif).unwrap().bytes).unwrap();
    };
    gif("a.gif", &[[255, 0, 0, 255], [0, 0, 255, 255]]);
    let path = dir.join("a.gif").to_string_lossy().into_owned();
    let film = load(&path).unwrap();
    assert_eq!((film.keys.pictures.len(), film.rest.pictures.len()), (2, 2));
    assert_eq!((film.keys.pictures[0].pixels.len(), film.rest.pictures[0].pixels.len()), (132, 64));
    assert_eq!(film.lasts(), Duration::from_millis(400));
    assert_eq!(film.rest.pictures[1].pixels[0], (Rgb::new(0, 0, 255), 255));
    // With one of its own for everything but keyboards.
    gif("1Zone_a.gif", &[[0, 255, 0, 255], [0, 255, 0, 255], [255, 255, 255, 255]]);
    let film = load(&path).unwrap();
    assert_eq!(film.keys.pictures[0].pixels[0].0, Rgb::new(255, 0, 0));
    assert_eq!(film.rest.pictures[0].pixels[0].0, Rgb::new(0, 255, 0));
    std::fs::write(dir.join("b.gif"), "no picture").unwrap();
    for bad in ["b.gif", "c.gif", ""] {
        assert!(load(&dir.join(bad).to_string_lossy()).is_none(), "{bad}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
