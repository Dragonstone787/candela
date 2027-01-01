//! The website address saved in the settings that couldn't be had at the start
//! (`listening.rs`): looked for again every [`crate::listening::LOOK_AGAIN`], and
//! served as a second listener once it can be had (Wi-Fi that came up after the
//! sign-in, a port another program let go), with the same limits as the main one
//! (`listener.rs`). The listener on this PC only stays, for the tray app and the
//! pages open there. Only while it is still the address saved in the settings: one
//! changed meanwhile (to this PC only, say) counts from the next start, as any
//! changed address does, and the old one is neither tried nor opened.

use super::listener::{Capped, Places};
use axum::Router;
use std::time::Duration;
use tokio::sync::watch;

/// Looks for the chosen address every `every` until it can be had or the service
/// stops (`stopping`), then serves `app` there until it stops; open connections get
/// `grace` to finish. `chosen` is the address saved in the settings now: while it
/// isn't the one looked for, nothing is tried.
pub(super) async fn run(
    app: Router,
    places: Places,
    mut stopping: watch::Receiver<bool>,
    every: Duration,
    grace: Duration,
    chosen: impl Fn() -> String + Send + 'static,
) {
    let Some(wanted) = crate::listening::wanted() else {
        return;
    };
    let still = || crate::listening::same_address(&wanted, &chosen());
    let listener = loop {
        tokio::select! {
            biased;
            _ = stopping.wait_for(|stop| *stop) => return,
            () = tokio::time::sleep(every) => {}
        }
        if !still() {
            continue;
        }
        if let Ok(l) = crate::instance::listen(&wanted, true) {
            // Changed while it was bound: let go of it unused.
            if still() {
                break l;
            }
            tracing::info!("the website address {wanted:?} is no longer the one chosen: not opened");
        }
    };
    let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
        return;
    };
    let at = listener.local_addr().map_or_else(|_| wanted.clone(), |a| a.to_string());
    tracing::info!("the website address {wanted:?} can be used now: Candela listens on {at:?} too");
    crate::listening::found();
    let stop = async move {
        let _ = stopping.wait_for(|stop| *stop).await;
    };
    if let Err(e) = super::serve_on(Capped::new(listener, places), app, stop, grace).await {
        tracing::warn!("the website at {at:?} stopped: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two tests share this run's one note (`listening.rs`).
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    /// A saved address another program held at the start: once it lets go, Candela
    /// listens there too and the note goes.
    #[tokio::test]
    async fn the_chosen_address_is_taken_as_soon_as_it_is_there() {
        let _one = ONE.lock().await;
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let wanted = other.local_addr().unwrap();
        let (_this_pc, fallback) = crate::listening::listen(&wanted.to_string(), true, true).unwrap();
        crate::listening::remember(fallback);
        assert_eq!(crate::listening::wanted(), Some(wanted.to_string()));
        let app = Router::new().route("/", axum::routing::get(|| async { "here" }));
        let (stop, stopping) = watch::channel(false);
        let chosen = wanted.to_string();
        let task = tokio::spawn(run(app, Places::new(4), stopping, Duration::from_millis(20), Duration::from_millis(100), move || chosen.clone()));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(crate::listening::wanted().is_some(), "still held");
        drop(other);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while crate::listening::wanted().is_some() {
            assert!(std::time::Instant::now() < deadline, "never taken");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(crate::listening::status_for(&wanted.to_string()).is_null());
        let mut reached = false;
        while !reached && std::time::Instant::now() < deadline {
            reached = tokio::net::TcpStream::connect(wanted).await.is_ok();
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(reached, "listening on {wanted}");
        stop.send_replace(true);
        tokio::time::timeout(Duration::from_secs(5), task).await.unwrap().unwrap();
    }

    /// The address changed to this PC only while another program held the old one:
    /// once that lets go, nothing listens there, and the note names it no more.
    #[tokio::test]
    async fn an_address_no_longer_chosen_is_not_opened_when_it_becomes_free() {
        let _one = ONE.lock().await;
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let wanted = other.local_addr().unwrap();
        let (_this_pc, fallback) = crate::listening::listen(&wanted.to_string(), true, true).unwrap();
        crate::listening::remember(fallback);
        let chosen = std::sync::Arc::new(std::sync::Mutex::new(wanted.to_string()));
        assert!(!crate::listening::status_for(&chosen.lock().unwrap()).is_null(), "named while chosen");
        let app = Router::new().route("/", axum::routing::get(|| async { "here" }));
        let (stop, stopping) = watch::channel(false);
        let now = std::sync::Arc::clone(&chosen);
        let task = tokio::spawn(run(app, Places::new(4), stopping, Duration::from_millis(20), Duration::from_millis(100), move || {
            now.lock().unwrap().clone()
        }));
        tokio::time::sleep(Duration::from_millis(60)).await;
        *chosen.lock().unwrap() = "127.0.0.1:7733".into();
        assert!(crate::listening::status_for("127.0.0.1:7733").is_null(), "the note names it no more");
        assert!(crate::listening::notices_for(crate::language::Lang::En, "127.0.0.1:7733").is_empty());
        drop(other);
        // Several rounds after it is free.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(std::net::TcpListener::bind(wanted).is_ok(), "nothing listens on {wanted}");
        stop.send_replace(true);
        tokio::time::timeout(Duration::from_secs(5), task).await.unwrap().unwrap();
        crate::listening::found();
    }
}
