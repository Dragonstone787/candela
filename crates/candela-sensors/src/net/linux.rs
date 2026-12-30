//! Linux: `/proc/net/dev`, for the interfaces the kernel ties to a device.

use super::{Adapter, SCAN_EVERY};
use crate::poller::BlockingSource;
use crate::util::short_hash;
use candela_core::SensorReading;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub(crate) struct Network {
    /// `/proc/net/dev`; tests have their own.
    counters: PathBuf,
    /// `/sys/class/net`.
    class: PathBuf,
    /// Each with its interface's name.
    adapters: Vec<(String, Adapter)>,
    scanned: Option<Instant>,
}

impl Network {
    pub(crate) fn new() -> Self {
        Self::with("/proc/net/dev".into(), "/sys/class/net".into())
    }

    fn with(counters: PathBuf, class: PathBuf) -> Self {
        Self { counters, class, adapters: Vec::new(), scanned: None }
    }

    fn scan(&mut self) {
        let mut names: Vec<String> = std::fs::read_dir(&self.class)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| is_real(&self.class.join(n)))
            .collect();
        names.sort();
        let mut old = std::mem::take(&mut self.adapters);
        for name in names {
            let kept = old.iter().position(|(n, _)| *n == name).map(|i| old.swap_remove(i).1);
            let adapter = kept.unwrap_or_else(|| {
                let (key, shown) = called(&name, is_wireless(&self.class.join(&name)));
                Adapter::new(&key, shown)
            });
            self.adapters.push((name, adapter));
        }
    }

    fn poll_at(&mut self, now: Instant) -> std::io::Result<Vec<SensorReading>> {
        if self.scanned.is_none_or(|t| now.saturating_duration_since(t) >= SCAN_EVERY) {
            self.scan();
            self.scanned = Some(now);
        }
        let mut out = Vec::with_capacity(self.adapters.len() * 2);
        if self.adapters.is_empty() {
            return Ok(out);
        }
        let text = std::fs::read_to_string(&self.counters)?;
        for (name, received, sent) in text.lines().filter_map(counted) {
            if let Some((_, a)) = self.adapters.iter_mut().find(|(n, _)| n == name) {
                a.poll(received, sent, now, &mut out);
            }
        }
        Ok(out)
    }
}

impl BlockingSource for Network {
    fn name(&self) -> &str {
        "Network"
    }

    fn poll(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        Ok(self.poll_at(Instant::now())?)
    }
}

/// A line of `/proc/net/dev`: the interface, the bytes received and sent.
fn counted(line: &str) -> Option<(&str, u64, u64)> {
    let (name, numbers) = line.split_once(':')?;
    let mut n = numbers.split_ascii_whitespace();
    // Eight numbers of what it received (bytes first), then of what it sent.
    Some((name.trim(), n.next()?.parse().ok()?, n.nth(7)?.parse().ok()?))
}

/// Tied to a device, and not to a share of another adapter for a virtual machine.
fn is_real(dir: &Path) -> bool {
    dir.join("device").exists() && !dir.join("device/physfn").exists()
}

fn is_wireless(dir: &Path) -> bool {
    dir.join("wireless").exists() || dir.join("phy80211").exists()
}

/// An interface's key and its name for people. A USB adapter's name (`enx…`, `wlx…`)
/// holds its MAC address: hashed in the key, left out of the name.
fn called(interface: &str, wireless: bool) -> (String, String) {
    let kind = if wireless { "Wi-Fi" } else { "Ethernet" };
    match interface.get(3..) {
        Some(mac) if mac.len() == 12 && mac.bytes().all(|b| b.is_ascii_hexdigit()) => {
            (format!("{}-{}", &interface[..3], short_hash(mac.as_bytes())), format!("{kind} (USB)"))
        }
        _ => (crate::util::sanitize_id(interface), format!("{kind} ({interface})")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempTree;
    use std::time::Duration;

    fn dev(ens: (u64, u64), docker: u64) -> String {
        format!(
            "Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 999 1 0 0 0 0 0 0 999 1 0 0 0 0 0 0
 ens18: {} 7 0 0 0 0 0 0 {} 9 0 0 0 0 0 0
docker0:{docker} 7 0 0 0 0 0 0 5 9 0 0 0 0 0 0
wlxaabbccddeeff: 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0
",
            ens.0, ens.1
        )
    }

    #[test]
    fn counts_the_real_adapters() {
        let t = TempTree::new("net");
        t.dir("class/ens18/device");
        t.dir("class/docker0");
        t.dir("class/lo");
        t.dir("class/ens1f0v0/device/physfn");
        t.dir("class/wlxaabbccddeeff/device");
        t.dir("class/wlxaabbccddeeff/wireless");
        t.file("dev", &dev((1_000_000, 500_000), 10));
        let mut n = Network::with(t.path("dev"), t.path("class"));
        let names: Vec<String> = {
            n.scan();
            n.adapters.iter().map(|(_, a)| a.name.clone()).collect()
        };
        assert_eq!(names, ["Ethernet (ens18)", "Wi-Fi (USB)"]);
        let t0 = Instant::now();
        assert!(n.poll_at(t0).unwrap().is_empty(), "no speed from one look");
        t.file("dev", &dev((2_250_000, 1_000_000), 99_999_999));
        let r = n.poll_at(t0 + Duration::from_secs(1)).unwrap();
        let seen: Vec<(&str, f64, &str)> = r.iter().map(|r| (r.id.as_str(), r.value, r.unit.as_str())).collect();
        assert_eq!(seen, [("net/ens18/down", 10.0, "Mbit/s"), ("net/ens18/up", 4.0, "Mbit/s")], "no Docker, no unused Wi-Fi");
        // Looked for again: a known adapter keeps its counters.
        t.file("dev", &dev((2_250_000, 1_000_000), 0));
        assert_eq!(n.poll_at(t0 + Duration::from_secs(2)).unwrap().len(), 2);
        n.scanned = None;
        assert_eq!(n.poll_at(t0 + Duration::from_secs(3)).unwrap().len(), 2);
    }

    #[test]
    fn no_mac_address_in_ids_and_names() {
        let (key, name) = called("wlxaabbccddeeff", true);
        assert!(key.starts_with("wlx-") && key.len() == 12 && !key.contains("aabb"), "{key}");
        assert_eq!(name, "Wi-Fi (USB)");
        assert_eq!(called("wlp3s0", true), ("wlp3s0".into(), "Wi-Fi (wlp3s0)".into()));
        assert_eq!(called("eth0", false), ("eth0".into(), "Ethernet (eth0)".into()));
    }

    /// This machine's own adapters, read-only.
    #[test]
    fn reads_this_machine() {
        let mut n = Network::new();
        let _ = n.poll_at(Instant::now());
        assert!(n.adapters.iter().all(|(i, _)| i != "lo" && i != "docker0"));
    }
}
