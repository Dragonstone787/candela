//! The cards the test knows: what Candela reads of each (the GPU service, and on
//! Linux the AMD and Intel cards' own files), who each card is to Vulkan, and the
//! temperatures a run stops at. Only reads.

use crate::state::{AppState, lock};
use candela_gpu::guard;
use candela_gputest::coverage::Sample;
use candela_gputest::logs::{PciAddr, Vendor};
use candela_gputest::matching::{self, CardIdentity, Matched, VkDevice};
use serde::Serialize;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Now, ms since 1970.
pub fn now_ms() -> i64 {
    ms_of(SystemTime::now())
}

fn ms_of(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// The moment of a reading made now, ms since 1970: later than every one given
/// before, so two readings never share one (a run counts a reading once, by its
/// moment: [`super::control`]).
pub fn reading_ms() -> i64 {
    static LAST: AtomicI64 = AtomicI64::new(0);
    let now = now_ms();
    let before = LAST.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |l| Some(now.max(l + 1))).unwrap_or(0);
    now.max(before + 1)
}

/// A run's readings of the service are never older than this: it samples every
/// [`super::control::SAMPLE_EVERY`], so each sample is a reading of the driver
/// of its own, while one another reader took meanwhile is used.
const FRESH_FOR_A_RUN: Duration = Duration::from_millis(400);

/// One card the test could run on.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// The GPU page's id (`nvml:GPU-…`, `adlx:…`, `demo:gpu0`) or, for a card only
    /// its own files describe, `drm:0000:03:00.0`.
    pub id: String,
    pub name: String,
    pub vendor: Option<Vendor>,
    pub identity: CardIdentity,
    /// Where its readings come from.
    pub from: From,
}

#[derive(Clone, Debug, PartialEq)]
pub enum From {
    /// The GPU service (NVML, ADLX, the demo cards).
    Service,
    /// The card's sysfs files (Linux, AMD and Intel).
    #[cfg_attr(any(test, not(target_os = "linux")), allow(dead_code))]
    Sysfs(candela_gputest::sysfs::SysfsCard),
}

/// The temperatures a run stops at, °C (description 8: the test is never meant
/// to reach the card's own limits; reader's choice, below each vendor's
/// throttle points).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Limits {
    pub core_c: f64,
    pub hotspot_c: f64,
    pub memory_c: f64,
}

pub fn limits(vendor: Option<Vendor>) -> Limits {
    match vendor {
        // NVIDIA's GPU temperature target is about 83 °C, its slowdown higher; the
        // memory junction of GDDR6X throttles at about 110 °C.
        Some(Vendor::Nvidia) => Limits {
            core_c: 87.0,
            hotspot_c: 100.0,
            memory_c: 100.0,
        },
        // AMD reads the edge and the junction; the junction may run to 110 °C.
        Some(Vendor::Amd) => Limits {
            core_c: 90.0,
            hotspot_c: 105.0,
            memory_c: 100.0,
        },
        Some(Vendor::Intel) | None => Limits {
            core_c: 90.0,
            hotspot_c: 100.0,
            memory_c: 100.0,
        },
    }
}

/// The limits for one card. NVIDIA publishes no temperature for the GDDR7 memory
/// of the RTX 50 cards, and [`limits`]'s 100 °C comes from GDDR6X: until one is
/// known, their memory stops the test at the lower number the tuning search has.
pub fn limits_of(card: &Card) -> Limits {
    let mut l = limits(card.vendor);
    let name = card.name.to_ascii_lowercase();
    if card.vendor == Some(Vendor::Nvidia) && (name.contains("rtx 50") || name.contains("blackwell")) {
        l.memory_c = l.memory_c.min(guard::limits(candela_gpu::Vendor::Nvidia).memory_c);
    }
    l
}

/// What is over its limit, in words; `None` while everything is below.
pub fn too_hot(s: &Sample, l: &Limits) -> Option<String> {
    let over = |v: Option<f64>, lim: f64, what: &str| {
        v.filter(|t| *t >= lim)
            .map(|t| format!("{what} reached {} °C (the test stops at {} °C)", t.round(), lim))
    };
    over(s.temp_c, l.core_c, "the GPU")
        .or_else(|| over(s.hotspot_c, l.hotspot_c, "the hot spot"))
        .or_else(|| over(s.mem_temp_c, l.memory_c, "the memory"))
}

