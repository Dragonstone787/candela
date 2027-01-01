//! Packs over HTTP: screens with their pictures and looks out as one file, and in again
//! on another PC.

use super::setup::bytes;
use super::{BAD, FORBIDDEN, LAN, LOOPBACK, OK, TestApp};
use crate::state::lock;
use axum::http::StatusCode;
use candela_lcd::picture::{self, Format, Picture};
use serde_json::{Value, json};
use std::io::{Cursor, Read, Write};
use std::time::Duration;

fn json_of(b: &[u8]) -> Value {
    serde_json::from_slice(b).unwrap_or(Value::Null)
}

/// A photo with something in it, so that encoding it again isn't the same bytes.
fn photo() -> Vec<u8> {
    let px: Vec<u8> = (0..96 * 96_u32).flat_map(|i| [(i % 251) as u8, (i / 96 * 2) as u8, (i * 7 % 256) as u8, 255]).collect();
    picture::encode(&Picture::still(96, 96, px).unwrap(), Format::Jpeg).unwrap().bytes
}

fn animation() -> Vec<u8> {
    let frame = |c: [u8; 4]| (c.repeat(64 * 64), Duration::from_millis(500));
    let a = Picture::animation(64, 64, vec![frame([255, 0, 0, 255]), frame([0, 255, 0, 255])]).unwrap();
    picture::encode(&a, Format::Gif).unwrap().bytes
}

async fn upload(app: &TestApp, name: &str, file: Vec<u8>) -> String {
    let (status, _, body) = bytes(app, LOOPBACK, "POST", &format!("/api/lcd/pictures?name={name}"), file).await;
    assert_eq!(status, StatusCode::CREATED);
    json_of(&body)["id"].as_str().unwrap().to_string()
}

fn layout(background: &str, element: &str, sensor: &str) -> Value {
    json!({ "name": "Mine", "background": { "type": "image", "image": background }, "elements": [
        { "type": "image", "image": element, "rect": [0.6, 0.6, 0.3, 0.3] },
        { "type": "ring", "value": sensor, "min": 0, "max": 100, "center": [0.5, 0.5], "radius": 0.4, "thickness": 0.05 },
        { "type": "text", "text": "GPU {gpu.temp:0}", "pos": [0.5, 0.5], "size": 0.1 },
        { "type": "sparkline", "value": "gpu.power", "rect": [0.1, 0.8, 0.8, 0.1] } ] })
}

/// A pack of one screen with two pictures and a look.
async fn neon(app: &TestApp) -> Vec<u8> {
    let (still, moving) = (upload(app, "Skyline.jpg", photo()).await, upload(app, "Rings.gif", animation()).await);
    let body = json!({ "name": " Neon ", "author": "Joe",
        "screens": [{ "name": "Neon", "suits": "round", "size": [480, 480], "layout": layout(&still, &moving, "sensor:wireview/SERIAL42/pin1_current") }],
        "looks": [{ "name": "Neon", "scene": { "layers": [{ "name": "Blue", "effect": { "type": "solid", "color": "#0044ff" } }] } }] });
    let (status, headers, file) = bytes(app, LOOPBACK, "POST", "/api/packs/export", body.to_string().into_bytes()).await;
    // The test's helper sends bytes: the route wants JSON.
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{}", String::from_utf8_lossy(&file));
    drop(headers);
    let (status, headers, file) = export(app, &body).await;
    assert_eq!(status, OK, "{}", String::from_utf8_lossy(&file));
    assert!(headers["content-disposition"].to_str().unwrap().contains("filename=\"Neon.candela-pack\""));
    file
}

async fn export(app: &TestApp, body: &Value) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    use tower::ServiceExt;
    let mut req = axum::http::Request::builder()
        .method("POST")
        .uri("/api/packs/export")
        .header("host", "127.0.0.1:7733")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap();
    super::peer(&mut req, LOOPBACK);
    let resp = crate::web::router(std::sync::Arc::clone(&app.state)).oneshot(req).await.unwrap();
    let (status, headers) = (resp.status(), resp.headers().clone());
    (status, headers, axum::body::to_bytes(resp.into_body(), 1 << 27).await.unwrap().to_vec())
}

