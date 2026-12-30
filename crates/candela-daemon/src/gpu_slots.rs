//! Where a graphics card sits: its PCI address ("01:00.0", the domain only when
//! it isn't 0000) and, where the system names it without anything installed,
//! the board's slot ("PCIEX16_1").
//!
//! - **SMBIOS** (type 9, System Slots): since SMBIOS 2.6 each slot carries the
//!   segment, bus, device and function of what sits in it, and its name as the
//!   board maker prints it. Windows gives the table to any program
//!   (`GetSystemFirmwareTable('RSMB')`, `system::win::smbios`); Linux only to
//!   root (`/sys/firmware/dmi/tables/DMI`), so a service run as a user does
//!   without it there.
//! - **Linux's hotplug slots** (`/sys/bus/pci/slots/<name>/address`,
//!   `DDDD:BB:DD`): the kernel's name for a slot (often just its number).
//! - **Windows' slot number** (`DEVPKEY_Device_UINumber`, the firmware's `_SUN`)
//!   where SMBIOS names nothing.
//!
//! A card often sits behind bridges of its own (an AMD card's upstream and
//! downstream ports), and some firmware names the root port rather than the
//! card: the card's address is matched first, then each bridge above it,
//! nearest first. The answer is kept for the run (a card doesn't move while the
//! PC runs); when nothing names the slot, the address alone is shown.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// A PCI function's place: segment (domain), bus, device, function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Bdf {
    pub domain: u16,
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

/// Where a card is, as the part says it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// `01:00.0`, or `0001:01:00.0` outside domain 0.
    pub address: String,
    /// The slot's name where the system gives one.
    pub slot: Option<String>,
}

/// The address as people read it: `01:00.0`, the domain only when not 0000.
pub fn address(b: Bdf) -> String {
    if b.domain == 0 {
        format!("{:02x}:{:02x}.{:x}", b.bus, b.device, b.function)
    } else {
        format!("{:04x}:{:02x}:{:02x}.{:x}", b.domain, b.bus, b.device, b.function)
    }
}

/// A slot of SMBIOS type 9 that says what sits in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SmbiosSlot {
    pub name: String,
    pub segment: u16,
    pub bus: u8,
    /// Device in bits 7..3, function in 2..0.
    pub devfn: u8,
}

/// The slots of a stream of SMBIOS structures (the table without Windows' 8-byte
/// header) that name their bus, device and function (SMBIOS 2.6 and later;
/// `FF` there means unknown).
pub fn smbios_slots(table: &[u8]) -> Vec<SmbiosSlot> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 4 <= table.len() {
        let kind = table[at];
        let len = table[at + 1] as usize;
        if len < 4 || at + len > table.len() {
            break;
        }
        let formatted = &table[at..at + len];
        // The strings follow, each NUL-ended, the set ended by a second NUL.
        let mut end = at + len;
        let strings_from = end;
        while end + 1 < table.len() && !(table[end] == 0 && table[end + 1] == 0) {
            end += 1;
        }
        let strings: Vec<&[u8]> = table[strings_from..end.min(table.len())]
            .split(|&b| b == 0)
            .filter(|s| !s.is_empty())
            .collect();
        if kind == 9 && len >= 0x11 {
            let name_at = formatted[4] as usize;
            let name = name_at
                .checked_sub(1)
                .and_then(|i| strings.get(i))
                .map(|s| String::from_utf8_lossy(s).trim().to_string())
                .unwrap_or_default();
            let segment = u16::from_le_bytes([formatted[0x0D], formatted[0x0E]]);
            let (bus, devfn) = (formatted[0x0F], formatted[0x10]);
            if !name.is_empty() && !(bus == 0xFF && devfn == 0xFF) {
                out.push(SmbiosSlot {
                    name,
                    segment,
                    bus,
                    devfn,
                });
            }
        }
        if kind == 127 {
            break;
        }
        at = end + 2;
    }
    out
}

/// What names slots on this system, read once.
#[derive(Clone, Debug, Default)]
pub struct Slots {
    pub smbios: Vec<SmbiosSlot>,
    /// Linux's hotplug slots: their name and address (domain, bus, device).
    pub hotplug: Vec<(String, (u16, u8, u8))>,
}