fn vendor_of(v: candela_gpu::Vendor) -> Vendor {
    match v {
        candela_gpu::Vendor::Nvidia => Vendor::Nvidia,
        candela_gpu::Vendor::Amd => Vendor::Amd,
    }
}

/// A reading of the GPU service as a sample.
fn sample_of(live: &candela_gpu::Live, at_ms: i64) -> Sample {
    Sample {
        at_ms,
        clock_mhz: live.core_clock_mhz,
        mem_clock_mhz: live.mem_clock_mhz,
        voltage_mv: live.core_voltage_mv,
        power_w: live.power_w,
        temp_c: live.temp_c,
        hotspot_c: live.hotspot_c,
        mem_temp_c: live.vram_temp_c,
        load_pct: live.load_pct,
        power_limit_w: live.power_limit_w,
        power_capped: live.power_capped,
        pin_a: None,
    }
    .cleaned()
}

fn identity_of(g: &candela_gpu::GpuReading) -> CardIdentity {
    let vendor = g
        .pci
        .map(|p| u32::from(p.vendor))
        .filter(|v| *v != 0)
        .unwrap_or_else(|| u32::from(vendor_of(g.vendor).pci_id()));
    CardIdentity {
        vendor,
        device_id: g.pci.map(|p| u32::from(p.device_id)).filter(|d| *d != 0),
        nvml_uuid: g.id.strip_prefix("nvml:").map(str::to_string),
        // The GPU service gives no PCI domain: domain 0, as on nearly every
        // desktop. On another domain Vulkan's address differs and the card is
        // refused, never mistaken.
        pci: g.pci.map(|p| PciAddr {
            domain: 0,
            bus: p.bus,
            device: p.device,
            function: Some(p.function),
        }),
        // ADLX's id isn't known to be the adapter LUID (open question 6): not used.
        luid: None,
    }
}

/// Every card Candela reads now, with a reading each.
pub fn list(s: &AppState) -> Vec<(Card, Option<Sample>)> {
    list_from(s, s.gpu.list(crate::gpu::context(s)))
}

/// The same from a reading without the driver calls that cost a game most
/// (`candela_gpu::Service::list_light`: on NVIDIA cards no NVAPI, so no
/// voltage, and on Linux no card that sleeps): for the crash records' readings,
/// taken every second as long as Candela runs.
pub fn list_light(s: &AppState) -> Vec<(Card, Option<Sample>)> {
    list_from(s, s.gpu.list_light(crate::gpu::context(s)))
}

fn list_from(s: &AppState, listing: candela_gpu::Listing) -> Vec<(Card, Option<Sample>)> {
    let ctx = crate::gpu::context(s);
    let now = listing.read_at.map_or_else(now_ms, ms_of);
    let out: Vec<(Card, Option<Sample>)> = listing
        .gpus
        .iter()
        // The demo tests its own cards only: its load is made up, and so would
        // be a real card's readings under it.
        .filter(|g| !ctx.demo || g.id.starts_with("demo:"))
        .map(|g| {
            (
                Card {
                    id: g.id.clone(),
                    name: g.name.clone(),
                    vendor: Some(vendor_of(g.vendor)),
                    identity: identity_of(g),
                    from: From::Service,
                },
                Some(sample_of(&g.live, now)),
            )
        })
        .collect();
    // Tests see the demo cards only.
    #[cfg(all(target_os = "linux", not(test)))]
    let out = if ctx.demo { out } else { with_sysfs(out, now_ms()) };
    out
}

/// The AMD and Intel cards the GPU service doesn't list (Linux reads them from
/// their own files).
#[cfg(all(target_os = "linux", not(test)))]
fn with_sysfs(mut out: Vec<(Card, Option<Sample>)>, now: i64) -> Vec<(Card, Option<Sample>)> {
    {
        for c in candela_gputest::sysfs::cards(std::path::Path::new("/sys/class/drm")) {
            let known = out
                .iter()
                .any(|(k, _)| k.identity.pci.is_some_and(|p| p.same(&c.pci)));
            if known {
                continue;
            }
            let reading = candela_gputest::sysfs::read_card(&c, now).cleaned();
            out.push((
                Card {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    vendor: Some(c.vendor),
                    identity: CardIdentity {
                        vendor: u32::from(c.vendor.pci_id()),
                        device_id: Some(c.device_id),
                        nvml_uuid: None,
                        pci: Some(c.pci),
                        luid: None,
                    },
                    from: From::Sysfs(c),
                },
                Some(reading),
            ));
        }
    }
    out
}

