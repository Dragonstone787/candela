//! The adapters endpoints: every game integration with its runtime state, and the
//! user's adapter files (`adapters/*.json` next to the configuration file).
//!
//! Adapter ids are checked (`[a-z0-9_]{1,64}`) before they are used in any path.
//! Files are written atomically and, while Candela has administrator rights,
//! never through a link (see `candela_games::files`). A change starts only the
//! adapter it concerns again; Reload starts them all again.
//!
//! Everything that writes (saving, deleting, reloading) is for this PC only: a
//! script adapter starts a program, and the service may listen on the network.
//! Pushes stay open to anyone with the adapter's token, which only this PC is
//! shown.

use crate::games;
use crate::state::{AppState, GameEntry, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use candela_core::GameStatus;
use candela_games::{AdapterInfo, PushError, files};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Largest adapter file read back for the editor, in bytes (the loader's limit).
const MAX_FILE: u64 = 1 << 20;

/// The largest body `PUT /api/adapters/{id}` reads: many times any real definition
/// (the templates are a few kilobytes), and small enough that the file written from
/// it (indented) stays within what the loader reads, [`MAX_FILE`]. Larger bodies
/// get 413 before they are read whole.
pub const MAX_BODY: usize = 256 << 10;

/// Whether `id` is a valid adapter id: 1 to 64 of `a-z`, `0-9` and `_`.
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn check_id(id: &str) -> Result<(), ApiError> {
    if valid_id(id) {
        Ok(())
    } else {
        Err(ApiError::bad(
            "adapter ids are 1 to 64 lowercase letters, digits and _",
        ))
    }
}

/// `GET /api/adapters`: file information merged with the runtime state. Push
/// tokens are only shown to this PC.
pub async fn list(State(s): St, peer: Option<Peer>) -> ApiResult {
    let local = from_this_pc(peer).is_ok();
    let infos = lock(&s.adapters).clone();
    let games = crate::games::shown(&s, local);
    let enabled = lock(&s.config).games.adapters;
    let token = |id: &str| {
        if local {
            s.game_ctx.push.token(id)
        } else {
            None
        }
    };
    let dir = s.game_ctx.adapters_dir.clone();
    let mut list: Vec<Value> = infos
        .iter()
        .map(|a| {
            let runtime = games.get(&a.id).filter(|_| a.enabled && a.error.is_none());
            let mut v = adapter_view(a, runtime, token(&a.id));
            if !local {
                without_paths(&mut v, &dir);
            }
            v
        })
        .collect();
    // Running integrations the loader did not list (should not happen).
    for g in games
        .values()
        .filter(|g| !infos.iter().any(|a| a.id == g.id))
    {
        let info = AdapterInfo {
            id: g.id.clone(),
            name: g.name.clone(),
            kind: g.kind.clone(),
            builtin: g.kind == "builtin",
            enabled: true,
            file: None,
            error: None,
            process: None,
            steam_app: None,
        };
        list.push(adapter_view(&info, Some(g), None));
    }
    let checked = dir.clone();
    let dir_error = blocking(move || files::check_dir(&checked).err().map(|e| e.to_string())).await?;
    let shown = |text: String| if local { text } else { hidden(&text, &dir) };
    Ok(Json(json!({
        // Paths hold the account's name: for this PC only.
        "dir": local.then(|| dir.display().to_string()),
        "dir_error": dir_error.map(shown),
        "enabled": enabled,
        "adapters": list,
    })))
}

/// `text` without the adapters' folder `dir`, which holds the account's name: a
/// path in it reads as its file's name.
fn hidden(text: &str, dir: &std::path::Path) -> String {
    let dir = dir.display().to_string();
    text.replace(&format!("{dir}{}", std::path::MAIN_SEPARATOR), "").replace(&dir, "…")
}

/// An adapter's view for another computer: its file by name only, and its error
/// without the folder ([`hidden`]).
fn without_paths(v: &mut Value, dir: &std::path::Path) {
    for key in ["file", "error"] {
        if let Some(text) = v[key].as_str() {
            v[key] = json!(hidden(text, dir));
        }
    }
}

fn adapter_view(a: &AdapterInfo, runtime: Option<&GameEntry>, push_token: Option<String>) -> Value {
    let status = runtime
        .map(|g| g.status.clone())
        .unwrap_or_else(|| GameStatus {
            game: a.id.clone(),
            ..Default::default()
        });
    json!({
        "id": a.id,
        "name": a.name,
        "kind": a.kind,
        "builtin": a.builtin,
        "enabled": a.enabled,
        "file": a.file.as_ref().map(|f| f.display().to_string()),
        "error": a.error,
        "status": status,
        "diagnostics": runtime.map(|g| g.diagnostics.clone()).unwrap_or_default(),
        "values": runtime.map(|g| g.values.clone()).unwrap_or_default(),
        "signals": runtime.map(|g| g.signals.clone()).unwrap_or_default(),
        "events": runtime.map(|g| g.events.clone()).unwrap_or_default(),
        "push_url": (a.kind == "http_push").then(|| format!("/api/adapters/{}/push", a.id)),
        "push_token": push_token.filter(|_| a.kind == "http_push"),
    })
}

/// `GET /api/adapters/templates`
pub async fn templates() -> Json<Value> {
    Json(json!({ "templates": candela_games::adapter_templates() }))
}

/// The file of user adapter `id`: the file it was loaded from, or else
/// `<dir>/<id>.json` (which may not exist yet). `None` for built-in integrations.
fn adapter_path(s: &AppState, id: &str) -> Option<PathBuf> {
    let adapters = lock(&s.adapters);
    let mut matching = adapters.iter().filter(|a| a.id == id);
    match matching.find(|a| a.builtin || a.file.is_some()) {
        Some(a) if a.builtin => None,
        Some(a) => a.file.clone(),
        None => Some(s.game_ctx.adapters_dir.join(format!("{id}.json"))),
    }
}

/// The load error of user adapter `id`, if it has one.
fn load_error(s: &AppState, id: &str) -> Option<String> {
    lock(&s.adapters)
        .iter()
        .find(|a| a.id == id && !a.builtin)
        .and_then(|a| a.error.clone())
}

/// `GET /api/adapters/{id}`: `{"id", "file", "definition", "error"}`. A file that
/// is not valid JSON comes back with `"definition": null` and its `text`. Another
/// computer sees a `token` set in the file as `"(hidden)"`, and no `text`.
pub async fn get_one(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    check_id(&id)?;
    let local = from_this_pc(peer).is_ok();
    let path = adapter_path(&s, &id)
        .ok_or_else(|| ApiError::not_found(format!("{id} is built in and has no adapter file")))?;
    let file = path.clone();
    let text = blocking(move || files::read_text(&file, MAX_FILE))
        .await?
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => ApiError::not_found(format!("no adapter {id}")),
            _ if local => ApiError::internal(format!("cannot read {}: {e}", path.display())),
            _ => ApiError::internal(format!("cannot read {}: {e}", hidden(&path.display().to_string(), &s.game_ctx.adapters_dir))),
        })?;
    let mut error = load_error(&s, &id);
    let mut file = path.display().to_string();
    if !local {
        let dir = &s.game_ctx.adapters_dir;
        file = hidden(&file, dir);
        error = error.map(|e| hidden(&e, dir));
    }
    Ok(Json(match serde_json::from_str::<Value>(&text) {
        Ok(mut definition) => {
            if !local && let Some(token) = definition.get_mut("token").filter(|t| !t.is_null()) {
                *token = json!("(hidden)");
            }
            json!({ "id": id, "file": file, "definition": definition, "error": error })
        }
        Err(e) => json!({
            "id": id, "file": file, "definition": null, "text": local.then_some(text),
            "error": error.unwrap_or_else(|| format!("not valid JSON: {e}")),
        }),
    }))
}

