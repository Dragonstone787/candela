//! The Razer driver against `docs/protocols/razer.md` and, for the laptops,
//! speakers and accessories on the 90-byte report, `docs/protocols/razer-2.md`
//! (the tests near the end, `R2_` packets): every golden packet of section 13 byte
//! for byte, the allow-list (sections 6 and 11), the LED layouts (section 9), reply
//! matching and retries (section 5), the limits (section 8) and the sequences
//! (section 7). No real device is opened: [`Bench`] is a scripted device on
//! [`MockIo`] that also checks every report against the allow-list. The Kraken
//! headsets' own formats are tested in `kraken_tests.rs`.

use super::layout::{Board, Layout};
use super::models::MODELS;
use super::protocol::{
    ARGB_REPORT_LEN, DEVICE_MODE_PIDS, EFFECT_LAST, Effect, MODE_DRIVER, MODE_NORMAL, Paired,
    REPORT_LEN, TID_1F, TID_3F, TID_9F, TID_FF, allowed, allowed_argb, checksum, status,
};
use super::*;
use crate::hid_util::MockIo;
use candela_core::ZoneLayout;
use candela_core::chroma::razer_key;
use std::collections::HashSet;

mod additions;

// Section 13, as the description prints them.
const G1: &str = "
00: 00 00 1F 00 00 00 47 0F 03 00 00 02 00 15 00 00
16: 00 00 00 00 FF 00 00 00 FF 00 00 00 FF 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 A3 00
";
const G2: &str = "
00: 00 00 1F 00 00 00 0C 0F 02 00 00 08 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 09 00
";
const G3: &str = "
00: 00 00 3F 00 00 00 46 03 0B FF 00 00 15 00 00 00
16: FF FF FF 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 FF 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 A4 00
";
const G4: &str = "
00: 00 00 3F 00 00 00 02 03 0A 05 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 0E 00
";
const G5: &str = "
00: 00 00 1F 00 00 00 26 0F 03 00 00 00 00 0A FF 00
16: 00 00 FF 00 00 00 FF 00 00 FF 00 00 FF 00 00 FF
32: 00 00 FF 00 00 FF 00 00 FF 00 00 FF 00 00 FF 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 DF 00
";
const G6: &str = "
00: 00 00 3F 00 00 00 3E 0F 03 00 00 00 00 12 00 80
16: FF 00 80 FF 00 80 FF 00 80 FF 00 80 FF 00 80 FF
32: 00 80 FF 00 80 FF 00 80 FF 00 80 FF 00 80 FF 00
48: 80 FF 00 80 FF 00 80 FF 00 80 FF 00 80 FF 00 80
64: FF 00 80 FF 00 80 FF 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 5F 00
";
const G7: &str = "
00: 00 00 FF 00 00 00 1D 0F 03 00 00 00 00 07 FF 40
16: 00 FF 40 00 FF 40 00 FF 40 00 FF 40 00 FF 40 00
32: FF 40 00 FF 40 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 16 00
";
const G8: &str = "
00: 00 00 1F 00 00 00 02 07 80 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 85 00
";
const G8_REPLY: &str = "
00: 00 02 1F 00 00 00 02 07 80 00 B4 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 31 00
";
const G9: &str = "
00: 00 00 1F 00 00 00 02 07 84 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 81 00
";
const G9_REPLY: &str = "
00: 00 02 1F 00 00 00 02 07 84 00 01 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 80 00
";
const G10: &str = "
00: 00 00 1F 00 00 00 02 00 81 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 83 00
";
const G10_REPLY: &str = "
00: 00 02 1F 00 00 00 02 00 81 01 02 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 80 00
";
const G11: &str = "
00: 00 00 1F 00 00 00 01 05 84 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 80 00
";
const G12: &str = "
00: 00 00 1F 00 00 00 0C 0F 82 01 05 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 85 00
";
const G13: &str = "
00: 00 00 1F 00 00 00 03 0F 84 01 05 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 8C 00
";
const G13_REPLY: &str = "
00: 00 02 1F 00 00 00 03 0F 84 01 05 B4 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 38 00
";
const G14_STATIC: &str = "
00: 00 00 1F 00 00 00 09 0F 02 00 05 01 00 00 01 FF
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 FE 00
";
const G14_SPECTRUM: &str = "
00: 00 00 1F 00 00 00 06 0F 02 00 05 03 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 0D 00
";
const G15: &str = "
00: 00 00 1F 00 00 00 03 0F 04 00 05 B4 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 B9 00
";
const G16_READ: &str = "
00: 00 00 3F 00 00 00 02 00 84 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 86 00
";
const G16_REPLY: &str = "
00: 00 02 3F 00 00 00 02 00 84 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 86 00
";
const G16_DRIVER: &str = "
00: 00 00 3F 00 00 00 02 00 04 03 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 05 00
";
const G16_NORMAL: &str = "
00: 00 00 3F 00 00 00 02 00 04 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 06 00
";
const G17: &str = "
00: 00 00 1F 00 00 00 50 00 BF 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 EF 00
";
const G17_REPLY: &str = "
00: 00 02 1F 00 00 00 50 00 BF 02 01 00 AB 00 FF FF
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 47 00
";
const G18: &str = "
00: 00 00 1F 00 00 00 50 0F 80 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 DF 00
";
const G19: &str = "
00: 00 00 1F 00 00 00 02 00 86 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 84 00
";
const G19_REPLY: &str = "
00: 00 02 1F 00 00 00 02 00 86 06 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 82 00
";
const G20: &str = "
000: 00 04 00 00 00 03 FF 00 00 00 FF 00 00 00 FF FF
016: FF FF 00 00 00 00 00 00 00 00 00 00 00 00 00 00
";
const G21: &str = "
00: 00 00 1F 00 00 00 0D 0F 88 06 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 8C 00
";

const RED: Rgb = Rgb::new(0xFF, 0, 0);
const GREEN: Rgb = Rgb::new(0, 0xFF, 0);
const BLUE: Rgb = Rgb::new(0, 0, 0xFF);
const WHITE: Rgb = Rgb::new(0xFF, 0xFF, 0xFF);

/// No pauses: the scripted device answers at once.
const QUICK: Timing = Timing {
    gap: Duration::ZERO,
    before_show: Duration::ZERO,
    poll: Duration::ZERO,
    retry: Duration::ZERO,
    reply_waits: false,
};

/// A dump of section 13 as bytes.
fn golden(dump: &str) -> Vec<u8> {
    dump.lines()
        .filter_map(|line| line.split_once(':'))
        .flat_map(|(_, bytes)| {
            bytes
                .split_whitespace()
                .map(|b| u8::from_str_radix(b, 16).unwrap())
        })
        .collect()
}

/// A dump that shows only the first bytes of a longer buffer (G20); the rest is 00.
fn padded(dump: &str, len: usize) -> Vec<u8> {
    let mut bytes = golden(dump);
    bytes.resize(len, 0);
    bytes
}

/// A dump with another transaction id, which the checksum doesn't cover (section 5).
fn with_tid(dump: &str, tid: u8) -> Vec<u8> {
    let mut bytes = golden(dump);
    bytes[2] = tid;
    bytes
}

fn cmd_of(report: &[u8]) -> Cmd {
    Cmd::new(report[7], report[8])
}

fn cmds(sent: &[Vec<u8>]) -> Vec<Cmd> {
    sent.iter().map(|r| cmd_of(r)).collect()
}

fn count(sent: &[Vec<u8>], cmd: Cmd) -> usize {
    sent.iter().filter(|r| cmd_of(r) == cmd).count()
}

/// A well-formed report of any command: header 00, the checksum right.
fn raw(tid: u8, cmd: Cmd, size: u8, args: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; REPORT_LEN];
    r[2] = tid;
    r[6] = size;
    r[7] = cmd.class;
    r[8] = cmd.id;
    r[9..9 + args.len()].copy_from_slice(args);
    r[89] = checksum(&r);
    r
}

fn args80(a: &[u8]) -> [u8; 80] {
    let mut args = [0u8; 80];
    args[..a.len()].copy_from_slice(a);
    args
}

/// The device's reply to `sent`: its transaction id, command and data size, status
/// `status`, and `args` (the request's own when empty).
fn reply(sent: &[u8], status: u8, args: &[u8]) -> Vec<u8> {
    let mut r = sent.to_vec();
    r[1] = status;
    if !args.is_empty() {
        r[9..89].fill(0);
        r[9..9 + args.len()].copy_from_slice(args);
    }
    r[89] = checksum(&r);
    r
}

/// A device that answers everything with status 02 and the request's arguments.
fn echo(sent: &[u8]) -> Vec<Vec<u8>> {
    vec![reply(sent, status::OK, &[])]
}

/// [`echo`], with 16 LEDs on the ARGB controller's first channel.
fn any_device(sent: &[u8]) -> Vec<Vec<u8>> {
    match cmd_of(sent) {
        Cmd::ARGB_SIZES => vec![reply(sent, status::OK, &[0x06, 0x01, 0x10])],
        _ => echo(sent),
    }
}

/// A device that answers every request with `status`.
fn always(status: u8) -> impl FnMut(&[u8]) -> Vec<Vec<u8>> + Send + 'static {
    move |sent: &[u8]| vec![reply(sent, status, &[])]
}

/// A region-list reply: one 5-byte record per region.
fn regions_reply(sent: &[u8], records: &[[u8; 5]]) -> Vec<Vec<u8>> {
    let args: Vec<u8> = records.iter().flatten().copied().collect();
    vec![reply(sent, status::OK, &args)]
}

type Script = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;

/// A scripted Razer device on a [`MockIo`]. Every report that reaches it must pass
/// the allow-list, or the test fails there and then; it is logged, and the
/// script's answers to it replace whatever wasn't read.
#[derive(Clone)]
struct Bench {
    mock: MockIo,
    permits: Permits,
    script: Arc<Mutex<Script>>,
    reads: Arc<Mutex<usize>>,
}

impl Bench {
    fn new(permits: Permits, script: impl FnMut(&[u8]) -> Vec<Vec<u8>> + Send + 'static) -> Self {
        Self {
            mock: MockIo::new(),
            permits,
            script: Arc::new(Mutex::new(Box::new(script))),
            reads: Arc::default(),
        }
    }

    /// Every report sent, in order.
    fn sent(&self) -> Vec<Vec<u8>> {
        self.mock.features()
    }

    /// The get-feature requests so far.
    fn reads(&self) -> usize {
        *self.reads.lock().unwrap()
    }

    fn clear(&self) {
        self.mock.clear();
        *self.reads.lock().unwrap() = 0;
    }

    /// Answers with `script` from now on.
    fn answer(&self, script: impl FnMut(&[u8]) -> Vec<Vec<u8>> + Send + 'static) {
        *self.script.lock().unwrap() = Box::new(script);
    }
}

impl HidIo for Bench {
    fn write(&mut self, _: &[u8]) -> DeviceResult<usize> {
        panic!("the Razer driver sends feature reports only");
    }

    fn read_timeout(&mut self, _: &mut [u8], _: i32) -> DeviceResult<usize> {
        panic!("the Razer driver reads feature reports only");
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        let colours = data.len() == ARGB_REPORT_LEN;
        let check = if colours {
            allowed_argb(data)
        } else {
            allowed(data, self.permits)
        };
        if let Err(why) = check {
            panic!("a report outside the allow-list reached the device ({why}): {data:02X?}");
        }
        self.mock.send_feature_report(data)?;
        if !colours {
            let replies = {
                let mut script = self.script.lock().unwrap();
                (*script)(data)
            };
            let mut queue = self.mock.feature_replies.lock().unwrap();
            queue.clear();
            queue.extend(replies);
        }
        Ok(())
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        *self.reads.lock().unwrap() += 1;
        self.mock.get_feature_report(buf)
    }
}

/// A Razer device opened on [`Bench`]es, with a clock the test moves.
struct Rig {
    dev: Razer<Bench>,
    io: Bench,
    colours: Option<Bench>,
    notes: Vec<String>,
    now: Arc<Mutex<Instant>>,
}

impl Rig {
    fn sent(&self) -> Vec<Vec<u8>> {
        self.io.sent()
    }

    fn clear(&self) {
        self.io.clear();
        if let Some(c) = &self.colours {
            c.clear();
        }
    }

    fn later(&self, by: Duration) {
        *self.now.lock().unwrap() += by;
    }

    fn blank(&self) -> Vec<Rgb> {
        vec![Rgb::BLACK; self.dev.total_leds()]
    }

    /// Where the LED called `name` is in a frame.
    fn led(&self, name: &str) -> usize {
        let mut first = 0;
        for z in self.dev.zones() {
            if let Some(i) = z.led_names.iter().position(|n| n == name) {
                return first + i;
            }
            first += z.led_count;
        }
        panic!("no LED called {name}");
    }

    fn zone_names(&self) -> Vec<&str> {
        self.dev.zones().iter().map(|z| z.name.as_str()).collect()
    }
}

/// Opens product `pid` on a scripted device.
fn connect(
    pid: u16,
    script: impl FnMut(&[u8]) -> Vec<Vec<u8>> + Send + 'static,
) -> DeviceResult<Rig> {
    connect_as(pid, pid, script)
}

/// Opens the device with USB id `pid` as product `like`, as a device rule does.
fn connect_as(
    pid: u16,
    like: u16,
    script: impl FnMut(&[u8]) -> Vec<Vec<u8>> + Send + 'static,
) -> DeviceResult<Rig> {
    let model = models::find(like).expect("a product of section 2");
    let io = Bench::new(Permits::for_pid(pid), script);
    let colours = model
        .is_argb()
        .then(|| Bench::new(Permits::default(), |_: &[u8]| Vec::new()));
    let now = Arc::new(Mutex::new(Instant::now()));
    let meta = Meta {
        pid,
        id: format!("{DRIVER}:1532:{pid:04x}:test"),
        location: "test".into(),
        serial: None,
    };
    let (dev, notes) = Razer::connect(
        Port::new(io.clone(), Guard::none(), QUICK),
        colours.clone().map(|c| Port::new(c, Guard::none(), QUICK)),
        model,
        meta,
        Clock(Some(now.clone())),
    )?;
    Ok(Rig {
        dev,
        io,
        colours,
        notes,
        now,
    })
}

/// A port on a scripted device, and the device.
fn scripted_port(
    script: impl FnMut(&[u8]) -> Vec<Vec<u8>> + Send + 'static,
) -> (Port<Bench>, Bench) {
    let bench = Bench::new(Permits::default(), script);
    (Port::new(bench.clone(), Guard::none(), QUICK), bench)
}

fn route(wireless: bool) -> Route {
    Route {
        permits: Permits::default(),
        wait: Duration::ZERO,
        wireless,
    }
}

// Section 13: the golden packets.

#[test]
fn g1_g2_extended_keyboard_row_and_show_frame() {
    let mut rig = connect(0x025E, echo).unwrap();
    rig.dev.start().unwrap();
    let mut colors = rig.blank();
    colors[rig.led("Q")] = RED;
    colors[rig.led("W")] = GREEN;
    colors[rig.led("E")] = BLUE;
    rig.clear();
    rig.dev.write_frame(&colors).unwrap();
    let sent = rig.sent();
    assert_eq!(sent.len(), 7, "six rows, then the show-frame command");
    assert_eq!(sent[2], golden(G1));
    assert_eq!(sent[6], golden(G2));
    assert_eq!(
        rig.io.reads(),
        0,
        "replies to frames aren't read on a cable"
    );
}

#[test]
fn g2_with_transaction_id_3f_keeps_its_checksum() {
    let g = with_tid(G2, TID_3F);
    assert_eq!(protocol::show_frame(TID_3F).report().to_vec(), g);
    assert_eq!(g[89], 0x09);
}

#[test]
fn g3_g4_standard_set_row_and_show_frame() {
    let mut rig = connect(0x0221, echo).unwrap();
    rig.clear();
    rig.dev.start().unwrap();
    assert!(
        rig.sent().is_empty(),
        "the standard set reads nothing at start"
    );
    let mut colors = rig.blank();
    colors[rig.led("Esc")] = WHITE;
    colors[rig.led("Logo")] = GREEN;
    rig.dev.write_frame(&colors).unwrap();
    let sent = rig.sent();
    assert_eq!(sent.len(), 7);
    assert_eq!(sent[0], golden(G3));
    assert_eq!(sent[6], golden(G4));
}

