//! Where things are: the service's address (its instance file, or with a service
//! that writes none the `bind` setting in its `config.json`), the app's own files,
//! and the control website's URL.

use crate::instance_file::{self, Instance};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};

/// The service's address when its configuration doesn't name one.
pub const DEFAULT_BIND: &str = "127.0.0.1:7733";

/// The service's configuration file: `%APPDATA%\candela\config.json` (the same
/// place as the service's own default, `dirs::config_dir()`).
pub fn service_config_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("candela").join("config.json"))
}

/// The app's settings: `%LOCALAPPDATA%\candela\app.json`.
pub fn app_settings_path() -> Option<PathBuf> {
    data_local_dir().map(|d| d.join("candela").join("app.json"))
}

/// The app's log: `%LOCALAPPDATA%\candela\candela-app.log`, next to the service's.
pub fn app_log_path() -> Option<PathBuf> {
    data_local_dir().map(|d| d.join("candela").join("candela-app.log"))
}

/// The icon of Candela's Windows notifications:
/// `%LOCALAPPDATA%\candela\candela-notify.png` (Windows reads it from there).
pub fn notify_icon_path() -> Option<PathBuf> {
    data_local_dir().map(|d| d.join("candela").join("candela-notify.png"))
}

/// The service's log in `--background` mode (for error messages).
pub fn service_log_path() -> Option<PathBuf> {
    data_local_dir().map(|d| d.join("candela").join("candela.log"))
}

/// Where the window's browser engine keeps its data (cache, local storage).
pub fn webview_data_dir() -> Option<PathBuf> {
    data_local_dir().map(|d| d.join("candela").join("WebView2"))
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

#[cfg(windows)]
fn config_dir() -> Option<PathBuf> {
    env_dir("APPDATA")
}

#[cfg(windows)]
fn data_local_dir() -> Option<PathBuf> {
    env_dir("LOCALAPPDATA")
}

#[cfg(not(windows))]
fn config_dir() -> Option<PathBuf> {
    env_dir("XDG_CONFIG_HOME").or_else(|| env_dir("HOME").map(|h| h.join(".config")))
}

#[cfg(not(windows))]
fn data_local_dir() -> Option<PathBuf> {
    env_dir("XDG_DATA_HOME").or_else(|| env_dir("HOME").map(|h| h.join(".local/share")))
}

/// The `bind` setting in the text of a `config.json`; the default when there is
/// none (a missing file, a file the service hasn't written yet, broken JSON).
pub fn bind_from_config(text: &str) -> String {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|v| {
            v.get("bind")?
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| DEFAULT_BIND.to_string())
}

/// The `bind` setting of the configuration file at `path`.
pub fn read_bind(path: Option<&Path>) -> String {
    path.and_then(|p| std::fs::read_to_string(p).ok())
        .map_or_else(|| DEFAULT_BIND.to_string(), |text| bind_from_config(&text))
}

/// This account's service as its instance file has it (see `instance_file.rs`):
/// where it listens, its process and the id it answers with.
pub fn service_instance() -> Option<Instance> {
    instance_file::read(&data_local_dir()?)
}

/// The local token this account's programs sign in to the service with (see
/// `local_token_file.rs`); `None` until a service has made it.
pub fn local_token() -> Option<String> {
    crate::local_token_file::read(&data_local_dir()?).ok()
}

/// The address that opens the website at `site` (`http://127.0.0.1:7733/`) on
/// `hash` (`#/devices`, or nothing), signed in with `ticket` when there is one
/// (`/local?ticket=…`, which sets the cookie and goes on to the website; the
/// browser keeps the `#…` across that redirect).
pub fn signed_in_url(site: &str, ticket: Option<&str>, hash: &str) -> String {
    match ticket {
        Some(ticket) => format!("{site}local?ticket={ticket}{hash}"),
        None => format!("{site}{hash}"),
    }
}

/// The `#…` of a URL, or nothing.
pub fn fragment(url: &str) -> &str {
    url.find('#').map_or("", |at| &url[at..])
}

/// The page (`#…`, or nothing for its start) a web view at `url` shows of the
/// website at `site`; `None` while it shows something else (the app's "starting"
/// page).
pub fn page_of<'a>(url: &'a str, site: &str) -> Option<&'a str> {
    same_site(url, site).then(|| fragment(url))
}

/// Where to reach this account's service, and the instance it must answer as
/// there (its id, and the proof of its secret): from its instance file, or without
/// one (a service older than the file) the `bind` setting, where only a service
/// without an id counts as this account's.
pub fn service_endpoint() -> (String, Option<Instance>) {
    endpoint(service_instance(), || read_bind(service_config_path().as_deref()))
}

