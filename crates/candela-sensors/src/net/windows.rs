//! Windows: the network interfaces' own counters (`GetIfTable2`, `GetIfEntry2`), no
//! administrator rights.

use super::{Adapter, SCAN_EVERY, is_real, windows_key};
use crate::poller::BlockingSource;
use anyhow::ensure;
use candela_core::SensorReading;
use std::time::Instant;
use windows_sys::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfEntry2, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2};

pub(crate) struct Network {
    /// Each with its interface's number (`NET_LUID`), the same while it is there.
    adapters: Vec<(u64, Adapter)>,
    scanned: Option<Instant>,
}

impl Network {
    pub(crate) fn new() -> Self {
        Self { adapters: Vec::new(), scanned: None }
    }

    fn scan(&mut self) -> anyhow::Result<()> {
        let mut found = Vec::new();
        interfaces(|row| {
            if is_real(row.Type, row.InterfaceAndOperStatusFlags._bitfield) {
                found.push((luid(row), text(&row.Description), guid(row)));
            }
        })?;
        let mut old = std::mem::take(&mut self.adapters);
        for (luid, description, guid) in found {
            let kept = old.iter().position(|(l, _)| *l == luid).map(|i| old.swap_remove(i).1);
            self.adapters.push((luid, kept.unwrap_or_else(|| Adapter::new(&windows_key(&description, &guid), description))));
        }
        Ok(())
    }
}

impl BlockingSource for Network {
    fn name(&self) -> &str {
        "Network"
    }

    fn poll(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        let now = Instant::now();
        if self.scanned.is_none_or(|t| now.saturating_duration_since(t) >= SCAN_EVERY) {
            self.scan()?;
            self.scanned = Some(now);
        }
        let mut out = Vec::with_capacity(self.adapters.len() * 2);
        for (luid, adapter) in &mut self.adapters {
            // Gone since the last look: left out until then.
            if let Some((received, sent)) = counters(*luid) {
                adapter.poll(received, sent, now, &mut out);
            }
        }
        Ok(out)
    }
}

/// Shows `each` every interface Windows has.
fn interfaces(mut each: impl FnMut(&MIB_IF_ROW2)) -> anyhow::Result<()> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: `table` is writable; Windows puts a table there that is freed below.
    let error = unsafe { GetIfTable2(&mut table) };
    ensure!(error == 0 && !table.is_null(), "Windows gives no list of network adapters (error {error})");
    // SAFETY: the table has `NumEntries` rows from `Table` on, valid until it is freed;
    // no reference to them is kept.
    unsafe {
        let rows = std::ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>();
        for i in 0..(*table).NumEntries as usize {
            each(&*rows.add(i));
        }
        FreeMibTable(table.cast());
    }
    Ok(())
}

/// The bytes an interface received and sent since it is there.
fn counters(luid: u64) -> Option<(u64, u64)> {
    let mut row = MIB_IF_ROW2::default();
    row.InterfaceLuid.Value = luid;
    // SAFETY: `row` is a whole row with the interface to read set, the rest zero.
    let error = unsafe { GetIfEntry2(&mut row) };
    (error == 0).then_some((row.InOctets, row.OutOctets))
}

fn luid(row: &MIB_IF_ROW2) -> u64 {
    // SAFETY: a union of the number and its bits; any bits are a number.
    unsafe { row.InterfaceLuid.Value }
}

fn guid(row: &MIB_IF_ROW2) -> [u8; 16] {
    let g = &row.InterfaceGuid;
    let mut b = [0; 16];
    b[..4].copy_from_slice(&g.data1.to_be_bytes());
    b[4..6].copy_from_slice(&g.data2.to_be_bytes());
    b[6..8].copy_from_slice(&g.data3.to_be_bytes());
    b[8..].copy_from_slice(&g.data4);
    b
}

/// The text up to its NUL.
fn text(utf16: &[u16]) -> String {
    let end = utf16.iter().position(|c| *c == 0).unwrap_or(utf16.len());
    String::from_utf16_lossy(&utf16[..end]).trim().to_string()
}
