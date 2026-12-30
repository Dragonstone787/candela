//! The Seiren V3 Chroma against `docs/protocols/razer-2.md` 16.2: its golden packet
//! byte for byte, and that nothing but the frame can go out.

use super::seiren::{LEDS, NAME, PID, REPORT_LEN, Seiren, allowed, frame};
use super::*;
use crate::hid_util::MockIo;

const RED: Rgb = Rgb::new(0xFF, 0, 0);

fn device() -> (Seiren<MockIo>, MockIo) {
    let io = MockIo::new();
    let meta = Meta {
        pid: PID,
        id: "test".into(),
        location: "test".into(),
        serial: None,
    };
    (Seiren::new(io.clone(), meta), io)
}

/// Section 16.2's golden packet: all ten LEDs red.
fn golden() -> Vec<u8> {
    let mut r = vec![
        0x07, 0x00, 0x1F, 0x00, 0x00, 0x00, 0x23, 0x0F, 0x03, 0x00, 0x00, 0x00, 0x00, 0x09,
    ];
    for _ in 0..10 {
        r.extend([0xFF, 0x00, 0x00]);
    }
    r.resize(63, 0x00);
    r.extend([0x39, 0x00]);
    r
}

#[test]
fn golden_16_2_and_nothing_else_from_start_to_stop() {
    let (mut dev, io) = device();
    assert_eq!(dev.info().name, "Razer Seiren V3 Chroma");
    dev.start().unwrap();
    dev.keepalive().unwrap();
    assert!(io.features().is_empty());
    dev.write_frame(&[RED; LEDS]).unwrap();
    dev.keepalive().unwrap();
    dev.stop().unwrap();
    assert_eq!(golden().len(), REPORT_LEN);
    assert_eq!(io.features(), [golden(), golden()]);
    assert!(io.writes().is_empty());
    assert!(dev.write_frame(&[RED; 9]).is_err());
}

#[test]
fn the_lower_front_is_shown_from_left_to_right() {
    let (mut dev, io) = device();
    let zones: Vec<_> = dev.zones().iter().map(|z| z.led_count).collect();
    assert_eq!(zones, [4, 2, 4]);
    let mut colors = [Rgb::BLACK; LEDS];
    colors[0] = RED;
    colors[9] = RED;
    dev.write_frame(&colors).unwrap();
    let sent = &io.features()[0];
    // The leftmost LED of the front is column 3, the rightmost of the top column 9.
    assert_eq!(sent[14 + 3 * 3], 0xFF);
    assert_eq!(sent[14 + 3 * 9], 0xFF);
    assert_eq!(sent[14..14 + 30].iter().filter(|&&b| b != 0).count(), 2);
}

#[test]
fn only_the_frame_passes() {
    let good = frame(&[RED; LEDS]);
    assert!(allowed(&good).is_ok());
    // Every header byte, each with a right checksum: other report ids, commands,
    // sizes, rows, columns and a first argument that would mean saving.
    for at in 0..14 {
        for value in 0..=0xFFu8 {
            if value == good[at] {
                continue;
            }
            let mut r = good;
            r[at] = value;
            r[63] = r[1..63].iter().fold(0, |x, b| x ^ b);
            assert!(allowed(&r).is_err(), "byte {at} = {value:02X}");
        }
    }
    let mut past = good;
    past[50] = 1;
    past[63] ^= 1;
    assert!(allowed(&past).is_err());
    let mut sum = good;
    sum[63] ^= 1;
    assert!(allowed(&sum).is_err());
    assert!(allowed(&good[..64]).is_err());
}

#[test]
fn it_is_listed_once_and_nowhere_else() {
    let listed: Vec<_> = SUPPORTED.iter().filter(|e| e.pid == Some(PID)).collect();
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].name, listed[0].interface), (NAME, Some(3)));
    assert!(models::find(PID).is_none() && kraken::find(PID).is_none());
    // The larger sibling and the soundbar whose form isn't clear stay out, with the
    // formats section 16.6 names.
    for pid in [
        0x058E, 0x0548, 0x059F, 0x0526, 0x051C, 0x051A, 0x053E, 0x055E,
    ] {
        assert!(
            SUPPORTED.iter().all(|e| e.pid != Some(pid)),
            "1532:{pid:04x}"
        );
    }
}
