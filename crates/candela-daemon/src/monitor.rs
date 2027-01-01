//! The hardware monitor: polls every sensor source once a second, keeps
//! session min/max values, and publishes readings as signals for effects.

use crate::devices::WorkerState;
use crate::state::{AppState, SensorEntry, SourceStatus, lock};
use candela_core::{SensorKind, SensorReading, SensorSource};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

mod demo;

/// The name of the source of the devices' update rates.
pub const UPDATE_RATES: &str = "update rates";
/// Polls not seen for this many cycles are dropped (unplugged hardware).
const FORGET_AFTER: u32 = 30;
/// A source that panics this many reads in a row is left out until the sensor
/// thread starts again (a settings change, a restart).
const SOURCE_PANICS: u32 = 3;
/// A graphics card's fan readings count as used this long after something read one.
const GPU_FANS_USED_FOR: Duration = Duration::from_secs(10);

/// Whether something uses a graphics card's fan readings now, so they are read from the
/// card on every poll, not every 5 s (`candela_gpu::fans::want_readings`; each fan
/// reading costs NVML's driver ~0.7 ms of a processor). Whatever takes them from the
/// signals counts once it reads one (fan control, alerts, calculated sensors, the
/// history, the OSD, a screen's dashboard, lighting, MQTT, automatic profiles), so does
/// a threshold rule on one, and an open page (any: it may show them).
fn gpu_fans_used(state: &AppState) -> bool {
    state.live_clients.load(Ordering::Relaxed) > 0
        || state.gpu_fan_reads.read_within(GPU_FANS_USED_FOR)
        || lock(&state.signals)
            .thresholds()
            .iter()
            .any(|r| r.enabled && candela_sensors::is_gpu_fan(&r.signal))
}

/// Starts a new sensor thread; any previous one ends.
pub fn spawn(state: Arc<AppState>) {
    let generation = state.sensor_gen.fetch_add(1, Ordering::SeqCst) + 1;
    state.shutdown.ring();
    let result = std::thread::Builder::new()
        .name("sensors".into())
        .spawn(move || run(state, generation));
    if let Err(e) = result {
        tracing::error!("cannot start sensor thread: {e}");
    }
}

/// Each running device's measured update rate (frames sent per second), as a
/// sensor: the hardware monitor keeps its minimum, maximum and average, and
/// dashboards and effects can use it.
struct UpdateRates(Arc<AppState>);

impl SensorSource for UpdateRates {
    fn name(&self) -> &str {
        UPDATE_RATES
    }

    fn read(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        let cfg = lock(&self.0.config).clone();
        Ok(self
            .0
            .devices
            .snapshot()
            .into_iter()
            .filter(|d| d.status.state == WorkerState::Running && d.caps.output.max_fps().is_some())
            .map(|d| SensorReading {
                id: format!("candela/{}/update_rate", d.info.id),
                hardware: cfg.device(&d.info.id).name.unwrap_or(d.info.name),
                kind: SensorKind::Other,
                label: "Update rate".into(),
                value: f64::from(d.status.fps),
                unit: "fps".into(),
            })
            .collect())
    }
}

/// A reading of the WireView: its serial source's, or wireviewd's hwmon chip's.
fn is_wireview(r: &SensorReading) -> bool {
    r.id.starts_with("wireview/") || r.id.contains("/wireview") || r.hardware.to_ascii_lowercase().contains("wireview")
}

/// Publishes the aliases (`gpu.temp`, ...). `gpu.fan` made of kept fan readings is as
/// old as the oldest of them.
fn publish_aliases(signals: &mut candela_core::SignalBus, aliases: Vec<(String, f32)>, kept: &HashMap<String, Instant>) {
    let fans_read = kept
        .iter()
        .filter(|(id, _)| candela_sensors::is_gpu_fan(id) && !id.ends_with("_rpm"))
        .map(|(_, at)| *at)
        .min();
    match fans_read {
        Some(at) => {
            let (fan, others): (Vec<_>, Vec<_>) = aliases.into_iter().partition(|(name, _)| name == "gpu.fan");
            for (name, value) in fan {
                signals.set_since(name, value, at);
            }
            signals.extend(others);
        }
        None => signals.extend(aliases),
    }
}

fn alive(state: &AppState, generation: u64) -> bool {
    !state.shutdown.load(Ordering::Relaxed)
        && state.sensor_gen.load(Ordering::SeqCst) == generation
}

