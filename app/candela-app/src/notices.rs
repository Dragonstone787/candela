//! Windows notifications for alerts, apart from Windows itself (`win/notify.rs`
//! shows them): which alerts get one, once each time they come on, and what it
//! says. Every alert whose rule shows it (`notify`) gets one, the user's own among
//! them: while a game fills the screen, the window and the tray icon aren't seen.
//! An alert on fans that is on gets another when one more fan or pump joins it, and
//! any alert when its rule was changed: whoever tries it out sees what it does.
//!
//! The service's other notices (a microphone's effects dropped off) get one each,
//! once, and open their page on a click; they aren't urgent.

use crate::api::ActiveAlert;
use crate::model::ServiceView;
use crate::words::Lang;
use std::collections::{HashMap, HashSet};

/// An alert found on that came on longer ago than this gets no notification:
/// the app started after it (or started again, and may have shown one).
pub const FRESH_S: f64 = 120.0;
/// Two looks at an alert see the same time it came on when their starts are this
/// close (the service counts whole seconds; the looks are a few seconds apart).
const SAME_S: f64 = 5.0;
/// An alert on again this soon after it was last seen on is the same trouble
/// going on: a fan that stops and starts again and again (or a service that
/// restarts) brings one notification.
pub const AGAIN_S: f64 = 120.0;
/// The most characters of a title and of a text (a balloon takes 63 and 255).
const MAX_TITLE: usize = 63;
const MAX_TEXT: usize = 255;
/// The page a click on a notification opens (the new website takes this address
/// for its alerts too).
pub const ALERTS_PAGE: &str = "#/sensors/alerts";
/// The same for a notification of new firmware.
pub const UPDATES_PAGE: &str = "#/settings/updates";

/// One notification.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    /// The alert's id: a newer notification of it takes the place of the older.
    pub alert: String,
    /// The alert's name: "A fan or pump stopped".
    pub title: String,
    /// What happened: "Pump (Galahad II LCD) stopped".
    pub text: String,
    /// Without Windows' sound: the alert has another, or none.
    pub silent: bool,
    /// The page a click opens; `None`: the alerts.
    pub page: Option<String>,
}

/// The alerts that notify as last seen, by alert id and how often its rule was
/// changed (`ActiveAlert::edits`).
#[derive(Debug, Default)]
pub struct Notified {
    seen: HashMap<(String, u32), Seen>,
    /// The service's other notices shown, by id, while the service has them.
    told: HashSet<String>,
}

/// When an alert came on, or another fan or pump last joined it (`joined`), and
/// when it was last seen on: seconds on the app's steady clock.
#[derive(Clone, Copy, Debug)]
struct Seen {
    start: f64,
    joined: bool,
    last: f64,
}

impl Notified {
    /// The notifications for the service's state `service`, read at `now_s`
    /// (seconds on the app's steady clock): one for each alert that notifies and
    /// came on (or was joined by another fan) since the last look, once each time
    /// it does, also when it is over already.
    pub fn notices(&mut self, service: &ServiceView, now_s: f64) -> Vec<Notice> {
        // Not answering: nothing is known, and what was shown stays shown.
        let Some(status) = &service.status else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut on = HashMap::new();
        let alerts = &status.alerts;
        for a in alerts.active.iter().chain(&alerts.ended).filter(|a| a.notify) {
            // On again since it ended: the one on now counts.
            if on.contains_key(a.id.as_str()) {
                continue;
            }
            on.insert(a.id.as_str(), a.edits);
            let alert = (a.id.clone(), a.edits);
            let joined = a.joined_s.is_some();
            let ago = a.joined_s.unwrap_or(a.since_s);
            let start = now_s - ago;
            let last = now_s - a.ended_s.unwrap_or(0.0);
            let before = self.seen.get(&alert).copied();
            // The same time it came on: kept as first seen, so the looks' small
            // differences never add up.
            let same = before.filter(|s| s.joined == joined && (s.start - start).abs() <= SAME_S);
            let again = !joined && before.is_some_and(|s| start - s.last <= AGAIN_S);
            if same.is_none() && !again && ago <= FRESH_S {
                out.push(notice(a, alerts.language.unwrap_or(Lang::En)));
            }
            let start = same.map_or(start, |s| s.start);
            self.seen.insert(alert, Seen { start, joined, last });
        }
        // Alerts off for a while are forgotten: the next time they come on is new.
        self.seen
            .retain(|(id, edits), s| on.get(id.as_str()) == Some(edits) || now_s - s.last <= AGAIN_S);
        // The other notices: each once, while it is new (an app started later
        // doesn't tell it again); forgotten once the service no longer has it.
        for n in &status.notices {
            if self.told.insert(n.id.clone()) && n.since_s <= FRESH_S {
                out.push(Notice {
                    alert: n.id.clone(),
                    title: cut(&n.title, MAX_TITLE),
                    text: cut(&n.text, MAX_TEXT),
                    silent: false,
                    page: n.page.clone(),
                });
            }
        }
        self.told.retain(|id| status.notices.iter().any(|n| n.id == *id));
        out
    }
}

