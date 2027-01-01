//! CPU load (total and per logical CPU), CPU clocks, and memory and swap use,
//! through `sysinfo`. Only the parts that are read get refreshed, which costs a
//! few hundred microseconds, so this source runs on the daemon's sensor thread.
//!
//! On Windows sysinfo's clock is the base clock scaled down by the throttle, never the
//! boost. The average clock there comes from Windows' performance counters instead
//! ([`Performance`]): the base clock times `% Processor Performance`, which is above 100
//! while the processor boosts; sysinfo's when they can't be read. The clocks of the
//! single CPUs come from the same counters, one per logical CPU, and are left out
//! when those can't be read: sysinfo's would show the base clock beside a boosting
//! average.

use crate::util::{clean_cpu_name, reading};
use candela_core::{SensorKind, SensorReading, SensorSource};
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, System};

/// Without cpufreq (virtual machines) the clock never changes and reading it
/// means parsing `/proc/cpuinfo` once per CPU, so it is refreshed this rarely.
const SLOW_FREQUENCY_EVERY: u32 = 30;

/// Ids and labels of one logical CPU, built once.
struct CoreIds {
    load_id: String,
    clock_id: String,
    label: String,
}

/// The system source.
pub(crate) struct SystemSource {
    sys: System,
    cpu_name: String,
    cores: Vec<CoreIds>,
    frequency_every_poll: bool,
    polls: u32,
    #[cfg(windows)]
    performance: Option<Performance>,
}

impl SystemSource {
    /// Takes the first samples so the next read has a load to report.
    pub(crate) fn new() -> Option<Self> {
        let mut sys = match System::new() {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("system sensors unavailable: {e}");
                return None;
            }
        };
        sys.refresh_cpu_specifics(CpuRefreshKind::nothing().with_usage().with_frequency());
        let cpu_name = sys
            .cpus()
            .first()
            .map(|c| clean_cpu_name(c.brand()))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "CPU".to_string());
        let cores = (0..sys.cpus().len())
            .map(|i| CoreIds {
                load_id: format!("system/cpu/{i}/load"),
                clock_id: format!("system/cpu/{i}/clock"),
                label: format!("CPU #{i}"),
            })
            .collect();
        Some(Self {
            sys,
            cpu_name,
            cores,
            frequency_every_poll: frequency_is_cheap(),
            // The clocks were just read; the slow path refreshes them again in 30 polls.
            polls: 1,
            #[cfg(windows)]
            performance: Performance::open(),
        })
    }
}

#[cfg(target_os = "linux")]
fn frequency_is_cheap() -> bool {
    std::path::Path::new("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq").exists()
}

#[cfg(not(target_os = "linux"))]
fn frequency_is_cheap() -> bool {
    true
}

impl SensorSource for SystemSource {
    fn name(&self) -> &str {
        "system"
    }

    fn read(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        use SensorKind as K;
        const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

        let mut kind = CpuRefreshKind::nothing().with_usage();
        if self.frequency_every_poll || self.polls.is_multiple_of(SLOW_FREQUENCY_EVERY) {
            kind = kind.with_frequency();
        }
        self.polls = self.polls.wrapping_add(1);
        self.sys.refresh_cpu_specifics(kind);
        self.sys
            .refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram().with_swap());

        let cpus = self.sys.cpus();
        let mut out = Vec::with_capacity(cpus.len() * 2 + 8);
        let cpu = self.cpu_name.as_str();
        out.push(reading(
            "system/cpu/load",
            cpu,
            K::Load,
            "CPU total",
            f64::from(self.sys.global_cpu_usage()),
            "%",
        ));
        let clocks: Vec<u64> = cpus
            .iter()
            .map(|c| c.frequency())
            .filter(|&f| f > 0)
            .collect();
        let average = (!clocks.is_empty()).then(|| clocks.iter().sum::<u64>() as f64 / clocks.len() as f64);
        #[cfg(not(windows))]
        let core_clocks: Option<Vec<f64>> = Some(cpus.iter().map(|c| c.frequency() as f64).collect());
        #[cfg(windows)]
        let (average, core_clocks) = {
            let (avg, cores) = self.performance.as_mut().map(|p| p.clocks(cpus.len())).unwrap_or_default();
            (avg.or(average), cores)
        };
        if let Some(avg) = average {
            out.push(reading(
                "system/cpu/clock",
                cpu,
                K::Clock,
                "Average core clock",
                avg,
                "MHz",
            ));
        }
        for (c, ids) in cpus.iter().zip(&self.cores) {
            out.push(reading(
                ids.load_id.clone(),
                cpu,
                K::Load,
                ids.label.clone(),
                f64::from(c.usage()),
                "%",
            ));
        }
        for (&clock, ids) in core_clocks.iter().flatten().zip(&self.cores) {
            if clock > 0.0 {
                out.push(reading(
                    ids.clock_id.clone(),
                    cpu,
                    K::Clock,
                    ids.label.clone(),
                    clock,
                    "MHz",
                ));
            }
        }