fn entry(file: &[u8], name: &str) -> Vec<u8> {
    let mut z = zip::ZipArchive::new(Cursor::new(file.to_vec())).unwrap();
    let mut out = Vec::new();
    z.by_name(name).unwrap().read_to_end(&mut out).unwrap();
    out
}

fn names(file: &[u8]) -> Vec<String> {
    zip::ZipArchive::new(Cursor::new(file.to_vec())).unwrap().file_names().map(|n| n.unwrap().into_owned()).collect()
}

/// A pack with this `pack.json` and these files.
fn packed(head: &Value, files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    z.start_file("pack.json", opts).unwrap();
    z.write_all(head.to_string().as_bytes()).unwrap();
    for (name, bytes) in files {
        z.start_file(*name, opts).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap().into_inner()
}

#[tokio::test]
async fn a_pack_takes_the_pictures_along_and_brings_them_to_another_pc() {
    let mine = TestApp::new("pack-out");
    let file = neon(&mine).await;
    let mut held = names(&file);
    held.sort();
    assert_eq!(held.len(), 4, "{held:?}");
    assert!(held[0] == "pack.json" && held[3] == "signature.json" && held.iter().any(|n| n.ends_with(".gif")) && held.iter().any(|n| n.ends_with(".jpg")), "{held:?}");
    let head = String::from_utf8(entry(&file, "pack.json")).unwrap();
    // No serial number; colours and sizes as they were written, not as `f32` prints.
    assert!(!head.contains("SERIAL42") && head.contains("sensor:own/pin1_current"), "{head}");
    assert!(head.contains("0.05") && !head.contains("0.0500000"), "{head}");

    // Another PC: what is in it, with a picture of the screen.
    let friend = TestApp::new("pack-in");
    let (status, _, body) = bytes(&friend, LOOPBACK, "POST", "/api/packs/read", file.clone()).await;
    let read = json_of(&body);
    assert_eq!(status, OK, "{read}");
    assert_eq!((&read["name"], &read["author"], &read["pictures"]), (&json!("Neon"), &json!("Joe"), &json!(2)));
    assert_eq!(read["screens"][0]["suits"], json!("round"));
    assert_eq!(read["screens"][0]["missing"], json!(3), "{}", read["screens"][0]["missing"]);
    let shown = read["screens"][0]["picture"].as_str().unwrap();
    assert!(shown.starts_with("data:image/jpeg;base64,") && shown.len() > 2000);
    assert_eq!(read["looks"][0]["scene"]["layers"][0]["name"], json!("Blue"));
    // Reading keeps nothing.
    assert!(friend.state.pictures.list().is_empty() && lock(&friend.state.config).screen_layouts.is_empty());

    // Added: the layout is the user's own, and draws pictures this PC keeps.
    let (status, _, body) = bytes(&friend, LOOPBACK, "POST", "/api/packs/add?screens=0", file.clone()).await;
    let added = json_of(&body);
    assert_eq!(status, OK, "{added}");
    let kept = friend.state.pictures.list();
    assert_eq!(kept.len(), 2);
    let mut called: Vec<&str> = kept.iter().map(|p| p.name.as_str()).collect();
    called.sort_unstable();
    assert_eq!(called, ["Rings.gif", "Skyline.jpg"]);
    let own = lock(&friend.state.config).screen_layouts.clone();
    assert_eq!((own.len(), own[0].name.as_str(), own[0].layout.name.as_str()), (1, "Neon", "Neon"));
    let drawn = own[0].layout.image_names();
    assert!(drawn.len() == 2 && drawn.iter().all(|id| friend.state.pictures.contains(id)), "{drawn:?}");
    assert_eq!(added["screens"][0]["name"], json!("Neon"));
    // Deleting one of them would take it from that layout: the list says which.
    let (_, _, body) = bytes(&friend, LOOPBACK, "GET", "/api/lcd/pictures", vec![]).await;
    for p in json_of(&body)["pictures"].as_array().unwrap() {
        assert_eq!((&p["used_by"], &p["used_by_layouts"]), (&json!([]), &json!(["Neon"])), "{p}");
    }

    // The same pack again: nothing twice, though the photo was encoded again.
    let (status, _, _) = bytes(&friend, LOOPBACK, "POST", "/api/packs/add?screens=0", file.clone()).await;
    assert_eq!((status, friend.state.pictures.list().len(), lock(&friend.state.config).screen_layouts.len()), (OK, 2, 1));
    // On the PC it came from, the pictures are there already.
    let (status, _, _) = bytes(&mine, LOOPBACK, "POST", "/api/packs/add?screens=0", file).await;
    assert_eq!((status, mine.state.pictures.list().len(), lock(&mine.state.config).screen_layouts.len()), (OK, 2, 1));
}

/// `file` with its entries as `change` leaves them.
fn rewritten(file: &[u8], change: impl Fn(&str, Vec<u8>) -> Option<Vec<u8>>) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for name in names(file) {
        if let Some(bytes) = change(&name, entry(file, &name)) {
            z.start_file(name.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(&bytes).unwrap();
        }
    }
    z.finish().unwrap().into_inner()
}

async fn signature(app: &TestApp, file: &[u8]) -> Value {
    let (status, _, body) = bytes(app, LOOPBACK, "POST", "/api/packs/read", file.to_vec()).await;
    assert_eq!(status, OK, "{}", String::from_utf8_lossy(&body));
    json_of(&body)["signature"].clone()
}

#[tokio::test]
async fn a_signature_shows_what_was_changed_and_who_made_it() {
    let (joe, friend) = (TestApp::new("pack-sign-joe"), TestApp::new("pack-sign-friend"));
    let file = neon(&joe).await;
    let own = signature(&joe, &file).await;
    assert_eq!((&own["is"], &own["author"]), (&json!("own"), &json!("Joe")));
    let code = own["code"].as_str().unwrap().to_string();
    assert_eq!(signature(&friend, &file).await, json!({ "is": "new", "author": "Joe", "code": code }));
    // Packed again without a change (another program's zip): still as it was signed.
    assert_eq!(signature(&friend, &rewritten(&file, |_, b| Some(b))).await["is"], json!("new"));

    // A word, a picture, a file more, a file less, the signature itself.
    let picture = names(&file).into_iter().find(|n| n.ends_with(".jpg")).unwrap();
    let word = rewritten(&file, |n, b| Some(if n == "pack.json" { String::from_utf8(b).unwrap().replace("Joe", "Jim").into_bytes() } else { b }));
    let other = rewritten(&file, |n, b| Some(if n == picture { animation() } else { b }));
    let less = rewritten(&file, |n, b| (n != picture).then_some(b));
    let spoilt = rewritten(&file, |n, b| Some(if n == "signature.json" { b"{}".to_vec() } else { b }));
    let more = {
        let mut z = zip::ZipWriter::new_append(Cursor::new(file.clone())).unwrap();
        z.start_file("pictures/more.png", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"x").unwrap();
        z.finish().unwrap().into_inner()
    };
    // Both pictures' lines of what was signed as the name of one file.
    let two: Vec<String> = names(&file).into_iter().filter(|n| n.starts_with("pictures/")).collect();
    let merged = {
        use sha2::Digest;
        let mut sorted = two.clone();
        sorted.sort_unstable();
        // The listing goes by name, and this name begins with the first picture's.
        let second = entry(&file, &sorted[1]);
        let hash: String = sha2::Sha256::digest(&second).iter().map(|b| format!("{b:02x}")).collect();
        let name = format!("{}\n{hash} {} {}", sorted[0], second.len(), sorted[1]);
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for n in ["pack.json", "signature.json", &sorted[0]] {
            z.start_file(if n == sorted[0] { name.as_str() } else { n }, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(&entry(&file, n)).unwrap();
        }
        z.finish().unwrap().into_inner()
    };
    for changed in [word, other, less, spoilt, more, merged] {
        assert_eq!(signature(&friend, &changed).await, json!({ "is": "changed" }));
        let (status, _, body) = bytes(&friend, LOOPBACK, "POST", "/api/packs/add?screens=0", changed).await;
        assert!(status == BAD && json_of(&body)["error"].as_str().unwrap().contains("changed after"), "{status}");
    }
    assert!(lock(&friend.state.config).pack_makers.is_empty() && friend.state.pictures.list().is_empty());
    // Without its signature it can be added, and says so.
    assert_eq!(signature(&friend, &rewritten(&file, |n, b| (n != "signature.json").then_some(b))).await, json!({ "is": "none" }));

    // Added: Joe is known now, and somebody else who signs as Joe isn't him.
    let (status, _, _) = bytes(&friend, LOOPBACK, "POST", "/api/packs/add", file.clone()).await;
    assert_eq!((status, lock(&friend.state.config).pack_makers.len()), (OK, 1));
    assert_eq!(signature(&friend, &file).await["is"], json!("known"));
    let stranger = TestApp::new("pack-sign-stranger");
    let theirs = signature(&friend, &neon(&stranger).await).await;
    assert!(theirs["is"] == json!("other") && theirs["code"] != json!(code), "{theirs}");
    // Joe's key under another name: said, with the name it had, also when that name is
    // one the friend knows from somebody else. Without a name it claims nothing.
    let named = async |author: &str| {
        let body = json!({ "name": "More", "author": author, "screens": [{ "name": "A", "suits": "square", "layout": { "elements": [] } }] });
        export(&joe, &body).await.2
    };
    crate::packs::signature::remember(&friend.state, "someone-elses", "Ann");
    for author in ["Jim", "Ann"] {
        assert_eq!(signature(&friend, &named(author).await).await, json!({ "is": "renamed", "author": "Joe", "code": code }));
    }
    for author in ["", "JOE"] {
        assert_eq!(signature(&friend, &named(author).await).await["is"], json!("known"), "{author}");
    }
    // The key stays the PC's own from pack to pack, and never shows.
    let again = neon(&joe).await;
    assert_eq!(signature(&friend, &again).await, json!({ "is": "known", "author": "Joe", "code": code }));
    let key = lock(&joe.state.config).pack_key.clone().unwrap();
    let settings = joe.get("/api/settings").await;
    assert!(!settings.to_string().contains(&key) && !String::from_utf8_lossy(&entry(&again, "signature.json")).contains(&key));
}

/// The fields of a text name sensors too: what says whose they are stays out of the file.
#[tokio::test]
async fn a_text_goes_out_without_what_belongs_to_this_pc() {
    let app = TestApp::new("pack-text");
    let text = "{sensor:wireview/20A1B2C3D4E5/pin1_current:1} A, {sensor:nvml/pci-1-0-0/hotspot} °C, {{literal}} {time:24}";
    let body = json!({ "name": "Text", "screens": [{ "name": "A", "suits": "square",
        "layout": { "elements": [{ "type": "text", "text": text, "pos": [0.5, 0.5], "size": 0.1 }] } }] });
    let (status, _, file) = export(&app, &body).await;
    assert_eq!(status, OK);
    let head = String::from_utf8(entry(&file, "pack.json")).unwrap();
    assert!(!head.contains("20A1B2C3D4E5"), "{head}");
    assert_eq!(json_of(head.as_bytes())["screens"][0]["layout"]["elements"][0]["text"],
        json!("{sensor:own/pin1_current:1} A, {sensor:nvml/pci-1-0-0/hotspot} °C, {{literal}} {time:24}"));
}

#[tokio::test]
async fn another_layout_of_the_same_name_gets_a_number() {
    let app = TestApp::new("pack-names");
    let screen = |text: &str| json!({ "name": "Clock", "suits": "square", "layout": { "elements": [{ "type": "text", "text": text, "pos": [0.5, 0.5], "size": 0.2 }] } });
    // The third is there already: not added again, and the answer says so by leaving it out.
    for (text, name) in [("{time}", json!("Clock")), ("{date}", json!("Clock 2")), ("{date}", Value::Null), ("{time.hour}", json!("Clock 3"))] {
        let (_, _, file) = export(&app, &json!({ "name": "P", "screens": [screen(text)] })).await;
        let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/packs/add?screens=0", file).await;
        assert_eq!((status, &json_of(&body)["screens"][0]["name"]), (OK, &name), "{text}");
    }
    assert_eq!(lock(&app.state.config).screen_layouts.len(), 3);
}

#[tokio::test]
async fn what_is_no_pack_or_cant_be_used_is_said_and_adds_nothing() {
    let app = TestApp::new("pack-bad");
    let ok = json!({ "name": "Good", "suits": "wide", "layout": { "elements": [] } });
    let head = |more: Value| {
        let mut h = json!({ "kind": "candela-pack", "format": 1, "name": "P" });
        h.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        h
    };
    for (file, says) in [
        (b"not a zip".to_vec(), "zip"),
        (packed(&json!({ "kind": "candela-setup", "format": 1 }), &[]), "not a Candela pack"),
        (packed(&head(json!({ "format": 3 })), &[]), "newer version"),
        (packed(&head(json!({ "screens": vec![ok.clone(); 17] })), &[]), "more than a pack may"),
    ] {
        let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/packs/read", file).await;
        let e = json_of(&body)["error"].as_str().unwrap_or_default().to_string();
        assert!(status == BAD && e.contains(says), "{says}: {status} {e}");
    }
    // One screen and one look this version can't use: the others can be added.
    let id = "0123456789abcdef";
    let broken = json!({ "name": "Odd", "suits": "round", "layout": { "elements": [{ "type": "hologram" }] } });
    let photo_of = json!({ "name": "Photo", "suits": "round", "layout": { "background": { "type": "image", "image": id }, "elements": [] } });
    let pack = packed(
        &head(json!({ "screens": [ok, broken, photo_of], "looks": [{ "name": "New", "scene": { "layers": [{ "name": "x", "effect": { "type": "plasma_storm" } }] } }],
            "pictures": [{ "id": id, "name": "x" }, { "id": "../../config", "name": "y" }] })),
        &[("pictures/0123456789abcdef.png", b"\x89PNG\r\n\x1a\nbroken".to_vec()), ("pictures/unused.gif", animation())],
    );
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/packs/read", pack.clone()).await;
    let read = json_of(&body);
    assert_eq!(status, OK, "{read}");
    assert_eq!(read["pictures"], json!(1), "only what a screen draws");
    assert!(read["screens"][0]["problem"].is_null() && read["screens"][1]["problem"].as_str().unwrap().contains("hologram"), "{read}");
    assert!(read["looks"][0]["problem"].is_string() && read["looks"][0]["scene"].is_null());
    for (screens, says) in [("1", "hologram"), ("7", "no screen 7"), ("x", "no place"), ("0,2", "the picture x")] {
        let (status, _, body) = bytes(&app, LOOPBACK, "POST", &format!("/api/packs/add?screens={screens}"), pack.clone()).await;
        let e = json_of(&body)["error"].as_str().unwrap_or_default().to_string();
        assert!(status == BAD && e.contains(says), "{screens}: {status} {e}");
    }
    assert!(app.state.pictures.list().is_empty() && lock(&app.state.config).screen_layouts.is_empty(), "nothing added");
    let (status, _, _) = bytes(&app, LOOPBACK, "POST", "/api/packs/add?screens=0", pack).await;
    assert_eq!((status, lock(&app.state.config).screen_layouts.len()), (OK, 1));
}

#[tokio::test]
async fn a_pack_with_a_picture_larger_than_an_upload_may_be_opens() {
    let app = TestApp::new("pack-large");
    let id = "0123456789abcdef";
    let large = crate::lcd::pictures::tests::padded(&animation(), (16 << 20) + (1 << 20));
    let head = json!({ "kind": "candela-pack", "format": 1, "name": "P", "pictures": [{ "id": id, "name": "Film" }],
        "screens": [{ "name": "Film", "suits": "round", "layout": { "background": { "type": "image", "image": id }, "elements": [] } }] });
    // As Candela writes packs it would be packed; stored here, so the test stays quick.
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    z.start_file("pack.json", opts).unwrap();
    z.write_all(head.to_string().as_bytes()).unwrap();
    z.start_file(format!("pictures/{id}.gif"), opts).unwrap();
    z.write_all(&large).unwrap();
    let pack = z.finish().unwrap().into_inner();
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/packs/read", pack.clone()).await;
    let read = json_of(&body);
    assert_eq!((status, &read["pictures"]), (OK, &json!(1)), "{read}");
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/packs/add?screens=0", pack).await;
    assert_eq!(status, OK, "{}", String::from_utf8_lossy(&body));
    assert_eq!(app.state.pictures.list().len(), 1);
}

#[tokio::test]
async fn an_export_needs_a_name_and_something_in_it() {
    let app = TestApp::new("pack-export");
    let scene = json!({ "layers": [{ "name": "Blue", "effect": { "type": "solid", "color": "#0044ff" } }] });
    for (body, says) in [
        (json!({ "name": "  ", "looks": [{ "name": "x", "scene": scene }] }), "name"),
        (json!({ "name": "P" }), "choose a screen, a look"),
        (json!({ "name": "P", "screens": [{ "name": "x", "suits": "round", "layout": "no_such" }] }), "no_such"),
        (json!({ "name": "P", "looks": [{ "name": "x", "scene": { "layers": 3 } }] }), "isn't a scene"),
    ] {
        let (status, _, body) = export(&app, &body).await;
        assert!(status == BAD && json_of(&body)["error"].as_str().unwrap().contains(says), "{says}: {}", String::from_utf8_lossy(&body));
    }
    // A look alone, and a built-in layout by its name. A picture that isn't kept any more is left out.
    let gone = json!({ "background": { "type": "image", "image": "0123456789abcdef" }, "elements": [] });
    let (status, _, file) = export(&app, &json!({ "name": "P", "looks": [{ "name": "x", "scene": scene }],
        "screens": [{ "name": "a", "suits": "round", "layout": "round_twin_rings" }, { "name": "b", "suits": "round", "layout": gone }] })).await;
    assert_eq!((status, names(&file)), (OK, vec!["pack.json".to_string(), "signature.json".to_string()]));
}

#[tokio::test]
async fn a_layout_has_a_picture_in_its_screens_proportions() {
    let app = TestApp::new("pack-picture");
    let of = async |body: Value| {
        use tower::ServiceExt;
        let mut req = axum::http::Request::builder()
            .method("POST")
            .uri("/api/lcd/layout/picture")
            .header("host", "127.0.0.1:7733")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(body.to_string()))
            .unwrap();
        super::peer(&mut req, LOOPBACK);
        let resp = crate::web::router(std::sync::Arc::clone(&app.state)).oneshot(req).await.unwrap();
        (resp.status(), axum::body::to_bytes(resp.into_body(), 1 << 24).await.unwrap().to_vec())
    };
    for (suits, size, want) in [("round", json!(null), (480, 480)), ("wide", json!([1280, 400]), (480, 150)), ("tall", json!([720, 1280]), (270, 480)), ("square", json!([99999, 1]), (480, 480))] {
        let (status, jpeg) = of(json!({ "layout": { "elements": [] }, "suits": suits, "size": size })).await;
        assert_eq!(status, OK);
        let p = picture::decode(&jpeg, &picture::Limits::default()).unwrap();
        assert_eq!((p.width(), p.height()), want, "{suits}");
    }
    assert_eq!(of(json!({ "layout": { "elements": [{ "type": "hologram" }] }, "suits": "round" })).await.0, BAD);
}

#[tokio::test]
async fn only_this_pc_opens_and_adds_packs() {
    let app = TestApp::new("pack-far");
    let file = neon(&app).await;
    for uri in ["/api/packs/export", "/api/packs/read", "/api/packs/add?screens=0"] {
        let (status, _, _) = bytes(&app, LAN, "POST", uri, file.clone()).await;
        assert!(status == FORBIDDEN || status == StatusCode::UNAUTHORIZED, "{uri}: {status}");
    }
    assert!(lock(&app.state.config).screen_layouts.is_empty());
}

/// A game effect on a game's health, a reaction to its kill and an area, as the website
/// sends them.
fn far_cry() -> Value {
    let pulse = json!({ "duration_ms": 1200, "tracks": [{ "motion": "heartbeat", "colors": ["#ff0000"] }] });
    json!({ "name": "Far Cry 6", "game": "icue_farcry6",
        "effects": [{ "id": "k3f9", "name": "Low health", "when": { "type": "value", "signal": "icue_farcry6.health" },
            "levels": [{ "from": 0.0, "animation": pulse }, { "from": 30.0 }] }],
        "reactions": [{ "event": "icue_farcry6.kill", "effect": { "type": "animation", "duration_ms": 800,
            "tracks": [{ "motion": "flash", "colors": ["#ffffff"] }] } }] })
}

#[tokio::test]
async fn a_pack_carries_games_animations_and_areas_and_then_says_format_two() {
    let (mine, friend) = (TestApp::new("pack-games-out"), TestApp::new("pack-games-in"));
    let wasd = json!([{ "keys": ["KeyW", "KeyA", "KeyS", "KeyD"] }]);
    let rise = json!({ "duration_ms": 1600, "tracks": [{ "motion": "rise", "colors": ["#ffc000"], "area": wasd }] });
    let body = json!({ "name": "Far Cry", "author": "Joe", "games": [far_cry()],
        "animations": [{ "name": " Level up ", "animation": rise }], "areas": [{ "name": "WASD", "area": wasd }] });
    let (status, _, file) = export(&mine, &body).await;
    assert_eq!(status, OK, "{}", String::from_utf8_lossy(&file));
    let head = json_of(&entry(&file, "pack.json"));
    assert_eq!((&head["format"], &head["animations"][0]["name"]), (&json!(2), &json!("Level up")), "{head}");
    assert_eq!(head["games"][0]["effects"][0]["levels"][1], json!({ "from": 30.0 }), "as it was sent");

    let (status, _, body) = bytes(&friend, LOOPBACK, "POST", "/api/packs/read", file.clone()).await;
    let read = json_of(&body);
    assert_eq!(status, OK, "{read}");
    assert_eq!((&read["signature"]["is"], &read["games"][0]["game"]), (&json!("new"), &json!("icue_farcry6")), "{read}");
    assert_eq!(read["games"][0]["reactions"][0]["event"], json!("icue_farcry6.kill"));
    assert_eq!((&read["animations"][0]["animation"], &read["areas"][0]["area"]), (&rise, &wasd));
    // Without a game, an animation or an area a pack stays one older versions open.
    let scene = json!({ "layers": [{ "name": "Blue", "effect": { "type": "solid", "color": "#0044ff" } }] });
    let (status, _, file) = export(&mine, &json!({ "name": "P", "looks": [{ "name": "x", "scene": scene }] })).await;
    assert_eq!((status, &json_of(&entry(&file, "pack.json"))["format"]), (OK, &json!(1)));
    // A changed format shows as a change.
    let old = rewritten(&file, |name, bytes| {
        Some(if name == "pack.json" { String::from_utf8(bytes).unwrap().replace("\"format\": 1", "\"format\": 2").into_bytes() } else { bytes })
    });
    assert_eq!(signature(&friend, &old).await["is"], json!("changed"));
}

#[tokio::test]
async fn a_game_animation_or_area_this_version_cant_use_is_said_and_the_rest_reads() {
    let app = TestApp::new("pack-games-bad");
    let mut odd_game = far_cry();
    odd_game["effects"][0]["levels"][0]["animation"]["tracks"][0]["motion"] = json!("hologram");
    let head = json!({ "kind": "candela-pack", "format": 2, "name": "P",
        "games": [odd_game, far_cry(), { "name": "Empty", "game": "cs2" }],
        "animations": [{ "name": "New", "animation": { "duration_ms": 50, "tracks": [{ "motion": "still" }] } },
            { "name": "Good", "animation": { "duration_ms": 500, "tracks": [{ "motion": "still" }] } }],
        "areas": [{ "name": "Odd", "area": [] }, { "name": "All", "area": [{}] }] });
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/packs/read", packed(&head, &[])).await;
    let read = json_of(&body);
    assert_eq!(status, OK, "{read}");
    let games = read["games"].as_array().unwrap();
    assert!(games[0]["problem"].as_str().unwrap().contains("hologram") && games[0]["game"] == json!("icue_farcry6"), "{read}");
    assert!(games[0]["effects"].is_null() && games[1]["problem"].is_null() && games[1]["effects"].is_array());
    assert!(games[2]["problem"].as_str().unwrap().contains("no effects"), "{read}");
    assert!(read["animations"][0]["problem"].as_str().unwrap().contains("100 to 20000") && read["animations"][1]["problem"].is_null(), "{read}");
    assert!(read["areas"][0]["problem"].is_string() && read["areas"][1]["area"] == json!([{}]), "{read}");
    // More than a pack may hold.
    let many = json!({ "kind": "candela-pack", "format": 2, "name": "P", "games": vec![far_cry(); 17] });
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/packs/read", packed(&many, &[])).await;
    assert!(status == BAD && json_of(&body)["error"].as_str().unwrap().contains("more than a pack may"));
    // Exported, the same is refused, in words.
    let mut bad_id = far_cry();
    bad_id["game"] = json!("Far Cry/6");
    let still = json!({ "name": "x", "animation": { "duration_ms": 500, "tracks": [{ "motion": "still" }] } });
    for (body, says) in [
        (json!({ "name": "P", "games": [bad_id] }), "no game's id"),
        (json!({ "name": "P", "games": [{ "name": "Empty", "game": "cs2" }] }), "no effects and no reactions"),
        (json!({ "name": "P", "animations": vec![still; 65] }), "at most 16 games, 64 animations"),
        (json!({ "name": "P", "areas": [{ "name": "", "area": [{}] }] }), "has no name"),
    ] {
        let (status, _, body) = export(&app, &body).await;
        assert!(status == BAD && json_of(&body)["error"].as_str().unwrap().contains(says), "{says}: {}", String::from_utf8_lossy(&body));
    }
}

#[tokio::test]
async fn a_pack_no_candela_could_open_isnt_made() {
    let app = TestApp::new("pack-too-big");
    let keys = json!({ "keys": vec!["KeyW"; 250] });
    let track = json!({ "motion": "still", "area": [keys, keys] });
    let animation = json!({ "name": "A", "animation": { "duration_ms": 500, "tracks": vec![track; 8] } });
    // Small enough to send, and too large once written with its line breaks.
    let (status, _, body) = export(&app, &json!({ "name": "Big", "animations": vec![animation; 64] })).await;
    assert_eq!(status, BAD);
    assert!(json_of(&body)["error"].as_str().unwrap().contains("too much for one pack"), "{}", String::from_utf8_lossy(&body));
}