/// Fills in a missing `id`, or checks that it is the path id.
fn set_definition_id(def: &mut Value, id: &str) -> Result<(), ApiError> {
    let obj = def
        .as_object_mut()
        .ok_or_else(|| ApiError::bad("an adapter definition is a JSON object"))?;
    match obj.get("id") {
        None | Some(Value::Null) => {
            obj.insert("id".into(), Value::String(id.to_string()));
            Ok(())
        }
        Some(Value::String(v)) if v == id => Ok(()),
        Some(other) => Err(ApiError::bad(format!(
            "the definition's id ({other}) must be the id in the path ({id})"
        ))),
    }
}

/// `PUT /api/adapters/{id}`: validates, writes the file and starts the adapter
/// (again). From this PC only.
pub async fn put_one(
    State(s): St,
    peer: Option<Peer>,
    Path(id): Path<String>,
    ApiJson(mut def): ApiJson<Value>,
) -> ApiResult {
    from_this_pc(peer)?;
    check_id(&id)?;
    set_definition_id(&mut def, &id)?;
    let path = adapter_path(&s, &id).ok_or_else(|| {
        ApiError::bad(format!(
            "{id} is the id of a built-in integration; choose another"
        ))
    })?;
    let checked = candela_games::validate_adapter(&def).map_err(ApiError::bad)?;
    if checked != id {
        return Err(ApiError::bad(format!(
            "the definition's id ({checked}) must be the id in the path ({id})"
        )));
    }
    let mut text = serde_json::to_string_pretty(&def).map_err(ApiError::internal)?;
    text.push('\n');
    if text.len() as u64 > MAX_FILE {
        return Err(ApiError::bad(format!(
            "the adapter's file would be larger than {} KiB, more than Candela reads",
            MAX_FILE >> 10
        )));
    }
    let st = Arc::clone(&s);
    blocking(move || {
        let added = !path.exists();
        files::write(&path, text.as_bytes())
            .map_err(|e| ApiError::internal(format!("cannot write {}: {e}", path.display())))?;
        tracing::info!("adapter {id:?} saved");
        games::reload_changed(&st);
        if added && id == candela_core::scene::minecraft::ID {
            add_minecraft_lighting(&st);
        }
        Ok(())
    })
    .await??;
    Ok(Json(json!({ "ok": true })))
}

