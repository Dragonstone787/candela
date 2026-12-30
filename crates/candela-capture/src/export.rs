//! Exports of a capture document:
//!
//! - [`pcapng`]: a pcapng file with the USBPcap link type, which Wireshark opens.
//!   Each device's descriptors come first, as the GET_DESCRIPTOR requests and
//!   answers USBPcapCMD's "inject descriptors" option writes, so Wireshark can
//!   decode the HID reports; each step's label is the comment of its first packet.
//! - [`replay_lines`]: one device's HID reports as the JSON lines the driver
//!   replay tests read, `{"dir":"out"|"in"|"feature_out"|"feature_in","data":"<hex>"}`,
//!   in hidapi's convention (report id first for writes and feature reports).

use crate::format::{Capture, CaptureDevice, Dir, Kind, Packet, Report};
use crate::pcapng::Writer;
use crate::usbpcap::{self, Write};
use crate::{hex, usb};

/// The USBD status a packet's `status` text stands for.
fn usbd_status(status: Option<&str>) -> u32 {
    match status {
        None => usbpcap::USBD_STATUS_SUCCESS,
        Some("stall") => usbpcap::USBD_STATUS_STALL_PID,
        Some("cancelled") => usbpcap::USBD_STATUS_CANCELED,
        Some(s) => s
            .strip_prefix("error 0x")
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            // USBD_STATUS_XACT_ERROR: a transaction error, for any other failure.
            .unwrap_or(0xC000_0011),
    }
}

/// Where a device is on the exported bus.
fn place(i: usize, d: &CaptureDevice) -> (u16, u16) {
    let bus = if d.bus == 0 { 1 } else { d.bus };
    let address = if d.address == 0 {
        (i + 1).min(127) as u16
    } else {
        d.address
    };
    (bus, address)
}

struct Out {
    w: Writer,
    irp: u64,
}

/// Where and how one written transfer went.
#[derive(Clone, Copy)]
struct At<'a> {
    ts: i64,
    bus: u16,
    address: u16,
    status: u32,
    /// Whether it completed (else only the request is written).
    done: bool,
    comment: Option<&'a str>,
}

impl Out {
    /// A control transfer: the SETUP packet with any OUT data, then the completion
    /// with any IN data.
    fn control(&mut self, at: At<'_>, setup: [u8; 8], out_data: &[u8], in_data: &[u8]) {
        let s = usb::Setup::parse(&setup);
        let function = if s.get_descriptor().is_some() {
            usbpcap::URB_GET_DESCRIPTOR_FROM_DEVICE
        } else {
            usbpcap::URB_CONTROL_TRANSFER
        };
        self.irp += 1;
        let head = Write {
            irp_id: self.irp,
            status: 0,
            function,
            completion: false,
            bus: at.bus,
            device: at.address,
            endpoint: if s.is_in() { 0x80 } else { 0x00 },
            transfer: usbpcap::TRANSFER_CONTROL,
            stage: Some(usbpcap::STAGE_SETUP),
        };
        let mut payload = setup.to_vec();
        payload.extend_from_slice(out_data);
        self.w
            .packet(0, at.ts, &usbpcap::write(&head, &payload), at.comment);
        if at.done {
            let tail = Write {
                completion: true,
                status: at.status,
                stage: Some(usbpcap::STAGE_COMPLETE),
                ..head
            };
            self.w
                .packet(0, at.ts, &usbpcap::write(&tail, in_data), None);
        }
    }