#[test]
fn g5_mouse_with_named_leds() {
    let mut rig = connect(0x0099, echo).unwrap();
    assert_eq!(rig.zone_names(), ["Logo", "Scroll wheel", "Underglow"]);
    rig.dev.start().unwrap();
    let mut colors = vec![BLUE; 11];
    colors[0] = RED;
    colors[1] = GREEN;
    rig.clear();
    rig.dev.write_frame(&colors).unwrap();
    assert_eq!(rig.sent(), [golden(G5), golden(G2)]);
}

#[test]
fn g6_mousemat_then_g2_with_3f() {
    let mut rig = connect(0x0C04, echo).unwrap();
    rig.dev.start().unwrap();
    rig.clear();
    rig.dev
        .write_frame(&[Rgb::new(0x00, 0x80, 0xFF); 19])
        .unwrap();
    assert_eq!(rig.sent(), [golden(G6), with_tid(G2, TID_3F)]);
}

#[test]
fn g7_g16_dock_in_driver_mode() {
    let mut rig = connect(0x00A4, |s: &[u8]| match cmd_of(s) {
        Cmd::MODE if s[2] == TID_3F => vec![golden(G16_REPLY)],
        _ => echo(s),
    })
    .unwrap();
    rig.clear();
    rig.dev.start().unwrap();
    let start = rig.sent();
    let read = start
        .iter()
        .position(|r| *r == golden(G16_READ))
        .expect("the mode is read");
    let set = start
        .iter()
        .position(|r| *r == golden(G16_DRIVER))
        .expect("driver mode is set");
    assert!(read < set);
    assert_eq!(count(&start, Cmd::SET_MODE), 1);
    rig.clear();
    rig.dev
        .write_frame(&[Rgb::new(0xFF, 0x40, 0x00); 8])
        .unwrap();
    assert_eq!(rig.sent(), [golden(G7), with_tid(G2, TID_FF)]);
    rig.clear();
    rig.dev.stop().unwrap();
    let stop = rig.sent();
    assert_eq!(
        stop[0],
        golden(G16_NORMAL),
        "the device mode goes back first"
    );
    assert_eq!(count(&stop, Cmd::SET_MODE), 1);
}

#[test]
fn g8_g9_battery_and_charging() {
    let rig = connect(0x00AA, |s: &[u8]| match cmd_of(s) {
        Cmd::BATTERY => vec![golden(G8_REPLY)],
        Cmd::CHARGING => vec![golden(G9_REPLY)],
        _ => echo(s),
    })
    .unwrap();
    let sent = rig.sent();
    assert!(sent.contains(&golden(G8)));
    assert!(sent.contains(&golden(G9)));
    assert_eq!(
        rig.dev.battery(),
        Some(Battery {
            percent: 71,
            charging: true
        })
    );
}

#[test]
fn g10_firmware_read_comes_first() {
    let rig = connect(0x025E, |s: &[u8]| match cmd_of(s) {
        Cmd::FIRMWARE => vec![golden(G10_REPLY)],
        _ => echo(s),
    })
    .unwrap();
    assert_eq!(rig.sent()[0], golden(G10));
    assert_eq!(rig.dev.info().firmware.as_deref(), Some("1.2"));
}

#[test]
fn g11_to_g15_saved_lighting_read_and_put_back() {
    let static_red = [0x01, 0x05, 0x01, 0x00, 0x00, 0x01, 0xFF, 0x00, 0x00];
    let mut rig = connect(0x02A7, move |s: &[u8]| match cmd_of(s) {
        Cmd::ACTIVE_PROFILE => vec![reply(s, status::OK, &[0x01])],
        Cmd::SAVED_EFFECT => vec![reply(s, status::OK, &static_red)],
        Cmd::BRIGHTNESS => vec![golden(G13_REPLY)],
        _ => echo(s),
    })
    .unwrap();
    rig.clear();
    rig.dev.start().unwrap();
    let full = protocol::set_brightness(TID_1F, 0x05, 0xFF)
        .report()
        .to_vec();
    assert_eq!(rig.sent(), [golden(G11), golden(G12), golden(G13), full]);
    rig.clear();
    rig.dev.stop().unwrap();
    assert_eq!(rig.sent(), [golden(G14_STATIC), golden(G15)]);
}

#[test]
fn g14_spectrum_put_back() {
    let mut rig = connect(0x025E, |s: &[u8]| match cmd_of(s) {
        Cmd::SAVED_EFFECT => vec![reply(s, status::OK, &[0x01, 0x05, 0x03, 0x00, 0x00, 0x00])],
        Cmd::BRIGHTNESS => vec![golden(G13_REPLY)],
        _ => echo(s),
    })
    .unwrap();
    rig.dev.start().unwrap();
    rig.clear();
    rig.dev.stop().unwrap();
    assert_eq!(rig.sent(), [golden(G14_SPECTRUM), golden(G15)]);
}

#[test]
fn g16_charging_pad_mode_with_3f() {
    let mut rig = connect(0x0F26, |s: &[u8]| match cmd_of(s) {
        Cmd::MODE if s[2] == TID_3F => vec![golden(G16_REPLY)],
        _ => echo(s),
    })
    .unwrap();
    rig.dev.start().unwrap();
    let sent = rig.sent();
    assert!(sent.contains(&golden(G16_READ)) && sent.contains(&golden(G16_DRIVER)));
    rig.clear();
    rig.dev.stop().unwrap();
    assert_eq!(rig.sent()[0], golden(G16_NORMAL));
}

#[test]
fn g17_a_receiver_skips_its_own_entry() {
    let rig = connect(0x00AB, |s: &[u8]| match cmd_of(s) {
        Cmd::PAIRED => vec![golden(G17_REPLY)],
        _ => echo(s),
    })
    .unwrap();
    assert!(rig.sent().contains(&golden(G17)));
    assert_eq!(rig.dev.targets.len(), 1);
    assert_eq!(rig.dev.total_leds(), 13);
}

#[test]
fn g17_a_paired_device_is_lit_through_the_receiver() {
    let mut rig = connect(0x0090, |s: &[u8]| match cmd_of(s) {
        Cmd::PAIRED => vec![golden(G17_REPLY)],
        _ => echo(s),
    })
    .unwrap();
    assert_eq!(rig.dev.targets.len(), 2);
    assert_eq!(
        rig.zone_names(),
        [
            "Scroll wheel",
            "Logo",
            "Side keypad",
            "Basilisk V3 Pro: Logo",
            "Basilisk V3 Pro: Scroll wheel",
            "Basilisk V3 Pro: Underglow"
        ]
    );
    assert!(
        rig.notes
            .iter()
            .any(|n| n.contains("Basilisk V3 Pro is paired"))
    );
    rig.dev.start().unwrap();
    rig.clear();
    rig.dev.write_frame(&[WHITE; 16]).unwrap();
    let sent = rig.sent();
    assert_eq!(
        cmds(&sent),
        [Cmd::FRAME_ROW, Cmd::EFFECT, Cmd::FRAME_ROW, Cmd::EFFECT]
    );
    assert_eq!(sent[2][13], 12, "the Basilisk's row: 13 LEDs");
    assert_eq!(
        rig.io.reads(),
        4,
        "every message's reply is read on a wireless path"
    );
}

#[test]
fn g18_region_list_read_at_open() {
    let rig = connect(0x025E, echo).unwrap();
    assert!(rig.sent().contains(&golden(G18)));
}

#[test]
fn g19_uk_layout_names_iso_keys() {
    let rig = connect(0x025E, |s: &[u8]| match cmd_of(s) {
        Cmd::LAYOUT => vec![golden(G19_REPLY)],
        _ => echo(s),
    })
    .unwrap();
    assert!(rig.sent().contains(&golden(G19)));
    let names = &rig.dev.zones()[0].led_names;
    assert!(names.iter().any(|n| n == "#") && names.iter().any(|n| n == "\\ (ISO)"));
    assert!(!names.iter().any(|n| n == "\\"));
    assert_eq!(
        protocol::layout(TID_FF).report().to_vec(),
        with_tid(G19, TID_FF)
    );
}

#[test]
fn g20_g21_argb_controller() {
    let mut rig = connect(0x0F1F, |s: &[u8]| match cmd_of(s) {
        Cmd::ARGB_SIZES => vec![reply(s, status::OK, &[0x06, 0x01, 0x04])],
        _ => echo(s),
    })
    .unwrap();
    assert!(rig.sent().contains(&golden(G21)));
    assert_eq!(rig.dev.total_leds(), 4);
    rig.clear();
    rig.dev.start().unwrap();
    let start = rig.sent();
    assert_eq!(
        start.iter().filter(|r| **r == with_tid(G2, TID_3F)).count(),
        1
    );
    let colours = rig.colours.clone().unwrap();
    rig.clear();
    rig.dev.write_frame(&[RED, GREEN, BLUE, WHITE]).unwrap();
    assert_eq!(colours.sent(), [padded(G20, ARGB_REPORT_LEN)]);
    assert!(
        rig.sent().is_empty(),
        "nothing else goes out with the colours"
    );
}

// Sections 6 and 11: the allow-list.

/// Every command section 6 lists.
const SECTION_6: &[Cmd] = &[
    Cmd::FRAME_ROW,
    Cmd::EFFECT,
    Cmd::STANDARD_ROW,
    Cmd::STANDARD_SHOW,
    Cmd::FIRMWARE,
    Cmd::SERIAL,
    Cmd::LAYOUT,
    Cmd::MODE,
    Cmd::SET_MODE,
    Cmd::PAIRED,
    Cmd::REGIONS,
    Cmd::REGION_EFFECTS,
    Cmd::ACTIVE_PROFILE,
    Cmd::SAVED_EFFECT,
    Cmd::BRIGHTNESS,
    Cmd::SET_BRIGHTNESS,
    Cmd::BATTERY,
    Cmd::CHARGING,
    Cmd::ARGB_SIZES,
    // razer-2.md section 6.
    Cmd::ONE_ROW,
    Cmd::SET_STANDARD_BRIGHTNESS,
    Cmd::STANDARD_BRIGHTNESS,
    Cmd::LAPTOP_BRIGHTNESS,
    // razer.md 16.12.
    Cmd::LED_COLOUR,
    Cmd::LED_EFFECT,
    Cmd::READ_LED_COLOUR,
    Cmd::READ_LED_EFFECT,
];

/// The products that take the one-row frame `03 0C`: the Mug Holder (razer-2.md 6.2)
/// and the old devices of sections 16.4, 16.6 and 16.7.
const ONE_ROW_PIDS: [u16; 7] = [
    0x0F07, 0x0204, 0x0046, 0x0053, 0x0044, 0x0045, 0x0C00,
];

#[test]
fn nothing_outside_section_6_passes() {
    // Every permit there is.
    let widest = Permits::widest(protocol::BACKLIGHT);
    let shapes: &[(u8, &[u8])] = &[
        (0x00, &[]),
        (0x01, &[]),
        (0x02, &[]),
        (0x02, &[0x01]),
        (0x32, &[0x00, 0x00, 0x10, 0x20, 0x30]),
        (0x02, &[0x03, 0x00]),
        (0x02, &[0x05, 0x00]),
        (0x03, &[0x00, 0x05, 0xFF]),
        (0x03, &[0x01, 0x05, 0x00]),
        (0x05, &[0x00, 0x05, 0xFF, 0x00, 0x00]),
        (0x05, &[0x01, 0x05]),
        (0x06, &[0x00, 0x05, 0x03, 0x00, 0x00, 0x00]),
        (0x07, &[0xFF, 0x00, 0x00, 0x00, 0x10, 0x20, 0x30]),
        (0x08, &[0x00, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF]),
        (0x0C, &[0x00, 0x00, 0x08]),
        (0x0C, &[0x01, 0x05]),
        (0x0D, &[0x06]),
        (0x16, &[]),
        (0x50, &[]),
        (0x50, &[0x05]),
    ];
    let mut passed = HashSet::new();
    for class in 0..=255u8 {
        for id in 0..=255u8 {
            let cmd = Cmd::new(class, id);
            for &(size, args) in shapes {
                if allowed(&raw(TID_1F, cmd, size, args), widest).is_ok() {
                    assert!(SECTION_6.contains(&cmd), "{cmd} passed the allow-list");
                    passed.insert(cmd);
                }
            }
        }
    }
    for cmd in SECTION_6 {
        assert!(
            passed.contains(cmd),
            "{cmd} never passed, so the shapes above test too little"
        );
    }
}

/// Section 11, row by row, with the arguments it shows.
const FORBIDDEN: &[(u8, u8, &[u8])] = &[
    // Effects and brightness saved to a profile.
    (0x0F, 0x02, &[0x01, 0x00, 0x08]),
    (
        0x0F,
        0x02,
        &[0x01, 0x05, 0x01, 0x00, 0x00, 0x01, 0xFF, 0x00, 0x00],
    ),
    (0x0F, 0x02, &[0x02, 0x05, 0x03, 0x00, 0x00, 0x00]),
    (0x0F, 0x02, &[0x03, 0x05, 0x03, 0x00, 0x00, 0x00]),
    (0x0F, 0x02, &[0x04, 0x05, 0x03, 0x00, 0x00, 0x00]),
    (0x0F, 0x02, &[0x05, 0x05, 0x03, 0x00, 0x00, 0x00]),
    (0x0F, 0x04, &[0x01, 0x05, 0xFF]),
    (0x0F, 0x04, &[0x02, 0x05, 0xFF]),
    (0x0F, 0x04, &[0x03, 0x05, 0xFF]),
    (0x0F, 0x04, &[0x04, 0x05, 0xFF]),
    (0x0F, 0x04, &[0x05, 0x05, 0xFF]),
    // Standard-set per-LED commands, saved.
    (0x03, 0x00, &[0x01, 0x05, 0x01]),
    (0x03, 0x01, &[0x01, 0x05, 0xFF, 0x00, 0x00]),
    (0x03, 0x02, &[0x01, 0x05, 0x04]),
    (0x03, 0x03, &[0x01, 0x05, 0xFF]),
    (0x03, 0x04, &[0x01, 0x05, 0x01]),
    (0x03, 0x0D, &[0x01, 0x05, 0x01]),
    (0x03, 0x10, &[0x01, 0x05, 0x01]),
    // Standard-set effects without a storage byte.
    (0x03, 0x0A, &[0x00]),
    (0x03, 0x0A, &[0x01, 0x01]),
    (0x03, 0x0A, &[0x02, 0x01, 0xFF, 0x00, 0x00]),
    (0x03, 0x0A, &[0x03, 0x01, 0xFF, 0x00, 0x00]),
    (0x03, 0x0A, &[0x04]),
    (0x03, 0x0A, &[0x06, 0xFF, 0x00, 0x00]),
    (0x03, 0x0A, &[0x19, 0x01, 0x01]),
    (0x03, 0x0A, &[0x05, 0x01]),
    // Profiles.
    (0x05, 0x02, &[0x01]),
    (0x05, 0x08, &[0x01, 0x00, 0x40]),
    (0x05, 0x03, &[0x01]),
    (0x05, 0x80, &[]),
    (0x05, 0x81, &[]),
    (0x05, 0x8A, &[]),
    (0x06, 0x08, &[]),
    (0x06, 0x09, &[]),
    (0x06, 0x0C, &[]),
    (0x06, 0x80, &[]),
    (0x06, 0x8E, &[]),
    // Settings saved to the device, and settings that aren't lighting.
    (0x04, 0x05, &[0x01, 0x03, 0x20, 0x03, 0x20]),
    (0x02, 0x14, &[0x01, 0x00]),
    (0x02, 0x16, &[0x01, 0x00]),
    (0x02, 0x17, &[0x01, 0x00]),
    (0x02, 0x15, &[]),
    (0x00, 0x05, &[0x01]),
    (0x00, 0x40, &[0x01]),
    (0x04, 0x06, &[]),
    (0x07, 0x03, &[]),
    (0x07, 0x01, &[]),
    (0x07, 0x02, &[]),
    (0x07, 0x10, &[]),
    (0x07, 0x15, &[]),
    (0x02, 0x06, &[]),
    (0x00, 0x33, &[]),
    // Device mode: factory or unknown values, for every device.
    (0x00, 0x04, &[0x01, 0x00]),
    (0x00, 0x04, &[0x02, 0x00]),
    (0x00, 0x04, &[0x04, 0x00]),
    (0x00, 0x04, &[0xFF, 0x00]),
    (0x00, 0x04, &[0x03, 0x01]),
    (0x00, 0x04, &[0x00, 0x01]),
    // Pairing.
    (0x00, 0x46, &[0x01]),
    (0x00, 0x41, &[0x01, 0x00, 0xAB]),
    (0x00, 0x42, &[0x00, 0xAB]),
    // The ARGB controller's configuration.
    (
        0x0F,
        0x08,
        &[
            0x06, 0x01, 0x10, 0x02, 0x10, 0x03, 0x10, 0x04, 0x10, 0x05, 0x10, 0x06, 0x10,
        ],
    ),
    (0x00, 0x44, &[]),
    (0x0F, 0x04, &[0x01, 0x1A, 0xFF]),
    (0x0F, 0x04, &[0x01, 0x1F, 0xFF]),
    (0x00, 0xB7, &[0x00]),
    (0x00, 0x36, &[0x01]),
    // Calibration and analog settings.
    (0x0B, 0x03, &[]),
    (0x0B, 0x05, &[]),
    (0x0B, 0x09, &[]),
    (0x0B, 0x0B, &[]),
    (0x15, 0x00, &[]),
    (0x15, 0x03, &[]),
    (0x15, 0x04, &[]),
    (0x15, 0x07, &[]),
    (0x15, 0x09, &[]),
    (0x15, 0x85, &[]),
    (0x17, 0x00, &[]),
    (0x17, 0x17, &[]),
    (0x17, 0x18, &[]),
    (0x17, 0x1D, &[]),
    (0x0D, 0x07, &[]),
    (0x0D, 0x83, &[]),
    // Not understood.
    (0x00, 0x00, &[]),
    (0x00, 0x08, &[]),
    (0x00, 0x0B, &[]),
    (0x00, 0x87, &[]),
    (0x00, 0xB5, &[]),
    (0x00, 0xB8, &[]),
    (0x00, 0xB9, &[]),
    (0x00, 0xBB, &[]),
    (0x00, 0xBC, &[]),
    (0x00, 0xC5, &[]),
    (0x02, 0x0C, &[]),
    (0x02, 0x0D, &[]),
    (0x02, 0x12, &[]),
    (0x02, 0x8D, &[]),
    (0x02, 0x92, &[]),
    (0x03, 0x0C, &[0x00, 0x00, 0xFF, 0x00, 0x00]),
    (0x07, 0x08, &[]),
    (0x07, 0x0B, &[]),
    (0x0F, 0x10, &[]),
];