/// [`service_endpoint`] from the instance file's contents and the `bind` setting.
fn endpoint(instance: Option<Instance>, bind: impl FnOnce() -> String) -> (String, Option<Instance>) {
    match instance {
        Some(i) => (authority(i.addr), Some(i)),
        None => (bind(), None),
    }
}

/// The address to connect to; wildcard binds (`0.0.0.0`, `[::]`) mean this machine.
/// Matches the service's own `desktop::connect_addr`.
pub fn connect_addr(bind: &str) -> Option<SocketAddr> {
    let mut addr = bind.to_socket_addrs().ok()?.next()?;
    if addr.ip().is_unspecified() {
        addr.set_ip(if addr.is_ipv4() {
            Ipv4Addr::LOCALHOST.into()
        } else {
            Ipv6Addr::LOCALHOST.into()
        });
    }
    Some(addr)
}

/// `host:port` as written in a URL or a `Host` header (`[v6]:port` for IPv6).
pub fn authority(addr: SocketAddr) -> String {
    match addr {
        SocketAddr::V6(a) => format!("[{}]:{}", a.ip(), a.port()),
        a => a.to_string(),
    }
}

/// The control website's URL, e.g. `http://127.0.0.1:7733/`.
pub fn ui_url(bind: &str) -> String {
    match connect_addr(bind) {
        Some(addr) => format!("http://{}/", authority(addr)),
        None => format!("http://{}/", bind.trim()),
    }
}

