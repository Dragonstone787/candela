//! Wave Link 3's local API on the wire: JSON-RPC 2.0 requests, answers and
//! notifications, and the allow-list in front of the one function that sends.
//!
//! Ported from wavelink-ts (<https://github.com/Raphiiko/wavelink-ts>, commit
//! 5fef568416, MIT, see `mod.rs` for the licence): `PROTOCOL.md` ("JSON-RPC 2.0
//! Format", the methods `getApplicationInfo`, `getInputDevices`, `getChannels`,
//! `getMixes` and `setInputDevice`'s "Toggle Effect", "Common Error Codes") and
//! `src/client.ts` (`call`, `handleMessage`, `handleResponse`,
//! `setChannelEffectEnabled`, `setInputEffectEnabled`), with `setChannel`'s
//! `effects` cross-checked with WaveLink.Client's `PROTOCOL.md` (section 5.3;
//! <https://github.com/Agash/WaveLink.Client>, commit b58bc8d5ff, MIT).
//!
//! # The allow-list
//!
//! Every frame Candela sends goes through [`guard`], on its exact text, right
//! before the socket write (`client.rs`, `Connection::write`, the only place that
//! writes a message). It lets out a JSON-RPC 2.0 request (`id`, `jsonrpc`,
//! `method`, `params`, nothing else) whose method is in [`ALLOWED`]:
//!
//! - the reads `getApplicationInfo`, `getInputDevices`, `getChannels` and
//!   `getMixes`, with no parameters (`null`);
//! - the one write, an existing effect switched on or off: `setChannel` with only
//!   the channel's id and one effect's id and switch, or `setInputDevice` with only
//!   the device's id, one input's id and one effect's id and switch. No level,
//!   mute, gain, mic/PC mix, mix, `dspEffects` or any other field gets through.
//!
//! What the sources can send that Candela never does: `setPluginInfo` (which tells
//! Wave Link which Stream Deck models are connected; Candela isn't one),
//! `setSubscription` (level meters and the focused app; the change notifications
//! come without it), `getOutputDevices`, `setOutputDevice`, `setMix`,
//! `addToChannel`, and every other field of `setChannel` and `setInputDevice`.
//! Besides these frames the socket carries only WebSocket's own control frames:
//! Candela's keep-alive pings, and the pongs and closing handshake the WebSocket
//! library answers with.

use serde_json::{Map, Value, json};

/// The methods Candela sends, and the only ones [`guard`] lets out: four reads and
/// the one write, an existing effect switched on or off, on a channel
/// (`setChannel`) or on an input (`setInputDevice`).
pub const ALLOWED: [&str; 6] = [
    "getApplicationInfo",
    "getInputDevices",
    "getChannels",
    "getMixes",
    "setChannel",
    "setInputDevice",
];

/// JSON-RPC's "method not found" and "invalid params": Wave Link doesn't know the
/// request as the sources describe it.
pub(crate) const UNKNOWN_METHOD: i64 = -32601;
pub(crate) const INVALID_PARAMS: i64 = -32602;

/// What Candela asks Wave Link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Request {
    /// Who answers: the app's id, name, version and interface revision.
    ApplicationInfo,
    /// The input devices, their inputs and the inputs' effects.
    InputDevices,
    /// The mixer's channels and their effects.
    Channels,
    /// The mixes (Stream Mix, Monitor Mix).
    Mixes,
    /// One existing effect of a channel switched on or off.
    ChannelEffect { channel: String, effect: String, on: bool },
    /// One existing effect of an input switched on or off.
    InputEffect { device: String, input: String, effect: String, on: bool },
}