    /// An interrupt or bulk transfer: OUT data with the request, IN data with the
    /// completion.
    fn data(&mut self, at: At<'_>, endpoint: u8, transfer: u8, data: &[u8]) {
        self.irp += 1;
        let is_in = endpoint & 0x80 != 0;
        let head = Write {
            irp_id: self.irp,
            status: 0,
            function: usbpcap::URB_BULK_OR_INTERRUPT_TRANSFER,
            completion: false,
            bus: at.bus,
            device: at.address,
            endpoint,
            transfer,
            stage: None,
        };
        self.w.packet(
            0,
            at.ts,
            &usbpcap::write(&head, if is_in { &[] } else { data }),
            at.comment,
        );
        if at.done {
            let tail = Write {
                completion: true,
                status: at.status,
                ..head
            };
            self.w.packet(
                0,
                at.ts,
                &usbpcap::write(&tail, if is_in { data } else { &[] }),
                None,
            );
        }
    }
}

/// The descriptors of a device as the requests that read them.
fn descriptors(out: &mut Out, ts: i64, bus: u16, address: u16, d: &CaptureDevice) {
    let get = |kind: u8, recipient: u8, index: u16, len: usize| {
        usb::Setup {
            request_type: 0x80 | recipient,
            request: usb::GET_DESCRIPTOR,
            value: u16::from(kind) << 8,
            index,
            length: u16::try_from(len).unwrap_or(u16::MAX),
        }
        .bytes()
    };
    let at = At {
        ts,
        bus,
        address,
        status: usbpcap::USBD_STATUS_SUCCESS,
        done: true,
        comment: None,
    };
    if let Some(dd) = &d.descriptors.device {
        out.control(at, get(usb::DT_DEVICE, 0, 0, dd.len()), &[], dd);
    }
    if let Some(cfg) = &d.descriptors.configuration {
        out.control(at, get(usb::DT_CONFIGURATION, 0, 0, cfg.len()), &[], cfg);
        if let Some((value, _)) = usb::configuration(cfg) {
            let set = usb::Setup {
                request_type: 0x00,
                request: usb::SET_CONFIGURATION,
                value: u16::from(value),
                index: 0,
                length: 0,
            };
            out.control(at, set.bytes(), &[], &[]);
        }
    }
    for (iface, report) in &d.descriptors.reports {
        out.control(
            at,
            get(usb::DT_HID_REPORT, 1, u16::from(*iface), report.len()),
            &[],
            report,
        );
    }
}

/// The capture as a pcapng file with the USBPcap link type.
pub fn pcapng(c: &Capture) -> Vec<u8> {
    let names: Vec<String> = c
        .devices
        .iter()
        .map(|d| format!("{} ({:04x}:{:04x})", d.name, d.vid, d.pid))
        .collect();
    let mut w = Writer::new(&c.tool, &c.platform, "");
    w.interface(
        usbpcap::LINKTYPE as u16,
        65_535,
        &format!("Candela capture {}", c.id),
        &names.join(", "),
    );
    let mut out = Out { w, irp: 0 };
    let start = c.started_us;
    for (i, d) in c.devices.iter().enumerate() {
        let (bus, address) = place(i, d);
        descriptors(&mut out, start, bus, address, d);
    }
    let mut packets: Vec<&Packet> = c.packets.iter().collect();
    packets.sort_by_key(|p| p.t_us);
    let mut announced: Option<u32> = None;
    for p in packets {
        let Some(d) = c.devices.get(usize::from(p.dev)) else {
            continue;
        };
        let (bus, address) = place(usize::from(p.dev), d);
        let ts = start + p.t_us;
        let mut comment = String::new();
        if let Some(step) = p.step
            && announced != Some(step)
        {
            announced = Some(step);
            if let Some(s) = c.steps.get(step as usize) {
                comment = format!("Step {}: {}", step + 1, s.label);
            }
        }
        if p.dry {
            if !comment.is_empty() {
                comment.push_str("; ");
            }
            comment.push_str("not sent (observe only)");
        }
        let done = p.status.as_deref() != Some("incomplete");
        let at = At {
            ts,
            bus,
            address,
            status: if done {
                usbd_status(p.status.as_deref())
            } else {
                0
            },
            done,
            comment: (!comment.is_empty()).then_some(comment.as_str()),
        };
        let ep = p.ep.unwrap_or(0) & 0x0F;
        match p.kind {
            Kind::Control => {
                let Some(setup) = p.setup else { continue };
                let (o, i) = if p.dir == Dir::Out {
                    (&p.data[..], &[][..])
                } else {
                    (&[][..], &p.data[..])
                };
                out.control(at, setup, o, i);
            }
            Kind::Interrupt | Kind::Bulk => {
                let transfer = if p.kind == Kind::Interrupt {
                    usbpcap::TRANSFER_INTERRUPT
                } else {
                    usbpcap::TRANSFER_BULK
                };
                let endpoint = ep | if p.dir == Dir::In { 0x80 } else { 0 };
                out.data(at, endpoint, transfer, &p.data);
            }
            Kind::Isochronous => {}
            Kind::Hid => {
                let wire = wire_of_hid(p);
                match p.setup {
                    Some(setup) => {
                        let (o, i) = if p.dir == Dir::Out {
                            (wire, &[][..])
                        } else {
                            (&[][..], wire)
                        };
                        out.control(at, setup, o, i);
                    }
                    None => out.data(
                        at,
                        hid_endpoint(d, p.dir),
                        usbpcap::TRANSFER_INTERRUPT,
                        wire,
                    ),
                }
            }
        }
    }
    out.w.finish()
}

