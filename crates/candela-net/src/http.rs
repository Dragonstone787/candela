//! The lights' HTTP APIs: short requests with a timeout for the whole request, no
//! proxy (a light on the LAN is never reached through one) and no redirects (a
//! request only ever reaches the address asked for).

use serde_json::Value;
use std::io::ErrorKind;
use std::time::Duration;

/// The most a light's answer may hold. WLED's `/json` with every effect and palette
/// name is about 30 kB, a Nanoleaf's info a few kB.
const MAX_BODY: u64 = 1024 * 1024;

/// Why a request failed, in words for the device's status.
#[derive(Clone, Debug, PartialEq)]
pub enum HttpError {
    /// Nothing answered: no route, refused, the name unknown.
    Unreachable(String),
    /// No answer in time.
    Timeout,
    /// An answer, but an error status, with the body's start.
    Status(u16, String),
    /// An answer that isn't the JSON expected.
    BadJson(String),
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HttpError::Unreachable(e) => write!(f, "doesn't answer ({e})"),
            HttpError::Timeout => f.write_str("doesn't answer in time"),
            HttpError::Status(s, body) if body.is_empty() => write!(f, "answered HTTP {s}"),
            HttpError::Status(s, body) => write!(f, "answered HTTP {s}: {body}"),
            HttpError::BadJson(e) => {
                write!(f, "answered something that isn't the JSON expected ({e})")
            }
        }
    }
}

/// An agent for one light, `timeout` for a whole request.
pub fn agent(timeout: Duration) -> ureq::Agent {
    config(timeout).into()
}

/// [`agent`] for the first request to a light that is slow after a pause: connecting
/// may take as long as the whole request.
pub fn patient_agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .proxy(None)
        .max_redirects(0)
        .user_agent("candela")
        .build()
        .into()
}

/// The settings of every light's agent (a Hue bridge's too, which brings its own
/// TLS): `timeout` for a whole request, no proxy, no redirects.
pub fn config(timeout: Duration) -> ureq::config::Config {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .timeout_connect(Some(timeout.min(Duration::from_millis(1500))))
        .http_status_as_error(false)
        .proxy(None)
        .max_redirects(0)
        .user_agent("candela")
        .build()
}

fn map_error(e: ureq::Error) -> HttpError {
    match e {
        ureq::Error::Timeout(_) => HttpError::Timeout,
        ureq::Error::Io(io) => match io.kind() {
            ErrorKind::TimedOut | ErrorKind::WouldBlock => HttpError::Timeout,
            ErrorKind::ConnectionRefused => HttpError::Unreachable("connection refused".into()),
            _ => HttpError::Unreachable(io.to_string()),
        },
        ureq::Error::HostNotFound => HttpError::Unreachable("unknown host".into()),
        other => HttpError::Unreachable(other.to_string()),
    }
}

/// Sends a request (`body`: JSON, or none) with these extra headers, and returns
/// the status and the body as JSON (`Null` for an empty body). An error status is
/// an error, with the start of its body.
pub fn call(
    agent: &ureq::Agent,
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&Value>,
) -> Result<Value, HttpError> {
    call_for(agent, method, url, headers, body, None).map(|(v, _)| v)
}

/// [`call`], also returning the answer's header `want` (when asked for and sent).
pub fn call_for(
    agent: &ureq::Agent,
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&Value>,
    want: Option<&str>,
) -> Result<(Value, Option<String>), HttpError> {
    let response = match (method, body) {
        ("GET", _) => {
            let mut req = agent.get(url);
            for (k, v) in headers {
                req = req.header(*k, *v);
            }
            req.call()
        }
        ("DELETE", _) => {
            let mut req = agent.delete(url);
            for (k, v) in headers {
                req = req.header(*k, *v);
            }
            req.call()
        }
        (m, body) => {
            let mut req = match m {
                "PUT" => agent.put(url),
                _ => agent.post(url),
            };
            for (k, v) in headers {
                req = req.header(*k, *v);
            }
            let bytes = body.map(|b| b.to_string()).unwrap_or_default();
            req.header("Content-Type", "application/json")
                .send(bytes.as_bytes())
        }
    }
    .map_err(map_error)?;
    let status = response.status().as_u16();
    let header = want
        .and_then(|w| response.headers().get(w))
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim().to_string());
    let bytes = response
        .into_body()
        .with_config()
        .limit(MAX_BODY)
        .read_to_vec()
        .map_err(map_error)?;
    if !(200..300).contains(&status) {
        let text: String = String::from_utf8_lossy(&bytes).chars().take(200).collect();
        return Err(HttpError::Status(status, text.trim().to_string()));
    }
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok((Value::Null, header));
    }
    serde_json::from_slice(&bytes)
        .map(|v| (v, header))
        .map_err(|e| HttpError::BadJson(e.to_string()))
}

/// GETs `url` as JSON.
pub fn get_json(agent: &ureq::Agent, url: &str) -> Result<Value, HttpError> {
    call(agent, "GET", url, &[], None)
}

/// `http://host:port`, with an IPv6 address in brackets.
pub fn base_url(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("http://[{host}]:{port}")
    } else {
        format!("http://{host}:{port}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::HttpFake;
    use serde_json::json;

    #[test]
    fn json_answers_errors_and_timeouts() {
        let fake = HttpFake::start(|req| match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/ok") => (200, json!({"a": 1}).to_string()),
            ("PUT", "/echo") => (200, req.body.clone()),
            ("POST", "/empty") => (204, String::new()),
            ("GET", "/slow") => {
                std::thread::sleep(Duration::from_millis(600));
                (200, "{}".into())
            }
            ("GET", "/text") => (200, "not json".into()),
            _ => (404, "no such thing".into()),
        });
        let a = agent(Duration::from_millis(300));
        let base = fake.url();
        assert_eq!(
            get_json(&a, &format!("{base}/ok")).unwrap(),
            json!({"a": 1})
        );
        let sent = json!({"on": true});
        assert_eq!(
            call(&a, "PUT", &format!("{base}/echo"), &[], Some(&sent)).unwrap(),
            sent
        );
        assert_eq!(
            call(&a, "POST", &format!("{base}/empty"), &[], None).unwrap(),
            Value::Null
        );
        assert_eq!(
            get_json(&a, &format!("{base}/nope")),
            Err(HttpError::Status(404, "no such thing".into()))
        );
        assert!(matches!(
            get_json(&a, &format!("{base}/text")),
            Err(HttpError::BadJson(_))
        ));
        assert_eq!(
            get_json(&a, &format!("{base}/slow")),
            Err(HttpError::Timeout)
        );
        let log = fake.requests();
        assert_eq!(log[1].body, sent.to_string());
        assert_eq!(log[1].header("content-type"), Some("application/json"));
    }

    #[test]
    fn a_closed_port_is_unreachable() {
        let port = crate::fake::closed_port();
        // Windows tries a closed port for about two seconds before it says no.
        let a = patient_agent(Duration::from_secs(20));
        assert!(matches!(
            get_json(&a, &format!("http://127.0.0.1:{port}/json/info")),
            Err(HttpError::Unreachable(_))
        ));
    }

    #[test]
    fn urls_put_ipv6_in_brackets() {
        assert_eq!(base_url("192.168.1.5", 80), "http://192.168.1.5:80");
        assert_eq!(base_url("fe80::1", 80), "http://[fe80::1]:80");
        assert_eq!(base_url("wled.local", 8080), "http://wled.local:8080");
    }
}
