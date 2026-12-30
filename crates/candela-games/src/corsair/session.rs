//! One game's conversation: its requests, their replies and the lighting they ask for.

use super::board::{Device, KeyboardLayout, Place};
use super::stage::Says;
use super::wire::{MAX_MESSAGE, read_colors, write_colors};
use crate::chroma::wire::{MAX_NAME, clip};
use candela_core::{ChromaDevice, ChromaGrid, Rgb};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

/// The iCUE version games are told. Unverified: a game may want another.
const SERVER_VERSION: &str = "5.30.90";
/// The protocol version games are told, or their library's own if that is newer.
/// Corsair's libraries 3.0.301 (version 11) and 3.0.464 (version 16) take it.
const PROTOCOL_VERSION: u64 = 16;
/// The protocol version of the game state SDK.
const STATE_PROTOCOL_VERSION: u64 = 1;
/// What every device can do: be lit, and nothing else.
const LIGHTING_ONLY: u8 = 1;

/// Corsair's error numbers.
const OK: u8 = 0;
const NOT_SUPPORTED: u8 = 4;
const INVALID: u8 = 5;

/// A game's requests, by their names on the wire (Corsair's spelling).
mod method {
    pub const HANDSHAKE: &str = "CorsiarHandshakeMethod";
    pub const DEVICE_COUNT: &str = "CorsairGetDeviceCount";
    pub const DEVICE_INFO: &str = "CorsairGetDeviceInfo";
    pub const POSITIONS: &str = "CorsairGetLedPositions";
    pub const POSITIONS_OF: &str = "CorsairGetLedPositionsByDeviceIndex";
    pub const SET: &str = "CorsairSetLedsColors";
    pub const FLUSH: &str = "CorsairSetLedsColorsFlushBuffer";
    pub const GET: &str = "CorsairGetLedsColors";
    pub const GET_OF: &str = "CorsairGetLedsColorsByDeviceIndex";
    pub const KEY_NAME: &str = "CorsairGetLedIdForKeyName";
    pub const TAKE_CONTROL: &str = "InternalAquireAccessMode";
    pub const RELEASE_CONTROL: &str = "CorsiarReleaseControlMethod";
    /// The game's place among others (`layerPriority`), which isn't read.
    pub const PRIORITY: &str = "CorsairSetLayerPriority";
    /// Key presses and devices coming and going, of which Candela tells nothing.
    pub const EVENTS: [&str; 3] =
        ["CorsairSubscribeForEventsMethod", "CorsairUnsubscribeFromEventsMethod", "CorsairRegisterKeypressCallback"];
    /// Settings of a device (`deviceIndex`, `propertyId`), which Candela's haven't.
    pub const PROPERTIES: [&str; 2] = ["CorsairGetBoolPropertyValue", "CorsairGetInt32PropertyValue"];

    // The game state SDK, on the same pipes: names of states and events, no colours.
    pub const STATE_HANDSHAKE: &str = "CgSdkPerfromProtocolHandshake";
    pub const STATE_CONTROL: &str = "CgSdkRequestControl";
    pub const STATE_GAME: &str = "CgSdkSetGame";
    pub const STATE_ON: &str = "CgSdkSetState";
    pub const STATE_OFF: &str = "CgSdkClearState";
    pub const STATE_EVENT: &str = "CgSdkSetEvent";
    pub const STATE_ALL_OFF: &str = "CgSdkClearAllStates";
    pub const STATE_EVENTS_OFF: &str = "CgSdkClearAllEvents";
    pub const STATE_RELEASE: &str = "CgSdkReleaseControl";
}

#[derive(Deserialize)]
struct Request {
    method: String,
    #[serde(default)]
    params: Value,
}

/// What becomes of a request.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// The reply's text: every request gets one, as the game's thread waits for it.
    pub reply: String,
    /// For [`ChromaHub::show`](crate::chroma::ChromaHub::show); `None` when the request
    /// has nothing to do with lighting. Empty for a game that says hello.
    pub show: Option<Vec<(ChromaDevice, Option<ChromaGrid>)>>,
    /// What a game with the game state SDK says, for
    /// [`ChromaHub::hear`](crate::chroma::ChromaHub::hear).
    pub says: Option<Says>,
    /// The request's name, if Candela doesn't know it.
    pub unknown: Option<String>,
}

/// One game's connection.
///
/// Requests are answered in any order, the handshake or not: Corsair's library insists
/// on it by itself, and refusing here could only leave a game dark.
#[derive(Default)]
pub struct Session {
    keyboard: KeyboardLayout,
    /// The protocol version of the game's library, once it has said hello.
    library_version: Option<u64>,
    /// The name a game with the game state SDK gave itself; empty before.
    game: String,
    /// What the game has set, by LED. Only LEDs of [`Device::ALL`].
    colors: HashMap<u16, Rgb>,
}