#[test]
fn section_11_is_refused_for_every_device() {
    let pids = MODELS.iter().map(|m| m.pid).chain([0x0244]);
    for pid in pids {
        let permits = Permits::for_pid(pid);
        for &(class, id, args) in FORBIDDEN {
            let cmd = Cmd::new(class, id);
            let sizes = [args.len(), 0x02, 0x03, 0x06, 0x09, 0x0C, 0x0D, 0x50];
            for size in sizes.into_iter().filter(|&s| s >= args.len()) {
                for tid in [TID_1F, TID_3F, TID_9F, TID_FF] {
                    let r = raw(tid, cmd, size as u8, args);
                    assert!(
                        allowed(&r, permits).is_err(),
                        "{cmd} {args:02X?} (size {size:#04X}) passed for 1532:{pid:04x}"
                    );
                }
            }
        }
    }
}

#[test]
fn device_mode_only_for_the_dock_and_the_pad() {
    assert_eq!(DEVICE_MODE_PIDS, [0x00A4, 0x0F26, 0x0F07]);
    let read = protocol::mode(TID_3F).report();
    let driver = protocol::set_mode(TID_3F, MODE_DRIVER).report();
    let normal = protocol::set_mode(TID_1F, MODE_NORMAL).report();
    // The Tartarus Pro restarts on it (section 11).
    for pid in MODELS.iter().map(|m| m.pid).chain([0x0244]) {
        let permits = Permits::for_pid(pid);
        let ok = DEVICE_MODE_PIDS.contains(&pid);
        assert_eq!(permits.device_mode(), ok);
        for r in [driver, normal] {
            assert_eq!(allowed(&r, permits).is_ok(), ok, "1532:{pid:04x}");
        }
        // The read alone also goes to the Blade 14 (2021, 2022) as a keep-alive.
        let reads = ok || [0x0270, 0x028C].contains(&pid);
        assert_eq!(allowed(&read, permits).is_ok(), reads, "1532:{pid:04x}");
        if let Some(m) = models::find(pid) {
            assert_eq!(m.device_mode, ok, "{}", m.name);
        }
    }
}

#[test]
fn a_device_rule_never_brings_the_device_mode_to_another_product() {
    // A Tartarus Pro opened as a Mouse Dock Pro: lit like the dock, but its USB id
    // keeps the device mode out (the Bench fails the test if it gets through).
    let mut rig = connect_as(0x0244, 0x00A4, echo).unwrap();
    rig.dev.start().unwrap();
    rig.dev.write_frame(&rig.blank()).unwrap();
    rig.dev.stop().unwrap();
    let sent = rig.sent();
    assert_eq!(count(&sent, Cmd::MODE) + count(&sent, Cmd::SET_MODE), 0);
    assert_eq!(count(&sent, Cmd::FRAME_ROW), 1);
}

#[test]
fn malformed_reports_are_refused() {
    let any = Permits::for_pid(0x00A4);
    let good = golden(G2);
    assert!(allowed(&good, any).is_ok());
    let tampered = |at: usize, value: u8| {
        let mut r = good.clone();
        r[at] = value;
        r[89] = checksum(&r);
        r
    };
    // Report id, status, packet count, protocol type, reserved byte.
    for at in [0, 1, 3, 4, 5, 90] {
        assert!(allowed(&tampered(at, 0x01), any).is_err(), "byte {at}");
    }
    let mut wrong_sum = good.clone();
    wrong_sum[89] ^= 0x01;
    assert!(allowed(&wrong_sum, any).is_err(), "checksum");
    assert!(
        allowed(&tampered(9 + 0x0C, 0x01), any).is_err(),
        "a byte past the data size"
    );
    assert!(
        allowed(&raw(TID_1F, Cmd::FIRMWARE, 0x51, &[]), any).is_err(),
        "data size above 0x50"
    );
    assert!(
        allowed(&good[..90], any).is_err()
            && allowed(&[good.clone(), vec![0]].concat(), any).is_err()
    );
    // Frame rows: storage bytes, more than 25 LEDs, a size that doesn't match.
    assert!(
        allowed(
            &raw(TID_1F, Cmd::FRAME_ROW, 8, &[0x01, 0, 0, 0, 0, 1, 2, 3]),
            any
        )
        .is_err()
    );
    assert!(
        allowed(
            &raw(TID_1F, Cmd::FRAME_ROW, 8, &[0, 0, 0, 0, 1, 1, 2, 3]),
            any
        )
        .is_err()
    );
    assert!(allowed(&raw(TID_1F, Cmd::FRAME_ROW, 80, &[0, 0, 0, 0, 25]), any).is_err());
    assert!(
        allowed(
            &raw(TID_1F, Cmd::STANDARD_ROW, 7, &[0x00, 0, 0, 0, 1, 2, 3]),
            any
        )
        .is_err()
    );
}

#[test]
fn every_request_the_driver_builds_passes() {
    let dock = Permits::for_pid(0x00A4);
    let row = [WHITE; MAX_ROW_LEDS];
    let mut requests = vec![
        protocol::frame_row(TID_1F, 5, 0, &row),
        protocol::frame_row(TID_1F, 0, 25, &row[..1]),
        protocol::show_frame(TID_1F),
        protocol::standard_row(TID_3F, 5, 0, &row),
        protocol::standard_show(TID_3F),
        protocol::firmware(TID_9F),
        protocol::serial(TID_1F),
        protocol::layout(TID_FF),
        protocol::mode(TID_3F),
        protocol::set_mode(TID_3F, MODE_DRIVER),
        protocol::set_mode(TID_FF, MODE_NORMAL),
        protocol::paired(TID_1F),
        protocol::regions(TID_1F),
        protocol::region_effects(TID_1F, 0x05),
        protocol::active_profile(),
        protocol::saved_effect(TID_1F, 0x05, 0x05),
        protocol::brightness(TID_1F, 0x01, 0x1A),
        protocol::set_brightness(TID_1F, 0x05, 0xFF),
        protocol::battery(TID_FF),
        protocol::charging(TID_9F),
        protocol::argb_sizes(),
    ];
    for effect in 0..=EFFECT_LAST {
        for n in 0..=4 {
            let e = Effect {
                led: 0x05,
                effect,
                param: 0x01,
                speed: 0x28,
                colors: vec![[1, 2, 3]; n],
            };
            requests.push(protocol::put_back(TID_1F, &e));
        }
    }
    for req in requests {
        assert!(allowed(&req.report(), dock).is_ok(), "{} refused", req.cmd);
    }
    let unknown = Effect {
        led: 0x05,
        effect: EFFECT_LAST + 1,
        param: 0,
        speed: 0,
        colors: Vec::new(),
    };
    assert!(allowed(&protocol::put_back(TID_1F, &unknown).report(), dock).is_err());
}

#[test]
fn the_port_refuses_before_anything_goes_out() {
    let (mut port, bench) = scripted_port(echo);
    let saved = Request {
        tid: TID_1F,
        cmd: Cmd::SET_BRIGHTNESS,
        size: 0x03,
        args: args80(&[0x01, 0x05, 0xFF]),
    };
    assert!(matches!(
        port.send(&saved, Permits::default()),
        Err(DeviceError::Protocol(_))
    ));
    let mode = protocol::set_mode(TID_3F, MODE_DRIVER);
    assert!(port.send(&mode, Permits::for_pid(0x0244)).is_err());
    assert!(port.ask(&mode, route(false)).is_err());
    let mut colours = [0u8; ARGB_REPORT_LEN];
    colours[1] = 0x04;
    colours[5] = 80;
    assert!(port.send_colours(&colours).is_err());
    assert!(bench.sent().is_empty());
}

#[test]
fn argb_colour_reports_are_checked() {
    let g20 = padded(G20, ARGB_REPORT_LEN);
    assert!(allowed_argb(&g20).is_ok());
    let last = protocol::argb_frame(5, &[WHITE; 80]);
    assert_eq!((last[1], last[2], last[3], last[5]), (0x84, 5, 5, 79));
    assert!(allowed_argb(&last).is_ok());
    let tampered = |at: usize, value: u8| {
        let mut r = g20.clone();
        r[at] = value;
        r
    };
    // Report id, first byte, channel, channel again, the 00, last LED, a colour
    // byte past the last LED.
    for (at, value) in [
        (0, 0x01),
        (1, 0x84),
        (2, 0x06),
        (3, 0x01),
        (4, 0x01),
        (5, 80),
        (18, 0x01),
    ] {
        assert!(allowed_argb(&tampered(at, value)).is_err(), "byte {at}");
    }
    assert!(allowed_argb(&g20[..320]).is_err());
}

// Section 5: replies.

#[test]
fn stale_replies_are_read_past() {
    let (mut port, bench) = scripted_port(|s: &[u8]| {
        let mut other_command = reply(s, status::OK, &[]);
        other_command[8] = 0x82;
        let mut other_id = reply(s, status::OK, &[]);
        other_id[2] = TID_3F;
        vec![other_command, other_id, reply(s, status::OK, &[0x01, 0x02])]
    });
    let answer = port.ask(&protocol::firmware(TID_1F), route(false)).unwrap();
    let Answer::Done(r) = answer else {
        panic!("{answer:?}");
    };
    assert_eq!(protocol::firmware_version(&r), "1.2");
    assert_eq!((bench.sent().len(), bench.reads()), (1, 3));
}

#[test]
fn new_and_busy_replies_are_read_again() {
    let (mut port, bench) = scripted_port(|s: &[u8]| {
        vec![
            reply(s, status::NEW, &[]),
            reply(s, status::BUSY, &[]),
            reply(s, status::OK, &[]),
        ]
    });
    assert!(matches!(
        port.ask(&protocol::firmware(TID_1F), route(false)),
        Ok(Answer::Done(_))
    ));
    assert_eq!((bench.sent().len(), bench.reads()), (1, 3));
}

#[test]
fn a_reply_with_a_data_size_above_0x50_is_broken() {
    let (mut port, bench) = scripted_port(|s: &[u8]| {
        let mut broken = reply(s, status::OK, &[]);
        broken[6] = 0x51;
        vec![broken, reply(s, status::OK, &[])]
    });
    assert!(matches!(
        port.ask(&protocol::firmware(TID_1F), route(false)),
        Ok(Answer::Done(_))
    ));
    assert_eq!(bench.reads(), 2);
}

#[test]
fn a_refused_read_is_sent_once_more() {
    let (mut port, bench) = scripted_port(always(status::FAILED));
    assert_eq!(
        port.ask(&protocol::firmware(TID_1F), route(false)).unwrap(),
        Answer::Refused
    );
    assert_eq!(bench.sent().len(), 2);
    let mut first = true;
    let (mut port, bench) = scripted_port(move |s: &[u8]| {
        let st = if std::mem::take(&mut first) {
            status::FAILED
        } else {
            status::OK
        };
        vec![reply(s, st, &[])]
    });
    assert!(matches!(
        port.ask(&protocol::firmware(TID_1F), route(false)),
        Ok(Answer::Done(_))
    ));
    assert_eq!(bench.sent().len(), 2);
}

#[test]
fn a_refused_write_is_not_sent_again() {
    let (mut port, bench) = scripted_port(always(status::FAILED));
    let write = protocol::set_brightness(TID_1F, 0x05, 0xFF);
    assert_eq!(port.ask(&write, route(false)).unwrap(), Answer::Refused);
    assert_eq!(bench.sent().len(), 1);
}

#[test]
fn not_supported_is_remembered() {
    let mut rig = connect(0x025E, |s: &[u8]| match cmd_of(s) {
        Cmd::SAVED_EFFECT => vec![reply(s, status::UNSUPPORTED, &[])],
        _ => echo(s),
    })
    .unwrap();
    rig.dev.start().unwrap();
    rig.dev.stop().unwrap();
    rig.dev.start().unwrap();
    assert_eq!(count(&rig.sent(), Cmd::SAVED_EFFECT), 1, "not asked again");
}

#[test]
fn status_04_behind_a_receiver_means_asleep() {
    let (mut port, bench) = scripted_port(always(status::TIMEOUT));
    assert_eq!(
        port.ask(&protocol::battery(TID_9F), route(true)).unwrap(),
        Answer::Asleep
    );
    assert_eq!(bench.sent().len(), 1, "not sent again at once");
}

#[test]
fn a_silent_device_is_asked_three_times() {
    let (mut port, bench) = scripted_port(|_: &[u8]| Vec::new());
    assert_eq!(
        port.ask(&protocol::firmware(TID_1F), route(false)).unwrap(),
        Answer::Silent
    );
    assert_eq!((bench.sent().len(), bench.reads()), (3, 3 * 25));
    let (mut port, bench) = scripted_port(|_: &[u8]| Vec::new());
    assert_eq!(
        port.ask(&protocol::firmware(TID_9F), route(true)).unwrap(),
        Answer::Silent
    );
    assert_eq!((bench.sent().len(), bench.reads()), (3, 3 * 50));
}

#[test]
fn nothing_more_goes_to_a_relayed_device_while_it_is_busy() {
    let (mut port, bench) = scripted_port(|s: &[u8]| vec![reply(s, status::BUSY, &[]); 60]);
    assert_eq!(
        port.ask(&protocol::firmware(TID_9F), route(true)).unwrap(),
        Answer::Asleep
    );
    assert_eq!((bench.sent().len(), bench.reads()), (1, 50));
}