/// Adding Minecraft (saving a `minecraft` adapter where there was none, as the
/// Games page's Add does with the example) gives the selected profile the game's
/// default reactions and tints, as adding War Thunder does: once, and not where
/// the profile has Minecraft lighting of its own (see
/// `candela_core::scene::minecraft`). A profile without room for them is left as
/// it was.
fn add_minecraft_lighting(s: &AppState) {
    {
        let ps = lock(&s.profile);
        let mut cfg = lock(&s.config);
        let name = cfg.active_profile.clone();
        let Some(scene) = cfg.profiles.get_mut(&name) else { return };
        match candela_core::scene::minecraft::add_defaults(scene) {
            Ok(true) => {}
            Ok(false) => return,
            Err(e) => {
                tracing::warn!("profile {name:?} has no room for Minecraft's lighting: {e}");
                return;
            }
        }
        if ps.active == name
            && let Err(e) = lock(&s.engine).set_scene(scene.clone())
        {
            tracing::warn!("profile {name:?} with Minecraft's lighting: {e}");
        }
    }
    s.save_config();
}

/// `DELETE /api/adapters/{id}`: deletes the file and stops the adapter. From this
/// PC only.
pub async fn delete_one(State(s): St, peer: Option<Peer>, Path(id): Path<String>) -> ApiResult {
    from_this_pc(peer)?;
    check_id(&id)?;
    let path = adapter_path(&s, &id)
        .ok_or_else(|| ApiError::not_found(format!("{id} is built in and has no adapter file")))?;
    let st = Arc::clone(&s);
    blocking(move || match files::remove(&path) {
        Ok(()) => {
            tracing::info!("adapter {id:?} deleted");
            games::reload_changed(&st);
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(ApiError::not_found(format!("no adapter {id}")))
        }
        Err(e) => Err(ApiError::internal(format!(
            "cannot delete {}: {e}",
            path.display()
        ))),
    })
    .await??;
    Ok(Json(json!({ "ok": true })))
}

/// `POST /api/adapters/reload`: starts every integration again. From this PC only.
pub async fn reload(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let r = blocking(move || games::spawn_all(&st)).await?;
    Ok(Json(
        json!({ "ok": true, "adapters": r.running, "errors": r.errors }),
    ))
}

