//! What a profile sets on devices that keep settings themselves (a mouse's DPI
//! stages and polling rate): `devices` of its `profile_settings`, option values by
//! device id. Only options a driver marks [`DeviceOption::for_now`] can be in it. They
//! are set for now, never saved on the device, and the device's own values come back
//! when the profile ends (see `devices/for_now.rs`).

use crate::devices::for_now::{Progress, Values, Wishes};
use crate::devices::{DeviceManager, DeviceSnapshot, Health, WorkerState};
use crate::state::{AppState, lock};
use serde_json::Value;
use std::collections::BTreeMap;

/// Limits for what a profile may name.
const MAX_DEVICES: usize = 16;
const MAX_OPTIONS: usize = 32;
const MAX_ID: usize = 256;
const MAX_KEY: usize = 64;
const MAX_TEXT: usize = 64;

/// Checks a profile's devices as far as that goes without them, and leaves out those
/// it sets nothing on.
pub fn check_form(devices: Wishes) -> Result<Wishes, String> {
    let kept: Wishes = devices.into_iter().filter(|(_, v)| !v.is_empty()).collect();
    if kept.len() > MAX_DEVICES {
        return Err(format!("a profile sets at most {MAX_DEVICES} devices"));
    }
    let plain = |s: &str, max: usize| !s.trim().is_empty() && s.len() <= max && !s.chars().any(char::is_control);
    for (id, values) in &kept {
        if !plain(id, MAX_ID) {
            return Err(format!("a device's id is 1 to {MAX_ID} characters"));
        }
        if values.len() > MAX_OPTIONS {
            return Err(format!("{id}: a profile sets at most {MAX_OPTIONS} settings of a device"));
        }
        for (key, value) in values {
            let fits = match value {
                Value::Bool(_) | Value::Number(_) => true,
                Value::String(s) => plain(s, MAX_TEXT),
                _ => false,
            };
            if !plain(key, MAX_KEY) || !fits {
                return Err(format!("{id}: {key:?} is no setting a profile can have"));
            }
        }
    }
    Ok(kept)
}

/// Why a profile's devices were refused.
#[derive(Debug, PartialEq)]
pub enum Refused {
    NotFound(String),
    Invalid(String),
}

/// Checks what a profile is to set on devices against the devices themselves, and
/// returns it as they write it. What the profile had `before` may stay for a device
/// that isn't there.
pub fn check(manager: &DeviceManager, devices: Wishes, before: &Wishes) -> Result<Wishes, Refused> {
    let devices = check_form(devices).map_err(Refused::Invalid)?;
    let here = manager.snapshot();
    let mut out = Wishes::new();
    for (id, values) in devices {
        let device = find(manager, &here, &id);
        let mut fitted = Values::new();
        for (key, value) in values {
            let option = device.and_then(|d| d.options.iter().find(|o| o.key == key && o.for_now));
            let value = match (option, device) {
                (Some(o), Some(d)) => o.fit(&value).map_err(|e| Refused::Invalid(format!("{}: {e}", d.info.said())))?,
                _ if before.get(&id).and_then(|v| v.get(&key)) == Some(&value) => value,
                (_, Some(d)) => return Err(Refused::Invalid(format!("{}: a profile can't set {key}", d.info.said()))),
                (_, None) => return Err(Refused::NotFound(format!("no device {id}"))),
            };
            fitted.insert(key, value);
        }
        out.insert(id, fitted);
    }
    Ok(out)
}

/// The device of this id, or another connection of the same one that is there.
fn find<'a>(manager: &DeviceManager, here: &'a [DeviceSnapshot], id: &str) -> Option<&'a DeviceSnapshot> {
    here.iter().find(|d| d.info.id == id).or_else(|| here.iter().find(|d| manager.for_now().same(&d.info.id, id)))
}

/// What a profile sets, by the ids of the connections that are there: a mouse set up on
/// its cable shows as the one behind the receiver.
pub fn shown(manager: &DeviceManager, devices: &Wishes) -> Wishes {
    if devices.is_empty() {
        return Wishes::new();
    }
    let here = manager.snapshot();
    let mut out = Wishes::new();
    for (id, values) in devices {
        let id = find(manager, &here, id).map_or(id, |d| &d.info.id);
        out.entry(id.clone()).or_default().extend(values.clone());
    }
    out
}

/// The running profile, or what it sets, may have changed. Not with the profile's or
/// the configuration's lock held.
pub fn changed(state: &AppState) {
    let wish = crate::profile_settings::active(state).1.devices;
    state.devices.want_for_now(wish);
}

/// Profile `name` runs from now on.
pub fn runs(state: &AppState, name: &str) {
    let wish = lock(&state.config).profile_settings.get(name).map(|s| s.devices.clone()).unwrap_or_default();
    state.devices.want_for_now(wish);
}

/// What became of the devices the running profile sets, by id.
pub fn status(manager: &DeviceManager) -> BTreeMap<String, Progress> {
    let here = manager.snapshot();
    let store = manager.for_now();
    let one = |id: &String| {
        let its: Vec<&DeviceSnapshot> = here.iter().filter(|d| store.same(&d.info.id, id)).collect();
        let runs = |d: &&&DeviceSnapshot| d.status.state == WorkerState::Running;
        let running: Vec<&str> = its.iter().filter(runs).map(|d| d.info.id.as_str()).collect();
        let state = |state| Progress { state, ..Progress::default() };
        if !running.is_empty() {
            return store.progress(id, &running);
        }
        if its.iter().any(|d| d.status.state == WorkerState::Paused) {
            return state("paused");
        }
        state(if its.iter().any(|d| d.status.health == Health::Off) { "off" } else { "not_connected" })
    };
    let shown = |id: &String| find(manager, &here, id).map_or_else(|| id.clone(), |d| d.info.id.clone());
    store.wanted().iter().map(|id| (shown(id), one(id))).collect()
}
