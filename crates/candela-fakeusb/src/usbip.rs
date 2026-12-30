//! The USB/IP wire format, from the Linux kernel's protocol description
//! (`Documentation/usb/usbip_protocol.rst`, version 1.1.1). Every field is big-endian.
//!
//! Two phases on one TCP connection: first an operation (`OP_REQ_DEVLIST` or
//! `OP_REQ_IMPORT`, an 8-byte header), then, after a successful import, a stream of
//! 48-byte URB headers (`USBIP_CMD_SUBMIT`, `USBIP_CMD_UNLINK` from the client,
//! `USBIP_RET_SUBMIT`, `USBIP_RET_UNLINK` from the server).

use std::io::{self, Read, Write};

/// Protocol version 1.1.1.
pub const VERSION: u16 = 0x0111;

pub const OP_REQ_DEVLIST: u16 = 0x8005;
pub const OP_REP_DEVLIST: u16 = 0x0005;
pub const OP_REQ_IMPORT: u16 = 0x8003;
pub const OP_REP_IMPORT: u16 = 0x0003;

pub const CMD_SUBMIT: u32 = 1;
pub const CMD_UNLINK: u32 = 2;
pub const RET_SUBMIT: u32 = 3;
pub const RET_UNLINK: u32 = 4;

pub const DIR_OUT: u32 = 0;
pub const DIR_IN: u32 = 1;

/// Linux's `enum usb_device_speed`: full speed (12 Mbit/s).
pub const SPEED_FULL: u32 = 2;

/// Negative errno values for URB status (Linux numbering, which the client expects).
pub const EPIPE: i32 = -32;
pub const ECONNRESET: i32 = -104;

/// `number_of_packets` of a transfer that is not isochronous.
pub const NOT_ISO: u32 = 0xFFFF_FFFF;

/// The 8-byte header that starts every operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpHeader {
    pub version: u16,
    pub code: u16,
    pub status: u32,
}

impl OpHeader {
    pub fn read(r: &mut impl Read) -> io::Result<Self> {
        let mut b = [0u8; 8];
        r.read_exact(&mut b)?;
        Ok(Self {
            version: u16::from_be_bytes([b[0], b[1]]),
            code: u16::from_be_bytes([b[2], b[3]]),
            status: u32::from_be_bytes([b[4], b[5], b[6], b[7]]),
        })
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.version.to_be_bytes());
        out.extend_from_slice(&self.code.to_be_bytes());
        out.extend_from_slice(&self.status.to_be_bytes());
    }
}

/// What a device list and an import reply say about one exported device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportedDevice {
    pub path: String,
    pub busid: String,
    pub busnum: u32,
    pub devnum: u32,
    pub speed: u32,
    pub vid: u16,
    pub pid: u16,
    pub bcd_device: u16,
    pub class: u8,
    pub subclass: u8,
    pub protocol: u8,
    pub configuration_value: u8,
    pub num_configurations: u8,
    /// Class, subclass and protocol of each interface.
    pub interfaces: Vec<(u8, u8, u8)>,
}

/// `s` in a zero-filled field of `len` bytes, always zero-terminated.
fn fixed_str(out: &mut Vec<u8>, s: &str, len: usize) {
    let bytes = s.as_bytes();
    let n = bytes.len().min(len - 1);
    out.extend_from_slice(&bytes[..n]);
    out.resize(out.len() + (len - n), 0);
}

