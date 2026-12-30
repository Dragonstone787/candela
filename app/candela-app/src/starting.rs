//! The window's page until the service answers: "Starting Candela…", or why the
//! service could not be started, with a "Try again" button, in the app's language.

use crate::paint::{self, Rgb};
use crate::words::{Lang, messages};

const PAGE: &str = include_str!("starting.html");

/// A string as a JavaScript literal that is safe inside a `<script>` element.
fn js_string(s: &str) -> String {
    serde_json::Value::from(s).to_string().replace("</", "<\\/")
}

/// The page, on the window's `background`, in `lang`; with `failure`, it says why the
/// service didn't start.
pub fn page(background: Rgb, failure: Option<&str>, lang: Lang) -> String {
    let scheme = if paint::is_dark(background) { "dark" } else { "light" };
    let html = format!("<html lang=\"{}\" class=\"{scheme}\" style=\"--bg: {}\">", lang.tag(), paint::css(background));
    let page = PAGE
        .replacen("<html lang=\"en\">", &html, 1)
        .replacen("{starting}", lang.of_text(&messages::STARTING), 1)
        .replacen("{again}", lang.of_text(&messages::TRY_AGAIN), 1);
    match failure {
        None => page,
        Some(message) => page.replace(
            "/*initial-state*/",
            &format!(
                "candelaState('failed', {}, {});",
                js_string(lang.of_text(&messages::NOT_STARTED)),
                js_string(message)
            ),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK: Rgb = [0x11, 0x12, 0x14];

    #[test]
    fn it_has_the_windows_colour() {
        assert!(page(DARK, None, Lang::En).contains(r#"<html lang="en" class="dark" style="--bg: #111214">"#));
        assert!(page([255, 250, 240], Some("no"), Lang::En).contains(r#"<html lang="en" class="light" style="--bg: #fffaf0">"#));
    }

    #[test]
    fn failures_are_written_into_the_page() {
        assert!(page(DARK, None, Lang::En).contains("/*initial-state*/"));
        let p = page(
            DARK,
            Some("candelaw.exe is missing from C:\\Candela; \"reinstall\""),
            Lang::En,
        );
        assert!(!p.contains("/*initial-state*/"));
        assert!(p.contains(
            r#"candelaState('failed', "Candela Service could not be started", "candelaw.exe is missing from C:\\Candela; \"reinstall\"");"#
        ));
    }

    #[test]
    fn a_message_cannot_end_the_script() {
        let p = page(DARK, Some("</script><script>alert(1)</script>"), Lang::En);
        assert_eq!(
            p.matches("</script>").count(),
            PAGE.matches("</script>").count()
        );
        assert!(p.contains(r#""<\/script><script>alert(1)<\/script>""#));
    }

    #[test]
    fn it_speaks_the_apps_language() {
        let german = page(DARK, Some("Darum"), Lang::De);
        assert!(german.contains(r#"<html lang="de""#) && german.contains(">Candela wird gestartet…</span>") && german.contains(">Erneut versuchen</button>"));
        assert!(german.contains(r#"candelaState('failed', "Der Candela-Dienst konnte nicht gestartet werden", "Darum");"#));
        for lang in Lang::ALL {
            let page = page(DARK, None, lang);
            assert!(!page.contains("{starting}") && !page.contains("{again}"));
        }
    }
}
