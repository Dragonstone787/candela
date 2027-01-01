//! Captures made elsewhere: pcap and pcapng files with the USBPcap link type
//! (Wireshark with USBPcap on Windows) or a usbmon one (Wireshark or tcpdump on
//! Linux). [`survey`] lists the devices in a file, [`import`] turns the chosen ones
//! into a capture document, through the same privacy filter as a live capture:
//! other devices and keyboard and mouse input are dropped and counted.

use crate::assemble::Assembler;
use crate::event::UsbEvent;
use crate::format::CaptureDevice;
use crate::session::{self, Bystander, Meta, Session, Target};
use crate::{pcap, pcapng, privacy, usb, usbmon, usbpcap};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Most devices one file lists: far more than a few USB buses hold (127 each). A
/// file naming more is broken or made up, and the rest are left out: each costs a
/// kilobyte or so, from 43 bytes of file.
pub const MAX_DEVICES: usize = 1024;

/// A file's USB events.
#[derive(Debug)]
pub struct FileEvents {
    /// `"pcap"` or `"pcapng"`.
    pub format: &'static str,
    /// The link types in it.
    pub linktypes: Vec<u32>,
    pub events: Vec<UsbEvent>,
    /// Packets that weren't USB events (other link types, broken packets).
    pub skipped: usize,
}

/// The USB events of a pcap or pcapng file.
pub fn events(bytes: &[u8]) -> Result<FileEvents, String> {
    let mut out = FileEvents {
        format: "pcap",
        linktypes: Vec::new(),
        events: Vec::new(),
        skipped: 0,
    };
    let convert =
        |linktype: u32, ts_us: i64, data: &[u8], big_endian: bool, out: &mut FileEvents| {
            let ev = match linktype {
                usbpcap::LINKTYPE => UsbEvent::from_usbpcap(ts_us, data, None),
                usbmon::LINKTYPE_USB_LINUX => UsbEvent::from_usbmon(data, false, big_endian),
                usbmon::LINKTYPE_USB_LINUX_MMAPPED => UsbEvent::from_usbmon(data, true, big_endian),
                _ => Ok(None),
            };
            match ev {
                Ok(Some(ev)) => out.events.push(ev),
                Ok(None) | Err(_) => out.skipped += 1,
            }
        };
    if pcapng::is_pcapng(bytes) {
        out.format = "pcapng";
        let (ifaces, packets) = pcapng::read(bytes)?;
        // A set beside the list: looking each one up in the list took 13 s for a
        // file of 100 000 interfaces.
        let mut seen = BTreeSet::new();
        for i in &ifaces {
            if seen.insert(i.linktype) {
                out.linktypes.push(i.linktype);
            }
        }
        for p in packets {
            let linktype = ifaces.get(p.iface).map_or(0, |i| i.linktype);
            convert(linktype, p.ts_us, &p.data, p.big_endian, &mut out);
        }
    } else if pcap::is_pcap(bytes) {
        let (h, records) = pcap::read(bytes)?;
        out.linktypes.push(h.linktype);
        for r in records {
            convert(h.linktype, r.ts_us, &r.data, h.big_endian, &mut out);
        }
    } else {
        return Err("not a pcap or pcapng file".into());
    }
    if out.events.is_empty() {
        let usb = [
            usbpcap::LINKTYPE,
            usbmon::LINKTYPE_USB_LINUX,
            usbmon::LINKTYPE_USB_LINUX_MMAPPED,
        ];
        if !out.linktypes.iter().any(|l| usb.contains(l)) {
            let mut kinds: Vec<String> = out.linktypes.iter().take(5).map(u32::to_string).collect();
            if out.linktypes.len() > kinds.len() {
                kinds.push(format!("{} more", out.linktypes.len() - kinds.len()));
            }
            return Err(format!(
                "not a USB capture (link type {}; USBPcap is 249, usbmon 189 or 220)",
                if kinds.is_empty() {
                    "unknown".into()
                } else {
                    kinds.join(", ")
                }
            ));
        }
    }
    // Events in time order (pcapng may interleave interfaces).
    out.events.sort_by_key(|e| e.ts_us);
    Ok(out)
}