fn notice(a: &ActiveAlert, lang: Lang) -> Notice {
    let lasted = a.ended_s.map(|e| lang.lasted((a.since_s - e).max(1.0)));
    let said: Vec<&str> = [a.text.as_deref(), lasted.as_deref()]
        .into_iter()
        .flatten()
        .filter(|t| !t.is_empty())
        .collect();
    Notice {
        alert: a.id.clone(),
        title: cut(&a.name, MAX_TITLE),
        text: cut(&sentence(&said.join("; ")), MAX_TEXT),
        silent: a.silent,
        page: a.firmware.then(|| UPDATES_PAGE.to_string()),
    }
}

/// The one notification that is no alert's. With Candela's first urgent one Windows
/// asks whether they may show in Do Not Disturb, and holds them back there until
/// that is allowed. So the app shows this one once, in a quiet moment: the first
/// alert may come in a game, where Windows turns Do Not Disturb on by itself.
pub fn introduction(lang: Lang) -> Notice {
    let (title, text) = lang.introduction();
    Notice {
        alert: "introduction".into(),
        title: title.into(),
        text: text.into(),
        silent: false,
        page: None,
    }
}

/// With a capital letter first, as a notification's line starts.
fn sentence(s: &str) -> String {
    let mut chars = s.trim().chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// At most `max` characters, the last an ellipsis when cut.
fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max - 1).chain(['…']).collect()
    }
}

/// The toast as Windows reads it: the alert's name and what happened, on the
/// screen for 25 seconds (`long`); a click opens the window on the alerts, or
/// on the notice's page. `urgent`: it shows in Do Not Disturb too, once that is
/// allowed (see [`introduction`]); never a notice with a page of its own, which
/// isn't an alert.
pub fn toast_xml(n: &Notice, urgent: bool) -> String {
    let launch = match &n.page {
        Some(page) => format!("page:{page}"),
        None => format!("alert:{}", n.alert),
    };
    format!(
        "<toast launch=\"{}\" duration=\"long\"{}><visual><binding template=\"ToastGeneric\">\
         <text>{}</text><text>{}</text></binding></visual>{}</toast>",
        xml(&launch),
        if urgent && n.page.is_none() { " scenario=\"urgent\"" } else { "" },
        xml(&n.title),
        xml(&n.text),
        if n.silent { "<audio silent=\"true\"/>" } else { "" }
    )
}

