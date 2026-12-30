//! Answers packed with gzip for other computers: a phone that opens the website over
//! Tailscale waits for each byte, and most of what it gets is text (the list of
//! supported devices is 1.4 MB, and 43 KB packed). This PC's own browser and the app
//! get everything as it is: there it would only cost time.

use axum::body::{Body, HttpBody};
use axum::extract::{ConnectInfo, Request};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;
use std::io::Write;

/// Shorter answers go as they are: they fit into a packet or two anyway.
const LEAST: u64 = 1400;
/// Longer ones are left alone as well: nothing the website asks for is that long.
const MOST: u64 = 32 * 1024 * 1024;
/// From this length on the packing (about 15 ms for a megabyte) leaves the thread that
/// serves the other requests.
const ASIDE: usize = 128 * 1024;

/// Packs text for a browser on another computer that takes gzip.
pub(super) async fn middleware(req: Request, next: Next) -> Response {
    let peer = req.extensions().get::<ConnectInfo<std::net::SocketAddr>>();
    let far = peer.is_some_and(|c| !super::on_this_pc(&c.0));
    let takes = takes_gzip(req.headers());
    let res = next.run(req).await;
    if !far || !worth_it(&res) {
        return res;
    }
    let (mut parts, body) = res.into_parts();
    parts.headers.append(header::VARY, HeaderValue::from_static("accept-encoding"));
    if !takes {
        return Response::from_parts(parts, body);
    }
    let Ok(plain) = axum::body::to_bytes(body, MOST as usize).await else {
        // It said how long it is, and broke off.
        parts.status = StatusCode::INTERNAL_SERVER_ERROR;
        parts.headers.remove(header::CONTENT_LENGTH);
        return Response::from_parts(parts, Body::empty());
    };
    let packed = if plain.len() < ASIDE {
        gzip(&plain)
    } else {
        let plain = plain.clone();
        tokio::task::spawn_blocking(move || gzip(&plain)).await.unwrap_or_default()
    };
    if packed.is_empty() || packed.len() >= plain.len() {
        return Response::from_parts(parts, Body::from(plain));
    }
    parts.headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    parts.headers.remove(header::CONTENT_LENGTH);
    // The same content in other bytes: the tag only says that (a strong one promises
    // the bytes). `If-None-Match` compares without the difference.
    let weak = parts.headers.get(header::ETAG).and_then(|t| t.to_str().ok()).filter(|t| t.starts_with('"'));
    if let Some(weak) = weak.and_then(|t| HeaderValue::from_str(&format!("W/{t}")).ok()) {
        parts.headers.insert(header::ETAG, weak);
    }
    Response::from_parts(parts, Body::from(packed))
}

/// Whether the browser takes gzip: it names it (or everything), and not to refuse it.
fn takes_gzip(headers: &HeaderMap) -> bool {
    let named = |name: &str| {
        headers.get_all(header::ACCEPT_ENCODING).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(',')).find_map(|one| {
            let mut parts = one.split(';').map(str::trim);
            let is = parts.next().is_some_and(|n| n.eq_ignore_ascii_case(name));
            let refused = parts.filter_map(|p| p.strip_prefix("q=")).any(|q| q.trim().parse::<f32>().is_ok_and(|q| q <= 0.0));
            is.then_some(!refused)
        })
    };
    named("gzip").or_else(|| named("*")).unwrap_or(false)
}

/// A whole answer of text, long enough, and as it is.
fn worth_it(res: &Response) -> bool {
    let kind = res.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    let kind = kind.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let text = kind.starts_with("text/") && kind != "text/event-stream"
        || matches!(kind.as_str(), "application/json" | "application/javascript" | "application/manifest+json" | "image/svg+xml");
    text && res.status() == StatusCode::OK
        && !res.headers().contains_key(header::CONTENT_ENCODING)
        && !res.headers().contains_key(header::CONTENT_RANGE)
        && res.body().size_hint().exact().is_some_and(|n| (LEAST..=MOST).contains(&n))
}

/// `data` packed; empty when that failed (it can't, into memory).
fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = flate2::write::GzEncoder::new(Vec::with_capacity(data.len() / 4), flate2::Compression::default());
    out.write_all(data).and_then(|()| out.finish()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_that_takes_gzip_says_so() {
        let takes = |value: &str| {
            let mut h = HeaderMap::new();
            h.insert(header::ACCEPT_ENCODING, value.parse().unwrap());
            takes_gzip(&h)
        };
        assert!(takes("gzip, deflate, br, zstd"));
        assert!(takes("br;q=1.0, GZIP;q=0.8"));
        assert!(takes("*"));
        assert!(!takes("gzip;q=0, *"));
        assert!(!takes("br"));
        assert!(!takes("identity"));
        assert!(!takes_gzip(&HeaderMap::new()));
    }
}