/// A device seen in a file.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Found {
    /// `"bus:address"`, what [`import`] takes.
    pub key: String,
    pub bus: u16,
    pub address: u16,
    /// From its device descriptor, if the file holds it.
    pub vid: Option<String>,
    pub pid: Option<String>,
    /// Transfers in the file.
    pub transfers: usize,
    /// A keyboard or mouse (its input won't be imported); `None`: unknown.
    pub private_input: Option<bool>,
    /// That is a card reader, a bar code scanner or a security key.
    pub reader: bool,
    /// Interface classes, `"HID"`, `"vendor specific"`.
    pub interfaces: Vec<String>,
    #[serde(skip)]
    pub device: CaptureDevice,
}

/// The devices of a file's events, with what their descriptors say.
pub fn survey(events: &[UsbEvent]) -> Vec<Found> {
    let mut asm = Assembler::new();
    let mut seen: BTreeMap<(u16, u16), (CaptureDevice, usize, bool)> = BTreeMap::new();
    for ev in events {
        let Some(done) = asm.push(ev.clone()) else {
            continue;
        };
        if done.address == 0 {
            continue;
        }
        let key = (done.bus, done.address);
        if seen.len() >= MAX_DEVICES && !seen.contains_key(&key) {
            continue;
        }
        let entry = seen
            .entry(key)
            .or_insert_with(|| (CaptureDevice::default(), 0, false));
        entry.1 += 1;
        let Some(setup) = done.setup.map(|s| usb::Setup::parse(&s)) else {
            continue;
        };
        let Some((kind, _)) = setup.get_descriptor() else {
            continue;
        };
        if !done.status.is_ok() {
            continue;
        }
        let d = &mut entry.0;
        match kind {
            usb::DT_DEVICE => {
                if let Some(dd) = usb::device_descriptor(&done.data) {
                    if entry.2 && (d.vid, d.pid) != (dd.vid, dd.pid) {
                        // Another device took the address: start over.
                        *d = CaptureDevice::default();
                    }
                    d.vid = dd.vid;
                    d.pid = dd.pid;
                    d.descriptors.device = Some(done.data[..18].to_vec());
                    entry.2 = true;
                }
            }
            usb::DT_CONFIGURATION
                if usb::config_total_length(&done.data).is_some_and(|n| done.data.len() >= n) =>
            {
                session::set_configuration(d, &done.data);
            }
            usb::DT_HID_REPORT if setup.recipient() == 1 => {
                session::set_report_descriptor(d, setup.index as u8, &done.data);
            }
            _ => {}
        }
    }
    seen.into_iter()
        .map(|((bus, address), (mut device, transfers, known))| {
            device.bus = bus;
            device.address = address;
            Found {
                key: format!("{bus}:{address}"),
                bus,
                address,
                vid: known.then(|| format!("{:04x}", device.vid)),
                pid: known.then(|| format!("{:04x}", device.pid)),
                transfers,
                private_input: privacy::private_device(&device.interfaces),
                reader: privacy::reader_device(&device.interfaces),
                interfaces: device
                    .interfaces
                    .iter()
                    .map(|i| usb::class_name(i.class).to_string())
                    .collect(),
                device,
            }
        })
        .collect()
}

