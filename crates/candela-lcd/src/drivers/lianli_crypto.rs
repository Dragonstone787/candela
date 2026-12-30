//! Encrypted command headers for Lian Li's USB-bulk screens (VID 0x1CBE: HydroShift II
//! LCD and OLED Curve, Lancool 207 Digital, Universal Screen, Vision 9.2", TL Flex and
//! SL Infinity Flex LCD, the screens of the SL V3 and TL V2 LCD fans).
//!
//! Ported from lian-li-linux (<https://github.com/sgtaziz/lian-li-linux>, commit
//! 09b7ffecc8): `crates/lianli-devices/src/crypto.rs` (Copyright (c) 2026 sgtaziz, MIT
//! licence, see the NOTICE file of this crate).
//!
//! Every command starts with a 512-byte header, in one of two forms:
//! - the screens' own (WinUSB) form: a 500-byte plaintext
//!   `[cmd, 0, 0x1A, 0x6D, timestamp u32 LE, params...]` encrypted with DES-CBC (key
//!   and IV `"slv3tuzx"`, PKCS#7 padding, 504 bytes), six zero bytes, and the trailer
//!   `A1 1A` ([`PacketBuilder::header`]);
//! - the older form the LCD fans take: the same layout as a 504-byte plaintext, whose
//!   PKCS#7 padding makes the whole 512 bytes ([`PacketBuilder::legacy_header`]).
//!
//! Payloads (JPEG, PNG) follow the header in the same transfer.

use crate::clock::Clock;
use cbc::cipher::{BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};
use std::sync::Arc;
use std::time::Instant;

const DES_KEY: [u8; 8] = *b"slv3tuzx";
type DesCbcEnc = cbc::Encryptor<des::Des>;

/// Length of every command header.
pub const HEADER_LEN: usize = 512;
const PLAINTEXT_LEN: usize = 500;
const MAX_PARAMS: usize = PLAINTEXT_LEN - 8;
/// The older form's plaintext, which its padding brings to [`HEADER_LEN`].
const LEGACY_PLAINTEXT_LEN: usize = 504;
const MAX_LEGACY_PARAMS: usize = LEGACY_PLAINTEXT_LEN - 8;

pub const CMD_GET_VER: u8 = 0x0A;
pub const CMD_BRIGHTNESS: u8 = 0x0E;
pub const CMD_FRAME_RATE: u8 = 0x0F;
pub const CMD_GET_H264_BLOCK: u8 = 0x11;
pub const CMD_WARN_SWITCH: u8 = 0x2E;
pub const CMD_SET_CLOCK: u8 = 0x33;
pub const CMD_STOP_CLOCK: u8 = 0x34;
pub const CMD_PUSH_JPG: u8 = 0x65;
pub const CMD_PUSH_PNG: u8 = 0x66;
pub const CMD_CLEAR_PNG: u8 = 0x67;
pub const CMD_HIDE_SHOW_FRAMES: u8 = 0x68;
pub const CMD_QUERY_BLOCK: u8 = 0x7A;
pub const CMD_STOP_PLAY: u8 = 0x7B;
/// Replies to these commands of the HydroShift II cooling channel carry no buffer level.
pub const CMD_GET_H2_PARAMS: u8 = 0xFA;
pub const CMD_SYNC_PUMP_FAN: u8 = 0xFB;
pub const CMD_PUSH_RGB_DATA: u8 = 0xFC;

/// Builds encrypted headers with strictly increasing timestamps (milliseconds
/// since the builder was created).
pub struct PacketBuilder {
    clock: Arc<dyn Clock>,
    start: Instant,
    last_timestamp: u32,
}