impl Session {
    pub fn new(keyboard: KeyboardLayout) -> Self {
        Self { keyboard, ..Self::default() }
    }

    /// The protocol version of the game's library, once it has said hello.
    pub fn library_version(&self) -> Option<u64> {
        self.library_version
    }

    /// The name the game gave itself (game state SDK); empty if it hasn't.
    pub fn game(&self) -> &str {
        &self.game
    }

    /// Answers one request.
    pub fn handle(&mut self, message: &str) -> Answer {
        let Ok(Request { method, params }) = serde_json::from_str(message) else {
            return failed(INVALID);
        };
        match method.as_str() {
            method::HANDSHAKE => self.handshake(&params),
            method::DEVICE_COUNT => done(Device::ALL.len()),
            method::DEVICE_INFO => self.device_info(&params),
            method::POSITIONS => done(positions(&Device::Keyboard.leds())),
            method::POSITIONS_OF => match device(&params) {
                Some(d) => done(positions(&d.leds())),
                None => failed(INVALID),
            },
            method::SET => match color_list(&params) {
                Some(colors) => self.set(colors.into_iter().map(|(id, c)| (None, id, c))),
                None => failed(INVALID),
            },
            method::FLUSH => match buffered(&params) {
                Some(colors) => self.set(colors),
                None => failed(INVALID),
            },
            method::GET | method::GET_OF => self.read_back(&params),
            method::KEY_NAME => {
                let letter = params.get("keyName").and_then(letter);
                done(letter.map_or(0, |l| self.keyboard.letter(l)))
            }
            // 0, control of the lighting, is the only mode there is.
            method::TAKE_CONTROL => match params.get("accessMode").and_then(number) {
                None | Some(0) => done(true),
                Some(_) => failed(INVALID),
            },
            method::RELEASE_CONTROL => self.release(),
            method::PRIORITY => done(true),
            m if method::EVENTS.contains(&m) => done(true),
            m if method::PROPERTIES.contains(&m) => failed(INVALID),
            method::STATE_HANDSHAKE => {
                let answer = reply(&StateHandshake {
                    server_protocol_version: STATE_PROTOCOL_VERSION,
                    server_version: SERVER_VERSION,
                    breaking_changes: false,
                });
                Answer { show: Some(Vec::new()), ..answer }
            }
            method::STATE_CONTROL => reply(&StateReply { result: true, error_code: None }),
            method::STATE_GAME => {
                self.game = name(&params).unwrap_or_default();
                Answer { show: Some(Vec::new()), ..heard(None) }
            }
            method::STATE_ON => heard(name(&params).map(Says::State)),
            method::STATE_OFF => heard(name(&params).map(Says::StateOver)),
            method::STATE_EVENT => heard(name(&params).map(Says::Event)),
            method::STATE_ALL_OFF => heard(Some(Says::StatesOver)),
            method::STATE_EVENTS_OFF => heard(Some(Says::EventsOver)),
            method::STATE_RELEASE => heard(Some(Says::Nothing)),
            _ => Answer { unknown: Some(method), ..failed(NOT_SUPPORTED) },
        }
    }

    /// Accepts any version of the library: refusing one is sure to leave the game dark.
    fn handshake(&mut self, params: &Value) -> Answer {
        let theirs = params.get("sdkProtocolVersion").and_then(number).and_then(|n| u64::try_from(n).ok());
        // The library keeps it in 32 bits.
        let theirs = theirs.unwrap_or(0).min(i32::MAX as u64);
        self.library_version = Some(theirs);
        let answer = reply(&Handshake {
            error_code: OK,
            breaking_changes: false,
            server_protocol_version: theirs.max(PROTOCOL_VERSION),
            server_version: SERVER_VERSION,
        });
        Answer { show: Some(Vec::new()), ..answer }
    }

    fn device_info(&self, params: &Value) -> Answer {
        let Some(d) = device(params) else {
            return failed(INVALID);
        };
        let (physical_layout, logical_layout) = d.layouts(&self.keyboard);
        done(DeviceInfo {
            kind: d.type_number(),
            model: d.model(),
            physical_layout,
            logical_layout,
            caps_mask: LIGHTING_ONLY,
            leds_count: d.leds().len(),
            channels: [],
            device_id: d.id(),
        })
    }