impl Slots {
    /// The slot of a card, given it and the bridges above it, nearest first.
    /// A segment of 0 matches an unknown domain (Windows doesn't give it here).
    pub fn find(&self, chain: &[Bdf], numbers: &[Option<u32>]) -> Option<String> {
        let devfn = |b: &Bdf| (b.device << 3) | (b.function & 7);
        for (i, b) in chain.iter().enumerate() {
            let card = i == 0;
            let smbios = self.smbios.iter().find(|s| {
                s.segment == b.domain
                    && s.bus == b.bus
                    && (s.devfn == devfn(b) || (card && s.devfn >> 3 == b.device))
            });
            if let Some(s) = smbios {
                return Some(s.name.clone());
            }
            if let Some((name, _)) = self
                .hotplug
                .iter()
                .find(|(_, a)| *a == (b.domain, b.bus, b.device))
            {
                return Some(name.clone());
            }
        }
        // The firmware's slot number, nearest first.
        numbers.iter().flatten().next().map(|n| n.to_string())
    }
}

/// The places found this run, by the card's bus, device and function.
type Found = Mutex<HashMap<(u8, u8, u8), Place>>;

fn cache() -> &'static Found {
    static CACHE: OnceLock<Found> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// The demo's pretend cards: their slots as a board would name them.
pub const DEMO_SLOTS: &[((u8, u8, u8), &str)] = &[((1, 0, 0), "PCIEX16_1"), ((2, 0, 0), "PCIEX16_2")];

/// Where the card at this bus, device and function sits (its domain found on
/// Linux; 0 elsewhere). `demo`: the demo's pretend cards answer with
/// [`DEMO_SLOTS`].
pub fn place(bus: u8, device: u8, function: u8, demo: bool) -> Place {
    if demo && let Some((_, name)) = DEMO_SLOTS.iter().find(|(b, _)| *b == (bus, device, function)) {
        return Place {
            address: address(Bdf {
                domain: 0,
                bus,
                device,
                function,
            }),
            slot: Some((*name).to_string()),
        };
    }
    let key = (bus, device, function);
    if let Some(p) = crate::state::lock(cache()).get(&key) {
        return p.clone();
    }
    let p = platform::place(bus, device, function);
    crate::state::lock(cache()).insert(key, p.clone());
    p
}

#[cfg(target_os = "linux")]
mod platform {
    use super::{Bdf, Place, Slots, address, smbios_slots};
    use std::path::Path;

    /// `0000:01:00.0` as numbers.
    fn parse(name: &str) -> Option<Bdf> {
        let mut it = name.split([':', '.']);
        let domain = u16::from_str_radix(it.next()?, 16).ok()?;
        let bus = u8::from_str_radix(it.next()?, 16).ok()?;
        let device = u8::from_str_radix(it.next()?, 16).ok()?;
        let function = u8::from_str_radix(it.next()?, 16).ok()?;
        it.next().is_none().then_some(Bdf {
            domain,
            bus,
            device,
            function,
        })
    }

    fn slots() -> Slots {
        // Only root may read the table; a user's service goes without.
        let smbios = std::fs::read("/sys/firmware/dmi/tables/DMI").map(|t| smbios_slots(&t)).unwrap_or_default();
        let mut hotplug = Vec::new();
        if let Ok(dir) = std::fs::read_dir("/sys/bus/pci/slots") {
            for e in dir.flatten() {
                let Ok(a) = std::fs::read_to_string(e.path().join("address")) else { continue };
                let mut it = a.trim().split(':');
                let (Some(d), Some(b), Some(dev)) = (it.next(), it.next(), it.next()) else { continue };
                let (Ok(d), Ok(b), Ok(dev)) = (
                    u16::from_str_radix(d, 16),
                    u8::from_str_radix(b, 16),
                    u8::from_str_radix(dev, 16),
                ) else {
                    continue;
                };
                hotplug.push((e.file_name().to_string_lossy().into_owned(), (d, b, dev)));
            }
        }
        hotplug.sort();
        Slots { smbios, hotplug }
    }