impl Request {
    pub(crate) fn method(&self) -> &'static str {
        match self {
            Request::ApplicationInfo => "getApplicationInfo",
            Request::InputDevices => "getInputDevices",
            Request::Channels => "getChannels",
            Request::Mixes => "getMixes",
            Request::ChannelEffect { .. } => "setChannel",
            Request::InputEffect { .. } => "setInputDevice",
        }
    }

    /// The parameters, as wavelink-ts sends them: `null` for the reads.
    fn params(&self) -> Value {
        match self {
            Request::ApplicationInfo | Request::InputDevices | Request::Channels | Request::Mixes => Value::Null,
            Request::ChannelEffect { channel, effect, on } => json!({
                "id": channel,
                "effects": [{ "id": effect, "isEnabled": on }],
            }),
            Request::InputEffect { device, input, effect, on } => json!({
                "id": device,
                "inputs": [{ "id": input, "effects": [{ "id": effect, "isEnabled": on }] }],
            }),
        }
    }

    /// The request as one JSON-RPC 2.0 frame with this id.
    pub(crate) fn frame(&self, id: u64) -> String {
        json!({ "id": id, "jsonrpc": "2.0", "method": self.method(), "params": self.params() }).to_string()
    }
}

/// Why [`guard`] stopped a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "not sent to Wave Link: {}", self.0)
    }
}

/// The allow-list, on the exact text of a frame about to be sent (see the module's
/// documentation).
pub fn guard(text: &str) -> Result<(), Refused> {
    let refuse = |why: &str| Err(Refused(why.to_owned()));
    let Ok(Value::Object(frame)) = serde_json::from_str::<Value>(text) else {
        return refuse("not a JSON object");
    };
    if !only(&frame, &["id", "jsonrpc", "method", "params"]) {
        return refuse("not a JSON-RPC request of four fields");
    }
    if frame.get("jsonrpc").and_then(Value::as_str) != Some("2.0") || frame.get("id").and_then(Value::as_u64).is_none() {
        return refuse("not a JSON-RPC 2.0 request");
    }
    let method = frame.get("method").and_then(Value::as_str).unwrap_or_default();
    let params = frame.get("params").unwrap_or(&Value::Null);
    match method {
        "getApplicationInfo" | "getInputDevices" | "getChannels" | "getMixes" => {
            if params.is_null() { Ok(()) } else { refuse("a read with parameters") }
        }
        "setChannel" => {
            let ok = params.as_object().is_some_and(|p| {
                only(p, &["id", "effects"]) && is_id(p.get("id")) && one_switch(p.get("effects"))
            });
            if ok { Ok(()) } else { refuse("setChannel with more than one effect's switch") }
        }
        "setInputDevice" => {
            let ok = params.as_object().is_some_and(|p| {
                only(p, &["id", "inputs"])
                    && is_id(p.get("id"))
                    && single(p.get("inputs")).is_some_and(|input| {
                        only(input, &["id", "effects"]) && is_id(input.get("id")) && one_switch(input.get("effects"))
                    })
            });
            if ok { Ok(()) } else { refuse("setInputDevice with more than one effect's switch") }
        }
        _ => Err(Refused(format!("{method:?} isn't on the allow-list"))),
    }
}

/// Whether the object has exactly these fields.
fn only(object: &Map<String, Value>, fields: &[&str]) -> bool {
    object.len() == fields.len() && fields.iter().all(|f| object.contains_key(*f))
}

fn is_id(value: Option<&Value>) -> bool {
    value.and_then(Value::as_str).is_some_and(|s| !s.is_empty())
}

/// The one object of a one-element array.
fn single(value: Option<&Value>) -> Option<&Map<String, Value>> {
    match value.and_then(Value::as_array).map(Vec::as_slice) {
        Some([Value::Object(o)]) => Some(o),
        _ => None,
    }
}

/// `[{"id": "...", "isEnabled": true | false}]`: one effect's switch.
fn one_switch(value: Option<&Value>) -> bool {
    single(value).is_some_and(|e| only(e, &["id", "isEnabled"]) && is_id(e.get("id")) && e.get("isEnabled").is_some_and(Value::is_boolean))
}

/// Wave Link's error answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RpcError {
    pub code: i64,
    pub message: String,
}