/// Imports the devices named by `keys` (`"bus:address"`, as [`survey`] gives
/// them), with `name` naming each device from its ids. The capture starts at the
/// file's first event unless `meta.started_us` is set.
pub fn import(
    file: &FileEvents,
    keys: &[String],
    mut meta: Meta,
    name: impl Fn(&mut CaptureDevice),
) -> Result<crate::Capture, String> {
    if keys.is_empty() {
        return Err("choose at least one device to import".into());
    }
    let found = survey(&file.events);
    let mut targets = Vec::new();
    for key in keys {
        let f = found
            .iter()
            .find(|f| &f.key == key)
            .ok_or_else(|| format!("the file has no device {key}"))?;
        if targets
            .iter()
            .any(|t: &Target| (t.bus, t.address) == (f.bus, f.address))
        {
            continue;
        }
        let mut device = f.device.clone();
        name(&mut device);
        targets.push(Target {
            device,
            bus: f.bus,
            address: f.address,
        });
    }
    let bystanders: Vec<Bystander> = found
        .iter()
        .filter(|f| !keys.contains(&f.key) && f.vid.is_some())
        .map(|f| Bystander {
            bus: f.bus,
            address: f.address,
            vid: f.device.vid,
            pid: f.device.pid,
        })
        .collect();
    let first = file.events.first().map_or(0, |e| e.ts_us);
    let last = file.events.last().map_or(0, |e| e.ts_us);
    if meta.started_us == 0 {
        meta.started_us = first;
    }
    meta.align_clocks = false;
    let mut s = Session::new(meta, targets, &bystanders);
    s.push(file.events.iter().cloned());
    let mut c = s.finish(last.max(first));
    // Where it was captured, as far as the link type tells.
    c.platform = match file.linktypes.as_slice() {
        [usbpcap::LINKTYPE] => "windows".into(),
        [usbmon::LINKTYPE_USB_LINUX | usbmon::LINKTYPE_USB_LINUX_MMAPPED] => "linux".into(),
        _ => String::new(),
    };
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::source;
    use crate::hid::samples;
    use crate::pcapng::Writer;
    use crate::session::tests::{T0, meta};
    use crate::usbpcap::Write;

    /// A USBPcap file: the hub's descriptors (as USBPcapCMD injects them), a feature
    /// report to it, and a keyboard's keystroke.
    pub(crate) fn usbpcap_file(as_pcapng: bool) -> Vec<u8> {
        let mut packets: Vec<(i64, Vec<u8>)> = Vec::new();
        let mut irp = 0;
        let mut control = |ts: i64,
                           address: u16,
                           setup: [u8; 8],
                           out: &[u8],
                           reply: &[u8],
                           packets: &mut Vec<(i64, Vec<u8>)>| {
            irp += 1;
            let head = Write {
                irp_id: irp,
                status: 0,
                function: usbpcap::URB_CONTROL_TRANSFER,
                completion: false,
                bus: 1,
                device: address,
                endpoint: setup[0] & 0x80,
                transfer: usbpcap::TRANSFER_CONTROL,
                stage: Some(usbpcap::STAGE_SETUP),
            };
            let mut payload = setup.to_vec();
            payload.extend_from_slice(out);
            packets.push((ts, usbpcap::write(&head, &payload)));
            let tail = Write {
                completion: true,
                stage: Some(usbpcap::STAGE_COMPLETE),
                ..head
            };
            packets.push((ts + 5, usbpcap::write(&tail, reply)));
        };
        let dd = usb::make_device_descriptor(0x0cf2, 0xa102, 0);
        let cfg =
            usb::make_configuration(&[(3, 0, 0, &[0x81, 0x01], samples::VENDOR.len() as u16)]);
        control(T0, 5, [0x80, 6, 0, 1, 0, 0, 18, 0], &[], &dd, &mut packets);
        control(
            T0 + 10,
            5,
            [0x80, 6, 0, 2, 0, 0, cfg.len() as u8, 0],
            &[],
            &cfg,
            &mut packets,
        );
        control(
            T0 + 20,
            5,
            [0x81, 6, 0, 0x22, 0, 0, samples::VENDOR.len() as u8, 0],
            &[],
            samples::VENDOR,
            &mut packets,
        );
        let kd = usb::make_device_descriptor(0x046d, 0xc31c, 0);
        let kcfg = usb::make_configuration(&[(3, 1, 1, &[0x81], samples::KEYBOARD.len() as u16)]);
        control(
            T0 + 30,
            3,
            [0x80, 6, 0, 1, 0, 0, 18, 0],
            &[],
            &kd,
            &mut packets,
        );
        control(
            T0 + 40,
            3,
            [0x80, 6, 0, 2, 0, 0, kcfg.len() as u8, 0],
            &[],
            &kcfg,
            &mut packets,
        );
        control(
            T0 + 1_000,
            5,
            [0x21, 9, 0xE0, 3, 0, 0, 4, 0],
            &[0xE0, 0x20, 0x00, 0x32],
            &[],
            &mut packets,
        );
        let key = Write {
            irp_id: 99,
            status: 0,
            function: usbpcap::URB_BULK_OR_INTERRUPT_TRANSFER,
            completion: true,
            bus: 1,
            device: 3,
            endpoint: 0x81,
            transfer: usbpcap::TRANSFER_INTERRUPT,
            stage: None,
        };
        packets.push((
            T0 + 1_100,
            usbpcap::write(&key, &[0, 0, 0x04, 0, 0, 0, 0, 0]),
        ));
        if as_pcapng {
            let mut w = Writer::new("test", "", "");
            w.interface(249, 65535, "", "");
            for (ts, p) in &packets {
                w.packet(0, *ts, p, None);
            }
            w.finish()
        } else {
            let mut b = pcap::write_header(249, 65535);
            for (ts, p) in &packets {
                pcap::write_record(&mut b, *ts, p);
            }
            b
        }
    }

    #[test]
    fn usbpcap_files_are_surveyed_and_imported() {
        for as_pcapng in [false, true] {
            let file = events(&usbpcap_file(as_pcapng)).unwrap();
            assert_eq!(file.format, if as_pcapng { "pcapng" } else { "pcap" });
            assert_eq!(file.linktypes, [249]);
            let found = survey(&file.events);
            let keys: Vec<(&str, Option<&str>, Option<bool>)> = found
                .iter()
                .map(|f| (f.key.as_str(), f.vid.as_deref(), f.private_input))
                .collect();
            assert_eq!(
                keys,
                [
                    ("1:3", Some("046d"), Some(true)),
                    ("1:5", Some("0cf2"), Some(false))
                ]
            );
            let mut m = meta();
            m.source = source::IMPORT.into();
            m.started_us = 0;
            let c = import(&file, &["1:5".into()], m, |d| {
                d.name = "UNI HUB SL-INF".into()
            })
            .unwrap();
            assert_eq!(c.started_us, T0);
            assert_eq!(
                c.platform, "windows",
                "USBPcap captures are made on Windows"
            );
            assert_eq!(c.devices.len(), 1);
            assert_eq!(c.devices[0].name, "UNI HUB SL-INF");
            assert!(c.devices[0].descriptors.reports.contains_key(&0));
            // The hub's three descriptor reads and its feature report; the keyboard's
            // traffic is counted, not kept.
            assert_eq!(c.packets.len(), 4);
            assert_eq!(c.packets[3].data, [0xE0, 0x20, 0x00, 0x32]);
            assert_eq!(c.dropped.other_devices, 3);
            // Importing the keyboard too keeps its descriptors but not its keystroke.
            let both = import(&file, &["1:5".into(), "1:3".into()], meta(), |_| {}).unwrap();
            assert_eq!(both.dropped.input_reports, 1);
            assert!(both.devices[1].private_input);
            assert!(import(&file, &["9:9".into()], meta(), |_| {}).is_err());
            assert!(import(&file, &[], meta(), |_| {}).is_err());
        }
    }

    #[test]
    fn usbmon_files_import_too() {
        // Linux: a GET_DESCRIPTOR for the device, then an interrupt OUT, as tcpdump
        // writes them (64-byte headers).
        let dd = usb::make_device_descriptor(0x1b1c, 0x0c1e, 0);
        let setup = [0x80, 6, 0, 1, 0, 0, 18, 0];
        let mut b = pcap::write_header(usbmon::LINKTYPE_USB_LINUX_MMAPPED, 65535);
        for (ts, ev) in [
            (
                T0,
                usbmon::write(1, b'S', 2, 0x80, 4, 2, T0, -115, Some(setup), &[]),
            ),
            (
                T0 + 5,
                usbmon::write(1, b'C', 2, 0x80, 4, 2, T0 + 5, 0, None, &dd),
            ),
            (
                T0 + 10,
                usbmon::write(2, b'S', 1, 0x01, 4, 2, T0 + 10, -115, None, &[0x00, 0x11]),
            ),
            (
                T0 + 12,
                usbmon::write(2, b'C', 1, 0x01, 4, 2, T0 + 12, 0, None, &[]),
            ),
        ] {
            pcap::write_record(&mut b, ts, &ev);
        }
        let file = events(&b).unwrap();
        let found = survey(&file.events);
        assert_eq!(found[0].key, "2:4");
        assert_eq!(found[0].pid.as_deref(), Some("0c1e"));
        let c = import(&file, &["2:4".into()], meta(), |_| {}).unwrap();
        assert_eq!(c.packets.len(), 2);
        assert_eq!(c.packets[1].data, [0x00, 0x11]);
    }

    #[test]
    fn other_files_are_refused() {
        assert!(events(b"hello").unwrap_err().contains("not a pcap"));
        let ethernet = pcap::write_header(1, 65535);
        assert!(events(&ethernet).unwrap_err().contains("link type 1"));
        let mut broken = usbpcap_file(false);
        broken.truncate(30);
        assert!(events(&broken).is_ok_and(|f| f.events.is_empty()));
    }
}
