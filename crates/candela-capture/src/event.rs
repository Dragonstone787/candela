//! One USB event, whatever recorded it: a request on its way to a device or its
//! completion. USBPcap packets and usbmon events both become these, so everything
//! after (pairing, the privacy filter, the capture document) is shared.

use crate::{usbmon, usbpcap};

/// The kind of transfer (USBPcap and usbmon number them alike).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Transfer {
    Isochronous,
    Interrupt,
    Control,
    Bulk,
}

impl Transfer {
    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Isochronous),
            1 => Some(Self::Interrupt),
            2 => Some(Self::Control),
            3 => Some(Self::Bulk),
            _ => None,
        }
    }

    pub fn code(self) -> u8 {
        match self {
            Self::Isochronous => 0,
            Self::Interrupt => 1,
            Self::Control => 2,
            Self::Bulk => 3,
        }
    }
}

/// How a transfer ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ok,
    /// The device refused (a STALL handshake).
    Stall,
    Cancelled,
    /// A USBPcap `USBD_STATUS` or a usbmon (negative errno) code.
    Error(i64),
}

impl Status {
    pub fn from_usbd(status: u32) -> Self {
        match status {
            usbpcap::USBD_STATUS_SUCCESS => Self::Ok,
            usbpcap::USBD_STATUS_STALL_PID => Self::Stall,
            usbpcap::USBD_STATUS_CANCELED => Self::Cancelled,
            s => Self::Error(i64::from(s)),
        }
    }

    pub fn from_errno(status: i32) -> Self {
        match status {
            0 => Self::Ok,
            -32 => Self::Stall,                  // EPIPE
            -2 | -104 | -108 => Self::Cancelled, // ENOENT, ECONNRESET, ESHUTDOWN
            s => Self::Error(i64::from(s)),
        }
    }

    /// The capture document's `status` (none when it went fine).
    pub fn text(self) -> Option<String> {
        match self {
            Self::Ok => None,
            Self::Stall => Some("stall".into()),
            Self::Cancelled => Some("cancelled".into()),
            Self::Error(code) if code < 0 => Some(format!("error {code}")),
            Self::Error(code) => Some(format!("error {code:#010X}")),
        }
    }

    pub fn is_ok(self) -> bool {
        self == Self::Ok
    }
}

/// Whether an event is a request or its completion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Submit,
    Complete,
}

/// One event of a capture source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsbEvent {
    /// Microseconds since the Unix epoch, on the source's clock.
    pub ts_us: i64,
    /// Which bus: USBPcap's capture device or root hub, usbmon's bus number.
    pub bus: u16,
    /// The device's address on that bus.
    pub address: u16,
    /// Endpoint address (bit 7: IN).
    pub endpoint: u8,
    pub transfer: Transfer,
    pub phase: Phase,
    /// Pairs a submission with its completion.
    pub id: u64,
    pub status: Status,
    /// Control submissions: the setup packet.
    pub setup: Option<[u8; 8]>,
    pub data: Vec<u8>,
}

impl UsbEvent {
    /// An event from a USBPcap packet; `None` for IRP information packets and
    /// unknown transfer types. `bus` overrides the header's bus (a live capture
    /// numbers its capture devices itself).
    pub fn from_usbpcap(
        ts_us: i64,
        packet: &[u8],
        bus: Option<u16>,
    ) -> Result<Option<Self>, String> {
        let (h, data) = usbpcap::parse(packet)?;
        let Some(transfer) = Transfer::from_code(h.transfer) else {
            return Ok(None);
        };
        let phase = if h.is_completion() {
            Phase::Complete
        } else {
            Phase::Submit
        };
        let (setup, data) = match (transfer, h.stage) {
            // SETUP: the setup packet, then any OUT data.
            (Transfer::Control, Some(usbpcap::STAGE_SETUP)) if data.len() >= 8 => {
                let mut s = [0u8; 8];
                s.copy_from_slice(&data[..8]);
                (Some(s), data[8..].to_vec())
            }
            (Transfer::Control, Some(usbpcap::STAGE_SETUP)) => return Ok(None),
            _ => (None, data.to_vec()),
        };
        Ok(Some(Self {
            ts_us,
            bus: bus.unwrap_or(h.bus),
            address: h.device,
            endpoint: h.endpoint,
            transfer,
            phase,
            id: h.irp_id,
            status: if phase == Phase::Complete {
                Status::from_usbd(h.status)
            } else {
                Status::Ok
            },
            setup,
            data,
        }))
    }