/// `POST /api/adapters/{id}/push`: hands any JSON document to an `http_push`
/// adapter, with its token in `?token=` (or `auth.token` in the body): every push
/// adapter has one (set in its file, or made by Candela). The body is read
/// whatever its content type, since games send all kinds. Open to other
/// computers: the token is what keeps them out.
pub async fn push(
    State(s): St,
    Path(id): Path<String>,
    Query(query): Query<BTreeMap<String, String>>,
    body: Bytes,
) -> ApiResult {
    let doc: Value = serde_json::from_slice(&body)
        .map_err(|e| ApiError::bad(format!("the body must be a JSON document: {e}")))?;
    s.game_ctx
        .push
        .push(&id, doc, query.get("token").map(String::as_str))
        .map_err(|e| match e {
            PushError::BadToken => ApiError::forbidden(format!("{id}: {e}")),
            _ => ApiError::not_found(format!("no http_push adapter {id} is loaded")),
        })?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_checked_before_paths() {
        for id in ["cs2", "war_thunder", "a", &"x".repeat(64)] {
            assert!(valid_id(id), "{id}");
        }
        for id in [
            "",
            "CS2",
            "cs-2",
            "../config",
            "a/b",
            "a.json",
            "é",
            &"x".repeat(65),
        ] {
            assert!(!valid_id(id), "{id}");
        }
    }

    #[test]
    fn definition_ids_are_filled_in_or_checked() {
        let mut def = json!({ "type": "http_push" });
        set_definition_id(&mut def, "cs2").unwrap();
        assert_eq!(def["id"], "cs2");
        assert!(set_definition_id(&mut json!({ "id": "cs2" }), "cs2").is_ok());
        assert!(set_definition_id(&mut json!({ "id": "other" }), "cs2").is_err());
        assert!(set_definition_id(&mut json!({ "id": 5 }), "cs2").is_err());
        assert!(set_definition_id(&mut json!([1]), "cs2").is_err());
    }

    /// Sensor aliases (`cpu.temp`), hardware readings (`sensor:<id>`) and the AIO
    /// readings (`aio.coolant_temp`) can't be shadowed by an adapter's id.
    #[test]
    fn the_names_others_publish_are_reserved() {
        let mut names: Vec<String> = candela_sensors::alias_catalog()
            .into_iter()
            .map(|d| d.name)
            .collect();
        for aio in ["aio.coolant_temp", "aio.pump_rpm", "aio.fan_rpm"] {
            assert!(crate::lcd::reading_desc(aio).is_some(), "{aio}");
            names.push(aio.into());
        }
        names.push("sensor:hwmon/k10temp/temp1".into());
        for name in names {
            let first = name.split(['.', ':']).next().unwrap();
            let e = candela_games::validate_adapter(&json!({ "id": first, "type": "http_push" }))
                .unwrap_err();
            assert!(e.contains("reserved"), "{name}: {e}");
        }
    }

    mod routes {
        use super::*;
        use crate::config::{Config, Overrides};
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt;

        struct App {
            state: Arc<AppState>,
            dir: PathBuf,
        }

        impl App {
            fn new(name: &str) -> Self {
                let dir = std::env::temp_dir().join(format!(
                    "candela-adapter-routes-{name}-{}",
                    std::process::id()
                ));
                let _ = std::fs::remove_dir_all(&dir);
                let mut cfg = Config::default();
                cfg.games.war_thunder.enabled = false;
                let overrides = Overrides {
                    demo: true,
                    no_hid: true,
                    ..Default::default()
                };
                Self {
                    state: AppState::new(cfg, dir.join("config.json"), overrides),
                    dir,
                }
            }

            /// Sends a request from `from` (this PC is 127.0.0.1).
            async fn call(
                &self,
                method: &str,
                uri: &str,
                body: Option<Value>,
                from: [u8; 4],
            ) -> (StatusCode, Value) {
                let mut req = Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("host", "127.0.0.1:7733")
                    .header("content-type", "application/json")
                    .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
                    .unwrap();
                req.extensions_mut().insert(axum::extract::ConnectInfo(
                    std::net::SocketAddr::from((from, 50_000)),
                ));
                crate::web::pairing::pair_for_test(&self.state, &mut req);
                let resp = crate::web::router(Arc::clone(&self.state))
                    .oneshot(req)
                    .await
                    .unwrap();
                let status = resp.status();
                let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
                    .await
                    .unwrap();
                (
                    status,
                    serde_json::from_slice(&bytes).unwrap_or(Value::Null),
                )
            }
        }

        impl Drop for App {
            fn drop(&mut self) {
                games::stop_all(&self.state);
                self.state.devices.stop_all();
                let _ = std::fs::remove_dir_all(&self.dir);
            }
        }

        const HERE: [u8; 4] = [127, 0, 0, 1];
        const LAN: [u8; 4] = [192, 168, 1, 50];

        #[tokio::test]
        async fn writes_are_for_this_pc_and_pushes_need_the_token() {
            let app = App::new("guards");
            let script = json!({ "type": "script", "command": ["sh", "-c", "exit 0"] });
            // Another computer can't create, delete or reload adapters.
            assert_eq!(
                app.call("PUT", "/api/adapters/evil", Some(script), LAN)
                    .await
                    .0,
                StatusCode::FORBIDDEN
            );
            assert!(!app.dir.join("adapters").join("evil.json").exists());
            let push = json!({ "type": "http_push", "token": "secret-1" });
            let (status, v) = app
                .call("PUT", "/api/adapters/game", Some(push), HERE)
                .await;
            assert_eq!(status, StatusCode::OK, "{v}");
            assert_eq!(
                app.call("DELETE", "/api/adapters/game", None, LAN).await.0,
                StatusCode::FORBIDDEN
            );
            assert_eq!(
                app.call("POST", "/api/adapters/reload", None, LAN).await.0,
                StatusCode::FORBIDDEN
            );
            assert!(app.dir.join("adapters").join("game.json").exists());

            // Pushes come from anywhere, with the token.
            let uri = "/api/adapters/game/push";
            assert_eq!(
                app.call("POST", uri, Some(json!({ "a": 1 })), LAN).await.0,
                StatusCode::FORBIDDEN
            );
            let with = format!("{uri}?token=secret-1");
            assert_eq!(
                app.call("POST", &with, Some(json!({ "a": 1 })), LAN)
                    .await
                    .0,
                StatusCode::OK
            );

            // The token is shown on this PC only.
            let here = app.call("GET", "/api/adapters", None, HERE).await.1;
            let lan = app.call("GET", "/api/adapters", None, LAN).await.1;
            let game = |v: &Value| {
                v["adapters"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|a| a["id"] == "game")
                    .cloned()
                    .unwrap()
            };
            assert_eq!(game(&here)["push_token"], "secret-1");
            assert_eq!(game(&lan)["push_token"], Value::Null);
            assert_eq!(
                app.call("GET", "/api/adapters/game", None, LAN).await.1["definition"]["token"],
                "(hidden)"
            );
            assert_eq!(
                app.call("GET", "/api/adapters/game", None, HERE).await.1["definition"]["token"],
                "secret-1"
            );

            // Without a token in the file, the adapter gets a random one.
            let (status, _) = app
                .call(
                    "PUT",
                    "/api/adapters/other",
                    Some(json!({ "type": "http_push" })),
                    HERE,
                )
                .await;
            assert_eq!(status, StatusCode::OK);
            let list = app.call("GET", "/api/adapters", None, HERE).await.1;
            let other = list["adapters"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["id"] == "other")
                .cloned()
                .unwrap();
            let token = other["push_token"].as_str().unwrap().to_string();
            assert_eq!(token.len(), 32);
            let push_other = "/api/adapters/other/push";
            assert_eq!(
                app.call("POST", push_other, Some(json!({ "a": 1 })), HERE)
                    .await
                    .0,
                StatusCode::FORBIDDEN
            );
            let with = format!("{push_other}?token={token}");
            assert_eq!(
                app.call("POST", &with, Some(json!({ "a": 1 })), HERE)
                    .await
                    .0,
                StatusCode::OK
            );

            // This PC may delete and reload.
            assert_eq!(
                app.call("DELETE", "/api/adapters/game", None, HERE).await.0,
                StatusCode::OK
            );
            assert_eq!(
                app.call("POST", "/api/adapters/reload", None, HERE).await.0,
                StatusCode::OK
            );
        }

        /// The definition that made the service allocate 578 MB is refused (with a
        /// message), and bodies beyond [`MAX_BODY`] aren't read.
        #[tokio::test]
        async fn definitions_are_bounded() {
            let app = App::new("bounded");
            let events: Vec<Value> = (0..512)
                .map(|i| json!({ "name": format!("e{i}"), "path": "/a", "on": "match", "pattern": "\\w{20}" }))
                .collect();
            let flood = json!({ "type": "http_push", "events": events });
            let (status, v) = app
                .call("PUT", "/api/adapters/flood", Some(flood), HERE)
                .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
            assert!(
                v["error"].as_str().unwrap().contains("at most 64 regular expressions"),
                "{v}"
            );
            let huge = json!({ "type": "http_push", "description": "x".repeat(MAX_BODY) });
            let (status, _) = app
                .call("PUT", "/api/adapters/huge", Some(huge), HERE)
                .await;
            assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
            // A definition that fits the body but not, indented, the file: refused too.
            let deep = (0..118).fold(json!(1), |v, _| json!([v]));
            let wide = json!({ "type": "http_push", "signals": (0..40).map(|i| json!({
                "name": format!("s{i}"), "path": "/a", "when": { "path": "/b", "equals": deep.clone() }
            })).collect::<Vec<_>>() });
            assert!(wide.to_string().len() < MAX_BODY);
            let (status, v) = app
                .call("PUT", "/api/adapters/wide", Some(wide), HERE)
                .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
            assert!(v["error"].as_str().unwrap().contains("larger than 1024 KiB"), "{v}");
            assert!(!app.dir.join("adapters").join("wide.json").exists());
        }
    }
}