#[test]
fn replies_parse_as_section_10_says() {
    let parse = |dump: &str| Reply::parse(&golden(dump)).unwrap();
    assert_eq!(protocol::battery_percent(&parse(G8_REPLY)), 71);
    assert!(protocol::charging_of(&parse(G9_REPLY)));
    assert_eq!(protocol::firmware_version(&parse(G10_REPLY)), "1.2");
    assert_eq!(protocol::brightness_of(&parse(G13_REPLY)), 0xB4);
    assert_eq!(
        protocol::device_mode(&parse(G16_REPLY)),
        (MODE_NORMAL, 0x00)
    );
    assert_eq!(
        protocol::paired_devices(&parse(G17_REPLY)),
        [Paired {
            pid: 0x00AB,
            connected: true
        }]
    );
    assert_eq!(protocol::key_standard(&parse(G19_REPLY)), KeyStandard::Iso);
    let battery = |level: u8| {
        let r = reply(
            &protocol::battery(TID_1F).report(),
            status::OK,
            &[0x00, level],
        );
        protocol::battery_percent(&Reply::parse(&r).unwrap())
    };
    assert_eq!((battery(0x00), battery(0x80), battery(0xFF)), (0, 50, 100));
    let layout = |id: u8| {
        let r = reply(&protocol::layout(TID_1F).report(), status::OK, &[id]);
        protocol::key_standard(&Reply::parse(&r).unwrap())
    };
    assert_eq!(
        (layout(0x01), layout(0x81)),
        (KeyStandard::Ansi, KeyStandard::Ansi)
    );
    assert_eq!(
        (layout(0x03), layout(0x07)),
        (KeyStandard::Iso, KeyStandard::Iso)
    );
    assert_eq!(layout(0x0C), KeyStandard::Japanese);
    assert_eq!(layout(0x09), KeyStandard::Unknown, "Korean");
    let regions = reply(
        &protocol::regions(TID_1F).report(),
        status::OK,
        &[
            0x05, 0x19, 0x03, 0x06, 0x12, 0x01, 0x01, 0x01, 0x01, 0x01, 0x00, 0x04, 0x00, 0x00,
            0x00, 0x04,
        ],
    );
    assert_eq!(
        protocol::regions_of(&Reply::parse(&regions).unwrap()),
        [
            [0x05, 0x19, 0x03, 0x06, 0x12],
            [0x01, 0x01, 0x01, 0x01, 0x01]
        ]
    );
    let sizes = reply(
        &protocol::argb_sizes().report(),
        status::OK,
        &[
            0x06, 0x01, 0x04, 0x02, 0x00, 0x03, 0x50, 0x04, 0x00, 0x05, 0x00, 0x06, 0xFF,
        ],
    );
    assert_eq!(
        protocol::argb_sizes_of(&Reply::parse(&sizes).unwrap()),
        [4, 0, 80, 0, 0, 80]
    );
}

#[test]
fn a_saved_effect_is_used_only_when_it_echoes_the_request() {
    let parse = |args: &[u8]| {
        let r = reply(
            &protocol::saved_effect(TID_1F, 0x01, 0x05).report(),
            status::OK,
            args,
        );
        protocol::saved_effect_of(&Reply::parse(&r).unwrap(), 0x01, 0x05)
    };
    let red = parse(&[0x01, 0x05, 0x01, 0x00, 0x00, 0x01, 0xFF, 0x00, 0x00]).unwrap();
    assert_eq!((red.effect, red.colors), (0x01, vec![[0xFF, 0x00, 0x00]]));
    assert!(
        parse(&[0x02, 0x05, 0x01, 0, 0, 0]).is_none(),
        "another profile"
    );
    assert!(parse(&[0x01, 0x04, 0x01, 0, 0, 0]).is_none(), "another LED");
    assert!(
        parse(&[0x01, 0x05, 0x0B, 0, 0, 0]).is_none(),
        "an effect section 4 doesn't name"
    );
    let three = [
        0x01, 0x05, 0x07, 0x00, 0x01, 0x03, 1, 2, 3, 4, 5, 6, 7, 8, 9,
    ];
    assert!(parse(&three).is_none(), "colours past the data size");
}

// Section 7: sequences.

#[test]
fn every_product_runs_within_the_allow_list() {
    for m in MODELS {
        let mut rig = connect(m.pid, any_device).unwrap_or_else(|e| panic!("{}: {e:?}", m.name));
        rig.dev.start().unwrap();
        rig.dev.write_frame(&rig.blank()).unwrap();
        rig.dev.keepalive().unwrap();
        rig.dev.refresh().unwrap();
        rig.dev.stop().unwrap();
        let sent = rig.sent();
        // Read, driver mode, back to normal; the keep-alive read on the Blade 14;
        // nothing on every other product.
        let modes = count(&sent, Cmd::MODE) + count(&sent, Cmd::SET_MODE);
        let expected = if DEVICE_MODE_PIDS.contains(&m.pid) {
            3
        } else if m.keep_awake {
            1
        } else {
            0
        };
        assert_eq!(modes, expected, "{}", m.name);
        if m.set == Set::Standard {
            let lighting_reads = cmds(&sent)
                .iter()
                .filter(|c| c.class == 0x0F || c.class == 0x05)
                .count();
            assert_eq!(lighting_reads, 0, "{}", m.name);
        }
    }
}

#[test]
fn the_standard_set_hands_back_nothing() {
    let mut rig = connect(0x0221, echo).unwrap();
    rig.dev.start().unwrap();
    rig.dev.write_frame(&rig.blank()).unwrap();
    let mut sent = rig.sent();
    rig.clear();
    rig.dev.stop().unwrap();
    assert!(rig.sent().is_empty());
    sent.extend(rig.sent());
    let used: HashSet<Cmd> = cmds(&sent).into_iter().collect();
    let expected = [
        Cmd::FIRMWARE,
        Cmd::SERIAL,
        Cmd::LAYOUT,
        Cmd::STANDARD_ROW,
        Cmd::STANDARD_SHOW,
    ];
    assert_eq!(used, expected.into_iter().collect());
    let caps = rig.dev.capabilities();
    assert!(
        caps.notes
            .iter()
            .any(|n| n.contains("saves nothing") && n.contains("switched off and on"))
    );
}

#[test]
fn the_transaction_id_falls_back_to_the_other_source() {
    // BlackWidow V3: 0x3F first, then 0x1F.
    let mut rig = connect(
        0x024E,
        |s: &[u8]| if s[2] == TID_1F { echo(s) } else { Vec::new() },
    )
    .unwrap();
    let firmware: Vec<u8> = rig
        .sent()
        .iter()
        .filter(|r| cmd_of(r) == Cmd::FIRMWARE)
        .map(|r| r[2])
        .collect();
    assert_eq!(firmware, [TID_3F, TID_3F, TID_3F, TID_1F]);
    rig.dev.start().unwrap();
    rig.clear();
    rig.dev.write_frame(&rig.blank()).unwrap();
    let sent = rig.sent();
    assert_eq!(sent.len(), 7);
    assert!(sent.iter().all(|r| r[2] == TID_1F));
}

#[test]
fn a_cabled_device_that_never_answers_is_not_opened() {
    let err = connect(0x025E, |_: &[u8]| Vec::new())
        .err()
        .expect("not opened");
    assert!(
        matches!(&err, DeviceError::Protocol(m) if m.contains("00 81")),
        "{err:?}"
    );
}

#[test]
fn a_receiver_whose_device_sleeps_is_opened_and_lit_when_it_wakes() {
    let mut rig = connect(0x0271, always(status::TIMEOUT)).unwrap();
    assert!(rig.dev.targets[0].asleep.is_some());
    rig.dev.start().unwrap();
    let frame = vec![WHITE; rig.dev.total_leds()];
    rig.clear();
    rig.dev.write_frame(&frame).unwrap();
    assert!(rig.sent().is_empty(), "nothing goes to a sleeping device");
    rig.io.answer(echo);
    rig.later(Duration::from_millis(999));
    rig.dev.write_frame(&frame).unwrap();
    assert!(rig.sent().is_empty(), "asked again after a second, not before");
    rig.later(Duration::from_millis(1));
    rig.dev.keepalive().unwrap();
    let sent = rig.sent();
    assert_eq!(cmd_of(&sent[0]), Cmd::FIRMWARE);
    assert!(
        sent.iter().any(|r| cmd_of(r) == Cmd::SAVED_EFFECT),
        "taken over when it wakes"
    );
    assert_eq!(count(&sent, Cmd::FRAME_ROW), 5, "the whole frame");
    assert!(sent.contains(&protocol::show_frame(TID_9F).report().to_vec()));
}

#[test]
fn a_device_that_falls_asleep_gets_nothing_until_it_answers() {
    let mut rig = connect(0x00AB, echo).unwrap();
    rig.dev.start().unwrap();
    rig.io.answer(always(status::TIMEOUT));
    let frame = vec![WHITE; 13];
    rig.clear();
    rig.dev.write_frame(&frame).unwrap();
    assert_eq!(
        cmds(&rig.sent()),
        [Cmd::FRAME_ROW],
        "no show-frame command after 04"
    );
    assert!(rig.dev.targets[0].asleep.is_some());
    rig.clear();
    rig.dev.write_frame(&frame).unwrap();
    assert!(rig.sent().is_empty(), "nothing to a sleeping device");
    // At stop it is asked once whether it is back; it isn't.
    rig.dev.stop().unwrap();
    assert_eq!(cmds(&rig.sent()), [Cmd::BATTERY]);
}

#[test]
fn a_device_back_from_its_sleep_at_stop_gets_its_lighting_back() {
    let mut rig = connect(0x00AB, echo).unwrap();
    rig.dev.start().unwrap();
    rig.io.answer(always(status::TIMEOUT));
    let frame = rig.blank();
    rig.dev.write_frame(&frame).unwrap();
    rig.io.answer(echo);
    rig.clear();
    rig.dev.stop().unwrap();
    let sent = rig.sent();
    assert_eq!(cmd_of(&sent[0]), Cmd::BATTERY);
    assert!(sent.len() > 1, "its brightness goes back: {:?}", cmds(&sent));
}

#[test]
fn a_device_that_slept_is_taken_over_again() {
    let mut rig = connect(0x00AB, echo).unwrap();
    rig.dev.start().unwrap();
    rig.io.answer(always(status::TIMEOUT));
    let frame = rig.blank();
    rig.dev.write_frame(&frame).unwrap();
    rig.io.answer(echo);
    rig.later(PROBE_EVERY);
    rig.clear();
    rig.dev.write_frame(&frame).unwrap();
    assert!(count(&rig.sent(), Cmd::SAVED_EFFECT) > 0);
}

#[test]
fn one_missed_reply_doesnt_stop_the_lighting() {
    let mut rig = connect(0x00AB, echo).unwrap();
    rig.dev.start().unwrap();
    let frame = rig.blank();
    // Two messages in a row (row and show) without any reply.
    rig.io.answer(|_: &[u8]| Vec::new());
    rig.clear();
    rig.dev.write_frame(&frame).unwrap();
    assert_eq!(cmds(&rig.sent()), [Cmd::FRAME_ROW, Cmd::EFFECT]);
    assert!(rig.dev.targets[0].asleep.is_none());
    rig.io.answer(echo);
    rig.dev.write_frame(&frame).unwrap();
    rig.io.answer(|_: &[u8]| Vec::new());
    rig.dev.write_frame(&frame).unwrap();
    assert!(rig.dev.targets[0].asleep.is_none(), "an answer in between starts the count again");
    // The third in a row does.
    rig.dev.write_frame(&frame).unwrap();
    assert!(rig.dev.targets[0].asleep.is_some());
}

#[test]
fn a_sleeping_device_is_asked_less_and_less_often() {
    let mut rig = connect(0x00AB, echo).unwrap();
    rig.dev.start().unwrap();
    rig.io.answer(always(status::TIMEOUT));
    let frame = rig.blank();
    rig.dev.write_frame(&frame).unwrap();
    for wait in [1, 2, 4, 8, 16, 30, 30] {
        rig.later(Duration::from_millis(wait * 1000 - 1));
        rig.clear();
        rig.dev.write_frame(&frame).unwrap();
        assert!(rig.sent().is_empty(), "before {wait} s");
        rig.later(Duration::from_millis(1));
        rig.dev.write_frame(&frame).unwrap();
        assert_eq!(cmds(&rig.sent()), [Cmd::BATTERY], "after {wait} s");
    }
}

#[test]
fn a_wireless_device_is_sent_an_unchanged_frame_rarely() {
    let rig = connect(0x00AB, echo).unwrap();
    assert_eq!(rig.dev.capabilities().keepalive_ms, Some(20_000));
    assert_eq!(rig.dev.resend(), Resend::SLOW);
    let cabled = connect(0x00AA, echo).unwrap();
    assert_eq!(cabled.dev.resend(), Resend::DEFAULT);
}

#[test]
fn the_docks_say_that_the_battery_light_is_replaced() {
    for (pid, says) in [(0x00A4, true), (0x00F1, true), (0x007E, false)] {
        let rig = connect(pid, echo).unwrap();
        let notes = rig.dev.capabilities().notes;
        assert_eq!(notes.iter().any(|n| n == NOTE_BATTERY_LIGHT), says, "{pid:04X}");
    }
}

/// The Basilisk V3 Pro behind its receiver: started, then asleep.
fn asleep_basilisk(battery: u8) -> Rig {
    let script = move |s: &[u8]| match cmd_of(s) {
        Cmd::BATTERY => vec![reply(s, battery, &[])],
        _ => echo(s),
    };
    let mut rig = connect(0x00AB, script).unwrap();
    rig.dev.start().unwrap();
    rig.io.answer(always(status::TIMEOUT));
    let frame = rig.blank();
    rig.dev.write_frame(&frame).unwrap();
    assert!(rig.dev.targets[0].asleep.is_some());
    rig.io.answer(script);
    rig.later(PROBE_EVERY);
    rig.clear();
    rig
}

#[test]
fn a_battery_is_gone_while_its_device_sleeps() {
    let script = |s: &[u8]| match cmd_of(s) {
        Cmd::BATTERY => vec![reply(s, status::OK, &[0, 0x33])],
        _ => echo(s),
    };
    let mut rig = connect(0x00AB, script).unwrap();
    rig.dev.start().unwrap();
    assert_eq!(rig.dev.battery().map(|b| b.percent), Some(20), "level read");
    rig.io.answer(always(status::TIMEOUT));
    let frame = rig.blank();
    rig.dev.write_frame(&frame).unwrap();
    assert!(rig.dev.targets[0].asleep.is_some(), "device gone");
    assert_eq!(rig.dev.battery(), None, "no level");
}

#[test]
fn a_device_without_a_battery_reading_is_still_seen_waking() {
    let mut rig = asleep_basilisk(status::UNSUPPORTED);
    rig.dev.keepalive().unwrap();
    let sent = rig.sent();
    assert_eq!(cmd_of(&sent[0]), Cmd::FIRMWARE, "{:?}", cmds(&sent));
    assert_eq!(count(&sent, Cmd::BATTERY), 0, "not asked again");
    assert!(rig.dev.targets[0].asleep.is_none());
    assert!(count(&sent, Cmd::FRAME_ROW) > 0, "the whole frame again");
}

#[test]
fn a_refused_read_means_the_device_answers_again() {
    let mut rig = asleep_basilisk(status::FAILED);
    rig.dev.keepalive().unwrap();
    let sent = rig.sent();
    assert_eq!(cmd_of(&sent[0]), Cmd::BATTERY, "{:?}", cmds(&sent));
    assert!(rig.dev.targets[0].asleep.is_none());
    assert!(count(&sent, Cmd::FRAME_ROW) > 0, "the whole frame again");
}

#[test]
fn regions_without_the_custom_frame_are_not_driven() {
    let err = connect(0x025E, |s: &[u8]| match cmd_of(s) {
        Cmd::REGIONS => regions_reply(s, &[[0x05, 0x19, 0x03, 0x06, 0x16]]),
        Cmd::REGION_EFFECTS => vec![reply(s, status::OK, &[0x05, 0x00, 0x01, 0x03, 0x04])],
        _ => echo(s),
    })
    .err()
    .expect("refused");
    assert!(matches!(err, DeviceError::Unsupported(_)), "{err:?}");
}