impl PacketBuilder {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        let start = clock.now();
        Self {
            clock,
            start,
            last_timestamp: 0,
        }
    }

    fn timestamp(&mut self) -> u32 {
        let raw = self.clock.now().duration_since(self.start).as_millis() as u32;
        let ts = if raw <= self.last_timestamp {
            self.last_timestamp + 1
        } else {
            raw
        };
        self.last_timestamp = ts;
        ts
    }

    /// The 512-byte header for `command` with raw parameter bytes.
    pub fn header(&mut self, command: u8, params: &[u8]) -> Vec<u8> {
        let mut buf = vec![0u8; PLAINTEXT_LEN + 8];
        buf[0] = command;
        buf[2] = 0x1A;
        buf[3] = 0x6D;
        let ts = self.timestamp();
        buf[4..8].copy_from_slice(&ts.to_le_bytes());
        let n = params.len().min(MAX_PARAMS);
        buf[8..8 + n].copy_from_slice(&params[..n]);
        let encrypted = DesCbcEnc::new(&DES_KEY.into(), &DES_KEY.into())
            .encrypt_padded::<Pkcs7>(&mut buf, PLAINTEXT_LEN)
            .expect("buffer has room for one padding block");
        let mut out = vec![0u8; HEADER_LEN];
        out[..encrypted.len()].copy_from_slice(encrypted);
        out[510] = 0xA1;
        out[511] = 0x1A;
        out
    }

    pub fn get_ver(&mut self) -> Vec<u8> {
        self.header(CMD_GET_VER, &[])
    }

    pub fn brightness(&mut self, percent: u8) -> Vec<u8> {
        self.header(CMD_BRIGHTNESS, &[percent.min(100)])
    }

    pub fn frame_rate(&mut self, fps: u8) -> Vec<u8> {
        self.header(CMD_FRAME_RATE, &[fps])
    }

    pub fn get_h264_block(&mut self) -> Vec<u8> {
        self.header(CMD_GET_H264_BLOCK, &[])
    }

    pub fn warn_switch(&mut self, open: bool) -> Vec<u8> {
        self.header(CMD_WARN_SWITCH, &[u8::from(open)])
    }

    /// Sets the panel clock. `civil` is `(year, month, day, hour, minute, second)`.
    pub fn sync_clock(&mut self, civil: (u16, u8, u8, u8, u8, u8), mode: u8) -> Vec<u8> {
        let (y, mo, d, h, mi, s) = civil;
        let [yh, yl] = y.to_be_bytes();
        self.header(CMD_SET_CLOCK, &[yh, yl, mo, d, h, mi, s, mode])
    }

    pub fn stop_clock(&mut self) -> Vec<u8> {
        self.header(CMD_STOP_CLOCK, &[0])
    }

    pub fn push_jpg(&mut self, len: usize) -> Vec<u8> {
        self.header(CMD_PUSH_JPG, &(len as u32).to_be_bytes())
    }

    pub fn push_png(&mut self, len: usize) -> Vec<u8> {
        self.header(CMD_PUSH_PNG, &(len as u32).to_be_bytes())
    }

    pub fn clear_png(&mut self) -> Vec<u8> {
        self.header(CMD_CLEAR_PNG, &[])
    }

    pub fn hide_show_frames_none(&mut self) -> Vec<u8> {
        self.header(CMD_HIDE_SHOW_FRAMES, &[0u8; 32])
    }

    pub fn query_block(&mut self) -> Vec<u8> {
        self.header(CMD_QUERY_BLOCK, &[])
    }

    pub fn stop_play(&mut self) -> Vec<u8> {
        self.header(CMD_STOP_PLAY, &[])
    }

    /// The third layer of the TL Flex and SL Infinity Flex LCD: a PNG of `len` bytes
    /// at (`x`, `y`), on the command byte that clears the PNG layer elsewhere.
    pub fn flex_layer(&mut self, len: usize, x: u16, y: u16) -> Vec<u8> {
        let mut params = [0u8; 8];
        params[..4].copy_from_slice(&(len as u32).to_be_bytes());
        params[4..6].copy_from_slice(&x.to_be_bytes());
        params[6..].copy_from_slice(&y.to_be_bytes());
        self.header(CMD_CLEAR_PNG, &params)
    }

    /// The HydroShift II's telemetry: coolant temperature, pump and fan speeds.
    pub fn get_h2_params(&mut self) -> Vec<u8> {
        self.header(CMD_GET_H2_PARAMS, &[])
    }

    /// The HydroShift II's pump and three fan speeds in one command: the pump as the
    /// PWM value of its speed tables, the fans as 0-255, then a CRC-16 of the first
    /// twelve bytes.
    pub fn sync_pump_fan(&mut self, pump_pwm: u16, fans: [u8; 3]) -> Vec<u8> {
        self.header(CMD_SYNC_PUMP_FAN, &sync_pump_fan_params(pump_pwm, fans))
    }

    /// The older 512-byte header the LCD fans take (see the module docs).
    pub fn legacy_header(&mut self, command: u8, params: &[u8]) -> Vec<u8> {
        let mut buf = vec![0u8; HEADER_LEN];
        buf[0] = command;
        buf[2] = 0x1A;
        buf[3] = 0x6D;
        let ts = self.timestamp();
        buf[4..8].copy_from_slice(&ts.to_le_bytes());
        let n = params.len().min(MAX_LEGACY_PARAMS);
        buf[8..8 + n].copy_from_slice(&params[..n]);
        DesCbcEnc::new(&DES_KEY.into(), &DES_KEY.into())
            .encrypt_padded::<Pkcs7>(&mut buf, LEGACY_PLAINTEXT_LEN)
            .expect("buffer has room for one padding block")
            .to_vec()
    }

    pub fn legacy_get_ver(&mut self) -> Vec<u8> {
        self.legacy_header(CMD_GET_VER, &[])
    }

    pub fn legacy_frame_rate(&mut self, fps: u8) -> Vec<u8> {
        self.legacy_header(CMD_FRAME_RATE, &[fps])
    }

    pub fn legacy_brightness(&mut self, level: u8) -> Vec<u8> {
        self.legacy_header(CMD_BRIGHTNESS, &[level.min(100)])
    }

    pub fn legacy_push_jpg(&mut self, len: usize) -> Vec<u8> {
        self.legacy_header(CMD_PUSH_JPG, &(len as u32).to_be_bytes())
    }
}