    /// An event from a usbmon record; `None` for unknown transfer types.
    pub fn from_usbmon(
        packet: &[u8],
        mmapped: bool,
        big_endian: bool,
    ) -> Result<Option<Self>, String> {
        let (h, data) = usbmon::parse(packet, mmapped, big_endian)?;
        let Some(transfer) = Transfer::from_code(h.xfer_type) else {
            return Ok(None);
        };
        let (phase, status) = match h.kind {
            b'S' => (Phase::Submit, Status::Ok),
            b'C' => (Phase::Complete, Status::from_errno(h.status)),
            // A submission that failed: it completes at once with its error.
            b'E' => (Phase::Complete, Status::from_errno(h.status)),
            _ => return Ok(None),
        };
        let setup = (transfer == Transfer::Control && h.kind == b'S' && h.flag_setup == 0)
            .then_some(h.setup);
        let data = if h.flag_data == 0 {
            data.to_vec()
        } else {
            Vec::new()
        };
        Ok(Some(Self {
            ts_us: h.ts_us(),
            bus: h.busnum,
            address: u16::from(h.devnum),
            endpoint: h.epnum,
            transfer,
            phase,
            id: h.id,
            status,
            setup,
            data,
        }))
    }

    pub fn is_in(&self) -> bool {
        self.endpoint & 0x80 != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usbpcap::{Write, write};

    #[test]
    fn usbpcap_packets_become_events() {
        let w = Write {
            irp_id: 42,
            status: 0,
            function: usbpcap::URB_CONTROL_TRANSFER,
            completion: false,
            bus: 2,
            device: 5,
            endpoint: 0x00,
            transfer: usbpcap::TRANSFER_CONTROL,
            stage: Some(usbpcap::STAGE_SETUP),
        };
        let mut payload = vec![0x21, 0x09, 0xE0, 0x03, 0x01, 0x00, 0x04, 0x00];
        payload.extend_from_slice(&[0xE0, 0x20, 0x00, 0x32]);
        let ev = UsbEvent::from_usbpcap(100, &write(&w, &payload), Some(7))
            .unwrap()
            .unwrap();
        assert_eq!(
            (ev.bus, ev.address, ev.phase, ev.id),
            (7, 5, Phase::Submit, 42)
        );
        assert_eq!(
            ev.setup,
            Some([0x21, 0x09, 0xE0, 0x03, 0x01, 0x00, 0x04, 0x00])
        );
        assert_eq!(ev.data, [0xE0, 0x20, 0x00, 0x32]);

        let done = Write {
            completion: true,
            stage: Some(usbpcap::STAGE_COMPLETE),
            status: usbpcap::USBD_STATUS_STALL_PID,
            ..w
        };
        let ev = UsbEvent::from_usbpcap(101, &write(&done, &[]), None)
            .unwrap()
            .unwrap();
        assert_eq!(
            (ev.bus, ev.phase, ev.status, ev.setup),
            (2, Phase::Complete, Status::Stall, None)
        );

        let info = Write {
            transfer: usbpcap::TRANSFER_IRP_INFO,
            stage: None,
            ..w
        };
        assert_eq!(
            UsbEvent::from_usbpcap(0, &write(&info, &[]), None).unwrap(),
            None
        );
    }

    #[test]
    fn usbmon_events_become_events() {
        let setup = [0x80, 0x06, 0x00, 0x01, 0x00, 0x00, 0x12, 0x00];
        let s = usbmon::write(9, b'S', 2, 0x80, 4, 1, 5_000_000, -115, Some(setup), &[]);
        let ev = UsbEvent::from_usbmon(&s, true, false).unwrap().unwrap();
        assert_eq!(
            (ev.phase, ev.setup, ev.ts_us, ev.status),
            (Phase::Submit, Some(setup), 5_000_000, Status::Ok)
        );
        let c = usbmon::write(9, b'C', 2, 0x80, 4, 1, 5_000_100, 0, None, &[18, 1]);
        let ev = UsbEvent::from_usbmon(&c, true, false).unwrap().unwrap();
        assert_eq!(
            (ev.phase, ev.data.as_slice(), ev.status),
            (Phase::Complete, &[18u8, 1][..], Status::Ok)
        );
        assert!(ev.is_in());
        let e = usbmon::write(9, b'E', 1, 0x01, 4, 1, 0, -19, None, &[]);
        let ev = UsbEvent::from_usbmon(&e, true, false).unwrap().unwrap();
        assert_eq!((ev.phase, ev.status), (Phase::Complete, Status::Error(-19)));
        assert_eq!(Status::Error(-19).text().unwrap(), "error -19");
        assert_eq!(
            Status::from_usbd(0xC000_0011).text().unwrap(),
            "error 0xC0000011"
        );
        assert_eq!(Status::Ok.text(), None);
    }
}