        let mem = "System memory";
        let total = self.sys.total_memory();
        if total > 0 {
            let used = self.sys.used_memory();
            out.push(reading(
                "system/mem/used",
                mem,
                K::Data,
                "Physical memory used",
                used as f64 / GIB,
                "GB",
            ));
            out.push(reading(
                "system/mem/available",
                mem,
                K::Data,
                "Physical memory available",
                self.sys.available_memory() as f64 / GIB,
                "GB",
            ));
            out.push(reading(
                "system/mem/load",
                mem,
                K::Load,
                "Physical memory load",
                used as f64 * 100.0 / total as f64,
                "%",
            ));
        }
        let swap_total = self.sys.total_swap();
        if swap_total > 0 {
            let used = self.sys.used_swap();
            out.push(reading(
                "system/swap/used",
                mem,
                K::Data,
                "Swap used",
                used as f64 / GIB,
                "GB",
            ));
            out.push(reading(
                "system/swap/load",
                mem,
                K::Load,
                "Swap load",
                used as f64 * 100.0 / swap_total as f64,
                "%",
            ));
        }
        Ok(out)
    }
}

/// The clock at `percent` of the base clock `base` (both MHz and % as Windows' counters
/// give them), or `None` when either is no value: then sysinfo's is used. Above five times
/// the base clock is no processor's boost but a counter's glitch.
#[cfg_attr(not(windows), allow(dead_code))]
fn effective_clock(base: f64, percent: f64) -> Option<f64> {
    let ok = |v: f64| v.is_finite() && v > 0.0;
    (ok(base) && ok(percent) && percent <= 500.0).then(|| base * percent / 100.0)
}

/// Each logical CPU's clock from the counters' instances (`"0,3"`: group 0, CPU 3;
/// `_Total` ones left out), in Windows' order: the base clocks and the percentages
/// by instance name. `None` unless every one of `cpus` has a value.
#[cfg_attr(not(windows), allow(dead_code))]
fn core_clocks(base: &[(String, f64)], percent: &[(String, f64)], cpus: usize) -> Option<Vec<f64>> {
    let number = |name: &str| {
        let (group, cpu) = name.split_once(',')?;
        Some((group.trim().parse::<u32>().ok()?, cpu.trim().parse::<u32>().ok()?))
    };
    let mut cores: Vec<((u32, u32), f64)> = Vec::with_capacity(cpus);
    for (name, b) in base {
        let Some(n) = number(name) else { continue };
        let p = percent.iter().find(|(m, _)| m == name)?.1;
        cores.push((n, effective_clock(*b, p)?));
    }
    cores.sort_by_key(|c| c.0);
    (cpus > 0 && cores.len() == cpus).then(|| cores.into_iter().map(|c| c.1).collect())
}

/// Windows' performance counters for the processor's clock (see the module docs).
#[cfg(windows)]
struct Performance {
    query: windows_sys::Win32::System::Performance::PDH_HQUERY,
    /// `Processor Frequency`: the base clock, in MHz.
    base: windows_sys::Win32::System::Performance::PDH_HCOUNTER,
    /// `% Processor Performance`.
    percent: windows_sys::Win32::System::Performance::PDH_HCOUNTER,
    /// The same two of every logical CPU (`(*)`), where Windows has them.
    cores: Option<(
        windows_sys::Win32::System::Performance::PDH_HCOUNTER,
        windows_sys::Win32::System::Performance::PDH_HCOUNTER,
    )>,
}