/// A fresh reading of one card, with the moment the driver was read; `None`
/// when it isn't listed any more.
pub fn read(s: &AppState, card: &Card) -> Option<Sample> {
    match &card.from {
        From::Sysfs(c) => {
            c.dir.exists().then(|| candela_gputest::sysfs::read_card(c, reading_ms()).cleaned())
        }
        From::Service => {
            let ctx = crate::gpu::context(s);
            let listing = s.gpu.list_within(ctx, FRESH_FOR_A_RUN);
            let g = listing.gpus.iter().find(|g| g.id == card.id)?;
            Some(sample_of(&g.live, listing.read_at.map_or_else(reading_ms, ms_of)))
        }
    }
}

/// The name the card is listed under now (to notice another card in its place).
pub fn listed_name(s: &AppState, card: &Card) -> Option<String> {
    match &card.from {
        From::Sysfs(c) => c.dir.exists().then(|| c.name.clone()),
        From::Service => {
            let listing = s.gpu.list(crate::gpu::context(s));
            listing
                .gpus
                .iter()
                .find(|g| g.id == card.id)
                .map(|g| g.name.clone())
        }
    }
}

/// Whether the card's voltage can be read (the coverage then has two axes).
pub fn voltage_readable(card: &Card, reading: Option<&Sample>) -> bool {
    match &card.from {
        #[cfg(all(target_os = "linux", not(test)))]
        From::Sysfs(c) => candela_gputest::sysfs::voltage_readable(c),
        #[cfg(any(test, not(target_os = "linux")))]
        From::Sysfs(_) => false,
        From::Service => reading.is_some_and(|r| r.voltage_mv.is_some()),
    }
}

/// What a card is to Vulkan: the device it matched and how, or why it can't be
/// tested.
pub fn testable(card: &Card, devices: &Result<Vec<VkDevice>, String>) -> Result<(VkDevice, Matched), String> {
    let devices = devices.as_ref().map_err(|e| format!("Vulkan isn't usable here: {e}"))?;
    let (i, how) = matching::pick(&card.identity, devices, false)?;
    let d = devices
        .iter()
        .find(|d| d.index == i)
        .cloned()
        .ok_or_else(|| "the Vulkan device went away".to_string())?;
    Ok((d, how))
}

/// The game Candela knows runs now (a game integration that sees its game).
pub fn running_game(s: &AppState) -> Option<String> {
    lock(&s.games)
        .values()
        .find(|g| g.status.running)
        .map(|g| g.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hot_card_is_named_with_what_is_hot() {
        let l = limits(Some(Vendor::Nvidia));
        let cool = Sample {
            temp_c: Some(70.0),
            mem_temp_c: Some(90.0),
            ..Sample::default()
        };
        assert_eq!(too_hot(&cool, &l), None);
        let hot = Sample {
            temp_c: Some(87.4),
            ..cool
        };
        assert!(too_hot(&hot, &l).unwrap().starts_with("the GPU reached 87 °C"));
        let mem = Sample {
            mem_temp_c: Some(101.0),
            ..cool
        };
        assert!(too_hot(&mem, &l).unwrap().starts_with("the memory"));
        // AMD's junction runs hotter than its edge.
        let amd = limits(Some(Vendor::Amd));
        assert!(amd.hotspot_c > amd.core_c);
    }

    #[test]
    fn the_memory_of_an_rtx_50_stops_the_test_where_it_stops_the_tuning() {
        let card = |name: &str| Card {
            id: "x".into(),
            name: name.into(),
            vendor: Some(Vendor::Nvidia),
            identity: CardIdentity::default(),
            from: From::Service,
        };
        let new = limits_of(&card("NVIDIA GeForce RTX 5090"));
        assert_eq!(new, Limits { core_c: 87.0, hotspot_c: 100.0, memory_c: 96.0 });
        let at = |mem: f64| Sample { mem_temp_c: Some(mem), ..Sample::default() };
        assert_eq!(too_hot(&at(95.9), &new), None);
        assert_eq!(too_hot(&at(96.0), &new).unwrap(), "the memory reached 96 °C (the test stops at 96 °C)");
        // The hot spot PawnIO's module gives them stops it too.
        let hot = Sample { temp_c: Some(80.0), hotspot_c: Some(100.0), ..Sample::default() };
        assert!(too_hot(&hot, &new).unwrap().starts_with("the hot spot"));
        // GDDR6X keeps its own number.
        assert_eq!(limits_of(&card("NVIDIA GeForce RTX 3090")).memory_c, 100.0);
    }
}
