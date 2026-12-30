//! USBPcap's packet format (`LINKTYPE_USBPCAP`, 249), from USBPcap's public header
//! `USBPcap.h` (BSD-2-Clause) and its capture-format page: every packet starts with
//! `USBPCAP_BUFFER_PACKET_HEADER`, packed, little-endian:
//!
//! | offset | field | |
//! |---|---|---|
//! | 0 | `headerLen` u16 | the whole header, transfer-specific part included |
//! | 2 | `irpId` u64 | pairs a request with its completion |
//! | 10 | `status` u32 | `USBD_STATUS`, valid on completion |
//! | 14 | `function` u16 | the URB function |
//! | 16 | `info` u8 | bit 0: completion (PDO → FDO) |
//! | 17 | `bus` u16 | the root hub |
//! | 19 | `device` u16 | the device address |
//! | 21 | `endpoint` u8 | bit 7: IN |
//! | 22 | `transfer` u8 | 0 isochronous, 1 interrupt, 2 control, 3 bulk, 0xFE IRP info |
//! | 23 | `dataLength` u32 | the data after the header |
//!
//! Control transfers add `stage` (offset 27): since USBPcap 1.5 a SETUP packet
//! carries the 8 setup bytes and any OUT data, and a COMPLETE packet the IN data;
//! older versions split DATA and STATUS stages off. Isochronous transfers add a
//! start frame, a packet count, an error count and 12 bytes per packet.

/// The link type.
pub const LINKTYPE: u32 = 249;
/// `sizeof(USBPCAP_BUFFER_PACKET_HEADER)`.
pub const HEADER_LEN: usize = 27;
/// `sizeof(USBPCAP_BUFFER_CONTROL_HEADER)`.
pub const CONTROL_HEADER_LEN: usize = 28;

/// `transfer` values.
pub const TRANSFER_ISOCHRONOUS: u8 = 0;
pub const TRANSFER_INTERRUPT: u8 = 1;
pub const TRANSFER_CONTROL: u8 = 2;
pub const TRANSFER_BULK: u8 = 3;
pub const TRANSFER_IRP_INFO: u8 = 0xFE;

/// Control `stage` values.
pub const STAGE_SETUP: u8 = 0;
pub const STAGE_DATA: u8 = 1;
pub const STAGE_STATUS: u8 = 2;
pub const STAGE_COMPLETE: u8 = 3;

/// `info` bit 0: the IRP is on its way back up (a completion).
pub const INFO_PDO_TO_FDO: u8 = 0x01;

/// URB functions used when writing packets (from the Windows DDK's `usb.h`).
pub const URB_SELECT_CONFIGURATION: u16 = 0x0000;
pub const URB_CONTROL_TRANSFER: u16 = 0x0008;
pub const URB_BULK_OR_INTERRUPT_TRANSFER: u16 = 0x0009;
pub const URB_GET_DESCRIPTOR_FROM_DEVICE: u16 = 0x000B;
pub const URB_ISOCH_TRANSFER: u16 = 0x000A;

/// `USBD_STATUS` values the capture names.
pub const USBD_STATUS_SUCCESS: u32 = 0;
pub const USBD_STATUS_STALL_PID: u32 = 0xC000_0004;
pub const USBD_STATUS_CANCELED: u32 = 0xC001_0000;

/// A parsed packet header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub header_len: u16,
    pub irp_id: u64,
    pub status: u32,
    pub function: u16,
    pub info: u8,
    pub bus: u16,
    pub device: u16,
    pub endpoint: u8,
    pub transfer: u8,
    pub data_len: u32,
    /// Control transfers only.
    pub stage: Option<u8>,
}