fn run(state: Arc<AppState>, generation: u64) {
    // The WireView is an optional module: its serial port is only looked for, and
    // its readings (also those of wireviewd's hwmon chip on Linux) only kept, once
    // it is installed.
    let (cfg, wireview, demo) = {
        let c = lock(&state.config);
        let demo = state.overrides.demo(&c);
        let on = crate::modules::installed(&c, crate::modules::WIREVIEW);
        let mut sensors = c.sensors.clone();
        sensors.wireview &= on;
        // ASUS Power Detector+ reads a graphics card's I²C port: like the other
        // drivers not yet tried on a real card, only with experimental drivers on.
        sensors.asus_power &= state.overrides.experimental(&c);
        // The motherboard's Super I/O chip (Windows, through PawnIO) is read only as
        // its fan devices are opened: native and experimental drivers on, and the
        // Motherboard fans module installed.
        sensors.superio &= state.overrides.hid(&c)
            && state.overrides.experimental(&c)
            && crate::modules::installed(&c, candela_sensors::superio::DRIVER);
        // The demo has drives and network adapters of its own.
        sensors.drives &= !demo;
        sensors.network &= !demo;
        (sensors, on, demo)
    };
    let mut sources = candela_sensors::sources(&cfg);
    // Sensors the devices measure themselves (an AIO's coolant temperature).
    sources.push(Box::new(crate::fans::DeviceSensors::new(&state.fans)));
    // How fast Candela updates each device.
    sources.push(Box::new(UpdateRates(Arc::clone(&state))));
    // Demo mode's drives and network, and its graphics card with its power monitoring and a WireView.
    if demo {
        sources.extend(demo::sources());
    }
    // The demo's WireView shows without the module.
    let wireview = wireview || demo;
    tracing::info!(
        "sensor sources: {}",
        sources
            .iter()
            .map(|s| s.name().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );
    // Panics in a row per source; one source's panic doesn't cost the others.
    let mut panics = vec![0u32; sources.len()];
    let mut guard = crate::supervise::Guard::new("the sensor thread");
    // The graphics card the GPU signals come from, kept while this thread runs.
    let mut gpu_pin = candela_sensors::GpuPin::default();
    let mut pc_power = crate::pc_power::PcPower::default();
    while alive(&state, generation) {
        let started = Instant::now();
        candela_gpu::fans::want_readings(gpu_fans_used(&state));
        let round = guard.run(|| {
            let mut statuses = Vec::with_capacity(sources.len());
            let mut readings = Vec::new();
            // Readings given again as read earlier, with when (a card's fans, see above).
            let mut kept: HashMap<String, Instant> = HashMap::new();
            for (src, panicked) in sources.iter_mut().zip(panics.iter_mut()) {
                if *panicked >= SOURCE_PANICS {
                    statuses.push(SourceStatus {
                        name: src.name().to_string(),
                        ok: false,
                        error: Some("stopped after repeated crashes; change a sensor setting or restart Candela to try again".into()),
                        readings: 0,
                    });
                    continue;
                }
                let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| src.read_kept()))
                    .unwrap_or_else(|p| {
                        *panicked += 1;
                        if *panicked >= SOURCE_PANICS {
                            tracing::error!("sensor source {}: crashed {SOURCE_PANICS} times in a row; left out", src.name());
                        }
                        Err(anyhow::anyhow!("crashed: {}", crate::supervise::panic_message(p.as_ref())))
                    });
                if read.is_ok() {
                    *panicked = 0;
                }
                match read {
                    Ok((r, k)) => {
                        statuses.push(SourceStatus {
                            name: src.name().to_string(),
                            ok: true,
                            error: None,
                            readings: r.len(),
                        });
                        readings.extend(r);
                        kept.extend(k);
                    }
                    Err(e) => statuses.push(SourceStatus {
                        name: src.name().to_string(),
                        ok: false,
                        error: Some(format!("{e:#}")),
                        readings: 0,
                    }),
                }
            }

            if !wireview {
                readings.retain(|r| !is_wireview(r));
            }
            let mut aliases = candela_sensors::aliases_held(&readings, &mut gpu_pin);
            if !wireview {
                aliases.retain(|(name, _)| !name.starts_with("wireview."));
            }
            {
                let mut signals = lock(&state.signals);
                for r in &readings {
                    match kept.get(&r.id) {
                        // As old as its read: not newer to what asks for fresh values.
                        Some(&at) => signals.set_since(format!("sensor:{}", r.id), r.value as f32, at),
                        None => signals.set(format!("sensor:{}", r.id), r.value as f32),
                    }
                }
                publish_aliases(&mut signals, aliases, &kept);
            }
            // Calculated sensors (coolant minus room, ...), made from the values
            // just published and listed with the others.
            let calculated = crate::calculated::tick(&state, &readings);
            readings.extend(calculated);
            // What the whole PC draws (which readings count: from the table's parts).
            if let Some((total, measured)) = pc_power.tick(&state, &readings) {
                let mut signals = lock(&state.signals);
                signals.set(crate::pc_power::PC_POWER.to_string(), total as f32);
                signals.set(crate::pc_power::PC_POWER_MEASURED.to_string(), if measured { 1.0 } else { 0.0 });
            }
            {
                let mut table = lock(&state.sensors);
                table.sources = statuses;
                for (_, age) in table.entries.values_mut() {
                    *age += 1;
                }
                for r in readings {
                    match table.entries.get_mut(&r.id) {
                        Some((entry, age)) => {
                            entry.update(r);
                            *age = 0;
                        }
                        None => {
                            let entry = SensorEntry::new(r);
                            table.entries.insert(entry.reading.id.clone(), (entry, 0));
                        }
                    }
                }
                table.entries.retain(|_, (_, age)| *age < FORGET_AFTER);
            }
        });

        let deadline = started + round.err().unwrap_or(Duration::from_secs(1));
        state.shutdown.wait_while(deadline, || state.sensor_gen.load(Ordering::SeqCst) == generation);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_core::signals::ThresholdRule;

    fn state(name: &str) -> Arc<AppState> {
        let dir = std::env::temp_dir().join(format!("candela-monitor-{name}-{}", std::process::id()));
        AppState::new(crate::config::Config::default(), dir.join("config.json"), Default::default())
    }

    #[test]
    fn gpu_fans_are_used_by_what_reads_them_a_threshold_or_a_page() {
        let st = state("used");
        lock(&st.signals).set("sensor:nvml/pci-1-0-0/fan1", 40.0);
        lock(&st.signals).set("gpu.temp", 60.0);
        assert!(!gpu_fans_used(&st), "nothing reads them");
        let _ = lock(&st.signals).get("gpu.temp");
        assert!(!gpu_fans_used(&st), "another reading");
        // Fan control, an alert, a dashboard: anything that takes it from the signals.
        let frame = lock(&st.signals).clone();
        let _ = frame.get_fresh("sensor:nvml/pci-1-0-0/fan1_rpm", Duration::from_secs(3));
        assert!(gpu_fans_used(&st), "a read, by a snapshot too");

        let st = state("threshold");
        let rule: ThresholdRule = serde_json::from_value(serde_json::json!({
            "enabled": true, "signal": "gpu.fan", "above": 90.0, "hysteresis": 0.0, "event": "fan.high"
        }))
        .expect("rule");
        lock(&st.signals).set_thresholds(vec![rule]);
        assert!(gpu_fans_used(&st));

        let st = state("page");
        assert!(!gpu_fans_used(&st));
        st.live_clients.fetch_add(1, Ordering::Relaxed);
        assert!(gpu_fans_used(&st));
    }

    #[test]
    fn kept_fan_readings_and_their_gpu_fan_are_as_old_as_their_read() {
        let mut bus = candela_core::SignalBus::new();
        let read = Instant::now().checked_sub(Duration::from_secs(4)).expect("clock");
        let kept: HashMap<String, Instant> = [("nvml/pci-1-0-0/fan1".to_string(), read)].into();
        publish_aliases(&mut bus, vec![("gpu.fan".into(), 40.0), ("gpu.temp".into(), 60.0)], &kept);
        assert_eq!(bus.get("gpu.fan"), Some(40.0));
        assert_eq!(bus.get_fresh("gpu.fan", Duration::from_secs(3)), None);
        assert_eq!(bus.get_fresh("gpu.temp", Duration::from_secs(1)), Some(60.0));
        publish_aliases(&mut bus, vec![("gpu.fan".into(), 41.0)], &HashMap::new());
        assert_eq!(bus.get_fresh("gpu.fan", Duration::from_secs(1)), Some(41.0), "read anew");
    }
}