    /// Takes colours, the later of two for one LED. LEDs that no reported device has,
    /// or that the device named with them hasn't, are ignored: games set LEDs without
    /// looking whether they exist, and would stay dark if that failed.
    fn set(&mut self, colors: impl IntoIterator<Item = (Option<Device>, i64, Rgb)>) -> Answer {
        let mut touched = Vec::new();
        for (on, id, color) in colors {
            let Some((id, device)) = u16::try_from(id).ok().and_then(|id| Some((id, Device::with_led(id)?))) else {
                continue;
            };
            if on.is_some_and(|d| d != device) {
                continue;
            }
            self.colors.insert(id, color);
            if !touched.contains(&device) {
                touched.push(device);
            }
        }
        let grids = touched.into_iter().flat_map(|d| d.grids(&self.colors)).collect();
        Answer { show: Some(grids), ..done(true) }
    }

    /// The colours now of the LEDs in the request's list; black for those never set.
    fn read_back(&self, params: &Value) -> Answer {
        let Some(asked) = color_list(params) else {
            return failed(INVALID);
        };
        let color = |id: i64| u16::try_from(id).ok().and_then(|id| self.colors.get(&id)).copied();
        let leds_colors = write_colors(asked.into_iter().map(|(id, _)| (id, color(id).unwrap_or_default())));
        let answer = reply(&Colors { error_code: OK, result: true, leds_colors });
        if answer.reply.len() >= MAX_MESSAGE { failed(INVALID) } else { answer }
    }

    /// The user's own lighting comes back until the game sets colours again. Unverified:
    /// iCUE may keep showing the colours of a game that only gives up being the only one.
    fn release(&mut self) -> Answer {
        self.colors.clear();
        let grids = Device::ALL.into_iter().flat_map(|d| d.grids(&self.colors)).collect();
        Answer { show: Some(grids), ..done(true) }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Handshake {
    error_code: u8,
    breaking_changes: bool,
    server_protocol_version: u64,
    server_version: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StateHandshake {
    server_protocol_version: u64,
    server_version: &'static str,
    breaking_changes: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StateReply {
    result: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error_code: Option<u8>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Reply<T> {
    error_code: u8,
    result: T,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Colors {
    error_code: u8,
    result: bool,
    leds_colors: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeviceInfo {
    #[serde(rename = "type")]
    kind: u8,
    model: &'static str,
    physical_layout: u8,
    logical_layout: u8,
    caps_mask: u8,
    leds_count: usize,
    /// How a channel is described is unknown.
    channels: [u8; 0],
    device_id: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Position {
    led_id: u16,
    top: u16,
    left: u16,
    height: u16,
    width: u16,
}

fn positions(leds: &[(u16, Place)]) -> Vec<Position> {
    let position = |&(led_id, Place { top, left, height, width }): &_| Position { led_id, top, left, height, width };
    leds.iter().map(position).collect()
}

fn reply(value: &impl Serialize) -> Answer {
    // Numbers and texts under fixed names: this can't fail.
    let reply = serde_json::to_string(value).unwrap_or_default();
    Answer { reply, show: None, says: None, unknown: None }
}

pub(super) fn done(result: impl Serialize) -> Answer {
    reply(&Reply { error_code: OK, result })
}

fn failed(error_code: u8) -> Answer {
    reply(&Reply { error_code, result: false })
}

/// The game state SDK's yes. A request without a name gets it too: the game could do
/// nothing about a no.
fn heard(says: Option<Says>) -> Answer {
    Answer { says, ..reply(&StateReply { result: true, error_code: Some(OK) }) }
}

/// The name in a request of the game state SDK.
fn name(params: &Value) -> Option<String> {
    let name = params.get("name")?.as_str()?.trim();
    (!name.is_empty()).then(|| clip(name, MAX_NAME).to_string())
}

/// A whole number, also as text.
fn number(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str()?.trim().parse().ok())
}

fn device(v: &Value) -> Option<Device> {
    let index = v.get("deviceIndex").and_then(number)?;
    Device::at(usize::try_from(index).ok()?)
}

/// The list of colours of a request, whose name has two spellings.
fn color_list(v: &Value) -> Option<Vec<(i64, Rgb)>> {
    read_colors(v.get("ledsColors").or_else(|| v.get("ledColors"))?.as_str()?)
}

/// The colours of a flush, each with its device. Those of a device that doesn't exist
/// are left out.
fn buffered(params: &Value) -> Option<Vec<(Option<Device>, i64, Rgb)>> {
    let mut out = Vec::new();
    for entry in params.get("ledsColorsByDeviceIndex")?.as_array()? {
        let colors = color_list(entry)?;
        if let Some(d) = device(entry) {
            out.extend(colors.into_iter().map(|(id, c)| (Some(d), id, c)));
        }
    }
    Some(out)
}

/// A key's name: a text of one letter, or a character's number.
fn letter(v: &Value) -> Option<char> {
    if let Some(code) = v.as_u64() {
        return u32::try_from(code).ok().and_then(char::from_u32);
    }
    let mut chars = v.as_str()?.chars();
    chars.next().filter(|_| chars.next().is_none())
}