impl Header {
    /// A completion (on its way back from the device).
    pub fn is_completion(&self) -> bool {
        self.info & INFO_PDO_TO_FDO != 0
    }
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Reads a packet: its header and its data (as much as was captured).
pub fn parse(packet: &[u8]) -> Result<(Header, &[u8]), String> {
    if packet.len() < HEADER_LEN {
        return Err(format!(
            "a USBPcap packet of {} bytes, shorter than its header",
            packet.len()
        ));
    }
    let header_len = u16_at(packet, 0);
    let mut irp = [0u8; 8];
    irp.copy_from_slice(&packet[2..10]);
    let transfer = packet[22];
    let h = Header {
        header_len,
        irp_id: u64::from_le_bytes(irp),
        status: u32_at(packet, 10),
        function: u16_at(packet, 14),
        info: packet[16],
        bus: u16_at(packet, 17),
        device: u16_at(packet, 19),
        endpoint: packet[21],
        transfer,
        data_len: u32_at(packet, 23),
        stage: (transfer == TRANSFER_CONTROL
            && packet.len() >= CONTROL_HEADER_LEN
            && header_len as usize >= CONTROL_HEADER_LEN)
            .then(|| packet[27]),
    };
    let start = usize::from(header_len);
    if start < HEADER_LEN || start > packet.len() {
        return Err(format!(
            "a USBPcap header length of {header_len} in a packet of {} bytes",
            packet.len()
        ));
    }
    // The snapshot length may have cut the data short.
    let end = start.saturating_add(h.data_len as usize).min(packet.len());
    Ok((h, &packet[start..end]))
}

/// What a written packet is.
#[derive(Clone, Copy, Debug)]
pub struct Write {
    pub irp_id: u64,
    pub status: u32,
    pub function: u16,
    pub completion: bool,
    pub bus: u16,
    pub device: u16,
    pub endpoint: u8,
    pub transfer: u8,
    /// Control transfers: the stage.
    pub stage: Option<u8>,
}

/// A packet: the header (control transfers with their stage) and `data`.
pub fn write(w: &Write, data: &[u8]) -> Vec<u8> {
    let header_len = if w.stage.is_some() {
        CONTROL_HEADER_LEN
    } else {
        HEADER_LEN
    };
    let mut b = Vec::with_capacity(header_len + data.len());
    b.extend_from_slice(&(header_len as u16).to_le_bytes());
    b.extend_from_slice(&w.irp_id.to_le_bytes());
    b.extend_from_slice(&w.status.to_le_bytes());
    b.extend_from_slice(&w.function.to_le_bytes());
    b.push(u8::from(w.completion));
    b.extend_from_slice(&w.bus.to_le_bytes());
    b.extend_from_slice(&w.device.to_le_bytes());
    b.push(w.endpoint);
    b.push(w.transfer);
    b.extend_from_slice(&(data.len() as u32).to_le_bytes());
    if let Some(stage) = w.stage {
        b.push(stage);
    }
    b.extend_from_slice(data);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A SET_REPORT setup packet as USBPcap 1.5 records it, written out byte by byte.
    const SET_REPORT_SETUP: [u8; 40] = [
        0x1C, 0x00, // headerLen 28
        0x10, 0x32, 0x54, 0x76, 0x98, 0xBA, 0xDC, 0xFE, // irpId
        0x00, 0x00, 0x00, 0x00, // status
        0x1B, 0x00, // function: URB_FUNCTION_CLASS_INTERFACE
        0x00, // info: request
        0x02, 0x00, // bus 2
        0x05, 0x00, // device 5
        0x00, // endpoint 0 OUT
        0x02, // control
        0x0C, 0x00, 0x00, 0x00, // 12 bytes of data
        0x00, // stage SETUP
        0x21, 0x09, 0xE0, 0x03, 0x01, 0x00, 0x04, 0x00, // setup
        0xE0, 0x20, 0x00, 0x32, // OUT data
    ];

    #[test]
    fn headers_from_synthetic_bytes() {
        let (h, data) = parse(&SET_REPORT_SETUP).unwrap();
        assert_eq!(h.header_len, 28);
        assert_eq!(h.irp_id, 0xFEDC_BA98_7654_3210);
        assert_eq!(
            (h.bus, h.device, h.endpoint, h.transfer),
            (2, 5, 0, TRANSFER_CONTROL)
        );
        assert_eq!(h.function, 0x1B);
        assert_eq!(h.stage, Some(STAGE_SETUP));
        assert!(!h.is_completion());
        assert_eq!(data.len(), 12);
        assert_eq!(
            &data[..8],
            &[0x21, 0x09, 0xE0, 0x03, 0x01, 0x00, 0x04, 0x00]
        );

        // An interrupt IN completion: 27-byte header, no stage.
        let w = Write {
            irp_id: 7,
            status: USBD_STATUS_SUCCESS,
            function: URB_BULK_OR_INTERRUPT_TRANSFER,
            completion: true,
            bus: 1,
            device: 9,
            endpoint: 0x81,
            transfer: TRANSFER_INTERRUPT,
            stage: None,
        };
        let b = write(&w, &[1, 2, 3]);
        assert_eq!(b.len(), 30);
        let (h, data) = parse(&b).unwrap();
        assert_eq!(
            (h.header_len, h.endpoint, h.stage, h.data_len),
            (27, 0x81, None, 3)
        );
        assert!(h.is_completion());
        assert_eq!(data, [1, 2, 3]);
    }

    #[test]
    fn writes_round_trip_with_stages() {
        let w = Write {
            irp_id: 1,
            status: USBD_STATUS_STALL_PID,
            function: URB_CONTROL_TRANSFER,
            completion: true,
            bus: 3,
            device: 0x7F,
            endpoint: 0x80,
            transfer: TRANSFER_CONTROL,
            stage: Some(STAGE_COMPLETE),
        };
        let b = write(&w, &[0xAA; 18]);
        let (h, data) = parse(&b).unwrap();
        assert_eq!(
            (h.status, h.stage, h.device),
            (USBD_STATUS_STALL_PID, Some(STAGE_COMPLETE), 0x7F)
        );
        assert_eq!(data, [0xAA; 18]);
    }

    #[test]
    fn short_and_inconsistent_packets() {
        assert!(parse(&SET_REPORT_SETUP[..20]).is_err());
        // Data cut short by the snapshot length: what is there is returned.
        let (_, data) = parse(&SET_REPORT_SETUP[..32]).unwrap();
        assert_eq!(data.len(), 4);
        // A header length past the packet's end.
        let mut bad = SET_REPORT_SETUP;
        bad[0] = 0xFF;
        assert!(parse(&bad).is_err());
        let mut bad = SET_REPORT_SETUP;
        bad[0] = 3;
        assert!(parse(&bad).is_err());
    }
}