#[test]
fn each_region_is_read_and_put_back() {
    let mut rig = connect(0x025E, |s: &[u8]| match cmd_of(s) {
        Cmd::REGIONS => regions_reply(
            s,
            &[
                [0x05, 0x19, 0x03, 0x06, 0x16],
                [0x01, 0x01, 0x01, 0x01, 0x01],
            ],
        ),
        Cmd::REGION_EFFECTS => vec![reply(s, status::OK, &[s[9], 0x00, 0x01, 0x08])],
        _ => echo(s),
    })
    .unwrap();
    rig.dev.start().unwrap();
    let leds = |sent: &[Vec<u8>], cmd: Cmd, at: usize| -> Vec<u8> {
        sent.iter()
            .filter(|r| cmd_of(r) == cmd)
            .map(|r| r[at])
            .collect()
    };
    assert_eq!(leds(&rig.sent(), Cmd::SAVED_EFFECT, 10), [0x05, 0x01]);
    rig.clear();
    rig.dev.stop().unwrap();
    assert_eq!(leds(&rig.sent(), Cmd::EFFECT, 10), [0x05, 0x01]);
    assert_eq!(leds(&rig.sent(), Cmd::SET_BRIGHTNESS, 10), [0x05, 0x01]);
}

/// The Huntsman V2 Analog's region list naming `rows` rows of 22.
fn analog(rows: u8) -> impl FnMut(&[u8]) -> Vec<Vec<u8>> + Send + 'static {
    move |s: &[u8]| match cmd_of(s) {
        Cmd::REGIONS => regions_reply(s, &[[0x05, 0x19, 0x03, rows, 0x16]]),
        Cmd::REGION_EFFECTS => vec![reply(s, status::OK, &[0x05, 0x08])],
        _ => echo(s),
    }
}

#[test]
fn a_region_record_can_pick_the_other_sources_size() {
    // 8 × 22 (OpenRazer, Polychromatic) unless a record says 9 × 22 (OpenRGB).
    for (rows, messages) in [(0x08, 9), (0x09, 10)] {
        let mut rig = connect(0x0266, analog(rows)).unwrap();
        rig.dev.start().unwrap();
        rig.clear();
        rig.dev.write_frame(&rig.blank()).unwrap();
        assert_eq!(rig.sent().len(), messages);
    }
}

#[test]
fn the_active_profile_picks_the_profile_byte() {
    let mut rig = connect(0x02CF, |s: &[u8]| match cmd_of(s) {
        Cmd::ACTIVE_PROFILE => vec![reply(s, status::OK, &[0x03])],
        _ => echo(s),
    })
    .unwrap();
    rig.clear();
    rig.dev.start().unwrap();
    let sent = rig.sent();
    assert_eq!(cmd_of(&sent[0]), Cmd::ACTIVE_PROFILE);
    let reads: Vec<&Vec<u8>> = sent
        .iter()
        .filter(|r| matches!(cmd_of(r), Cmd::SAVED_EFFECT | Cmd::BRIGHTNESS))
        .collect();
    assert_eq!(reads.len(), 2);
    assert!(reads.iter().all(|r| r[9] == 0x03));
    let models: Vec<u16> = MODELS
        .iter()
        .filter(|m| m.active_profile)
        .map(|m| m.pid)
        .collect();
    assert_eq!(models, [0x02A7, 0x02CF, 0x02EA]);
}

#[test]
fn brightness_goes_up_only_where_it_was_read() {
    let mut rig = connect(0x0099, |s: &[u8]| match cmd_of(s) {
        Cmd::BRIGHTNESS => vec![reply(s, status::UNSUPPORTED, &[])],
        _ => echo(s),
    })
    .unwrap();
    rig.dev.start().unwrap();
    rig.dev.stop().unwrap();
    assert_eq!(count(&rig.sent(), Cmd::SET_BRIGHTNESS), 0);
}

#[test]
fn the_battery_is_read_once_a_minute() {
    let mut rig = connect(0x00AA, echo).unwrap();
    rig.dev.start().unwrap();
    let frame = rig.blank();
    rig.clear();
    rig.dev.write_frame(&frame).unwrap();
    assert_eq!(count(&rig.sent(), Cmd::BATTERY), 0);
    rig.later(Duration::from_secs(60));
    rig.dev.write_frame(&frame).unwrap();
    assert_eq!(count(&rig.sent(), Cmd::BATTERY), 1);
    // No battery on the cabled Basilisk V3 35K (section 10).
    let cabled = connect(0x00CB, echo).unwrap();
    assert_eq!(count(&cabled.sent(), Cmd::BATTERY), 0);
}

#[test]
fn keepalive_sends_the_last_frame_again() {
    let mut rig = connect(0x0099, echo).unwrap();
    assert_eq!(rig.dev.capabilities().keepalive_ms, Some(5_000));
    rig.dev.start().unwrap();
    rig.clear();
    rig.dev.write_frame(&[RED; 11]).unwrap();
    let frame = rig.sent();
    rig.clear();
    rig.dev.keepalive().unwrap();
    assert_eq!(rig.sent(), frame);
}

#[test]
fn a_frame_of_the_wrong_length_is_refused() {
    let mut rig = connect(0x0099, echo).unwrap();
    rig.dev.start().unwrap();
    rig.clear();
    assert!(rig.dev.write_frame(&[RED; 3]).is_err());
    assert!(rig.sent().is_empty());
}

#[test]
fn argb_channels_without_leds_get_no_report() {
    let sizes = [
        0x06, 0x01, 0x04, 0x02, 0x00, 0x03, 0x02, 0x04, 0x00, 0x05, 0x00, 0x06, 0x50,
    ];
    let mut rig = connect(0x0F1F, move |s: &[u8]| match cmd_of(s) {
        Cmd::ARGB_SIZES => vec![reply(s, status::OK, &sizes)],
        _ => echo(s),
    })
    .unwrap();
    assert_eq!(rig.zone_names(), ["Channel 1", "Channel 3", "Channel 6"]);
    rig.dev.start().unwrap();
    rig.clear();
    rig.dev.write_frame(&[WHITE; 86]).unwrap();
    let reports = rig.colours.as_ref().unwrap().sent();
    let heads: Vec<(u8, u8, u8, u8)> = reports.iter().map(|r| (r[1], r[2], r[3], r[5])).collect();
    assert_eq!(heads, [(0x04, 0, 0, 3), (0x04, 2, 2, 1), (0x84, 5, 5, 79)]);
    assert!(rig.sent().is_empty());
}

#[test]
fn an_argb_controller_without_leds_is_not_opened() {
    let err = connect(0x0F1F, echo).err().expect("no LEDs");
    assert!(matches!(err, DeviceError::Unsupported(_)), "{err:?}");
}

#[test]
fn names_and_kinds() {
    let wireless = connect(0x007D, echo).unwrap();
    assert_eq!(
        wireless.dev.info().name,
        "Razer DeathAdder V2 Pro (wireless)"
    );
    assert_eq!(wireless.dev.info().kind, DeviceKind::Mouse);
    assert!(
        wireless
            .dev
            .capabilities()
            .notes
            .iter()
            .any(|n| n.starts_with("Wireless"))
    );
    let mat = connect(0x0C04, echo).unwrap();
    assert_eq!(mat.dev.info().name, "Razer Firefly V2");
    assert_eq!(mat.dev.info().kind, DeviceKind::Mousepad);
    assert_eq!(mat.dev.info().driver, DRIVER);
}

// Section 8: limits.

#[test]
fn frame_rates_stay_under_the_caps() {
    let fps = |pid: u16| {
        let rig = connect(pid, any_device).unwrap();
        rig.dev.capabilities().output.max_fps()
    };
    assert_eq!(fps(0x025E), Some(30.0), "on a cable");
    // 7 messages × (4.9 ms + 3 ms): 18 a second, capped at 15.
    assert_eq!(fps(0x025C), Some(15.0), "through a keyboard receiver");
    // 2 messages × (59.9 ms + 3 ms).
    assert_eq!(fps(0x007B), Some(7.0), "the Viper Ultimate's receiver");
    assert_eq!(fps(0x0F1F), Some(30.0), "the ARGB controller");
}

#[test]
fn full_brightness_is_100_on_the_deathadder_essential_v2() {
    for (pid, top) in [(0x0098, 100), (0x0099, 0xFF)] {
        let mut rig = connect(pid, echo).unwrap();
        rig.clear();
        rig.dev.start().unwrap();
        let set: Vec<u8> = rig
            .sent()
            .iter()
            .filter(|r| cmd_of(r) == Cmd::SET_BRIGHTNESS)
            .map(|r| r[11])
            .collect();
        assert_eq!(set, [top]);
    }
}

#[test]
fn waits_follow_section_2() {
    // The last two, and the last rows of the mice: section 16.
    let receivers = [
        0x025C, 0x0271, 0x02D5, 0x02D2, 0x02BA, 0x0290, 0x0296, 0x02C9, 0x027B,
    ];
    // With the Thunderbolt 4 Dock Chroma (razer-2.md section 3).
    let mice = [
        0x00AA, 0x00AB, 0x00CC, 0x00CD, 0x00B9, 0x0086, 0x0088, 0x0090, 0x00A7, 0x00A8, 0x00AF,
        0x00B0, 0x007E, 0x00F1, 0x0F21, 0x00E2, 0x00E3, 0x00EB, 0x00EA, 0x00DA, 0x00DB, 0x00D6,
        0x00D7, 0x00D0, 0x00D1, 0x00C7, 0x00C8, 0x00D3, 0x00D4, 0x0059, 0x005A, 0x0070, 0x006F,
        0x0073, 0x0072, 0x0044, 0x0045,
    ];
    let slow = [0x007C, 0x007D, 0x007A, 0x007B];
    for m in MODELS {
        let expected = if receivers.contains(&m.pid) {
            4_900
        } else if mice.contains(&m.pid) {
            31_000
        } else if slow.contains(&m.pid) {
            59_900
        } else {
            600
        };
        assert_eq!(m.wait_us, expected, "{}", m.name);
    }
}

#[test]
fn battery_ids_follow_section_2() {
    let battery: &[(u16, u8)] = &[
        (0x025A, 0x3F),
        (0x025C, 0x9F),
        (0x0258, 0x1F),
        (0x0271, 0x9F),
        (0x02D7, 0x1F),
        (0x02D5, 0x9F),
        (0x02D4, 0x1F),
        (0x02D2, 0x9F),
        (0x02B9, 0x1F),
        (0x02BA, 0x9F),
        (0x0292, 0x1F),
        (0x0290, 0x9F),
        (0x0298, 0x1F),
        (0x0296, 0x9F),
        (0x02CD, 0x1F),
        (0x007C, 0x3F),
        (0x007D, 0x3F),
        (0x00AA, 0x1F),
        (0x00AB, 0x1F),
        (0x00CC, 0x1F),
        (0x00CD, 0x1F),
        (0x00B9, 0x1F),
        (0x0086, 0x1F),
        (0x0088, 0x1F),
        (0x007A, 0xFF),
        (0x007B, 0xFF),
        (0x008F, 0x1F),
        (0x0090, 0x1F),
        (0x00A7, 0x1F),
        (0x00A8, 0x1F),
        (0x00AF, 0x1F),
        (0x00B0, 0x1F),
    ];
    for m in MODELS {
        let expected = battery
            .iter()
            .find(|(pid, _)| *pid == m.pid)
            .map(|(_, tid)| *tid);
        assert_eq!(m.battery_tid, expected, "{}", m.name);
    }
}

// Section 9: LED layouts.

fn board(b: Board, keys: KeyStandard) -> Map {
    layout::build(Layout::Board(b), keys, false, &[0; ARGB_CHANNELS])
}

/// The cells of the key called `name`.
fn key(map: &Map, name: &str) -> Vec<(u8, u8)> {
    let i = map.zones[0]
        .led_names
        .iter()
        .position(|n| n == name)
        .unwrap_or_else(|| panic!("no key {name}"));
    map.cells[i].clone()
}

fn has_key(map: &Map, name: &str) -> bool {
    map.zones[0].led_names.iter().any(|n| n == name)
}

/// The zones after the keys: name and LED count.
fn strips(map: &Map) -> Vec<(&str, usize)> {
    map.zones[1..]
        .iter()
        .map(|z| (z.name.as_str(), z.led_count))
        .collect()
}

#[test]
fn grid_keys_sit_where_candela_core_puts_them() {
    for keys in [KeyStandard::Ansi, KeyStandard::Iso, KeyStandard::Unknown] {
        let map = board(Board::CynosaChroma, keys);
        for (name, cells) in map.zones[0].led_names.iter().zip(&map.cells) {
            assert_eq!(razer_key(name), Some(cells[0]), "{name}");
        }
    }
}

#[test]
fn ansi_and_iso_boards_light_different_cells() {
    let leds = |keys| board(Board::CynosaChroma, keys).led_count();
    // The 103 keys both have and the logo, then \ (ANSI), or # and \ (ISO), or all
    // three when the layout is unknown.
    assert_eq!(leds(KeyStandard::Ansi), 105);
    assert_eq!(leds(KeyStandard::Iso), 106);
    assert_eq!(leds(KeyStandard::Unknown), 107);
    let iso = board(Board::CynosaChroma, KeyStandard::Iso);
    assert!(!has_key(&iso, "\\"));
    assert_eq!(key(&iso, "#"), [(3, 13)]);
    assert_eq!(key(&iso, "\\ (ISO)"), [(4, 2)]);
    let ansi = board(Board::CynosaChroma, KeyStandard::Ansi);
    assert_eq!(key(&ansi, "\\"), [(2, 14)]);
    assert!(!has_key(&ansi, "#"));
}

#[test]
fn full_size_boards_follow_section_9_2() {
    let ansi = KeyStandard::Ansi;
    let bw3 = board(Board::BlackWidowV3, ansi);
    assert_eq!(key(&bw3, "Space"), [(5, 6)]);
    assert_eq!(key(&bw3, "Right Alt"), [(5, 10)]);
    assert_eq!(key(&bw3, "Logo"), [(5, 11)]);
    assert_eq!(key(&bw3, "Fn"), [(5, 12)]);

    let elite = board(Board::BlackWidowElite, ansi);
    assert_eq!(key(&elite, "Space"), [(5, 6)]);
    assert!(!has_key(&elite, "Logo"));

    let chroma = board(Board::BlackWidowChromaV2, ansi);
    assert_eq!(key(&chroma, "M1"), [(1, 0)]);
    assert_eq!(key(&chroma, "M5"), [(5, 0)]);
    assert_eq!(key(&chroma, "Logo"), [(0, 20)]);

    for b in [Board::BlackWidowV4, Board::BlackWidowV4Pro] {
        let v4 = board(b, ansi);
        assert_eq!((v4.rows, v4.cols), (8, 23));
        assert_eq!(key(&v4, "Esc"), [(0, 2)]);
        assert_eq!(key(&v4, "KP ."), [(5, 21)]);
        assert_eq!(key(&v4, "M5"), [(1, 1)]);
        assert_eq!(key(&v4, "M1"), [(5, 1)]);
        assert_eq!(key(&v4, "Previous"), [(0, 19)]);
        assert_eq!(key(&v4, "Mute"), [(0, 22)]);
    }
    let v4 = board(Board::BlackWidowV4, ansi);
    assert_eq!(key(&v4, "M6"), [(0, 1)]);
    assert_eq!(strips(&v4), [("Left underglow", 9), ("Right underglow", 9)]);
    let v4_pro = board(Board::BlackWidowV4Pro, ansi);
    assert_eq!(key(&v4_pro, "Command dial"), [(0, 1)]);
    assert_eq!(
        strips(&v4_pro),
        [
            ("Left underglow", 9),
            ("Right underglow", 9),
            ("Wrist rest", 20),
            ("Other LEDs", 5)
        ]
    );

    let v4_x = board(Board::BlackWidowV4X, ansi);
    assert_eq!(key(&v4_x, "M6"), [(0, 0)]);
    assert_eq!(key(&v4_x, "M1"), [(5, 0)]);

    for b in [
        Board::BlackWidowElite,
        Board::OrnataV2,
        Board::CynosaV2,
        Board::HuntsmanElite,
        Board::HuntsmanV2Analog,
    ] {
        let m = board(b, ansi);
        assert_eq!(key(&m, "Previous"), [(0, 18)], "{b:?}");
        assert_eq!(key(&m, "Mute"), [(0, 21)], "{b:?}");
    }
    let cynosa = board(Board::CynosaV2, ansi);
    assert_eq!(key(&cynosa, "Volume Up"), [(4, 15)]);
    assert_eq!(key(&cynosa, "Volume Down"), [(4, 17)]);

    let v3_pro = board(Board::HuntsmanV3Pro, ansi);
    assert_eq!(key(&v3_pro, "KP 0"), [(5, 18)]);
    assert_eq!(key(&v3_pro, "KP ."), [(5, 19)]);
    assert_eq!(key(&v3_pro, "Media"), [(0, 18)]);
    assert_eq!(key(&v3_pro, "Volume dial"), [(5, 20), (0, 20)]);

    let huntsman_elite = board(Board::HuntsmanElite, ansi);
    assert_eq!((huntsman_elite.rows, huntsman_elite.cols), (9, 22));
    assert_eq!(
        strips(&huntsman_elite),
        [
            ("Underglow, top and right", 19),
            ("Underglow, left and front", 19),
            ("Wrist rest", 20)
        ]
    );
    let analog = board(Board::HuntsmanV2Analog, ansi);
    assert_eq!((analog.rows, analog.cols), (8, 22));
    assert_eq!(strips(&analog), [("Light bar", 22), ("Wrist rest", 20)]);

    let deathstalker = board(Board::DeathStalkerV2, KeyStandard::Iso);
    assert_eq!(key(&deathstalker, "Esc"), [(0, 0)]);
    assert_eq!(key(&deathstalker, "\\ (ISO)"), [(4, 1)]);
}