/// A recorder packet's data as it is on the bus: without hidapi's id byte when the
/// device doesn't number its reports (report id 0). Reads come without it already.
fn wire_of_hid(p: &Packet) -> &[u8] {
    let read = p.report == Some(Report::Input) && p.dir == Dir::In && p.setup.is_none();
    if !read && p.data.first() == Some(&0) {
        &p.data[1..]
    } else {
        &p.data[..]
    }
}

/// The interrupt endpoint a recorder packet went through: the device's HID one when
/// known, else 0x01 / 0x81.
fn hid_endpoint(d: &CaptureDevice, dir: Dir) -> u8 {
    let want_in = dir == Dir::In;
    d.interfaces
        .iter()
        .filter(|i| i.class == usb::CLASS_HID)
        .flat_map(|i| i.endpoints.iter().copied())
        .find(|e| (e & 0x80 != 0) == want_in)
        .unwrap_or(if want_in { 0x81 } else { 0x01 })
}

/// One line of a replay trace.
fn line(out: &mut String, dir: &str, data: &[u8]) {
    out.push_str("{\"dir\":\"");
    out.push_str(dir);
    out.push_str("\",\"data\":\"");
    out.push_str(&hex::encode(data));
    out.push_str("\"}\n");
}

/// Device `dev`'s HID reports as replay trace lines (in time order), with how many
/// packets had no place in a trace (not HID reports: vendor control requests,
/// bulk data).
pub fn replay_lines(c: &Capture, dev: u16) -> Result<(String, usize), String> {
    if usize::from(dev) >= c.devices.len() {
        return Err(format!("the capture has no device {dev}"));
    }
    let mut packets: Vec<&Packet> = c.packets.iter().filter(|p| p.dev == dev).collect();
    packets.sort_by_key(|p| p.t_us);
    let mut out = String::new();
    let mut skipped = 0;
    for p in packets {
        if p.status.as_deref().is_some_and(|s| s != "incomplete") {
            // A failed transfer: the device never took it.
            skipped += 1;
            continue;
        }
        match p.kind {
            Kind::Hid => {
                let dir = match (p.report, p.dir) {
                    (Some(Report::Output), Dir::Out) => "out",
                    (Some(Report::Input), Dir::In) => "in",
                    (Some(Report::Feature), Dir::Out) => "feature_out",
                    (Some(Report::Feature), Dir::In) => "feature_in",
                    _ => {
                        skipped += 1;
                        continue;
                    }
                };
                line(&mut out, dir, &p.data);
            }
            Kind::Control => {
                let Some((kind, id)) = p.setup.and_then(|s| usb::Setup::parse(&s).hid_report())
                else {
                    skipped += 1;
                    continue;
                };
                let dir = match (kind, p.dir) {
                    (2, Dir::Out) => "out",
                    (3, Dir::Out) => "feature_out",
                    (3, Dir::In) => "feature_in",
                    // An input report asked for (hidapi's `get_input_report`).
                    (1, Dir::In) => "in",
                    _ => {
                        skipped += 1;
                        continue;
                    }
                };
                // hidapi's buffers start with the report id, 0 when unnumbered.
                let mut data = Vec::with_capacity(p.data.len() + 1);
                if id == 0 {
                    data.push(0);
                }
                data.extend_from_slice(&p.data);
                line(&mut out, dir, &data);
            }
            Kind::Interrupt if p.report.is_some() => {
                if p.dir == Dir::Out {
                    // Unnumbered (or unknown): hidapi's write buffer starts with 0.
                    let mut data = Vec::with_capacity(p.data.len() + 1);
                    if p.report_id.is_none_or(|id| id == 0) {
                        data.push(0);
                    }
                    data.extend_from_slice(&p.data);
                    line(&mut out, "out", &data);
                } else {
                    line(&mut out, "in", &p.data);
                }
            }
            _ => skipped += 1,
        }
    }
    Ok((out, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{self, Step};
    use crate::recorder::{Recorder, RecordingIo, hid_device};
    use crate::session::Session;
    use crate::session::tests::{T0, hub_target, meta, set_report};
    use crate::{assemble::tests::ev, event::Phase, event::Transfer, event::UsbEvent, pcapng};
    use candela_drivers::hid_util::{HidIo, MockIo};

    fn usb_capture() -> Capture {
        let mut s = Session::new(meta(), vec![hub_target()], &[]);
        s.push(set_report(T0 + 1_000, 1, 5, &[0xE0, 0x20, 0x00, 0x1E]));
        s.step("fan 1 → 50 %", T0 + 2_000).unwrap();
        s.push(set_report(T0 + 2_500, 2, 5, &[0xE0, 0x20, 0x00, 0x32]));
        s.push([
            ev(
                T0 + 2_600,
                5,
                0x01,
                Transfer::Interrupt,
                Phase::Submit,
                3,
                None,
                &[0x11, 0x22],
            ),
            ev(
                T0 + 2_610,
                5,
                0x01,
                Transfer::Interrupt,
                Phase::Complete,
                3,
                None,
                &[],
            ),
            ev(
                T0 + 2_700,
                5,
                0x81,
                Transfer::Interrupt,
                Phase::Complete,
                4,
                None,
                &[0x33],
            ),
        ]);
        s.finish(T0 + 5_000)
    }

    #[test]
    fn pcapng_exports_read_back_as_the_same_transfers() {
        let c = usb_capture();
        let file = pcapng(&c);
        let (ifaces, packets) = pcapng::read(&file).unwrap();
        assert_eq!(ifaces[0].linktype, usbpcap::LINKTYPE);
        // Descriptors (device descriptor read? none stored for the hub target: its
        // configuration, SET_CONFIGURATION, report descriptor), then the packets.
        let events: Vec<UsbEvent> = packets
            .iter()
            .filter_map(|p| UsbEvent::from_usbpcap(p.ts_us, &p.data, None).unwrap())
            .collect();
        // Reading the export back through a session gives the same packets.
        let mut m = meta();
        m.id = "20261210-153012-0009".into();
        let mut again = Session::new(m, vec![hub_target()], &[]);
        again.push(events);
        let back = again.finish(T0 + 5_000);
        let strip = |c: &Capture| -> Vec<(i64, Kind, Dir, Vec<u8>)> {
            c.packets
                .iter()
                .filter(|p| {
                    p.setup
                        .is_none_or(|s| usb::Setup::parse(&s).get_descriptor().is_none())
                        && p.setup.is_none_or(|s| s[1] != usb::SET_CONFIGURATION)
                })
                .map(|p| (p.t_us, p.kind, p.dir, p.data.clone()))
                .collect()
        };
        assert_eq!(strip(&back), strip(&c));
        // The step's label is the comment of its first packet.
        assert!(
            packets
                .iter()
                .any(|p| p.comment.as_deref() == Some("Step 1: fan 1 → 50 %"))
        );
        // Wireshark needs the configuration and the report descriptor up front.
        let first = usbpcap::parse(&packets[0].data).unwrap().1;
        assert_eq!(&first[..2], &[0x80, 0x06], "a GET_DESCRIPTOR first");
    }

    #[test]
    fn replay_lines_from_a_usb_capture() {
        let c = usb_capture();
        let (lines, skipped) = replay_lines(&c, 0).unwrap();
        assert_eq!(
            lines,
            "{\"dir\":\"feature_out\",\"data\":\"e020001e\"}\n\
             {\"dir\":\"feature_out\",\"data\":\"e0200032\"}\n\
             {\"dir\":\"out\",\"data\":\"001122\"}\n\
             {\"dir\":\"in\",\"data\":\"33\"}\n"
        );
        assert_eq!(skipped, 0);
        assert!(replay_lines(&c, 3).is_err());
    }

    #[test]
    fn recorder_captures_export_too() {
        let rec = Recorder::new("20261210-153012-0004", "Candela test");
        let dev = rec.add_device(hid_device(
            0x3434, 0x1060, "Q6 HE 8K", "Keychron", 1, 0xFF60, 0x61,
        ));
        let m = MockIo::new();
        m.push_reply([0x03, 0x00]);
        m.push_feature_reply([0x07, 0x02, 0xFF, 0x00]);
        let mut io = RecordingIo::new(m, rec.clone(), dev);
        let mut buf = [0u8; 8];
        io.read_timeout(&mut buf, 10).unwrap();
        io.write(&[0x00, 0x01]).unwrap();
        io.send_feature_report(&[0x07, 0x02, 0xFF]).unwrap();
        buf[0] = 0x07;
        io.get_feature_report(&mut buf[..4]).unwrap();
        let c = rec.finish();
        let (lines, _) = replay_lines(&c, dev).unwrap();
        // The testing agent's example trace, in the same canonical form.
        assert_eq!(
            lines,
            "{\"dir\":\"in\",\"data\":\"0300\"}\n{\"dir\":\"out\",\"data\":\"0001\"}\n\
             {\"dir\":\"feature_out\",\"data\":\"0702ff\"}\n{\"dir\":\"feature_in\",\"data\":\"0702ff00\"}\n"
        );
        // And as pcapng: the write goes out without hidapi's 0 byte.
        let (_, packets) = pcapng::read(&pcapng(&c)).unwrap();
        let writes: Vec<Vec<u8>> = packets
            .iter()
            .filter_map(|p| {
                let (h, data) = usbpcap::parse(&p.data).unwrap();
                (h.transfer == usbpcap::TRANSFER_INTERRUPT
                    && h.endpoint == 0x01
                    && !h.is_completion())
                .then(|| data.to_vec())
            })
            .collect();
        assert_eq!(writes, [vec![0x01]]);
    }

    #[test]
    fn statuses_map_back() {
        assert_eq!(usbd_status(None), 0);
        assert_eq!(usbd_status(Some("stall")), usbpcap::USBD_STATUS_STALL_PID);
        assert_eq!(usbd_status(Some("error 0xC0000030")), 0xC000_0030);
        assert_eq!(usbd_status(Some("error -71")), 0xC000_0011);
        let c = Capture {
            steps: vec![Step {
                label: "x".into(),
                start_us: 0,
                end_us: 1,
            }],
            ..Capture::new("x".into(), 0, format::source::IMPORT)
        };
        assert!(!pcapng(&c).is_empty());
    }
}
