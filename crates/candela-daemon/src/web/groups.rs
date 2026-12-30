//! `/api/groups`: devices that share one set of effects, like iCUE's memory: the
//! memory sticks (`memory`). See "Device groups" in `docs/develop/api/scene.md`.

use super::{ApiError, ApiJson, Lights, St, lock, parse_checked, scene_tags, switch_lights, try_update_scene};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use candela_core::scene::{DeviceScene, GROUPS, group_kind};
use serde_json::{Value, json};

/// `GET /api/groups`: every group with its connected members (in device order)
/// and whether it has effects of its own in the running scene.
pub(super) async fn list(State(s): St) -> Json<Value> {
    let cfg = lock(&s.config).clone();
    let snaps = s.devices.snapshot();
    let scene = lock(&s.engine).scene().clone();
    let groups: Vec<Value> = GROUPS
        .iter()
        .map(|(id, name, kind)| {
            let members: Vec<Value> = snaps
                .iter()
                .filter(|d| d.info.kind == *kind)
                .map(|d| {
                    json!({
                        "id": d.info.id,
                        "name": cfg.device(&d.info.id).name.unwrap_or(d.info.name.clone()),
                        "own": scene.devices.contains_key(&d.info.id),
                    })
                })
                .collect();
            json!({
                "id": id,
                "name": name,
                "kind": kind,
                "members": members,
                "linked": !scene.groups.contains_key(*id),
            })
        })
        .collect();
    Json(Value::Array(groups))
}

fn known(id: &str) -> Result<(), ApiError> {
    group_kind(id)
        .map(|_| ())
        .ok_or_else(|| ApiError::not_found(format!("no group {id}")))
}

/// `GET /api/groups/{id}/scene`: the group's shared effects in the running scene.
pub(super) async fn get_scene(State(s): St, Path(id): Path<String>) -> Result<Response, ApiError> {
    known(&id)?;
    let scene = lock(&s.engine).scene().groups.get(&id).cloned();
    Ok(scene_tags::tagged(&scene_tags::own(scene.as_ref()), json!({ "linked": scene.is_none(), "scene": scene })))
}

/// `PUT /api/groups/{id}/scene`: gives the group shared effects (unlinking its
/// members) or replaces them, in the active profile.
pub(super) async fn put_scene(
    State(s): St,
    Path(id): Path<String>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<Value>,
) -> Result<Response, ApiError> {
    let shared: DeviceScene = parse_checked(body)?;
    shared.check_limits().map_err(ApiError::bad)?;
    known(&id)?;
    let tag = scene_tags::own(Some(&shared));
    try_update_scene(&s, |scene| {
        scene_tags::check(&headers, &scene_tags::own(scene.groups.get(&id)))?;
        scene.groups.insert(id, shared);
        Ok(true)
    })?;
    Ok(scene_tags::tagged(&tag, json!({ "ok": true })))
}

/// `PATCH /api/groups/{id}/scene` with `{"off": true}`: the members' lights off in the
/// active profile, the group's effects kept; `{"off": false}` brings them back, or
/// links the members again when the group has nothing of its own.
pub(super) async fn patch_scene(
    State(s): St,
    Path(id): Path<String>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<Value>,
) -> Result<Response, ApiError> {
    let Lights { off } = parse_checked(body)?;
    known(&id)?;
    let mut tag = String::new();
    try_update_scene(&s, |scene| {
        scene_tags::check(&headers, &scene_tags::own(scene.groups.get(&id)))?;
        let changed = switch_lights(&mut scene.groups, &id, off);
        tag = scene_tags::own(scene.groups.get(&id));
        Ok(changed)
    })?;
    Ok(scene_tags::tagged(&tag, json!({ "ok": true })))
}

/// `DELETE /api/groups/{id}/scene`: the members follow the linked effects again.
pub(super) async fn delete_scene(
    State(s): St,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    known(&id)?;
    try_update_scene(&s, |scene| {
        scene_tags::check(&headers, &scene_tags::own(scene.groups.get(&id)))?;
        Ok(scene.groups.remove(&id).is_some())
    })?;
    Ok(scene_tags::tagged(&scene_tags::own(None), json!({ "ok": true })))
}