#[test]
fn compact_boards_follow_section_9_3() {
    for b in [Board::Tenkeyless, Board::HuntsmanTe] {
        let m = board(b, KeyStandard::Ansi);
        assert_eq!((m.rows, m.cols), (6, 18));
        assert!(!has_key(&m, "KP 7") && !has_key(&m, "Num Lock"));
        assert_eq!(key(&m, "Pause"), [(0, 17)]);
        assert_eq!(key(&m, "Right"), [(5, 17)]);
    }
    assert_eq!(
        key(&board(Board::HuntsmanTe, KeyStandard::Ansi), "Space"),
        [(5, 7), (5, 6)]
    );

    let mini = board(Board::HuntsmanMini, KeyStandard::Ansi);
    assert_eq!((mini.rows, mini.cols), (5, 15));
    assert!(!has_key(&mini, "F1") && !has_key(&mini, "`") && !has_key(&mini, "Delete"));
    for (name, cell) in [
        ("Esc", (0, 1)),
        ("Backspace", (0, 14)),
        ("Tab", (1, 1)),
        ("Left Ctrl", (4, 1)),
        ("Left Win", (4, 2)),
        ("Left Alt", (4, 3)),
        ("Space", (4, 7)),
        ("Right Alt", (4, 11)),
        ("Fn", (4, 12)),
        ("Menu", (4, 13)),
        ("Right Ctrl", (4, 14)),
    ] {
        assert_eq!(key(&mini, name), [cell], "{name}");
    }

    let tkl = board(Board::DeathStalkerV2ProTkl, KeyStandard::Ansi);
    assert_eq!((tkl.rows, tkl.cols), (6, 17));
    for gone in ["Print Screen", "Scroll Lock", "Pause", "KP 7"] {
        assert!(!has_key(&tkl, gone), "{gone}");
    }
    assert_eq!(key(&tkl, "Esc"), [(0, 0)]);
    assert_eq!(key(&tkl, "Right"), [(5, 16)]);
}

#[test]
fn led_counts_follow_section_2() {
    // Product, LEDs, and LEDs at the other source's size where the two disagree.
    let counts: &[(u16, usize, Option<usize>)] = &[
        (0x0084, 1, Some(2)),
        (0x007C, 1, None),
        (0x008C, 1, None),
        (0x0098, 2, None),
        (0x0099, 11, None),
        (0x00AA, 13, None),
        (0x00CC, 13, None),
        (0x00CB, 11, None),
        (0x00B9, 1, None),
        (0x0085, 2, None),
        (0x0086, 14, None),
        (0x0078, 1, None),
        (0x008A, 1, None),
        (0x007A, 1, None),
        (0x008F, 3, None),
        (0x00A7, 2, None),
        (0x008D, 3, None),
        (0x0096, 2, None),
        (0x00E7, 3, None),
        (0x00A3, 1, None),
        (0x00AF, 11, None),
        (0x006C, 20, None),
        (0x0C04, 19, None),
        (0x0C08, 17, None),
        (0x0C01, 1, None),
        (0x0C02, 1, None),
        (0x0C06, 1, None),
        (0x0C05, 19, None),
        (0x0F20, 8, None),
        (0x0F08, 15, None),
        (0x007E, 1, None),
        (0x00A4, 8, Some(9)),
        (0x00F1, 8, None),
        (0x0F26, 10, None),
        (0x02A1, 10, None),
        (0x028F, 10, None),
        (0x02A3, 8, None),
        (0x0294, 1, None),
        (0x02A2, 1, None),
        (0x0258, 80, None),
        (0x02B3, 108, None),
        (0x02B0, 75, None),
        (0x02CF, 132, None),
        (0x02CD, 96, None),
    ];
    for &(pid, leds, alt) in counts {
        let m = models::find(pid).unwrap();
        let built = |alt| {
            layout::build(m.layout, KeyStandard::Unknown, alt, &[0; ARGB_CHANNELS]).led_count()
        };
        assert_eq!(built(false), leds, "{}", m.name);
        assert_eq!(
            built(true),
            alt.unwrap_or(leds),
            "{} at the other size",
            m.name
        );
    }
}

#[test]
fn every_map_holds_together() {
    for m in MODELS {
        for keys in [
            KeyStandard::Ansi,
            KeyStandard::Iso,
            KeyStandard::Japanese,
            KeyStandard::Unknown,
        ] {
            for alt in [false, true] {
                let map = layout::build(m.layout, keys, alt, &[80, 1, 0, 3, 0, 80]);
                let in_zones: usize = map.zones.iter().map(|z| z.led_count).sum();
                assert_eq!(in_zones, map.led_count(), "{}", m.name);
                let mut seen = HashSet::new();
                for &(r, c) in map.cells.iter().flatten() {
                    assert!(
                        r < map.rows && c < map.cols,
                        "{}: ({r},{c}) outside",
                        m.name
                    );
                    assert!(seen.insert((r, c)), "{}: two LEDs at ({r},{c})", m.name);
                }
                for z in &map.zones {
                    if let ZoneLayout::Matrix {
                        width,
                        height,
                        map: cells,
                    } = &z.layout
                    {
                        assert_eq!(cells.len(), usize::from(*width) * usize::from(*height));
                        let mut leds: Vec<u16> = cells.iter().flatten().copied().collect();
                        leds.sort_unstable();
                        assert_eq!(
                            leds,
                            (0..z.led_count as u16).collect::<Vec<_>>(),
                            "{}",
                            m.name
                        );
                    }
                    assert!(
                        z.led_names.is_empty() || z.led_names.len() == z.led_count,
                        "{}",
                        m.name
                    );
                }
                // A row fits one message, except the ARGB controller's own reports.
                assert!(
                    m.is_argb() || usize::from(map.cols) <= MAX_ROW_LEDS,
                    "{}",
                    m.name
                );
            }
        }
        let map = layout::build(m.layout, KeyStandard::Unknown, false, &[0; ARGB_CHANNELS]);
        assert_eq!((map.rows, map.cols), m.layout.size(), "{}", m.name);
    }
}

// The table of products.

#[test]
fn supported_devices_and_products_agree() {
    for e in SUPPORTED {
        let pid = e.pid.unwrap();
        if pid == seiren::PID {
            continue;
        }
        if let Some(h) = kraken::find(pid) {
            assert!(e.experimental && e.name.starts_with(h.name), "{}", e.name);
            assert!(models::find(pid).is_none(), "{}", e.name);
            continue;
        }
        let m = models::find(pid).unwrap_or_else(|| panic!("{} has no product", e.name));
        assert!(e.experimental, "{}", e.name);
        assert_eq!((e.driver, e.vendor, e.vid), (DRIVER, "Razer", 0x1532));
        assert!(e.name.starts_with(m.name), "{} / {}", e.name, m.name);
        if m.has_twin() {
            let end = if m.receiver { "(receiver)" } else { "(wired)" };
            assert!(e.name.ends_with(end), "{}", e.name);
        }
    }
    // Windows has no described collection for these, so they are left alone there.
    let linux_only = [0x0F12, 0x0F28];
    for m in MODELS {
        let listed = SUPPORTED.iter().any(|e| e.pid == Some(m.pid));
        assert_eq!(
            listed,
            !(cfg!(windows) && linux_only.contains(&m.pid)),
            "{}",
            m.name
        );
    }
    for h in kraken::HEADSETS {
        assert!(SUPPORTED.iter().any(|e| e.pid == Some(h.pid)), "{}", h.name);
    }
    let mut pids = HashSet::new();
    assert!(
        MODELS
            .iter()
            .map(|m| m.pid)
            .chain(kraken::HEADSETS.iter().map(|h| h.pid))
            .all(|pid| pids.insert(pid)),
        "one product per USB id"
    );
}

// docs/protocols/razer-2.md: the laptops, headsets, speakers and accessories on the
// 90-byte report. Its section 13, as the description prints it.

const R2_G1: &str = "
00: 00 00 FF 00 00 00 34 03 0B FF 02 00 0F 00 00 00
16: FF FF FF FF 00 00 00 FF 00 00 00 FF 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 CE 00
";
const R2_G2: &str = "
00: 00 00 FF 00 00 00 02 03 0A 05 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 0E 00
";
const R2_G3: &str = "
00: 00 00 FF 00 00 00 03 03 03 00 05 80 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 86 00
";
const R2_G4: &str = "
00: 00 00 FF 00 00 00 02 0E 84 01 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 89 00
";
const R2_G4_REPLY: &str = "
00: 00 02 FF 00 00 00 02 0E 84 01 B4 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 3D 00
";
const R2_G5: &str = "
00: 00 00 1F 00 00 00 02 00 84 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 86 00
";
const R2_G10: &str = "
00: 00 00 3F 00 00 00 1D 0F 03 00 00 00 00 07 FF 00
16: 00 FF 00 00 FF 00 00 FF 00 00 FF 00 00 FF 00 00
32: FF 00 00 FF 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 16 00
";
const R2_G11: &str = "
00: 07 00 1F 00 00 00 20 0F 03 00 00 01 00 08 00 00
16: FF 00 00 FF 00 00 FF 00 00 FF 00 00 FF 00 00 FF
32: 00 00 FF 00 00 FF 00 00 FF 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 DA 00
";
const R2_G12: &str = "
00: 00 00 FF 00 00 00 32 03 0C 00 0E 40 40 40 40 40
16: 40 40 40 40 40 40 40 40 40 40 40 40 40 40 40 40
32: 40 40 40 40 40 40 40 40 40 40 40 40 40 40 40 40
48: 40 40 40 40 40 40 40 40 00 00 00 00 00 00 00 00
64: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
80: 00 00 00 00 00 00 00 00 00 73 00
";

/// A laptop that answers its brightness read with `level`.
fn blade_at(level: u8) -> impl FnMut(&[u8]) -> Vec<Vec<u8>> + Send + 'static {
    move |s: &[u8]| match cmd_of(s) {
        Cmd::LAPTOP_BRIGHTNESS => vec![reply(s, status::OK, &[0x01, level])],
        _ => echo(s),
    }
}

#[test]
fn r2_g1_g2_laptop_row_and_show_frame() {
    let mut rig = connect(0x020F, echo).unwrap();
    rig.dev.start().unwrap();
    let mut colors = rig.blank();
    colors[rig.led("Tab")] = WHITE;
    colors[rig.led("Q")] = RED;
    colors[rig.led("W")] = GREEN;
    colors[rig.led("E")] = BLUE;
    rig.clear();
    rig.dev.write_frame(&colors).unwrap();
    let sent = rig.sent();
    assert_eq!(sent.len(), 7, "six rows, then the show-frame command");
    assert_eq!(sent[2], golden(R2_G1));
    assert_eq!(sent[6], golden(R2_G2));
    assert_eq!(rig.io.reads(), 0);
    // With another transaction id only byte 2 changes.
    assert_eq!(
        protocol::standard_show(TID_1F).report().to_vec(),
        with_tid(R2_G2, TID_1F)
    );
}

#[test]
fn r2_g3_g4_laptop_brightness_read_raised_and_put_back() {
    assert_eq!(protocol::laptop_brightness(TID_FF).report().to_vec(), golden(R2_G4));
    let r = Reply::parse(&golden(R2_G4_REPLY)).unwrap();
    assert_eq!(protocol::laptop_brightness_of(&r), 0xB4);
    assert_eq!(
        protocol::set_standard_brightness(TID_FF, 0x05, 0x80).report().to_vec(),
        golden(R2_G3)
    );
    let mut rig = connect(0x020F, blade_at(0x80)).unwrap();
    rig.clear();
    rig.dev.start().unwrap();
    let start = rig.sent();
    assert_eq!(start[0], golden(R2_G4));
    assert_eq!(start[1], protocol::set_standard_brightness(TID_FF, 0x05, 0xFF).report());
    assert_eq!(start.len(), 2, "no effect reads, no device mode on a laptop");
    rig.dev.write_frame(&rig.blank()).unwrap();
    rig.clear();
    rig.dev.stop().unwrap();
    assert_eq!(rig.sent(), [golden(R2_G3)], "the brightness read at start, unsaved");
    let caps = rig.dev.capabilities();
    assert!(caps.notes.iter().any(|n| n.contains("until the laptop restarts")));
}

#[test]
fn a_laptop_without_0e_84_is_read_with_03_83() {
    let mut rig = connect(0x020F, |s: &[u8]| match cmd_of(s) {
        Cmd::LAPTOP_BRIGHTNESS => vec![reply(s, status::UNSUPPORTED, &[])],
        Cmd::STANDARD_BRIGHTNESS => vec![reply(s, status::OK, &[0x01, 0x05, 0x40])],
        _ => echo(s),
    })
    .unwrap();
    rig.dev.start().unwrap();
    rig.clear();
    rig.dev.stop().unwrap();
    assert_eq!(
        rig.sent(),
        [protocol::set_standard_brightness(TID_FF, 0x05, 0x40).report()]
    );
    // Neither read: the brightness is left alone.
    let mut rig = connect(0x020F, |s: &[u8]| match cmd_of(s) {
        Cmd::LAPTOP_BRIGHTNESS | Cmd::STANDARD_BRIGHTNESS => {
            vec![reply(s, status::UNSUPPORTED, &[])]
        }
        _ => echo(s),
    })
    .unwrap();
    rig.dev.start().unwrap();
    rig.dev.write_frame(&rig.blank()).unwrap();
    rig.dev.stop().unwrap();
    assert_eq!(count(&rig.sent(), Cmd::SET_STANDARD_BRIGHTNESS), 0);
}

#[test]
fn the_backlight_led_id_is_00_on_three_laptops() {
    for (pid, led) in [(0x028A, 0x00), (0x028C, 0x00), (0x029D, 0x00), (0x0270, 0x05)] {
        let mut rig = connect(pid, blade_at(0x10)).unwrap();
        rig.dev.start().unwrap();
        let set: Vec<u8> = rig
            .sent()
            .iter()
            .filter(|r| cmd_of(r) == Cmd::SET_STANDARD_BRIGHTNESS)
            .map(|r| r[10])
            .collect();
        assert_eq!(set, [led], "1532:{pid:04x}");
    }
}