impl RpcError {
    /// Wave Link doesn't know the method or its parameters: its API isn't the one
    /// the sources describe.
    pub(crate) fn unknown(&self) -> bool {
        self.code == UNKNOWN_METHOD || self.code == INVALID_PARAMS
    }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}

/// One message from Wave Link.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Incoming {
    /// The answer to the request with this id: its result, or Wave Link's error.
    Answer { id: u64, result: Result<Value, RpcError> },
    /// A notification (no id): what changed.
    Note { method: String, params: Value },
}

/// Reads one text frame: an answer when it has an id (as wavelink-ts's
/// `handleMessage` tells them apart), a notification otherwise. `None` for
/// anything else, which is ignored.
pub(crate) fn parse(text: &str) -> Option<Incoming> {
    let Value::Object(mut message) = serde_json::from_str::<Value>(text).ok()? else {
        return None;
    };
    if let Some(id) = message.get("id") {
        let id = id.as_u64()?;
        if let Some(error) = message.get("error") {
            let code = error.get("code").and_then(Value::as_i64).unwrap_or_default();
            let text = error.get("message").and_then(Value::as_str).unwrap_or("error without a message");
            return Some(Incoming::Answer { id, result: Err(RpcError { code, message: text.to_owned() }) });
        }
        let result = message.remove("result").unwrap_or(Value::Null);
        return Some(Incoming::Answer { id, result: Ok(result) });
    }
    let method = message.get("method")?.as_str()?.to_owned();
    let params = message.remove("params").unwrap_or(Value::Null);
    Some(Incoming::Note { method, params })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(method: &str, params: Value) -> String {
        json!({ "id": 7, "jsonrpc": "2.0", "method": method, "params": params }).to_string()
    }

    #[test]
    fn every_request_candela_makes_passes_the_guard() {
        let requests = [
            Request::ApplicationInfo,
            Request::InputDevices,
            Request::Channels,
            Request::Mixes,
            Request::ChannelEffect { channel: "mic".into(), effect: "fx1".into(), on: true },
            Request::ChannelEffect { channel: "mic".into(), effect: "fx1".into(), on: false },
            Request::InputEffect { device: "wave3".into(), input: "in1".into(), effect: "fx2".into(), on: true },
        ];
        for (n, r) in requests.iter().enumerate() {
            let text = r.frame(n as u64 + 1);
            assert_eq!(guard(&text), Ok(()), "{text}");
            assert!(ALLOWED.contains(&r.method()));
        }
        // As wavelink-ts sends them.
        let set = Request::ChannelEffect { channel: "mic".into(), effect: "fx1".into(), on: false }.frame(3);
        let v: Value = serde_json::from_str(&set).unwrap();
        assert_eq!(v, json!({"id": 3, "jsonrpc": "2.0", "method": "setChannel", "params": {"id": "mic", "effects": [{"id": "fx1", "isEnabled": false}]}}));
        let get: Value = serde_json::from_str(&Request::Channels.frame(4)).unwrap();
        assert_eq!(get, json!({"id": 4, "jsonrpc": "2.0", "method": "getChannels", "params": null}));
    }

    #[test]
    fn what_the_sources_can_send_and_candela_never_does_is_refused() {
        // Every other method of the sources, with the parameters they send.
        let others = [
            frame("setPluginInfo", json!({"connectedDevices": ["SD", "SDPlus"]})),
            frame("setSubscription", json!({"focusedAppChanged": {"isEnabled": true}})),
            frame("setSubscription", json!({"levelMeterChanged": {"isEnabled": true, "type": "channel", "id": "all"}})),
            frame("getOutputDevices", Value::Null),
            frame("setOutputDevice", json!({"outputDevice": {"id": "speakers", "outputs": [{"id": "o1", "level": 0.5}]}})),
            frame("setOutputDevice", json!({"mainOutput": {"outputDeviceId": "speakers", "outputId": "o1"}})),
            frame("setMix", json!({"id": "stream_mix", "level": 0.85})),
            frame("addToChannel", json!({"appId": "com.spotify.music", "channelId": "music"})),
        ];
        for text in &others {
            assert!(guard(text).is_err(), "{text}");
        }
        // The allowed writes with anything besides one effect's switch.
        let changed = [
            frame("setChannel", json!({"id": "mic", "isMuted": true})),
            frame("setChannel", json!({"id": "mic", "level": 0.8})),
            frame("setChannel", json!({"id": "mic", "mixes": [{"id": "stream_mix", "level": 0.5}]})),
            frame("setChannel", json!({"id": "mic", "isMuted": false, "effects": [{"id": "fx", "isEnabled": true}]})),
            frame("setChannel", json!({"id": "mic", "effects": [{"id": "a", "isEnabled": true}, {"id": "b", "isEnabled": true}]})),
            frame("setChannel", json!({"id": "mic", "effects": [{"id": "a", "isEnabled": true, "level": 1}]})),
            frame("setChannel", json!({"id": "mic", "effects": [{"id": "a", "isEnabled": "yes"}]})),
            frame("setChannel", json!({"id": "", "effects": [{"id": "a", "isEnabled": true}]})),
            frame("setChannel", json!({"effects": [{"id": "a", "isEnabled": true}]})),
            frame("setInputDevice", json!({"id": "wave3", "inputs": [{"id": "in1", "isMuted": true}]})),
            frame("setInputDevice", json!({"id": "wave3", "inputs": [{"id": "in1", "gain": {"value": 0.75}}]})),
            frame("setInputDevice", json!({"id": "wave3", "inputs": [{"id": "in1", "micPcMix": {"value": 0.5}}]})),
            frame("setInputDevice", json!({"id": "wave3", "inputs": [{"id": "in1", "isGainLockOn": true}]})),
            frame("setInputDevice", json!({"id": "wave3", "inputs": [{"id": "in1", "dspEffects": [{"id": "clipguard", "isEnabled": false}]}]})),
            frame("setInputDevice", json!({"id": "wave3", "inputs": [{"id": "in1", "effects": [{"id": "fx", "isEnabled": true}], "gain": {"value": 1}}]})),
            frame("setInputDevice", json!({"id": "wave3", "inputs": [{"id": "in1", "effects": [{"id": "fx", "isEnabled": true}]}, {"id": "in2", "effects": [{"id": "fx", "isEnabled": true}]}]})),
            frame("getChannels", json!({})),
        ];
        for text in &changed {
            assert!(guard(text).is_err(), "{text}");
        }
        // Not a request at all, or one with more than its four fields.
        for text in [
            "",
            "null",
            "[1]",
            r#"{"id":1,"jsonrpc":"2.0","method":"getChannels"}"#,
            r#"{"id":1,"jsonrpc":"1.0","method":"getChannels","params":null}"#,
            r#"{"id":"1","jsonrpc":"2.0","method":"getChannels","params":null}"#,
            r#"{"id":1,"jsonrpc":"2.0","method":"getChannels","params":null,"extra":1}"#,
            r#"{"jsonrpc":"2.0","method":"setChannel","params":{"id":"mic","effects":[{"id":"a","isEnabled":true}]}}"#,
        ] {
            assert!(guard(text).is_err(), "{text}");
        }
    }

    #[test]
    fn answers_and_notifications_are_told_apart() {
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","id":3,"result":{"channels":[]}}"#),
            Some(Incoming::Answer { id: 3, result: Ok(json!({"channels": []})) })
        );
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","id":4,"error":{"code":-32601,"message":"Method not found"}}"#),
            Some(Incoming::Answer { id: 4, result: Err(RpcError { code: UNKNOWN_METHOD, message: "Method not found".into() }) })
        );
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","method":"channelChanged","params":{"id":"mic","isMuted":true}}"#),
            Some(Incoming::Note { method: "channelChanged".into(), params: json!({"id": "mic", "isMuted": true}) })
        );
        assert_eq!(parse(r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}"#), None);
        assert_eq!(parse("not json"), None);
        assert_eq!(parse("[]"), None);
    }
}
