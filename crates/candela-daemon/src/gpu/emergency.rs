//! "GPU to stock" (docs/protocols/gpu-tuning-safety-survey.md, candidate 6):
//! one action that puts every card's clock and voltage values back to stock,
//! usable in a game or when the pages don't open.
//!
//! - **Where**: `POST /api/gpu/stock` (this PC only), quick control's
//!   `gpu_stock` (so a global hotkey, Settings → Connections, and the Stream
//!   Deck), the tray app's menu, and `candela gpu-stock`, which asks the running
//!   service or, when none answers, writes the cards itself ([`command`]).
//! - **What**: on every card whose clock offsets, clock limit or voltage
//!   aren't at stock, or that has Candela's tuned values: those go back through
//!   the tuning's guarded restore, the offsets first and then the clock limit
//!   (`candela_gpu::guard::RESTORE_ORDER`; while the offset doesn't read back
//!   at stock the limit stays), read back. A running search stops and puts its
//!   own stock back. A change on trial is dropped. Power limits and the other
//!   values stay as they are.
//! - **Afterwards** each card it changed has a note on the GPU page ("Stock
//!   clocks are back: you asked for it; apply again?"); until it is answered
//!   "Apply at start" and profiles leave the card alone, as after a driver
//!   reset ([`super::stock_back`]). Without the service (`candela gpu-stock`
//!   on its own) no note is kept: the service's next start puts stock back
//!   again on cards it had tuned and asks.

use super::stock_back::{self, Event, TUNED};
use crate::ask::{Failed, Service as Running};
use crate::state::{AppState, lock};
use crate::web::{ApiResult, Peer, St, blocking, from_this_pc};
use axum::Json;
use axum::extract::State;
use candela_gpu::guard::{Goal, Guard, Limit, Stock};
use candela_gpu::{Context, GpuReading, Service, Setting};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// The tuned settings `g` offers.
fn settings_of(g: &GpuReading) -> BTreeSet<Setting> {
    TUNED.iter().copied().filter(|s| Limit::of(g, *s).is_some()).collect()
}

/// Whether `g`'s tuned values are all at stock (as the guard reads them; a
/// reading that makes no sense counts as not at stock).
fn at_stock(g: &GpuReading, settings: &BTreeSet<Setting>) -> bool {
    let Ok((stock, _)) = stock_back::stock_of(g, settings) else { return false };
    let guard = Guard::new(Goal::Efficient, stock.clone());
    let now = guard.state_of(g);
    stock.limits.iter().all(|(k, l)| {
        // A limit the driver can't report counts as what Candela last set (none).
        now.get(k).is_some_and(|v| (v - l.stock).abs() < 0.5)
    })
}

/// Every card back to stock through the service: each card's outcome.
pub fn all_to_stock(st: &AppState) -> Vec<Value> {
    // A search stops and puts its stock back itself.
    crate::gpu_tune::upset(st, None, &Event::Emergency);
    // "Apply at start" that still waits writes nothing, also where the card is at stock.
    st.gpu_tuning.to_stock.store(true, std::sync::atomic::Ordering::SeqCst);
    let ctx = super::context(st);
    let listing = st.gpu.list(ctx);
    let ours = stock_back::applied_now(st);
    let saved = lock(&st.config).gpu.saved.clone();
    let mut out = Vec::new();
    let mut cards = BTreeMap::new();
    for g in &listing.gpus {
        if st.gpu.is_held(&g.id) {
            out.push(json!({ "id": g.id, "name": g.name, "ok": true, "note": "the automatic tuning stops and puts stock back itself" }));
            continue;
        }
        let settings = settings_of(g);
        if settings.is_empty() {
            continue;
        }
        let trial = lock(&st.gpu_tuning.trials).contains_key(&g.id) || lock(&st.gpu_tuning.failed).contains_key(&g.id);
        if !trial && !ours.contains_key(&g.id) && at_stock(g, &settings) {
            out.push(json!({ "id": g.id, "name": g.name, "ok": true, "note": "already at stock" }));
            continue;
        }
        // What "Apply again" puts back: Candela's values on it now, else the saved ones.
        let values = ours.get(&g.id).cloned().or_else(|| saved.get(&g.id).cloned()).unwrap_or_default();
        cards.insert(g.id.clone(), (settings, values));
    }
    let ids: Vec<String> = cards.keys().cloned().collect();
    if !ids.is_empty() {
        tracing::warn!("GPU to stock: putting stock back on {}", ids.join(", "));
        stock_back::put_back(st, cards, &Event::Emergency, &[Duration::ZERO, Duration::from_secs(1)]);
    }
    let notes = lock(&st.gpu_tuning.stock_back.notes).clone();
    for id in ids {
        let name = listing.gpus.iter().find(|g| g.id == id).map(|g| g.name.clone()).unwrap_or_else(|| id.clone());
        let note = notes.get(&id);
        let ok = note.is_some_and(|n| n.restored);
        let error = note.and_then(|n| n.error.clone()).or_else(|| note.is_none().then(|| "already being put back".to_string()));
        // What was left as it is (a voltage only AMD Software can reset).
        let left = note.filter(|_| ok).and_then(|n| n.detail.as_ref()).map(|d| format!("back to its stock clocks. {d}"));
        out.push(json!({ "id": id, "name": name, "ok": ok, "error": if ok { None } else { error }, "note": left }));
    }
    st.history.event(crate::history::EventKind::Gpu, "stock_back", "GPU to stock: every card back to its stock clocks", None);
    out
}

/// `POST /api/gpu/stock`: every card back to stock. Answers `{"cards": [{id,
/// name, ok, error?, note?}]}`. From this PC only.
pub async fn post_stock(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let cards = blocking(move || all_to_stock(&st)).await?;
    Ok(Json(json!({ "cards": cards })))
}