/// The text of a zero-terminated, zero-filled field.
pub fn read_fixed_str(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

impl ExportedDevice {
    /// The 312-byte device record (path to bNumInterfaces), shared by both replies.
    pub fn encode_record(&self, out: &mut Vec<u8>) {
        fixed_str(out, &self.path, 256);
        fixed_str(out, &self.busid, 32);
        out.extend_from_slice(&self.busnum.to_be_bytes());
        out.extend_from_slice(&self.devnum.to_be_bytes());
        out.extend_from_slice(&self.speed.to_be_bytes());
        out.extend_from_slice(&self.vid.to_be_bytes());
        out.extend_from_slice(&self.pid.to_be_bytes());
        out.extend_from_slice(&self.bcd_device.to_be_bytes());
        out.extend_from_slice(&[
            self.class,
            self.subclass,
            self.protocol,
            self.configuration_value,
            self.num_configurations,
            self.interfaces.len() as u8,
        ]);
    }

    /// The 4-byte records that follow a device in the device list.
    pub fn encode_interfaces(&self, out: &mut Vec<u8>) {
        for &(class, subclass, protocol) in &self.interfaces {
            out.extend_from_slice(&[class, subclass, protocol, 0]);
        }
    }
}

/// `OP_REP_DEVLIST`: every exported device with its interfaces.
pub fn devlist_reply(devices: &[ExportedDevice]) -> Vec<u8> {
    let mut out = Vec::new();
    OpHeader {
        version: VERSION,
        code: OP_REP_DEVLIST,
        status: 0,
    }
    .encode(&mut out);
    out.extend_from_slice(&(devices.len() as u32).to_be_bytes());
    for d in devices {
        d.encode_record(&mut out);
        d.encode_interfaces(&mut out);
    }
    out
}

/// `OP_REP_IMPORT`: the device on success; only the header (status 1) otherwise.
pub fn import_reply(device: Option<&ExportedDevice>) -> Vec<u8> {
    let mut out = Vec::new();
    let status = if device.is_some() { 0 } else { 1 };
    OpHeader {
        version: VERSION,
        code: OP_REP_IMPORT,
        status,
    }
    .encode(&mut out);
    if let Some(d) = device {
        d.encode_record(&mut out);
    }
    out
}

/// The 20 bytes every URB message starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Basic {
    pub command: u32,
    pub seqnum: u32,
    pub devid: u32,
    pub direction: u32,
    pub ep: u32,
}

/// A message from the client after the import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Submit(Submit),
    Unlink { seqnum: u32, unlink_seqnum: u32 },
}

/// `USBIP_CMD_SUBMIT`, with its OUT data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Submit {
    pub seqnum: u32,
    pub devid: u32,
    pub direction: u32,
    pub ep: u32,
    pub transfer_flags: u32,
    pub transfer_buffer_length: u32,
    pub number_of_packets: u32,
    pub interval: u32,
    pub setup: [u8; 8],
    /// The data of an OUT transfer (empty for IN).
    pub data: Vec<u8>,
    /// An isochronous transfer's packets: their offset and length.
    pub iso: Vec<(u32, u32)>,
}

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Most bytes one transfer may carry here. A picture for a screen comes in one transfer;
/// anything far larger is a framing error.
const MAX_TRANSFER: u32 = 1 << 20;

impl Command {
    /// Reads one command. `Ok(None)` when the client closed the connection cleanly.
    pub fn read(r: &mut impl Read) -> io::Result<Option<Self>> {
        let mut h = [0u8; 48];
        match r.read_exact(&mut h) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
            Err(e) => return Err(e),
        }
        Self::decode(&h, r).map(Some)
    }

    /// The command whose 48-byte header is `h`; OUT data and ISO descriptors are
    /// read from `r`.
    pub fn decode(h: &[u8; 48], r: &mut impl Read) -> io::Result<Self> {
        let basic = Basic {
            command: be32(h, 0),
            seqnum: be32(h, 4),
            devid: be32(h, 8),
            direction: be32(h, 12),
            ep: be32(h, 16),
        };
        match basic.command {
            CMD_SUBMIT => {
                let transfer_buffer_length = be32(h, 24);
                let number_of_packets = be32(h, 32);
                if transfer_buffer_length > MAX_TRANSFER {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "transfer too large",
                    ));
                }
                let mut data = Vec::new();
                if basic.direction == DIR_OUT {
                    data = vec![0u8; transfer_buffer_length as usize];
                    r.read_exact(&mut data)?;
                }
                // Isochronous descriptors (16 bytes each): their offset and length
                // are kept for the answer.
                let mut packets = Vec::new();
                if number_of_packets != NOT_ISO && number_of_packets != 0 {
                    if number_of_packets > 1024 {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "too many ISO packets",
                        ));
                    }
                    let mut iso = vec![0u8; 16 * number_of_packets as usize];
                    r.read_exact(&mut iso)?;
                    packets = iso.chunks(16).map(|d| (be32(d, 0), be32(d, 4))).collect();
                }
                let mut setup = [0u8; 8];
                setup.copy_from_slice(&h[40..48]);
                Ok(Command::Submit(Submit {
                    seqnum: basic.seqnum,
                    devid: basic.devid,
                    direction: basic.direction,
                    ep: basic.ep,
                    transfer_flags: be32(h, 20),
                    transfer_buffer_length,
                    number_of_packets,
                    interval: be32(h, 36),
                    setup,
                    data,
                    iso: packets,
                }))
            }
            CMD_UNLINK => Ok(Command::Unlink {
                seqnum: basic.seqnum,
                unlink_seqnum: be32(h, 20),
            }),
            other => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unknown USB/IP command {other:#x}"),
            )),
        }
    }
}