// SAFETY: a PDH query and its counters may be used from any thread; this one is used by
// one thread at a time (the sensor thread) and closed once.
#[cfg(windows)]
unsafe impl Send for Performance {}

#[cfg(windows)]
impl Performance {
    /// Opens the two counters and takes the first sample (a value takes two); `None`
    /// when Windows has no such counters (they can be switched off).
    fn open() -> Option<Self> {
        use windows_sys::Win32::System::Performance::{PdhAddEnglishCounterW, PdhCollectQueryData, PdhOpenQueryW};
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let mut query = std::ptr::null_mut();
        // SAFETY: a live query from the local computer, written to our out pointer.
        if unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut query) } != 0 {
            tracing::info!("system: Windows' performance counters can't be opened; the processor clock is sysinfo's");
            return None;
        }
        let mut me = Performance { query, base: std::ptr::null_mut(), percent: std::ptr::null_mut(), cores: None };
        for (path, counter) in [
            (r"\Processor Information(_Total)\Processor Frequency", &mut me.base),
            (r"\Processor Information(_Total)\% Processor Performance", &mut me.percent),
        ] {
            let path = wide(path);
            // SAFETY: our open query; a terminated path that outlives the call.
            let status = unsafe { PdhAddEnglishCounterW(me.query, path.as_ptr(), 0, counter) };
            if status != 0 {
                tracing::info!("system: Windows has no processor performance counter ({status:#x}); the processor clock is sysinfo's");
                return None;
            }
        }
        let (mut base, mut percent) = (std::ptr::null_mut(), std::ptr::null_mut());
        let each = [
            (r"\Processor Information(*)\Processor Frequency", &mut base),
            (r"\Processor Information(*)\% Processor Performance", &mut percent),
        ]
        .into_iter()
        .all(|(path, counter)| {
            let path = wide(path);
            // SAFETY: our open query; a terminated path that outlives the call.
            unsafe { PdhAddEnglishCounterW(me.query, path.as_ptr(), 0, counter) == 0 }
        });
        if each {
            me.cores = Some((base, percent));
        } else {
            tracing::info!("system: Windows has no performance counters per processor; the single CPUs' clocks are left out");
        }
        // SAFETY: our open query.
        unsafe { PdhCollectQueryData(me.query) };
        Some(me)
    }

    /// The average clock since the last sample, and each of the `cpus` logical
    /// CPUs' (none unless all of them can be read), in MHz.
    fn clocks(&mut self, cpus: usize) -> (Option<f64>, Option<Vec<f64>>) {
        use windows_sys::Win32::System::Performance::PdhCollectQueryData;
        // SAFETY: our open query.
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return (None, None);
        }
        let average = value(self.base).zip(value(self.percent)).and_then(|(b, p)| effective_clock(b, p));
        let cores = self
            .cores
            .and_then(|(base, percent)| core_clocks(&values(base)?, &values(percent)?, cpus));
        (average, cores)
    }
}

/// The values of a counter's every instance by the instance's name, not capped at
/// 100; `None` when they can't be read.
#[cfg(windows)]
fn values(counter: windows_sys::Win32::System::Performance::PDH_HCOUNTER) -> Option<Vec<(String, f64)>> {
    use windows_sys::Win32::System::Performance::{
        PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_MORE_DATA,
        PdhGetFormattedCounterArrayW,
    };
    const NOCAP100: u32 = 0x0000_8000;
    let (mut size, mut count) = (0u32, 0u32);
    // SAFETY: a counter of our open query; no buffer, so only the size is written.
    let status =
        unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE | NOCAP100, &mut size, &mut count, std::ptr::null_mut()) };
    if status != PDH_MORE_DATA || size == 0 {
        return None;
    }
    // Room for `size` bytes, aligned for the items.
    let mut buf = vec![0u64; (size as usize).div_ceil(8)];
    // SAFETY: as above, with a buffer of at least `size` bytes.
    let status = unsafe {
        PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE | NOCAP100, &mut size, &mut count, buf.as_mut_ptr().cast())
    };
    if status != 0 {
        return None;
    }
    // SAFETY: PDH wrote `count` items at the buffer's start, their names after them in it.
    let items = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(), count as usize) };
    let mut out = Vec::with_capacity(items.len());
    for it in items {
        if it.szName.is_null() || !(it.FmtValue.CStatus == PDH_CSTATUS_VALID_DATA || it.FmtValue.CStatus == PDH_CSTATUS_NEW_DATA) {
            continue;
        }
        // SAFETY: a terminated name in the buffer, which outlives this.
        let name = unsafe {
            let len = (0..).take_while(|&i| *it.szName.add(i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(it.szName, len))
        };
        // SAFETY: asked for as a double.
        out.push((name, unsafe { it.FmtValue.Anonymous.doubleValue }));
    }
    Some(out)
}

