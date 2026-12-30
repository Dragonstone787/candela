//! CPU per thread and the memory, for Settings → Expert, Diagnostics.

#[cfg(any(target_os = "linux", windows))]
use super::TestApp;

#[tokio::test]
#[cfg(any(target_os = "linux", windows))]
async fn threads_show_their_cpu_busiest_first() {
    let app = TestApp::new("diagnostics");
    let v = app.get("/api/diagnostics/threads?ms=150").await;
    let window = v["window_s"].as_f64().unwrap();
    assert!((0.15..2.0).contains(&window), "{v}");
    assert!(v["cores"].as_u64().unwrap() >= 1, "{v}");
    assert!(v["memory_bytes"].as_u64().unwrap() > 1 << 20, "{v}");
    let threads = v["threads"].as_array().unwrap();
    assert!(!threads.is_empty(), "{v}");
    let cpu: Vec<f64> = threads
        .iter()
        .map(|t| t["cpu_pct"].as_f64().unwrap())
        .collect();
    assert!(cpu.windows(2).all(|w| w[0] >= w[1]), "{v}");
    assert!((cpu.iter().sum::<f64>() - v["cpu_pct"].as_f64().unwrap()).abs() < 1e-6);
    assert!(
        threads
            .iter()
            .all(|t| t["name"].is_string() && t["threads"].as_u64().unwrap() >= 1)
    );
    // Too short a window is made longer.
    let v = app.get("/api/diagnostics/threads?ms=1").await;
    assert!(v["window_s"].as_f64().unwrap() >= 0.1, "{v}");
}