/// Without the service: every card through `svc` back to stock, each card's
/// outcome in words (`Err` for one that didn't go back).
pub fn direct(svc: &Arc<Service>, ctx: Context) -> Vec<Result<String, String>> {
    let mut out = Vec::new();
    for g in svc.list(ctx).gpus {
        let settings = settings_of(&g);
        if settings.is_empty() {
            continue;
        }
        if at_stock(&g, &settings) {
            out.push(Ok(format!("{}: already at stock", g.name)));
            continue;
        }
        let back = stock_back::stock_of(&g, &settings).and_then(|(stock, remark): (Stock, Option<String>)| {
            let hold = svc.hold(&g.id, ctx).map_err(|e| e.to_string())?;
            svc.guarded_restore(&hold, ctx, &Guard::new(Goal::Efficient, stock)).map(|_| remark)
        });
        out.push(match back {
            Ok(None) => Ok(format!("{}: back to its stock clocks", g.name)),
            // A voltage only AMD Software can reset: said, not failed.
            Ok(Some(remark)) => Ok(format!("{}: back to its stock clocks. {remark}", g.name)),
            Err(e) => Err(format!("{}: {e}", g.name)),
        });
    }
    out
}

const USAGE: &str = "\
Usage: candela gpu-stock [--config PATH] [--bind ADDR]

Puts every graphics card back to its stock clocks and voltage: the clock
offsets first, then the clock limit, each read back. Power limits and fans stay
as they are.

It asks the running service, which also stops a running automatic tuning and
asks on the Performance page before it applies values again. When no service
answers, it writes the cards itself (with administrator rights where the driver
needs them).

To keep the service from applying GPU values at its next start, create a file
named no-gpu-apply next to its settings file (or start it with --no-gpu-apply).

Options:
  --config PATH   The settings file of the service (default: <config dir>/candela/config.json)
  --bind ADDR     The address of the service (default: where this account's runs)
  -h, --help      Show this help
";

/// `candela gpu-stock`; returns the exit code.
pub fn command(args: &[String]) -> i32 {
    let mut config = None;
    let mut bind = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return 0;
            }
            "--config" | "--bind" => {
                let Some(v) = rest.next() else {
                    eprintln!("error: {arg} needs a value");
                    return 2;
                };
                if arg == "--config" {
                    config = Some(PathBuf::from(v));
                } else {
                    bind = Some(v.clone());
                }
            }
            other => {
                eprintln!("error: unknown option {other}\n\n{USAGE}");
                return 2;
            }
        }
    }
    let path = config.clone().unwrap_or_else(crate::config::Config::default_path);
    let cfg = crate::config::Config::load(&path).unwrap_or_else(|e| {
        eprintln!("warning: {e:#}");
        crate::config::Config::default()
    });
    if let Some(service) = Running::find(config.as_deref(), bind.as_deref(), || cfg.bind.clone()) {
        return match ask_service(&service) {
            Ok((all_ok, lines)) => {
                for l in &lines {
                    println!("{l}");
                }
                if all_ok {
                    println!("Every card is back to stock. The Performance page asks before values are applied again.");
                    0
                } else {
                    eprintln!("error: not every card is back to stock: reset it on the Performance page, or restart the PC");
                    1
                }
            }
            Err(e) => {
                eprintln!("error: {e}");
                1
            }
        };
    }
    println!("No Candela service answers: Candela writes the cards itself.");
    if let Some(dir) = path.parent() {
        candela_gpu::set_state_dir(dir);
        candela_gpu::boot::keep_in(dir);
    }
    let svc = Service::following_experimental(Box::new(candela_gpu::open_for));
    let ctx = Context { elevated: super::elevated(), experimental: cfg.experimental_drivers, demo: false };
    let results = direct(&svc, ctx);
    if results.is_empty() {
        println!("No graphics card with clock values Candela can change was found.");
    }
    let mut failed = false;
    for r in results {
        match r {
            Ok(l) => println!("{l}"),
            Err(e) => {
                failed = true;
                eprintln!("error: {e}");
            }
        }
    }
    i32::from(failed)
}

/// `POST /api/gpu/stock`: whether every card went back, and each card's outcome in words.
fn ask_service(service: &Running) -> Result<(bool, Vec<String>), String> {
    // Putting stock back waits for the driver a little: up to a few seconds a card.
    let v = service.ask("POST", "/api/gpu/stock", None, Duration::from_secs(60)).map_err(|e| match e {
        Failed::NoAnswer(why) => why,
        Failed::Refused(why) => format!("the service at {} didn't put the cards back: {why}", service.addr),
    })?;
    let all_ok = v
        .get("cards")
        .and_then(Value::as_array)
        .is_none_or(|cards| cards.iter().all(|c| c.get("ok").and_then(Value::as_bool) == Some(true)));
    Ok((all_ok, lines(&v)))
}

/// The answer of `POST /api/gpu/stock` in words, one line a card.
pub fn lines(v: &Value) -> Vec<String> {
    v.get("cards")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|c| {
            let name = c.get("name").and_then(Value::as_str).unwrap_or("a card");
            match (c.get("ok").and_then(Value::as_bool), c.get("note").and_then(Value::as_str), c.get("error").and_then(Value::as_str)) {
                (_, Some(n), _) => format!("{name}: {n}"),
                (Some(true), _, _) => format!("{name}: back to its stock clocks"),
                (_, _, Some(e)) => format!("{name}: not back to stock: {e}"),
                _ => format!("{name}: not back to stock"),
            }
        })
        .collect()
}