#[test]
fn r2_g5_the_blade_14_keep_alive() {
    // The Blade 14 (2022) answers only to OpenRGB's 0x1F.
    let mut rig = connect(
        0x028C,
        |s: &[u8]| if s[2] == TID_1F { echo(s) } else { Vec::new() },
    )
    .unwrap();
    let tids: Vec<u8> = rig
        .sent()
        .iter()
        .filter(|r| cmd_of(r) == Cmd::FIRMWARE)
        .map(|r| r[2])
        .collect();
    assert_eq!(tids, [TID_FF, TID_FF, TID_FF, TID_1F]);
    assert_eq!(rig.dev.capabilities().keepalive_ms, Some(2_000));
    rig.dev.start().unwrap();
    rig.dev.write_frame(&rig.blank()).unwrap();
    rig.clear();
    rig.dev.keepalive().unwrap();
    let sent = rig.sent();
    assert_eq!(sent[0], golden(R2_G5));
    assert_eq!(count(&sent, Cmd::STANDARD_ROW), 6, "and the frame again");
    // Other laptops get no device-mode read, and a slower keepalive.
    let mut other = connect(0x029D, echo).unwrap();
    assert_eq!(other.dev.capabilities().keepalive_ms, Some(5_000));
    other.dev.start().unwrap();
    other.dev.keepalive().unwrap();
    assert_eq!(count(&other.sent(), Cmd::MODE), 0);
}

#[test]
fn laptops_try_every_transaction_id() {
    // OpenRazer's 0xFF, OpenRGB's 0x3F, then 0x1F.
    let rig = connect(
        0x0253,
        |s: &[u8]| if s[2] == TID_1F { echo(s) } else { Vec::new() },
    )
    .unwrap();
    let tids: Vec<u8> = rig
        .sent()
        .iter()
        .filter(|r| cmd_of(r) == Cmd::FIRMWARE)
        .map(|r| r[2])
        .collect();
    assert_eq!(tids, [TID_FF, TID_FF, TID_FF, TID_3F, TID_3F, TID_3F, TID_1F]);
    for m in MODELS.iter().filter(|m| m.kind == models::Kind::Laptop) {
        let ids: Vec<u8> = m.tids().collect();
        assert_eq!(ids[0], TID_FF, "{}", m.name);
        assert_eq!(ids.last(), Some(&TID_1F), "{}", m.name);
        assert!(m.set == Set::Standard, "{}", m.name);
    }
}

#[test]
fn the_late_2016_blade_sends_its_frames_with_3f() {
    let mut rig = connect(0x0224, echo).unwrap();
    rig.dev.start().unwrap();
    rig.clear();
    rig.dev.write_frame(&rig.blank()).unwrap();
    let sent = rig.sent();
    assert_eq!(sent.len(), 7);
    assert!(sent.iter().all(|r| r[2] == TID_3F));
    rig.clear();
    rig.dev.stop().unwrap();
    assert!(rig.sent().iter().all(|r| r[2] == TID_FF));
}

#[test]
fn a_laptop_that_refuses_frames_is_closed() {
    for refusal in [status::FAILED, status::UNSUPPORTED] {
        let io = Arc::new(Mutex::new(Vec::new()));
        let log = io.clone();
        let err = connect(0x0239, move |s: &[u8]| {
            log.lock().unwrap().push(s.to_vec());
            match cmd_of(s) {
                Cmd::STANDARD_ROW => vec![reply(s, refusal, &[])],
                _ => echo(s),
            }
        })
        .err()
        .expect("not opened");
        assert!(matches!(err, DeviceError::Unsupported(_)), "{err:?}");
        let sent = io.lock().unwrap().clone();
        assert_eq!(count(&sent, Cmd::STANDARD_ROW), 1);
        assert_eq!(count(&sent, Cmd::STANDARD_SHOW), 0, "the trial row is never shown");
        assert_eq!(cmd_of(sent.last().unwrap()), Cmd::STANDARD_ROW, "nothing after it");
    }
    // A laptop that takes it is opened, and its trial row is black.
    let rig = connect(0x0255, echo).unwrap();
    let rows: Vec<Vec<u8>> = rig
        .sent()
        .into_iter()
        .filter(|r| cmd_of(r) == Cmd::STANDARD_ROW)
        .collect();
    assert_eq!(rows, [protocol::standard_row(TID_FF, 0, 0, &[Rgb::BLACK; 16]).report()]);
    // Laptops OpenRazer gives frames get no trial.
    let rig = connect(0x020F, echo).unwrap();
    assert_eq!(count(&rig.sent(), Cmd::STANDARD_ROW), 0);
}

#[test]
fn the_2016_stealth_falls_back_to_16_columns() {
    let rig = connect(0x0205, |s: &[u8]| match cmd_of(s) {
        Cmd::STANDARD_ROW if s[12] > 15 => vec![reply(s, status::FAILED, &[])],
        _ => echo(s),
    })
    .unwrap();
    assert_eq!(rig.dev.total_leds(), 96);
    let rig = connect(0x0205, echo).unwrap();
    assert_eq!(rig.dev.total_leds(), 132);
    // The Blade Pro (Late 2016): OpenRazer's 22, else OpenRGB's 25.
    let rig = connect(0x0210, |s: &[u8]| match cmd_of(s) {
        Cmd::STANDARD_ROW if s[12] == 21 => vec![reply(s, status::FAILED, &[])],
        _ => echo(s),
    })
    .unwrap();
    assert_eq!(rig.dev.total_leds(), 150);
}

#[test]
fn r2_g10_nommo_pro_row_then_the_show_frame_with_3f() {
    let mut rig = connect(0x0518, echo).unwrap();
    assert_eq!(rig.zone_names(), ["Left speaker", "Right speaker"]);
    assert_eq!(rig.dev.info().kind, DeviceKind::Other);
    rig.dev.start().unwrap();
    let mut colors = rig.blank();
    colors[..8].fill(RED);
    rig.clear();
    rig.dev.write_frame(&colors).unwrap();
    let sent = rig.sent();
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[0], golden(R2_G10));
    assert_eq!(sent[2], with_tid(G2, TID_3F));
    let nommo = connect(0x0517, echo).unwrap();
    assert_eq!(nommo.zone_names(), ["Right speaker", "Left speaker"]);
    assert_eq!(nommo.dev.total_leds(), 48);
}

#[test]
fn r2_g11_the_leviathan_puts_report_id_07_first() {
    let mut rig = connect(0x0532, echo).unwrap();
    rig.dev.start().unwrap();
    let mut colors = rig.blank();
    colors[9..].fill(BLUE);
    rig.clear();
    rig.dev.write_frame(&colors).unwrap();
    rig.dev.stop().unwrap();
    let sent = rig.sent();
    assert_eq!(sent[1], golden(R2_G11));
    assert!(sent.iter().all(|r| r[0] == protocol::REPORT_ID_SOUNDBAR));
    // The report id is checked: 07 for the soundbars only, never the checksum's.
    let g11 = golden(R2_G11);
    let mut as_00 = g11.clone();
    as_00[0] = 0x00;
    assert!(allowed(&g11, Permits::for_pid(0x0532)).is_ok());
    assert!(allowed(&g11, Permits::for_pid(0x054A)).is_ok());
    assert!(allowed(&as_00, Permits::for_pid(0x0532)).is_err());
    assert!(allowed(&g11, Permits::for_pid(0x0518)).is_err());
    assert_eq!(checksum(&g11), checksum(&as_00));
    let x = connect(0x054A, echo).unwrap();
    assert!(x.sent().iter().all(|r| r[0] == 0x07));
}

#[test]
fn the_nommo_v2_fills_each_speakers_six_columns() {
    // razer-2.md 16.1: columns 0 to 5 the right speaker, 6 to 11 the left.
    for pid in [0x055C, 0x055A] {
        let mut rig = connect(pid, echo).unwrap();
        assert_eq!(rig.zone_names(), ["Right speaker", "Left speaker"]);
        rig.dev.start().unwrap();
        rig.clear();
        rig.dev.write_frame(&[RED, BLUE]).unwrap();
        let sent = rig.sent();
        assert_eq!(cmds(&sent), [Cmd::FRAME_ROW, Cmd::EFFECT]);
        assert!(sent.iter().all(|r| r[0] == 0x07 && r[2] == TID_1F));
        assert_eq!(sent[0][9..14], [0, 0, 0, 0, 11]);
        let colours: Vec<&[u8]> = sent[0][14..14 + 36].chunks(3).collect();
        assert!(colours[..6].iter().all(|c| *c == [0xFF, 0, 0]));
        assert!(colours[6..].iter().all(|c| *c == [0, 0, 0xFF]));
    }
}

#[test]
fn r2_g12_mug_holder_one_row_in_driver_mode() {
    let mut rig = connect(0x0F07, |s: &[u8]| match cmd_of(s) {
        Cmd::STANDARD_BRIGHTNESS => vec![reply(s, status::OK, &[0x01, 0x05, 0x99])],
        _ => echo(s),
    })
    .unwrap();
    rig.clear();
    rig.dev.start().unwrap();
    let start = rig.sent();
    assert_eq!(
        start,
        [
            protocol::standard_brightness(TID_FF).report(),
            protocol::mode(TID_FF).report(),
            protocol::set_mode(TID_FF, MODE_DRIVER).report(),
            protocol::set_standard_brightness(TID_FF, 0x05, 0xFF).report(),
        ]
    );
    rig.clear();
    rig.dev.write_frame(&[Rgb::new(0x40, 0x40, 0x40); 15]).unwrap();
    assert_eq!(rig.sent(), [golden(R2_G12), golden(R2_G2)]);
    rig.clear();
    rig.dev.stop().unwrap();
    assert_eq!(
        rig.sent(),
        [
            protocol::set_mode(TID_FF, MODE_NORMAL).report(),
            protocol::set_standard_brightness(TID_FF, 0x05, 0x99).report(),
        ]
    );
}

#[test]
fn the_core_uses_the_standard_set() {
    let mut rig = connect(0x0215, echo).unwrap();
    assert_eq!(rig.zone_names(), ["Side window", "Strip"]);
    rig.dev.start().unwrap();
    rig.clear();
    rig.dev.write_frame(&rig.blank()).unwrap();
    assert_eq!(
        cmds(&rig.sent()),
        [Cmd::STANDARD_ROW, Cmd::STANDARD_SHOW]
    );
    // FF 00 00 08 and nine colours (razer-2.md 6.2).
    assert_eq!(rig.sent()[0][6], 4 + 3 * 9);
    assert_eq!(rig.sent()[0][9..13], [0xFF, 0x00, 0x00, 0x08]);
}

#[test]
fn accessories_hand_back_their_own_lighting() {
    // The Tiamat: razer.md's start and stop (saved effect, brightness), LED id 00,
    // never the device mode.
    let mut rig = connect(0x0F03, |s: &[u8]| match cmd_of(s) {
        Cmd::SAVED_EFFECT => vec![reply(s, status::OK, &[0x01, 0x00, 0x03, 0x00, 0x00, 0x00])],
        Cmd::BRIGHTNESS => vec![reply(s, status::OK, &[0x01, 0x00, 0x30])],
        Cmd::REGIONS => vec![reply(s, status::UNSUPPORTED, &[])],
        _ => echo(s),
    })
    .unwrap();
    assert_eq!(rig.zone_names(), ["Controller", "Left cup", "Right cup"]);
    rig.dev.start().unwrap();
    rig.dev.write_frame(&rig.blank()).unwrap();
    rig.clear();
    rig.dev.stop().unwrap();
    let e = Effect {
        led: 0x00,
        effect: 0x03,
        param: 0,
        speed: 0,
        colors: Vec::new(),
    };
    assert_eq!(
        rig.sent(),
        [
            protocol::put_back(TID_3F, &e).report(),
            protocol::set_brightness(TID_3F, 0x00, 0x30).report(),
        ]
    );
    // The Kitty Edition never gets the device mode (section 11).
    let mut kitty = connect(0x0F19, echo).unwrap();
    kitty.dev.start().unwrap();
    kitty.dev.write_frame(&kitty.blank()).unwrap();
    kitty.dev.stop().unwrap();
    assert_eq!(count(&kitty.sent(), Cmd::SET_MODE) + count(&kitty.sent(), Cmd::MODE), 0);
}

/// Section 11 of razer-2.md, row by row, with the arguments it shows.
const FORBIDDEN_2: &[(u8, u8, &[u8])] = &[
    // The laptops' logo, on/off and effect, saved.
    (0x03, 0x00, &[0x01, 0x04, 0x01]),
    (0x03, 0x00, &[0x01, 0x04, 0x00]),
    (0x03, 0x02, &[0x01, 0x04, 0x04]),
    // OpenRazer's laptop brightness.
    (0x0E, 0x04, &[0x01, 0xFF]),
    (0x0E, 0x04, &[0x00, 0xFF]),
    // Brightness saved.
    (0x03, 0x03, &[0x01, 0x05, 0xFF]),
    (0x03, 0x03, &[0x02, 0x05, 0xFF]),
    (0x03, 0x03, &[0x05, 0x00, 0xFF]),
    (0x0F, 0x04, &[0x01, 0x00, 0xFF]),
    (0x0F, 0x04, &[0x05, 0x05, 0xFF]),
    // The standard set's effects.
    (0x03, 0x0A, &[0x06, 0xFF, 0x00, 0x00]),
    (0x03, 0x0A, &[0x04]),
    (0x03, 0x0A, &[0x01, 0x01]),
    (0x03, 0x0A, &[0x03, 0x01, 0xFF, 0x00, 0x00]),
    (0x03, 0x0A, &[0x02, 0x01, 0xFF, 0x00, 0x00]),
    (0x03, 0x0A, &[0x19, 0x01, 0x01]),
    (0x03, 0x0A, &[0x00]),
    // Fn-key mode, fan, power mode, boost, charge limit and their reads.
    (0x02, 0x06, &[0x00, 0x01]),
    (0x0D, 0x01, &[0x00, 0x01, 0x20]),
    (0x0D, 0x01, &[0x00, 0x02, 0x20]),
    (0x0D, 0x02, &[0x00, 0x01, 0x02, 0x01]),
    (0x0D, 0x07, &[0x00, 0x01, 0x02]),
    (0x0D, 0x07, &[0x00, 0x02, 0x02]),
    (0x07, 0x12, &[0xD0]),
    (0x0D, 0x82, &[]),
    (0x0D, 0x87, &[]),
    (0x07, 0x92, &[]),
    // Reads Candela doesn't need: the logo state and effect, the mug sensor.
    (0x03, 0x80, &[0x01, 0x04]),
    (0x03, 0x82, &[0x01, 0x04]),
    (0x02, 0x81, &[]),
    // The standard set's brightness read with another LED or profile byte.
    (0x03, 0x83, &[0x00, 0x05]),
    (0x03, 0x83, &[0x01, 0x04]),
    // The laptops' brightness read with another byte.
    (0x0E, 0x84, &[0x00]),
    (0x0E, 0x84, &[0x02]),
];