/// The basic header of a reply: devid, direction and ep are 0 from the server.
fn basic_reply(out: &mut Vec<u8>, command: u32, seqnum: u32) {
    out.extend_from_slice(&command.to_be_bytes());
    out.extend_from_slice(&seqnum.to_be_bytes());
    out.extend_from_slice(&[0u8; 12]);
}

/// `USBIP_RET_SUBMIT`. `data` is what an IN transfer returns (empty for OUT);
/// `actual_length` is its length, or for OUT the bytes taken.
pub fn ret_submit(seqnum: u32, status: i32, actual_length: u32, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(48 + data.len());
    basic_reply(&mut out, RET_SUBMIT, seqnum);
    out.extend_from_slice(&status.to_be_bytes());
    out.extend_from_slice(&actual_length.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes()); // start_frame
    out.extend_from_slice(&NOT_ISO.to_be_bytes()); // number_of_packets
    out.extend_from_slice(&0u32.to_be_bytes()); // error_count
    out.extend_from_slice(&[0u8; 8]); // padding
    out.extend_from_slice(data);
    out
}

/// The error of an isochronous packet that was missed (`EXDEV`).
pub const EXDEV: i32 = -18;

/// `USBIP_RET_SUBMIT` of an isochronous transfer none of whose packets went
/// through: no data, every packet with its offset and length, nothing done and
/// [`EXDEV`], as a host controller says of packets it missed.
pub fn ret_submit_iso_missed(seqnum: u32, packets: &[(u32, u32)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(48 + 16 * packets.len());
    basic_reply(&mut out, RET_SUBMIT, seqnum);
    out.extend_from_slice(&0i32.to_be_bytes()); // status
    out.extend_from_slice(&0u32.to_be_bytes()); // actual_length
    out.extend_from_slice(&0u32.to_be_bytes()); // start_frame
    out.extend_from_slice(&(packets.len() as u32).to_be_bytes());
    out.extend_from_slice(&(packets.len() as u32).to_be_bytes()); // error_count
    out.extend_from_slice(&[0u8; 8]);
    for (offset, length) in packets {
        out.extend_from_slice(&offset.to_be_bytes());
        out.extend_from_slice(&length.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&EXDEV.to_be_bytes());
    }
    out
}

/// `USBIP_RET_UNLINK`: `ECONNRESET` when the URB was still pending and is now
/// cancelled, 0 when it had completed already.
pub fn ret_unlink(seqnum: u32, status: i32) -> Vec<u8> {
    let mut out = Vec::with_capacity(48);
    basic_reply(&mut out, RET_UNLINK, seqnum);
    out.extend_from_slice(&status.to_be_bytes());
    out.extend_from_slice(&[0u8; 24]);
    out
}

/// Writes a whole message.
pub fn send(w: &mut impl Write, msg: &[u8]) -> io::Result<()> {
    w.write_all(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device() -> ExportedDevice {
        ExportedDevice {
            path: "/fake/1-1".into(),
            busid: "1-1".into(),
            busnum: 1,
            devnum: 1,
            speed: SPEED_FULL,
            vid: 0x1B1C,
            pid: 0x0C0B,
            bcd_device: 0x0009,
            class: 0,
            subclass: 0,
            protocol: 0,
            configuration_value: 1,
            num_configurations: 1,
            interfaces: vec![(3, 0, 0)],
        }
    }

    #[test]
    fn op_header_round_trip() {
        let req = [0x01, 0x11, 0x80, 0x05, 0, 0, 0, 0];
        let h = OpHeader::read(&mut &req[..]).unwrap();
        assert_eq!(
            h,
            OpHeader {
                version: VERSION,
                code: OP_REQ_DEVLIST,
                status: 0
            }
        );
        let mut out = Vec::new();
        h.encode(&mut out);
        assert_eq!(out, req);
    }

    #[test]
    fn devlist_layout_matches_the_kernel_description() {
        let empty = devlist_reply(&[]);
        assert_eq!(empty, [0x01, 0x11, 0x00, 0x05, 0, 0, 0, 0, 0, 0, 0, 0]);

        let d = device();
        let out = devlist_reply(&[d.clone(), d]);
        // 12-byte header, then 0x138 per device and 4 per interface.
        assert_eq!(out.len(), 12 + 2 * (0x138 + 4));
        assert_eq!(&out[8..12], &[0, 0, 0, 2]);
        assert_eq!(&out[0x0C..0x0C + 9], b"/fake/1-1");
        assert_eq!(out[0x0C + 9], 0);
        assert_eq!(&out[0x10C..0x10F], b"1-1");
        assert_eq!(&out[0x12C..0x130], &[0, 0, 0, 1]); // busnum
        assert_eq!(&out[0x130..0x134], &[0, 0, 0, 1]); // devnum
        assert_eq!(&out[0x134..0x138], &[0, 0, 0, 2]); // speed
        assert_eq!(&out[0x138..0x13C], &[0x1B, 0x1C, 0x0C, 0x0B]);
        assert_eq!(&out[0x13C..0x13E], &[0x00, 0x09]);
        assert_eq!(&out[0x13E..0x144], &[0, 0, 0, 1, 1, 1]);
        assert_eq!(&out[0x144..0x148], &[3, 0, 0, 0]);
        // The second device starts at 0xC + 0x138 + 4.
        assert_eq!(&out[0x148 + 0x100..0x148 + 0x103], b"1-1");
    }

    #[test]
    fn import_reply_layout() {
        let ok = import_reply(Some(&device()));
        assert_eq!(ok.len(), 8 + 0x138);
        assert_eq!(&ok[..8], &[0x01, 0x11, 0x00, 0x03, 0, 0, 0, 0]);
        assert_eq!(&ok[0x108..0x10B], b"1-1");
        assert_eq!(&ok[0x134..0x138], &[0x1B, 0x1C, 0x0C, 0x0B]);
        assert_eq!(ok[0x13F], 1, "bNumInterfaces");
        let refused = import_reply(None);
        assert_eq!(refused, [0x01, 0x11, 0x00, 0x03, 0, 0, 0, 1]);
    }

    #[test]
    fn long_strings_are_cut_and_still_terminated() {
        let mut out = Vec::new();
        fixed_str(&mut out, &"x".repeat(40), 32);
        assert_eq!(out.len(), 32);
        assert_eq!(out[31], 0);
        assert_eq!(read_fixed_str(&out), "x".repeat(31));
    }

    fn header(
        cmd: u32,
        seq: u32,
        dir: u32,
        ep: u32,
        flags: u32,
        len: u32,
        setup: [u8; 8],
    ) -> [u8; 48] {
        let mut h = [0u8; 48];
        h[0..4].copy_from_slice(&cmd.to_be_bytes());
        h[4..8].copy_from_slice(&seq.to_be_bytes());
        h[8..12].copy_from_slice(&0x0001_0002u32.to_be_bytes());
        h[12..16].copy_from_slice(&dir.to_be_bytes());
        h[16..20].copy_from_slice(&ep.to_be_bytes());
        h[20..24].copy_from_slice(&flags.to_be_bytes());
        h[24..28].copy_from_slice(&len.to_be_bytes());
        h[32..36].copy_from_slice(&NOT_ISO.to_be_bytes());
        h[36..40].copy_from_slice(&1u32.to_be_bytes());
        h[40..48].copy_from_slice(&setup);
        h
    }

    #[test]
    fn submit_in_carries_no_data() {
        let setup = [0x80, 0x06, 0x00, 0x01, 0x00, 0x00, 0x12, 0x00];
        let h = header(CMD_SUBMIT, 7, DIR_IN, 0, 0x200, 18, setup);
        // Bytes after the header belong to the next message and must stay unread.
        let rest = [0xAAu8; 4];
        let mut r = &rest[..];
        let Command::Submit(s) = Command::decode(&h, &mut r).unwrap() else {
            panic!()
        };
        assert_eq!(r.len(), 4);
        assert_eq!(
            (s.seqnum, s.devid, s.direction, s.ep),
            (7, 0x0001_0002, DIR_IN, 0)
        );
        assert_eq!(
            (s.transfer_flags, s.transfer_buffer_length, s.interval),
            (0x200, 18, 1)
        );
        assert_eq!(s.setup, setup);
        assert!(s.data.is_empty());
    }

    #[test]
    fn submit_out_reads_its_data() {
        let h = header(CMD_SUBMIT, 9, DIR_OUT, 2, 0, 3, [0; 8]);
        let body = [0x33, 0xFF, 0x00, 0xEE];
        let mut r = &body[..];
        let Command::Submit(s) = Command::decode(&h, &mut r).unwrap() else {
            panic!()
        };
        assert_eq!(s.data, [0x33, 0xFF, 0x00]);
        assert_eq!(r, &[0xEE]);
    }

    #[test]
    fn unlink_and_unknown_commands() {
        let mut h = header(CMD_UNLINK, 12, 0, 0, 0, 0, [0; 8]);
        h[20..24].copy_from_slice(&11u32.to_be_bytes());
        h[24..48].fill(0);
        let c = Command::decode(&h, &mut &[][..]).unwrap();
        assert_eq!(
            c,
            Command::Unlink {
                seqnum: 12,
                unlink_seqnum: 11
            }
        );
        let bad = header(9, 1, 0, 0, 0, 0, [0; 8]);
        assert!(Command::decode(&bad, &mut &[][..]).is_err());
        let huge = header(CMD_SUBMIT, 1, DIR_IN, 1, 0, MAX_TRANSFER + 1, [0; 8]);
        assert!(Command::decode(&huge, &mut &[][..]).is_err());
    }

    #[test]
    fn read_reports_a_clean_close() {
        assert_eq!(Command::read(&mut &[][..]).unwrap(), None);
    }

    #[test]
    fn ret_submit_layout() {
        let m = ret_submit(5, 0, 3, &[1, 2, 3]);
        assert_eq!(m.len(), 51);
        assert_eq!(&m[0..4], &[0, 0, 0, 3]);
        assert_eq!(&m[4..8], &[0, 0, 0, 5]);
        assert_eq!(&m[8..20], &[0; 12], "devid, direction, ep are 0");
        assert_eq!(&m[20..24], &[0, 0, 0, 0]);
        assert_eq!(&m[24..28], &[0, 0, 0, 3]);
        assert_eq!(&m[32..36], &[0xFF; 4]);
        assert_eq!(&m[40..48], &[0; 8]);
        assert_eq!(&m[48..], &[1, 2, 3]);
        let stall = ret_submit(6, EPIPE, 0, &[]);
        assert_eq!(&stall[20..24], &(-32i32).to_be_bytes());
    }

    #[test]
    fn ret_unlink_layout() {
        let m = ret_unlink(8, ECONNRESET);
        assert_eq!(m.len(), 48);
        assert_eq!(&m[0..4], &[0, 0, 0, 4]);
        assert_eq!(&m[4..8], &[0, 0, 0, 8]);
        assert_eq!(&m[20..24], &[0xFF, 0xFF, 0xFF, 0x98]);
        assert!(m[24..].iter().all(|&b| b == 0));
    }
}