/// Whether `url` belongs to the control website at `ui_url` (same scheme, host
/// and port). Everything else opens in the default browser instead of the window.
pub fn same_site(url: &str, ui_url: &str) -> bool {
    fn origin(u: &str) -> Option<String> {
        let (scheme, rest) = u.split_once("://")?;
        let authority = rest.split(['/', '?', '#']).next()?;
        if authority.is_empty() || authority.contains('@') {
            return None;
        }
        Some(format!(
            "{}://{}",
            scheme.to_ascii_lowercase(),
            authority.to_ascii_lowercase()
        ))
    }
    match (origin(url), origin(ui_url)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// What the window does with a navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Navigation {
    /// The control website itself, or the app's own "starting" page.
    Allow,
    /// A link elsewhere: it opens in the default browser instead.
    External,
    /// Anything else (a dropped file, other schemes) is refused.
    Block,
}

/// Web and mail links, which may be handed to the default browser or mail program.
pub fn is_web_link(url: &str) -> bool {
    let lower = url.trim_start().to_ascii_lowercase();
    ["http://", "https://", "mailto:"]
        .iter()
        .any(|p| lower.starts_with(p))
}

/// Decides a navigation in the window showing `site`.
pub fn navigation(url: &str, site: &str) -> Navigation {
    let lower = url.to_ascii_lowercase();
    if same_site(url, site)
        || ["about:", "data:", "blob:"]
            .iter()
            .any(|p| lower.starts_with(p))
    {
        Navigation::Allow
    } else if is_web_link(url) {
        Navigation::External
    } else {
        Navigation::Block
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_the_websites_own() {
        let site = "http://127.0.0.1:7733/";
        assert_eq!(page_of("http://127.0.0.1:7733/#/devices/a%3Ab/screen", site), Some("#/devices/a%3Ab/screen"));
        assert_eq!(page_of("http://127.0.0.1:7733/", site), Some(""));
        // Signing in keeps the page across the ticket's link.
        assert_eq!(page_of("http://127.0.0.1:7733/local?ticket=t#/fans", site), Some("#/fans"));
        // The "starting" page, and another service's.
        assert_eq!(page_of("about:blank", site), None);
        assert_eq!(page_of("http://127.0.0.1:7734/#/fans", site), None);
    }

    #[test]
    fn navigation_stays_on_the_site() {
        let site = "http://127.0.0.1:7733/";
        assert_eq!(
            navigation("http://127.0.0.1:7733/#/settings", site),
            Navigation::Allow
        );
        assert_eq!(navigation("about:blank", site), Navigation::Allow);
        assert_eq!(
            navigation("data:text/html;charset=utf-8,<p>x</p>", site),
            Navigation::Allow
        );
        assert_eq!(
            navigation("blob:http://127.0.0.1:7733/1234-abcd", site),
            Navigation::Allow
        );
        assert_eq!(
            navigation("https://github.com/Dragonstone787/candela/releases", site),
            Navigation::External
        );
        assert_eq!(
            navigation("mailto:someone@example.com", site),
            Navigation::External
        );
        assert_eq!(
            navigation("http://127.0.0.1:8111/", site),
            Navigation::External
        );
        assert_eq!(
            navigation("file:///C:/Users/me/Downloads/profile.json", site),
            Navigation::Block
        );
        assert_eq!(
            navigation("ms-settings:startupapps", site),
            Navigation::Block
        );
        assert_eq!(navigation("javascript:alert(1)", site), Navigation::Block);
    }

    #[test]
    fn bind_comes_from_the_config_or_the_default() {
        assert_eq!(
            bind_from_config(r#"{"bind": "0.0.0.0:8000", "fps": 60}"#),
            "0.0.0.0:8000"
        );
        assert_eq!(
            bind_from_config(r#"{"bind": "  127.0.0.1:7744 "}"#),
            "127.0.0.1:7744"
        );
        for text in [
            "",
            "{}",
            "not json",
            r#"{"bind": ""}"#,
            r#"{"bind": 7733}"#,
            "[]",
        ] {
            assert_eq!(bind_from_config(text), DEFAULT_BIND, "{text:?}");
        }
        assert_eq!(read_bind(None), DEFAULT_BIND);
        assert_eq!(
            read_bind(Some(Path::new("/nonexistent/candela/config.json"))),
            DEFAULT_BIND
        );
    }

    #[test]
    fn a_signed_in_link_keeps_the_page() {
        let site = "http://127.0.0.1:7733/";
        assert_eq!(signed_in_url(site, Some("00ff"), ""), "http://127.0.0.1:7733/local?ticket=00ff");
        assert_eq!(
            signed_in_url(site, Some("00ff"), "#/screen/window%3A1"),
            "http://127.0.0.1:7733/local?ticket=00ff#/screen/window%3A1"
        );
        assert_eq!(signed_in_url(site, None, "#/devices"), "http://127.0.0.1:7733/#/devices");
        assert_eq!(fragment("http://127.0.0.1:7733/#/settings/general"), "#/settings/general");
        assert_eq!(fragment("http://127.0.0.1:7733/"), "");
    }

    #[test]
    fn the_instance_file_says_where_the_service_is() {
        let instance = Instance {
            id: "abc".into(),
            pid: 7,
            addr: SocketAddr::from(([127, 0, 0, 1], 7735)),
            secret: Some("s3cret".into()),
        };
        assert_eq!(
            endpoint(Some(instance.clone()), || unreachable!("the setting isn't needed")),
            ("127.0.0.1:7735".to_string(), Some(instance))
        );
        // A service older than the file: its setting, and no id.
        assert_eq!(endpoint(None, || DEFAULT_BIND.to_string()), (DEFAULT_BIND.to_string(), None));
    }

    #[test]
    fn read_bind_reads_the_file() {
        let dir = std::env::temp_dir().join(format!("candela-app-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        std::fs::write(&path, r#"{ "brightness": 0.5, "bind": "127.0.0.1:9000" }"#).unwrap();
        assert_eq!(read_bind(Some(&path)), "127.0.0.1:9000");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn urls_for_bind_addresses() {
        assert_eq!(ui_url("127.0.0.1:7733"), "http://127.0.0.1:7733/");
        assert_eq!(ui_url("0.0.0.0:7733"), "http://127.0.0.1:7733/");
        assert_eq!(ui_url("[::]:7733"), "http://[::1]:7733/");
        assert_eq!(ui_url("192.168.1.20:80"), "http://192.168.1.20:80/");
        assert_eq!(connect_addr("nonsense"), None);
        assert_eq!(
            connect_addr("0.0.0.0:7733"),
            Some(SocketAddr::from(([127, 0, 0, 1], 7733)))
        );
    }

    #[test]
    fn same_site_compares_scheme_host_and_port() {
        let ui = "http://127.0.0.1:7733/";
        assert!(same_site("http://127.0.0.1:7733/#/devices", ui));
        assert!(same_site("http://127.0.0.1:7733", ui));
        assert!(same_site("HTTP://127.0.0.1:7733/api/status?x=1", ui));
        assert!(!same_site("http://127.0.0.1:7734/", ui));
        assert!(!same_site("https://127.0.0.1:7733/", ui));
        assert!(!same_site("http://localhost:7733/", ui));
        assert!(!same_site("http://127.0.0.1:7733@evil.example/", ui));
        assert!(!same_site("https://github.com/Dragonstone787/candela", ui));
        assert!(!same_site("about:blank", ui));
        assert!(!same_site("file:///C:/Users/me/profile.json", ui));
    }
}