/// A counter's value as a number, not capped at 100.
#[cfg(windows)]
fn value(counter: windows_sys::Win32::System::Performance::PDH_HCOUNTER) -> Option<f64> {
    use windows_sys::Win32::System::Performance::{
        PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PdhGetFormattedCounterValue,
    };
    /// pdh.h's `PDH_FMT_NOCAP100`, which windows-sys leaves out.
    const NOCAP100: u32 = 0x0000_8000;
    let mut v = PDH_FMT_COUNTERVALUE::default();
    // SAFETY: a counter of our open query; a value of ours to fill, the type left out.
    let status = unsafe { PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE | NOCAP100, std::ptr::null_mut(), &mut v) };
    let valid = status == 0 && (v.CStatus == PDH_CSTATUS_VALID_DATA || v.CStatus == PDH_CSTATUS_NEW_DATA);
    // SAFETY: asked for as a double; any bytes are one (zeros when nothing came).
    valid.then_some(unsafe { v.Anonymous.doubleValue })
}

#[cfg(windows)]
impl Drop for Performance {
    fn drop(&mut self) {
        // SAFETY: our query, closed once, with its counters.
        unsafe { windows_sys::Win32::System::Performance::PdhCloseQuery(self.query) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_is_the_base_clock_at_the_processors_performance() {
        // A Ryzen 9 9950X: 4.3 GHz base, boosting to 5.4.
        assert_eq!(effective_clock(4300.0, 125.0), Some(5375.0));
        assert_eq!(effective_clock(4300.0, 40.0), Some(1720.0), "below the base clock when idle");
        // No value: sysinfo's is taken.
        assert_eq!(effective_clock(0.0, 125.0), None);
        assert_eq!(effective_clock(4300.0, 0.0), None);
        assert_eq!(effective_clock(f64::NAN, 125.0), None);
        assert_eq!(effective_clock(4300.0, 2.0e6), None, "a glitch");
    }

    /// Each logical CPU's clock in Windows' order, by its instance; none when one
    /// of them is missing, so no base clock stands beside a boosting average.
    #[test]
    fn single_cpus_clocks_from_the_counters() {
        let named = |v: &[(&str, f64)]| v.iter().map(|(n, x)| (n.to_string(), *x)).collect::<Vec<_>>();
        let base = named(&[("0,1", 4300.0), ("0,_Total", 4300.0), ("0,0", 4300.0), ("1,0", 4300.0), ("_Total", 4300.0)]);
        let percent = named(&[("0,0", 125.0), ("0,1", 100.0), ("1,0", 50.0), ("_Total", 92.0), ("0,_Total", 112.0)]);
        assert_eq!(core_clocks(&base, &percent, 3), Some(vec![5375.0, 4300.0, 2150.0]));
        assert_eq!(core_clocks(&base, &percent, 4), None, "a CPU without a value");
        assert_eq!(core_clocks(&base, &percent[1..], 3), None);
        assert_eq!(core_clocks(&[], &[], 0), None);
    }

    #[test]
    fn reads_this_machine() {
        let mut src = SystemSource::new().expect("sysinfo works here");
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        let r = src.read().expect("read");
        let total = r
            .iter()
            .find(|x| x.id == "system/cpu/load")
            .expect("cpu load");
        assert!((0.0..=100.0).contains(&total.value));
        let cores = r
            .iter()
            .filter(|x| x.id.ends_with("/load") && x.id.starts_with("system/cpu/"))
            .count();
        assert_eq!(cores, src.cores.len() + 1);
        let mem = r
            .iter()
            .find(|x| x.id == "system/mem/load")
            .expect("mem load");
        assert!(mem.value > 0.0 && mem.value <= 100.0);
        assert!(r.iter().all(|x| x.value.is_finite()));
    }
}