/// SyncPumpFan's parameters: `FF 0F A2 00`, the pump PWM (big endian), the three fan
/// bytes, three zeros, and the CRC-16 of those twelve bytes (big endian).
pub fn sync_pump_fan_params(pump_pwm: u16, fans: [u8; 3]) -> [u8; 14] {
    let mut p = [0u8; 14];
    p[..4].copy_from_slice(&[0xFF, 0x0F, 0xA2, 0x00]);
    p[4..6].copy_from_slice(&pump_pwm.to_be_bytes());
    p[6..9].copy_from_slice(&fans);
    let crc = crc16_ccitt(&p[..12]);
    p[12..].copy_from_slice(&crc.to_be_bytes());
    p
}

/// CRC-16/CCITT as SyncPumpFan uses it: polynomial 0x1021, initial value 0, no
/// reflection, no final XOR (also known as CRC-16/XMODEM).
pub fn crc16_ccitt(data: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Decrypts a header back to its 500-byte plaintext (the allow-list, tests).
pub fn decrypt_header(header: &[u8]) -> Option<Vec<u8>> {
    use cbc::cipher::BlockModeDecrypt;
    if header.len() != HEADER_LEN || header[510..] != [0xA1, 0x1A] {
        return None;
    }
    let mut buf = header[..504].to_vec();
    let plain = cbc::Decryptor::<des::Des>::new(&DES_KEY.into(), &DES_KEY.into())
        .decrypt_padded::<Pkcs7>(&mut buf)
        .ok()?;
    Some(plain.to_vec())
}

/// Decrypts an older-form header (the first 512 bytes of `packet`) back to its
/// 504-byte plaintext (the allow-list, tests).
pub fn decrypt_legacy_header(packet: &[u8]) -> Option<Vec<u8>> {
    use cbc::cipher::BlockModeDecrypt;
    let mut buf = packet.get(..HEADER_LEN)?.to_vec();
    let plain = cbc::Decryptor::<des::Des>::new(&DES_KEY.into(), &DES_KEY.into())
        .decrypt_padded::<Pkcs7>(&mut buf)
        .ok()?;
    (plain.len() == LEGACY_PLAINTEXT_LEN).then(|| plain.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::mock::MockBus;
    use std::time::Duration;

    #[test]
    fn header_layout_and_round_trip() {
        let bus = MockBus::new();
        let clock = bus.clock();
        let mut b = PacketBuilder::new(clock.clone());
        clock.sleep(Duration::from_millis(1234));
        let h = b.push_jpg(0x0001_2345);
        assert_eq!(h.len(), 512);
        assert_eq!(&h[504..], &[0, 0, 0, 0, 0, 0, 0xA1, 0x1A]);
        let plain = decrypt_header(&h).unwrap();
        assert_eq!(plain.len(), 500);
        assert_eq!(&plain[..4], &[0x65, 0, 0x1A, 0x6D]);
        assert_eq!(u32::from_le_bytes(plain[4..8].try_into().unwrap()), 1234);
        assert_eq!(&plain[8..12], &[0x00, 0x01, 0x23, 0x45]);
        assert!(plain[12..].iter().all(|&x| x == 0));
    }

    #[test]
    fn timestamps_strictly_increase() {
        let bus = MockBus::new();
        let mut b = PacketBuilder::new(bus.clock());
        let ts = |h: &[u8]| {
            let p = decrypt_header(h).unwrap();
            u32::from_le_bytes(p[4..8].try_into().unwrap())
        };
        let a = ts(&b.get_ver());
        let c = ts(&b.get_ver());
        let d = ts(&b.stop_play());
        assert!(a < c && c < d);
    }

    #[test]
    fn known_ciphertext() {
        // A GetVer header at timestamp 1, checked against `openssl enc -des-cbc -K
        // 736c763374757a78 -iv 736c763374757a78` of the same 500-byte plaintext.
        let bus = MockBus::new();
        let mut b = PacketBuilder::new(bus.clock());
        let h1 = b.get_ver();
        assert_eq!(
            &h1[..16],
            &[
                0xf1, 0x32, 0xa5, 0xd4, 0xe3, 0xcf, 0xf8, 0x57, 0x48, 0xb8, 0x2a, 0xaa, 0xca,
                0xc6, 0x8f, 0x8a
            ]
        );
        assert_eq!(&h1[496..504], &[0xb1, 0x3e, 0xc4, 0x2b, 0xb4, 0x83, 0x67, 0x04]);
        let mut b2 = PacketBuilder::new(bus.clock());
        assert_eq!(h1, b2.get_ver());
        let plain = decrypt_header(&h1).unwrap();
        assert_eq!(&plain[..8], &[0x0A, 0, 0x1A, 0x6D, 1, 0, 0, 0]);
    }

    #[test]
    fn clock_and_brightness_params() {
        let bus = MockBus::new();
        let mut b = PacketBuilder::new(bus.clock());
        let p = decrypt_header(&b.sync_clock((2026, 12, 7, 21, 5, 9), 2)).unwrap();
        assert_eq!(&p[8..16], &[0x07, 0xEA, 12, 7, 21, 5, 9, 2]);
        let p = decrypt_header(&b.brightness(150)).unwrap();
        assert_eq!((p[0], p[8]), (CMD_BRIGHTNESS, 100));
        let p = decrypt_header(&b.hide_show_frames_none()).unwrap();
        assert_eq!(p[0], CMD_HIDE_SHOW_FRAMES);
    }

    #[test]
    fn crc16_known_vectors() {
        // CRC-16/XMODEM of "123456789", and lian-li-linux's table entry for 0x01.
        assert_eq!(crc16_ccitt(b"123456789"), 0x31C3);
        assert_eq!(crc16_ccitt(&[0x01]), 0x1021);
        assert_eq!(crc16_ccitt(&[]), 0);
    }

    #[test]
    fn cooling_and_layer_params() {
        let bus = MockBus::new();
        let mut b = PacketBuilder::new(bus.clock());
        let p = decrypt_header(&b.sync_pump_fan(0x0123, [10, 20, 255])).unwrap();
        assert_eq!(p[0], CMD_SYNC_PUMP_FAN);
        assert_eq!(&p[8..20], &[0xFF, 0x0F, 0xA2, 0, 0x01, 0x23, 10, 20, 255, 0, 0, 0]);
        let crc = crc16_ccitt(&p[8..20]).to_be_bytes();
        assert_eq!(&p[20..22], &crc);
        assert!(p[22..].iter().all(|&x| x == 0));
        let p = decrypt_header(&b.flex_layer(0x0304, 0, 0)).unwrap();
        assert_eq!((p[0], &p[8..16]), (CMD_CLEAR_PNG, &[0, 0, 3, 4, 0, 0, 0, 0][..]));
        assert_eq!(decrypt_header(&b.get_h2_params()).unwrap()[0], CMD_GET_H2_PARAMS);
    }

    #[test]
    fn legacy_headers_fill_512_bytes_with_their_padding() {
        let bus = MockBus::new();
        let clock = bus.clock();
        let mut b = PacketBuilder::new(clock.clone());
        clock.sleep(Duration::from_millis(7));
        let h = b.legacy_push_jpg(0x0001_0203);
        assert_eq!(h.len(), 512);
        let plain = decrypt_legacy_header(&h).unwrap();
        assert_eq!(plain.len(), 504);
        assert_eq!(&plain[..12], &[0x65, 0, 0x1A, 0x6D, 7, 0, 0, 0, 0, 1, 2, 3]);
        assert!(plain[12..].iter().all(|&x| x == 0));
        // Brightness is capped at 100.
        assert_eq!(decrypt_legacy_header(&b.legacy_brightness(130)).unwrap()[8], 100);
        // The two forms don't pass for each other.
        assert!(decrypt_header(&h).is_none());
        assert!(decrypt_legacy_header(&b.get_ver()).is_none());
    }
}