#[test]
fn razer_2_section_11_is_refused_for_every_device() {
    let pids: Vec<u16> = MODELS
        .iter()
        .map(|m| m.pid)
        .chain([0x0244, 0x0560, 0x0F35])
        .collect();
    // Each with whether it takes the one-row frame, which razer.md forbids only
    // "outside its old devices".
    let mut permits: Vec<(Permits, bool)> = pids
        .iter()
        .map(|&p| (Permits::for_pid(p), ONE_ROW_PIDS.contains(&p)))
        .collect();
    permits.push((Permits::widest(0x05), true));
    permits.push((Permits::widest(0x00), true));
    for (p, one_row) in permits {
        let rows = FORBIDDEN_2
            .iter()
            .chain(FORBIDDEN)
            .filter(|&&(class, id, _)| !(one_row && Cmd::new(class, id) == Cmd::ONE_ROW))
            // The laptops' logo effect read is the DeathAdder Chroma's own (razer.md
            // 16.12).
            .filter(|&&(class, id, _)| {
                p != Permits::for_pid(0x0043) || Cmd::new(class, id) != Cmd::READ_LED_EFFECT
            });
        for &(class, id, args) in rows {
            let cmd = Cmd::new(class, id);
            let sizes = [args.len(), 0x01, 0x02, 0x03, 0x04, 0x0C, 0x32, 0x50];
            for size in sizes.into_iter().filter(|&s| s >= args.len()) {
                for tid in [TID_1F, TID_3F, TID_FF] {
                    let r = raw(tid, cmd, size as u8, args);
                    assert!(
                        allowed(&r, p).is_err(),
                        "{cmd} {args:02X?} (size {size:#04X}) passed for {p:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_commands_of_some_products_go_only_to_them() {
    let one_row = protocol::one_row(TID_FF, 0, &[WHITE; 15]).report();
    let set_std = protocol::set_standard_brightness(TID_FF, 0x05, 0xFF).report();
    let read_std = protocol::standard_brightness(TID_FF).report();
    let laptop = protocol::laptop_brightness(TID_FF).report();
    let mut checked = 0;
    for pid in MODELS.iter().map(|m| m.pid).chain([0x0244, 0x0560]) {
        let m = models::find(pid);
        let p = Permits::for_pid(pid);
        let is_laptop = m.is_some_and(|m| m.kind == models::Kind::Laptop);
        let standard = [0x0215, 0x0F07].contains(&pid) || is_laptop;
        assert_eq!(
            allowed(&one_row, p).is_ok(),
            ONE_ROW_PIDS.contains(&pid),
            "1532:{pid:04x}"
        );
        assert_eq!(allowed(&laptop, p).is_ok(), is_laptop, "1532:{pid:04x}");
        assert_eq!(allowed(&read_std, p).is_ok(), standard, "1532:{pid:04x}");
        let led05 = standard && ![0x028A, 0x028C, 0x029D].contains(&pid);
        assert_eq!(allowed(&set_std, p).is_ok(), led05, "1532:{pid:04x}");
        checked += 1;
    }
    assert!(checked > 100);
    // A device rule that opens another id as the Mug Holder doesn't bring them
    // along: its frames are refused before they go out.
    let mut rig = connect_as(0x0244, 0x0F07, echo).unwrap();
    rig.dev.start().unwrap();
    assert!(rig.dev.write_frame(&rig.blank()).is_err());
    let sent = rig.sent();
    assert_eq!(count(&sent, Cmd::ONE_ROW) + count(&sent, Cmd::SET_MODE), 0);
}

#[test]
fn the_one_row_frame_is_checked() {
    let p = Permits::for_pid(0x0F07);
    let good = golden(R2_G12);
    assert!(allowed(&good, p).is_ok());
    // Another data size, more than 16 LEDs, a colour past the last LED.
    let mut r = good.clone();
    r[6] = 0x2F;
    r[89] = checksum(&r);
    assert!(allowed(&r, p).is_err());
    let mut r = good.clone();
    r[10] = 16;
    r[89] = checksum(&r);
    assert!(allowed(&r, p).is_err());
    let mut r = good.clone();
    r[56] = 0x01;
    r[89] = checksum(&r);
    assert!(allowed(&r, p).is_err());
}

#[test]
fn what_razer_2_leaves_alone_is_never_opened() {
    // The Kraken V3 family, the headset behind 1532:0560, the Hanbo Chroma.
    for pid in [0x0549, 0x0533, 0x0537, 0x0554, 0x0560, 0x0F35] {
        assert!(SUPPORTED.iter().all(|e| e.pid != Some(pid)), "1532:{pid:04x}");
        assert!(models::find(pid).is_none() && kraken::find(pid).is_none());
    }
    // The Thunderbolt 4 Dock: only its consumer collection, never the 0001:0003
    // collection OpenRGB takes for a headset (section 11).
    let dock: Vec<_> = SUPPORTED.iter().filter(|e| e.pid == Some(0x0F21)).collect();
    assert_eq!(dock.len(), 1);
    assert_eq!((dock[0].usage_page, dock[0].usage), (Some(0x000C), Some(0x0001)));
}

#[test]
fn razer_2_led_counts_follow_section_2() {
    let counts: &[(u16, usize)] = &[
        (0x0246, 1),
        (0x024A, 1),
        (0x0252, 1),
        (0x0255, 16),
        (0x0259, 16),
        (0x026F, 16),
        (0x027A, 16),
        (0x02C6, 102),
        (0x02C7, 114),
        (0x0F19, 4),
        (0x0F03, 17),
        (0x0517, 48),
        (0x0518, 16),
        (0x0532, 18),
        (0x054A, 14),
        (0x0215, 9),
        (0x0F1A, 16),
        (0x0F07, 15),
        (0x0F09, 64),
        (0x0F0E, 32),
        (0x0F0D, 15),
        (0x055C, 2),
        (0x055A, 2),
        (0x0F2B, 15),
        (0x0F1D, 8),
        (0x0F13, 64),
        (0x0F17, 20),
        (0x0F12, 12),
        (0x0F28, 12),
        (0x0F21, 12),
        (0x0F52, 18),
        (0x0F1B, 64),
    ];
    for &(pid, leds) in counts {
        let m = models::find(pid).unwrap();
        let map = layout::build(m.layout, KeyStandard::Unknown, false, &[0; ARGB_CHANNELS]);
        assert_eq!(map.led_count(), leds, "{}", m.name);
    }
}

fn laptop_map(l: layout::Laptop, keys: KeyStandard) -> Map {
    layout::build(Layout::Laptop(l), keys, false, &[0; ARGB_CHANNELS])
}

#[test]
fn laptop_keys_follow_section_9_1() {
    use layout::Laptop;
    let ansi = laptop_map(Laptop::Blade, KeyStandard::Ansi);
    assert_eq!((ansi.rows, ansi.cols), (6, 16));
    for (name, cell) in [
        ("Esc", (0, 1)),
        ("F1", (0, 2)),
        ("F12", (0, 13)),
        ("`", (1, 1)),
        ("9", (1, 10)),
        ("0", (1, 11)),
        ("=", (1, 13)),
        ("Backspace", (1, 15)),
        ("Tab", (2, 1)),
        ("P", (2, 11)),
        ("]", (2, 13)),
        ("\\", (2, 15)),
        ("Caps Lock", (3, 1)),
        ("L", (3, 10)),
        ("'", (3, 12)),
        ("Enter", (3, 15)),
        ("Left Shift", (4, 1)),
        ("Z", (4, 3)),
        ("M", (4, 9)),
        ("/", (4, 12)),
        ("Right Shift", (4, 15)),
        ("Left Ctrl", (5, 1)),
        ("Fn", (5, 2)),
        ("Left Win", (5, 3)),
        ("Left Alt", (5, 5)),
        ("Right Alt", (5, 9)),
        ("Right Ctrl", (5, 11)),
        ("Left", (5, 12)),
        ("Up", (5, 13)),
        ("Right", (5, 14)),
        ("Down", (5, 15)),
    ] {
        assert_eq!(key(&ansi, name), [cell], "{name}");
    }
    assert!(!has_key(&ansi, "Space") && !has_key(&ansi, "#"));
    assert!(ansi.cells.iter().flatten().all(|&(_, c)| c != 0), "column 0 holds no key");
    let iso = laptop_map(Laptop::Blade, KeyStandard::Iso);
    assert_eq!(key(&iso, "#"), [(3, 13)]);
    assert_eq!(key(&iso, "\\ (ISO)"), [(4, 2)]);
    assert_eq!(key(&iso, "Enter"), [(3, 15)]);
    assert!(!has_key(&iso, "\\"));
    // The column-0 rule and the key count: 76 keys on ANSI, 77 on ISO.
    assert_eq!(ansi.led_count(), 76);
    assert_eq!(iso.led_count(), 77);
}

#[test]
fn laptop_keys_follow_section_9_2() {
    use layout::Laptop;
    let ansi = KeyStandard::Ansi;
    let b14 = laptop_map(Laptop::Blade14, ansi);
    assert_eq!((key(&b14, "Delete"), key(&b14, "Power")), (vec![(0, 14)], vec![(0, 15)]));
    let b14s = laptop_map(Laptop::Blade14Space, ansi);
    assert_eq!(key(&b14s, "Space"), [(5, 7)]);
    let p17 = laptop_map(Laptop::Blade17Pro2021, ansi);
    assert_eq!(key(&p17, "Insert"), [(0, 14)]);
    assert_eq!(key(&p17, "Delete"), [(0, 15)]);
    assert_eq!(key(&p17, "Right Fn"), [(5, 10)]);
    let a21 = laptop_map(Laptop::Blade15Advanced2021, ansi);
    assert_eq!(key(&a21, "\\"), [(2, 14)]);
    assert_eq!(key(&a21, "Enter"), [(3, 14)]);
    assert_eq!(key(&a21, "Right Shift"), [(4, 14), (4, 15)]);
    assert_eq!(key(&a21, "Space"), [(5, 8)]);
    assert_eq!(key(&a21, "F1"), [(0, 2)], "row 0 as 9.1");
    let a22 = laptop_map(Laptop::Blade15Advanced2022, ansi);
    assert_eq!(key(&a22, "Power"), [(0, 15)]);
    assert_eq!(key(&a22, "Enter"), [(3, 15)]);
    assert_eq!(key(&a22, "Right Shift"), [(4, 14), (4, 15)]);
    let d18 = laptop_map(Laptop::Blade15Of2018, ansi);
    for (name, cell) in [
        ("Up", (4, 13)),
        ("Left", (5, 12)),
        ("Down", (5, 13)),
        ("Right", (5, 14)),
        ("Right Fn", (5, 15)),
    ] {
        assert_eq!(key(&d18, name), [cell], "{name}");
    }
    let p19 = laptop_map(Laptop::BladePro2019, KeyStandard::Iso);
    for (name, cell) in [
        ("Up", (4, 13)),
        ("Down", (5, 14)),
        ("Right", (5, 15)),
        ("Left Alt", (5, 4)),
        ("Right Alt", (5, 9)),
        ("Right Fn", (5, 10)),
        ("#", (3, 13)),
    ] {
        assert_eq!(key(&p19, name), [cell], "{name}");
    }
    let b16 = laptop_map(Laptop::Blade16, ansi);
    assert_eq!(key(&b16, "Power"), [(0, 15)]);
    assert_eq!(key(&b16, "Right Fn"), [(5, 10)]);
    // Models without an entry name neither (0,14) nor (0,15).
    let plain = laptop_map(Laptop::Blade, ansi);
    assert!(!plain.cells.iter().flatten().any(|&c| c == (0, 14) || c == (0, 15)));
    // Each product gets its own (razer-2.md 2.1).
    for (pid, l) in [
        (0x0270, Laptop::Blade14),
        (0x026A, Laptop::Blade14),
        (0x028C, Laptop::Blade14Space),
        (0x029D, Laptop::Blade14Space),
        (0x0279, Laptop::Blade17Pro2021),
        (0x0276, Laptop::Blade15Advanced2021),
        (0x028A, Laptop::Blade15Advanced2022),
        (0x0233, Laptop::Blade15Of2018),
        (0x0234, Laptop::BladePro2019),
        (0x029F, Laptop::Blade16),
        (0x0225, Laptop::BladePro2017),
        (0x022F, Laptop::BladePro2017),
    ] {
        assert_eq!(models::find(pid).unwrap().layout, Layout::Laptop(l), "1532:{pid:04x}");
    }
}

#[test]
fn the_blade_pro_2017_follows_section_9_3() {
    let map = laptop_map(layout::Laptop::BladePro2017, KeyStandard::Ansi);
    assert_eq!((map.rows, map.cols), (6, 25));
    for (name, cell) in [
        ("Esc", (0, 2)),
        ("F1", (0, 3)),
        ("F12", (0, 14)),
        ("Insert", (0, 15)),
        ("Delete", (0, 17)),
        ("Mute", (0, 24)),
        ("`", (1, 2)),
        ("1", (1, 3)),
        ("0", (1, 12)),
        ("=", (1, 14)),
        ("Backspace", (1, 15)),
        ("Q", (2, 4)),
        ("]", (2, 15)),
        ("\\", (2, 17)),
        ("Caps Lock", (3, 1)),
        ("A", (3, 4)),
        ("'", (3, 14)),
        ("Enter", (3, 18)),
        ("Left Shift", (4, 0)),
        ("Z", (4, 4)),
        ("/", (4, 13)),
        ("Up", (4, 14)),
        ("Right Shift", (4, 18)),
        ("Space", (5, 7)),
        ("Right Fn", (5, 16)),
    ] {
        assert_eq!(key(&map, name), [cell], "{name}");
    }
    assert_eq!(strips(&map), [("Touchpad", 18)]);
}

#[test]
fn the_seiren_emote_picture_follows_section_9_6() {
    let map = layout::build(Layout::Picture, KeyStandard::Unknown, false, &[0; ARGB_CHANNELS]);
    assert_eq!((map.rows, map.cols), (4, 16));
    // Picture row p, column q: frame row p / 2, column (p mod 2) × 8 + q.
    assert_eq!(map.cells[0], [(0, 0)]);
    assert_eq!(map.cells[7], [(0, 7)]);
    assert_eq!(map.cells[8], [(0, 8)]);
    assert_eq!(map.cells[17], [(1, 1)]);
    assert_eq!(map.cells[63], [(3, 15)]);
    assert!(matches!(
        map.zones[0].layout,
        ZoneLayout::Matrix { width: 8, height: 8, .. }
    ));
}

#[test]
fn razer_2_names_and_kinds() {
    for (pid, name, kind) in [
        (0x0270, "Razer Blade 14 (2021)", DeviceKind::Keyboard),
        (0x0F03, "Razer Tiamat 7.1 V2", DeviceKind::Headset),
        (0x0F12, "Razer Raptor 27", DeviceKind::Display),
        (0x0F09, "Razer Chroma HDK", DeviceKind::LedStrip),
        (0x0F07, "Razer Chroma Mug Holder", DeviceKind::Other),
    ] {
        let rig = connect(pid, echo).unwrap();
        assert_eq!(rig.dev.info().name, name);
        assert_eq!(rig.dev.info().kind, kind);
    }
}

#[test]
fn parts_on_an_argb_channel_fit_in_its_size_which_is_never_written() {
    let script = |s: &[u8]| match cmd_of(s) {
        Cmd::ARGB_SIZES => vec![reply(s, status::OK, &[0x06, 0x01, 0x10])],
        _ => echo(s),
    };
    let mut plain = connect(0x0F1F, script).unwrap();
    plain.dev.start().unwrap();
    let colours = plain.colours.clone().unwrap();
    colours.clear();
    let frame: Vec<Rgb> = (0..16).map(|i| Rgb::new(i, 1, 2)).collect();
    plain.dev.write_frame(&frame).unwrap();
    let want = colours.sent();

    let rig = connect(0x0F1F, script).unwrap();
    let (io, colours) = (rig.io.clone(), rig.colours.clone().unwrap());
    let mut dev = with_parts(rig.dev);
    let setup = dev.setup().unwrap();
    assert_eq!(setup.limits["limits"][0]["fixed"], true);
    assert_eq!(setup.limits["limits"][0]["max_leds"], 16);
    io.clear();
    dev.set_setup(&serde_json::json!({ "channels": [{ "devices": [{ "component": "generic.argb.fan120_12" }] }] })).unwrap();
    assert!(io.sent().is_empty(), "nothing is written to the controller");
    let zones: Vec<(&str, usize)> = dev.zones().iter().map(|z| (z.name.as_str(), z.led_count)).collect();
    assert_eq!(zones, [("Channel 1 · 1 · ARGB fan 120 mm, 12 LEDs", 12), ("Channel 1 · 2 · Rest of the channel (4 LEDs)", 4)]);
    dev.start().unwrap();
    colours.clear();
    dev.write_frame(&frame).unwrap();
    assert_eq!(colours.sent(), want, "the same 16 colours");
    // It doesn't grow.
    let e = dev
        .set_setup(&serde_json::json!({ "channels": [{ "devices": [{ "component": "generic.argb.fan120_16" }, { "leds": 1 }] }] }))
        .unwrap_err()
        .to_string();
    assert!(e.contains("1 too many"), "{e}");
    assert!(dev.set_zone_size(0, 20).is_err());
}