    pub fn place(bus: u8, device: u8, function: u8) -> Place {
        let devices = Path::new("/sys/bus/pci/devices");
        // The card in whichever domain has it (one, on a desktop).
        let card = std::fs::read_dir(devices).ok().and_then(|dir| {
            dir.flatten().filter_map(|e| parse(&e.file_name().to_string_lossy())).find(|b| {
                (b.bus, b.device, b.function) == (bus, device, function)
            })
        });
        let Some(card) = card else {
            return Place {
                address: address(Bdf {
                    domain: 0,
                    bus,
                    device,
                    function,
                }),
                slot: None,
            };
        };
        // The card, then the bridges above it: its path in /sys/devices.
        let mut chain = Vec::new();
        if let Ok(real) = std::fs::canonicalize(devices.join(format!(
            "{:04x}:{:02x}:{:02x}.{:x}",
            card.domain, card.bus, card.device, card.function
        ))) {
            for a in real.ancestors() {
                match a.file_name().and_then(|n| parse(&n.to_string_lossy())) {
                    Some(b) => chain.push(b),
                    None => break,
                }
            }
        }
        if chain.is_empty() {
            chain.push(card);
        }
        Place {
            address: address(card),
            slot: slots().find(&chain, &[]),
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::{Bdf, Place, Slots, address, smbios_slots};
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT, CM_Get_DevNode_PropertyW, CM_Get_Device_ID_ListW,
        CM_Get_Device_ID_List_SizeW, CM_Get_Parent, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS,
    };
    use windows_sys::Win32::Devices::Properties::{
        DEVPKEY_Device_Address, DEVPKEY_Device_BusNumber, DEVPKEY_Device_UINumber, DEVPROP_TYPE_UINT32, DEVPROPTYPE,
    };
    use windows_sys::Win32::Foundation::DEVPROPKEY;

    /// A device node's 32-bit property.
    fn u32_of(node: u32, key: &DEVPROPKEY) -> Option<u32> {
        let mut v = 0u32;
        let mut size = 4u32;
        let mut kind: DEVPROPTYPE = 0;
        // SAFETY: `v` is 4 bytes, as `size` says; the other pointers are locals.
        let cr = unsafe {
            CM_Get_DevNode_PropertyW(node, key, &mut kind, (&raw mut v).cast(), &mut size, 0)
        };
        (cr == CR_SUCCESS && kind == DEVPROP_TYPE_UINT32 && size == 4).then_some(v)
    }

    /// A PCI device node's bus, device and function (the address is
    /// `device << 16 | function` on the PCI bus).
    fn bdf(node: u32) -> Option<Bdf> {
        let bus = u32_of(node, &DEVPKEY_Device_BusNumber)?;
        let a = u32_of(node, &DEVPKEY_Device_Address)?;
        Some(Bdf {
            domain: 0,
            bus: u8::try_from(bus).ok()?,
            device: u8::try_from(a >> 16).ok()?,
            function: u8::try_from(a & 0xFFFF).ok()?,
        })
    }

    /// The present PCI devices' nodes.
    fn pci_nodes() -> Vec<u32> {
        let filter: Vec<u16> = "PCI".encode_utf16().chain(std::iter::once(0)).collect();
        let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
        let mut len = 0u32;
        // SAFETY: `filter` is NUL-ended; `len` is a local.
        if unsafe { CM_Get_Device_ID_List_SizeW(&mut len, filter.as_ptr(), flags) } != CR_SUCCESS || len == 0 {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize];
        // SAFETY: `buf` holds `len` characters.
        if unsafe { CM_Get_Device_ID_ListW(filter.as_ptr(), buf.as_mut_ptr(), len, flags) } != CR_SUCCESS {
            return Vec::new();
        }
        let mut out = Vec::new();
        for id in buf.split(|&c| c == 0).filter(|s| !s.is_empty()) {
            let wide: Vec<u16> = id.iter().copied().chain(std::iter::once(0)).collect();
            let mut node = 0;
            // SAFETY: `wide` is NUL-ended.
            if unsafe { CM_Locate_DevNodeW(&mut node, wide.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) } == CR_SUCCESS {
                out.push(node);
            }
        }
        out
    }

    pub fn place(bus: u8, device: u8, function: u8) -> Place {
        let want = Bdf {
            domain: 0,
            bus,
            device,
            function,
        };
        let mut chain = Vec::new();
        let mut numbers = Vec::new();
        if let Some(mut node) = pci_nodes().into_iter().find(|&n| bdf(n) == Some(want)) {
            // The card, then each PCI bridge above it.
            while let Some(b) = bdf(node) {
                chain.push(b);
                numbers.push(u32_of(node, &DEVPKEY_Device_UINumber));
                let mut parent = 0;
                // SAFETY: `parent` is a local.
                if unsafe { CM_Get_Parent(&mut parent, node, 0) } != CR_SUCCESS {
                    break;
                }
                node = parent;
            }
        }
        if chain.is_empty() {
            chain.push(want);
        }
        // Windows' copy of the table starts with an 8-byte header.
        let smbios = crate::system::win::smbios().map(|t| smbios_slots(t.get(8..).unwrap_or_default())).unwrap_or_default();
        Place {
            address: address(want),
            slot: Slots {
                smbios,
                hotplug: Vec::new(),
            }
            .find(&chain, &numbers),
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod platform {
    use super::{Bdf, Place, address};

    pub fn place(bus: u8, device: u8, function: u8) -> Place {
        Place {
            address: address(Bdf {
                domain: 0,
                bus,
                device,
                function,
            }),
            slot: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A type 9 structure (SMBIOS 2.6, 0x11 bytes) and its name.
    fn slot9(name: &str, segment: u16, bus: u8, devfn: u8) -> Vec<u8> {
        let mut s = vec![9, 0x11, 0, 0, 1, 0xB6, 0x0D, 0x04, 0x04, 1, 0, 0x04, 0x01];
        s.extend(segment.to_le_bytes());
        s.extend([bus, devfn]);
        s.extend(name.as_bytes());
        s.extend([0, 0]);
        s
    }

    fn bdf(domain: u16, bus: u8, device: u8, function: u8) -> Bdf {
        Bdf {
            domain,
            bus,
            device,
            function,
        }
    }

    #[test]
    fn addresses() {
        assert_eq!(address(bdf(0, 1, 0, 0)), "01:00.0");
        assert_eq!(address(bdf(0, 0x1b, 0, 0)), "1b:00.0");
        assert_eq!(address(bdf(1, 0x41, 0, 1)), "0001:41:00.1");
    }

    #[test]
    fn smbios_slots_are_read() {
        let mut table = Vec::new();
        // A BIOS structure first (type 0, no strings).
        table.extend([0, 4, 0, 0, 0, 0]);
        table.extend(slot9("PCIEX16_1", 0, 0x01, 0x00));
        table.extend(slot9("PCIEX16_2", 0, 0x00, (1 << 3) | 2));
        // An empty slot: bus and device unknown.
        table.extend(slot9("PCIEX1_1", 0, 0xFF, 0xFF));
        // An older, shorter type 9: no address.
        table.extend([9, 0x0D, 0, 0, 1, 0xB6, 0, 0, 0, 0, 0, 0, 0]);
        table.extend(b"M2_1\0\0");
        table.extend([127, 4, 0, 0, 0, 0]);
        let slots = smbios_slots(&table);
        assert_eq!(
            slots,
            [
                SmbiosSlot {
                    name: "PCIEX16_1".into(),
                    segment: 0,
                    bus: 1,
                    devfn: 0
                },
                SmbiosSlot {
                    name: "PCIEX16_2".into(),
                    segment: 0,
                    bus: 0,
                    devfn: 10
                },
            ]
        );
        assert!(smbios_slots(&[9, 0x40, 0]).is_empty(), "cut short");
    }

    /// The card's own address first; else a bridge above it (an AMD card's
    /// ports, or firmware that names the root port), nearest first.
    #[test]
    fn a_slot_by_the_card_or_a_bridge_above_it() {
        let slots = Slots {
            smbios: vec![
                SmbiosSlot {
                    name: "PCIEX16_1".into(),
                    segment: 0,
                    bus: 0,
                    devfn: (1 << 3) | 1,
                },
                SmbiosSlot {
                    name: "PCIEX16_2".into(),
                    segment: 0,
                    bus: 0x41,
                    devfn: 0,
                },
            ],
            hotplug: vec![("7".into(), (0, 0x0a, 0))],
        };
        // Behind the root port 00:01.1, through a switch: by the root port.
        let amd = [bdf(0, 3, 0, 0), bdf(0, 2, 0, 0), bdf(0, 1, 0, 0), bdf(0, 0, 1, 1)];
        assert_eq!(slots.find(&amd, &[]).as_deref(), Some("PCIEX16_1"));
        // The root port next to it (00:01.2) is another slot.
        assert_eq!(slots.find(&[bdf(0, 5, 0, 0), bdf(0, 0, 1, 2)], &[]), None);
        // By the card, its function left aside (the card's sound at .1).
        assert_eq!(slots.find(&[bdf(0, 0x41, 0, 1)], &[]).as_deref(), Some("PCIEX16_2"));
        // Linux's hotplug slot, by bus and device.
        assert_eq!(slots.find(&[bdf(0, 0x0a, 0, 0), bdf(0, 0, 3, 1)], &[]).as_deref(), Some("7"));
        // Windows' slot number where nothing else names it.
        assert_eq!(slots.find(&[bdf(0, 9, 0, 0)], &[None, Some(2)]).as_deref(), Some("2"));
        assert_eq!(Slots::default().find(&[bdf(0, 9, 0, 0)], &[]), None);
    }

    #[test]
    fn the_demo_cards_have_slots() {
        let p = place(2, 0, 0, true);
        assert_eq!((p.address.as_str(), p.slot.as_deref()), ("02:00.0", Some("PCIEX16_2")));
    }
}