/// Text for XML: its five special characters escaped, characters XML can't hold
/// dropped.
fn xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' => out.push(' '),
            c if c.is_control() || c == '\u{fffe}' || c == '\u{ffff}' => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{Alerts, ServiceNotice, Status, TrayWanted};

    fn alert(id: &str, since_s: f64) -> ActiveAlert {
        ActiveAlert {
            id: id.into(),
            edits: 0,
            name: format!("Alert {id}"),
            text: Some(format!("{id} happened")),
            since_s,
            joined_s: None,
            ended_s: None,
            notify: true,
            silent: false,
            firmware: false,
        }
    }

    fn view(active: Vec<ActiveAlert>) -> ServiceView {
        view_with(active, vec![])
    }

    fn view_with(active: Vec<ActiveAlert>, ended: Vec<ActiveAlert>) -> ServiceView {
        ServiceView {
            status: Some(Status {
                version: "0.1.19".into(),
                brightness: 1.0,
                active_profile: "Default".into(),
                open_window: false,
                alerts: Alerts {
                    language: Some(Lang::En),
                    on: active.iter().map(|a| a.name.clone()).collect(),
                    active,
                    ended,
                    countdown: None,
                },
                notices: Vec::new(),
                tray: TrayWanted::default(),
            }),
            ..ServiceView::default()
        }
    }

    fn told(notices: &[(&str, f64)]) -> ServiceView {
        let mut v = view(vec![]);
        if let Some(s) = v.status.as_mut() {
            s.notices = notices
                .iter()
                .map(|(id, since_s)| ServiceNotice {
                    id: id.to_string(),
                    title: "The microphone's effects are off".into(),
                    text: format!("{id} dropped off"),
                    page: Some("#/audio/devices/mic".into()),
                    since_s: *since_s,
                })
                .collect();
        }
        v
    }

    #[test]
    fn each_of_the_services_notices_shows_once_and_opens_its_page() {
        let mut n = Notified::default();
        let first = n.notices(&told(&[("micfx:removed:a", 3.0)]), 100.0);
        assert_eq!(ids(&first), ["micfx:removed:a"]);
        assert_eq!((first[0].page.as_deref(), first[0].silent), (Some("#/audio/devices/mic"), false));
        // Not urgent: it isn't an alert; a click opens its page.
        let xml = toast_xml(&first[0], true);
        assert!(xml.starts_with("<toast launch=\"page:#/audio/devices/mic\" duration=\"long\"><visual>"), "{xml}");
        // Still there at the next looks, the service not answering between: once.
        assert!(n.notices(&told(&[("micfx:removed:a", 13.0)]), 110.0).is_empty());
        assert!(n.notices(&ServiceView::default(), 120.0).is_empty());
        assert!(n.notices(&told(&[("micfx:removed:a", 33.0)]), 130.0).is_empty());
        // Another cause for the microphone: news.
        assert_eq!(ids(&n.notices(&told(&[("micfx:switched_off:a", 1.0)]), 140.0)), ["micfx:switched_off:a"]);
        // Gone, and back: news again.
        assert!(n.notices(&told(&[]), 150.0).is_empty());
        assert_eq!(ids(&n.notices(&told(&[("micfx:removed:a", 2.0)]), 160.0)), ["micfx:removed:a"]);
        // An app started long after it came doesn't tell it again.
        let mut later = Notified::default();
        assert!(later.notices(&told(&[("micfx:removed:a", 600.0)]), 5.0).is_empty());
    }

    fn ids(notices: &[Notice]) -> Vec<&str> {
        notices.iter().map(|n| n.alert.as_str()).collect()
    }

    #[test]
    fn every_alert_that_shows_notifies_once_each_time() {
        let mut n = Notified::default();
        // A fan stopped 3 s before the look; the other alert's rule doesn't show it.
        let mut quiet = alert("a2", 3.0);
        quiet.notify = false;
        let first = n.notices(&view(vec![alert("a1", 3.0), quiet]), 100.0);
        assert_eq!(ids(&first), ["a1"]);
        assert_eq!(first[0].title, "Alert a1");
        assert_eq!(first[0].text, "A1 happened");
        // Still on ten seconds later: nothing new.
        assert!(n.notices(&view(vec![alert("a1", 13.0)]), 110.0).is_empty());
        // The service not answering for a while changes nothing.
        assert!(n.notices(&ServiceView::default(), 120.0).is_empty());
        assert!(n.notices(&view(vec![alert("a1", 33.0)]), 130.4).is_empty());
        // Another comes too.
        assert_eq!(ids(&n.notices(&view(vec![alert("a1", 43.0), alert("a3", 1.0)]), 140.0)), ["a3"]);
        // a1 ends, and comes on again after more than two minutes: a new notification.
        assert!(n.notices(&view(vec![alert("a3", 11.0)]), 150.0).is_empty());
        assert!(n.notices(&view(vec![]), 265.0).is_empty());
        assert_eq!(ids(&n.notices(&view(vec![alert("a1", 2.0)]), 300.0)), ["a1"]);
        // Ended and on again between two looks, much later: new too.
        assert!(n.notices(&view(vec![]), 310.0).is_empty());
        assert!(n.notices(&view(vec![]), 500.0).is_empty());
        assert_eq!(ids(&n.notices(&view(vec![alert("a1", 4.0)]), 510.0)), ["a1"]);
    }

    /// A power connector over its limit for 3 s, between two looks 10 s apart.
    #[test]
    fn an_alert_over_before_the_look_notifies_too() {
        let over = |id: &str, since_s: f64, ended_s: f64| ActiveAlert {
            ended_s: Some(ended_s),
            ..alert(id, since_s)
        };
        let mut n = Notified::default();
        let first = n.notices(&view_with(vec![], vec![over("a3", 7.0, 4.0)]), 100.0);
        assert_eq!(ids(&first), ["a3"]);
        assert_eq!(first[0].text, "A3 happened; it lasted 3 s");
        // Listed for a while: said once.
        assert!(n.notices(&view_with(vec![], vec![over("a3", 17.0, 14.0)]), 110.0).is_empty());
        // On again soon after, and an alert seen while it was on that ended: no news.
        assert!(n.notices(&view_with(vec![alert("a3", 2.0)], vec![over("a3", 27.0, 24.0)]), 120.0).is_empty());
        assert!(n.notices(&view_with(vec![], vec![over("a3", 12.0, 1.0)]), 130.0).is_empty());
        // Two minutes after its end, not after the last look that listed it: new.
        assert!(n.notices(&view_with(vec![], vec![over("a3", 40.0, 29.0)]), 158.0).is_empty());
        assert_eq!(ids(&n.notices(&view(vec![alert("a3", 1.0)]), 251.0)), ["a3"]);
        // Came, went and came again between two looks: one, for the one on now.
        let mut n = Notified::default();
        let both = n.notices(&view_with(vec![alert("a3", 1.0)], vec![over("a3", 9.0, 6.0)]), 100.0);
        assert_eq!(both.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["A3 happened"]);
    }

    /// The pump fails while the alert for a fan is on.
    #[test]
    fn another_fan_or_pump_that_joins_notifies_again() {
        let joined = |since_s: f64, joined_s: f64| ActiveAlert {
            joined_s: Some(joined_s),
            ..alert("a4", since_s)
        };
        let mut n = Notified::default();
        assert_eq!(ids(&n.notices(&view(vec![alert("a4", 2.0)]), 100.0)), ["a4"]);
        assert!(n.notices(&view(vec![alert("a4", 902.0)]), 1000.0).is_empty());
        assert_eq!(ids(&n.notices(&view(vec![joined(912.0, 4.0)]), 1010.0)), ["a4"]);
        assert!(n.notices(&view(vec![joined(922.0, 14.0)]), 1020.0).is_empty());
        // One more, and it ends: that was said already.
        assert_eq!(ids(&n.notices(&view(vec![joined(952.0, 1.0)]), 1050.0)), ["a4"]);
        let mut over = joined(962.0, 11.0);
        over.ended_s = Some(3.0);
        assert!(n.notices(&view_with(vec![], vec![over]), 1060.0).is_empty());
        // Another joined a moment after it came on, and after the look at that.
        let mut n = Notified::default();
        assert_eq!(ids(&n.notices(&view(vec![alert("a4", 0.0)]), 100.0)), ["a4"]);
        assert_eq!(ids(&n.notices(&view(vec![joined(10.0, 8.0)]), 110.0)), ["a4"]);
        // Joined long before the app started: nothing.
        assert!(Notified::default().notices(&view(vec![joined(900.0, 600.0)]), 5.0).is_empty());
    }

    #[test]
    fn a_fan_that_stops_again_and_again_notifies_once() {
        let mut n = Notified::default();
        assert_eq!(ids(&n.notices(&view(vec![alert("a1", 6.0)]), 100.0)), ["a1"]);
        // It runs, stops again, runs, stops: within two minutes of each other, the
        // same trouble going on.
        assert!(n.notices(&view(vec![]), 110.0).is_empty());
        assert!(n.notices(&view(vec![alert("a1", 5.0)]), 120.0).is_empty());
        assert!(n.notices(&view(vec![alert("a1", 3.0)]), 130.0).is_empty());
        assert!(n.notices(&view(vec![]), 140.0).is_empty());
        assert!(n.notices(&view(vec![alert("a1", 8.0)]), 250.0).is_empty());
        // The service restarted while it was on: it counts again from 0, the same trouble.
        assert!(n.notices(&view(vec![alert("a1", 1.0)]), 260.0).is_empty());
        assert!(n.notices(&view(vec![alert("a1", 11.0)]), 270.0).is_empty());
    }

    /// Someone tries an alert's sounds one after the other: each change shows (and,
    /// with Windows' own sound, sounds) again.
    #[test]
    fn a_changed_rule_notifies_again_at_once() {
        let changed = |edits: u32, since_s: f64| ActiveAlert { edits, ..alert("a1", since_s) };
        let over = |edits: u32, since_s: f64, ended_s: f64| ActiveAlert {
            ended_s: Some(ended_s),
            ..changed(edits, since_s)
        };
        let mut n = Notified::default();
        assert_eq!(ids(&n.notices(&view(vec![changed(0, 0.0)]), 100.0)), ["a1"]);
        // Changed 3 s later: on again at once, with the time before listed as over.
        let now = view_with(vec![changed(1, 0.0)], vec![over(0, 3.0, 0.0)]);
        assert_eq!(ids(&n.notices(&now, 103.0)), ["a1"]);
        let later = view_with(vec![changed(1, 10.0)], vec![over(0, 13.0, 10.0)]);
        assert!(n.notices(&later, 113.0).is_empty(), "said once");
        // Turned off, then on again.
        assert!(n.notices(&view_with(vec![], vec![over(1, 17.0, 1.0)]), 120.0).is_empty());
        assert_eq!(ids(&n.notices(&view(vec![changed(2, 1.0)]), 130.0)), ["a1"]);
        // A value going up and down around the new limit is the same trouble still.
        assert!(n.notices(&view(vec![]), 140.0).is_empty());
        assert!(n.notices(&view(vec![changed(2, 1.0)]), 150.0).is_empty());
    }

    #[test]
    fn alerts_on_long_before_the_app_started_and_quiet_rules_get_none() {
        let mut n = Notified::default();
        let mut quiet = alert("a2", 10.0);
        quiet.notify = false;
        assert!(n.notices(&view(vec![alert("a1", 600.0), quiet]), 1000.0).is_empty());
        // Neither later.
        assert!(n.notices(&view(vec![alert("a1", 610.0)]), 1010.0).is_empty());
        // One that came on just before the app started does.
        let mut fresh = Notified::default();
        assert_eq!(ids(&fresh.notices(&view(vec![alert("a1", 90.0)]), 5.0)), ["a1"]);
    }

    #[test]
    fn the_toast_says_it_safely() {
        let odd = Notice {
            alert: "a\"1".into(),
            title: "Fans & pumps <stopped>".into(),
            text: "Pump 'AIO'\u{1}\nstopped".into(),
            silent: false,
            page: None,
        };
        assert_eq!(
            toast_xml(&odd, false),
            "<toast launch=\"alert:a&quot;1\" duration=\"long\"><visual><binding template=\"ToastGeneric\">\
             <text>Fans &amp; pumps &lt;stopped&gt;</text><text>Pump &apos;AIO&apos; stopped</text></binding></visual></toast>"
        );
        assert!(toast_xml(&odd, true).starts_with("<toast launch=\"alert:a&quot;1\" duration=\"long\" scenario=\"urgent\"><visual>"));
        // Candela plays the alert's own sound: Windows none with it.
        let mut own = alert("a1", 1.0);
        own.silent = true;
        assert!(toast_xml(&notice(&own, Lang::En), true).ends_with("</visual><audio silent=\"true\"/></toast>"));
        let long = alert(&"x".repeat(100), 1.0);
        let n = notice(&long, Lang::En);
        assert_eq!(n.title.chars().count(), MAX_TITLE);
        assert!(n.title.ends_with('…'));
        let mut critical = alert("a9", 1.0);
        critical.text = Some("too hot (CPU 96.5 °C): every fan and pump Candela controls runs at full speed".into());
        assert_eq!(notice(&critical, Lang::En).text, "Too hot (CPU 96.5 °C): every fan and pump Candela controls runs at full speed");
        critical.text = None;
        assert_eq!(notice(&critical, Lang::En).text, "");
        let (since_s, ended_s) = (7.0, Some(4.0));
        let over = ActiveAlert { text: Some("steht still: Pumpe".into()), since_s, ended_s, ..critical };
        assert_eq!(notice(&over, Lang::De).text, "Steht still: Pumpe; Dauer: 3\u{a0}s");
    }
}
