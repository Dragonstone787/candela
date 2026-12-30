//! `GET /api/diagnostics/threads`: the CPU each of the service's threads used
//! over a window, and the service's memory, for Settings → Expert, Diagnostics. See
//! "Diagnostics" in `docs/develop/api/status.md`.

use super::{ApiResult, blocking};
use crate::threads;
use axum::Json;
use axum::extract::Query;
use serde::Deserialize;
use serde_json::json;
use std::time::{Duration, Instant};

/// The window when none is asked for.
const WINDOW_MS: u64 = 1000;
/// The shortest and longest window.
const WINDOW_LIMITS: (u64, u64) = (100, 60_000);

#[derive(Deserialize)]
pub(super) struct Window {
    ms: Option<u64>,
}

/// `GET /api/diagnostics/threads?ms=1000`: looks at the threads, waits `ms`
/// milliseconds (100 to 60000), and answers with what each name of thread used in
/// between, the busiest first.
pub(super) async fn threads(Query(q): Query<Window>) -> ApiResult {
    let ms =
        q.ms.unwrap_or(WINDOW_MS)
            .clamp(WINDOW_LIMITS.0, WINDOW_LIMITS.1);
    let (before, start) = blocking(|| (threads::threads(), Instant::now())).await?;
    tokio::time::sleep(Duration::from_millis(ms)).await;
    let (after, end, memory) =
        blocking(|| (threads::threads(), Instant::now(), threads::memory())).await?;
    let span = end - start;
    let used = threads::usage(&before, &after, span);
    let total: f64 = used.iter().map(|u| u.cpu_pct).sum();
    Ok(Json(json!({
        "window_s": span.as_secs_f64(),
        "cores": std::thread::available_parallelism().map_or(1, |n| n.get()),
        "cpu_pct": total,
        "memory_bytes": memory,
        "threads": used,
    })))
}
