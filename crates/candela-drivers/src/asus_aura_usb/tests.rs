//! Tests from the description's golden packets and tables
//! (`docs/protocols/asus-aura-usb.md`, section 13), its sequences (section 7), what
//! section 14.3 asks of the driver, and its forbidden list (section 11). The
//! controller is [`Board`]: it answers the queries of section 4 as a board would and
//! keeps everything the driver sends in a [`MockIo`].

use super::*;
use crate::hid_util::MockIo;
use serde_json::json;
use std::sync::{Arc, Mutex, MutexGuard};

// ---------------------------------------------------------------------------
// The controller

/// The user's ROG STRIX X670E-E GAMING WIFI as section 13 writes its table (the rest
/// zero): three ARGB headers in Gen 1 mode, 4 LEDs on the fixed channel, 7 colour
/// slots, `03` at 0x1D.
const USER: &str = "1E 9F 03  01 00 00 78 3C 00  01 00 00 78 3C 00  01 00 00 78 3C 00 \
                    00 00 00 00 00 00  04 07 03  01 F4  00 00 00 00";
/// A table in Gen 2 state (ROG STRIX X870-A), as section 13 writes it.
const X870A_GEN2: &str = "10 1F 03  01 02 00 78 3C 00  01 02 00 78 3C 00  01 02 00 78 3C 00 \
                          00 00 00 00 00 00  03 06 03  01 F4  01 01 01 00";
/// Channel types like the B760-F's (section 13): fixed on 0 to 2 (any low nibble),
/// ARGB headers 1 to 3 on 3 to 5.
const B760F: &[u8] = &[0x10, 0x13, 0x1F, 0x20, 0x21, 0x22];
/// The other numbering: ARGB headers on 0 to 2, the fixed LEDs on 3.
const HEADERS_FIRST: &[u8] = &[0x20, 0x21, 0x22, 0x10];

/// Bytes from hex pairs separated by spaces.
fn bytes(hex: &str) -> Vec<u8> {
    hex.split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect()
}

/// A 65-byte packet: `hex`, then zeros.
fn packet(hex: &str) -> Vec<u8> {
    let mut p = bytes(hex);
    assert!(p.len() <= PACKET_LEN);
    p.resize(PACKET_LEN, 0);
    p
}

/// A 60-byte config table: `hex`, then zeros.
fn table(hex: &str) -> [u8; TABLE_LEN] {
    let b = bytes(hex);
    let mut t = [0u8; TABLE_LEN];
    t[..b.len()].copy_from_slice(&b);
    t
}

/// A direct-colour packet: its first five bytes, then `colors`.
fn colours(head: &str, colors: &[Rgb]) -> Vec<u8> {
    let mut p = bytes(head);
    for c in colors {
        p.extend([c.r, c.g, c.b]);
    }
    p.resize(PACKET_LEN, 0);
    p
}

/// `EC 35 cc 00 00 FF` for each of `channels`.
fn modes(channels: impl IntoIterator<Item = u8>) -> Vec<Vec<u8>> {
    channels
        .into_iter()
        .map(|cc| packet(&format!("EC 35 {cc:02X} 00 00 FF")))
        .collect()
}

/// What a board answers, and how.
struct State {
    /// `None`: no reply to `EC 82`.
    firmware: Option<String>,
    /// `None`: no reply to `EC B0`.
    table: Option<[u8; TABLE_LEN]>,
    /// The type byte of each effect channel from 0; channels after the list answer
    /// type 00. `None`: no reply to `EC B1` at all.
    channels: Option<Vec<u8>>,
    /// Channels from this one on don't answer.
    silent_from: Option<u8>,
    /// Asked for this channel, the reply names channel 0.
    misnumbered: Option<u8>,
    /// The channel `EC 31 cc` picked.
    selected: u8,
    /// Reports that come before the next reply.
    noise: Vec<Vec<u8>>,
    /// Every description comes twice: the late copy stays in the queue.
    twice: bool,
    /// The Gen 1 switch takes: every header record says Gen 1 after it.
    switch_takes: bool,
    /// The write this many writes from now fails with this error.
    fail: Option<(usize, &'static str)>,
    /// When each write went out.
    times: Vec<Instant>,
}

/// A controller for the tests.
#[derive(Clone)]
struct Board {
    mock: MockIo,
    state: Arc<Mutex<State>>,
}

impl Board {
    fn new(firmware: &str, table_hex: &str, channels: Option<&[u8]>) -> Self {
        Board {
            mock: MockIo::new(),
            state: Arc::new(Mutex::new(State {
                firmware: Some(firmware.to_string()),
                table: Some(table(table_hex)),
                channels: channels.map(<[u8]>::to_vec),
                silent_from: None,
                misnumbered: None,
                selected: 0,
                noise: Vec::new(),
                twice: false,
                switch_takes: true,
                fail: None,
                times: Vec::new(),
            })),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn writes(&self) -> Vec<Vec<u8>> {
        self.mock.writes()
    }

    /// Forgets what was sent so far.
    fn clear(&self) {
        self.mock.clear();
        self.state().times.clear();
    }

    /// The `n`th write from now (counting from 1) fails with `error`.
    fn fail_write(&self, n: usize, error: &'static str) {
        self.state().fail = Some((n, error));
    }
}

impl HidIo for Board {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let mut s = self.state.lock().unwrap();
        if let Some((n, error)) = s.fail {
            s.fail = (n > 1).then(|| (n - 1, error));
            if n == 1 {
                return Err(DeviceError::Io(error.into()));
            }
        }
        let written = self.mock.write(data)?;
        s.times.push(Instant::now());
        let mut replies = Vec::new();
        match (data[0], data[1]) {
            (0xEC, 0x82) => {
                if let Some(name) = &s.firmware {
                    let mut r = packet("EC 02");
                    r[2..2 + name.len()].copy_from_slice(name.as_bytes());
                    replies.push(r);
                }
            }
            (0xEC, 0xB0) => {
                if let Some(t) = &s.table {
                    let mut r = packet("EC 30");
                    r[4..4 + TABLE_LEN].copy_from_slice(t);
                    replies.push(r);
                }
            }
            (0xEC, 0x31) => s.selected = data[2],
            (0xEC, 0xB1) => {
                let cc = s.selected;
                if let Some(list) = &s.channels
                    && s.silent_from.is_none_or(|from| cc < from)
                {
                    let kind = list.get(usize::from(cc)).copied().unwrap_or(0);
                    let named = if s.misnumbered == Some(cc) { 0 } else { cc };
                    let r = packet(&format!("EC 31 {named:02X} {kind:02X} 00 78"));
                    if s.twice {
                        replies.push(r.clone());
                    }
                    replies.push(r);
                }
            }
            (0xEC, 0x52) if s.switch_takes => {
                if let Some(t) = &mut s.table {
                    for i in 0..MAX_ARGB_HEADERS {
                        t[TABLE_RECORDS + RECORD_LEN * i + 1] = 0;
                    }
                }
            }
            _ => {}
        }
        if !replies.is_empty() {
            for n in std::mem::take(&mut s.noise) {
                self.mock.push_reply(n);
            }
        }
        for r in replies {
            self.mock.push_reply(r);
        }
        Ok(written)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.mock.read_timeout(buf, timeout_ms)
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.mock.send_feature_report(data)
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.mock.get_feature_report(buf)
    }
}

/// A controller of its own for every test.
fn meta(pid: u16) -> Meta {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Meta {
        id: format!("asus_aura_usb:test{n}"),
        name: "ASUS test board".into(),
        location: "/dev/hidraw-test".into(),
        serial: None,
        pid,
        spec: None,
    }
}

/// The user's board, as Candela finds it by its DMI name.
fn user_meta() -> Meta {
    Meta {
        name: "ASUS ROG STRIX X670E-E GAMING WIFI".into(),
        spec: board::find("ROG STRIX X670E-E GAMING WIFI"),
        ..meta(0x19AF)
    }
}

/// A board opened, with what opening sent forgotten.
fn opened(board: &Board, meta: Meta) -> AuraUsb<Board> {
    let dev = AuraUsb::new(board.clone(), meta).unwrap();
    board.clear();
    dev
}

/// The user's board, its channels described as `channels`.
fn user_board(channels: Option<&[u8]>) -> (AuraUsb<Board>, Board) {
    let b = Board::new("AULA3-AR32-0309", USER, channels);
    (opened(&b, user_meta()), b)
}

/// Sets the ARGB headers' LED counts, from header 1.
fn size_headers(dev: &mut AuraUsb<Board>, sizes: &[usize]) {
    let first = dev.board.first_argb_zone();
    for (i, &n) in sizes.iter().enumerate() {
        dev.set_zone_size(first + i, n).unwrap();
    }
}

fn effect_messages(b: &Board) -> usize {
    b.writes().iter().filter(|w| w[1] == CMD_EFFECT).count()
}

// ---------------------------------------------------------------------------
// The config table (sections 4.2, 13 and 14.1)

#[test]
fn the_users_table_reads_as_section_14_1_says() {
    let t = table(USER);
    let l = BoardLayout::from_table(&t);
    // Three ARGB headers, all in Gen 1 mode; 4 LEDs on the fixed channel.
    assert_eq!((l.argb_headers, l.fixed_leds()), (3, 4));
    assert!(!l.any_gen2());
    assert_eq!(l.modes_text(), "Gen1, Gen1, Gen1");
    // 0x1D (03) isn't the number of 12 V headers: the table alone makes none.
    assert_eq!((l.onboard, l.rgb_headers), (4, 0));
    // The spec page's one 12 V header: 3 board LEDs, then the header.
    let spec = board::find("ROG STRIX X670E-E GAMING WIFI").unwrap();
    assert_eq!(spec.product, "asus.rog_strix_x670e_e");
    let l = l.with_rgb_headers(spec.rgb_headers);
    assert_eq!((l.onboard, l.rgb_headers, l.fixed_leds()), (3, 1, 4));
    // 7 colour slots: the table's own sum of 0x02 and 0x1B (the driver needs neither).
    assert_eq!(t[0x1C], t[0x02] + t[0x1B]);
}

#[test]
fn the_other_tables_of_section_13() {
    // Gen 2 state (ROG STRIX X870-A): every header in Gen 2.
    let l = BoardLayout::from_table(&table(X870A_GEN2));
    assert_eq!((l.argb_headers, l.fixed_leds()), (3, 3));
    assert!(l.gen2(0) && l.gen2(1) && l.gen2(2) && !l.gen2(3));
    assert_eq!(l.modes_text(), "Gen2, Gen2, Gen2");
    // No onboard LEDs (TUF B650E-E, B860M MAX): the user's table with 00 03 03.
    let mut t = table(USER);
    t[0x1B..0x1E].copy_from_slice(&[0x00, 0x03, 0x03]);
    let l = BoardLayout::from_table(&t);
    assert_eq!((l.argb_headers, l.fixed_leds()), (3, 0));
    // ProArt Z690-Creator: two headers, a zero record for the third, 01 03 02.
    let mut t = table(USER);
    t[0x02] = 2;
    t[0x0F..0x15].fill(0);
    t[0x1B..0x1E].copy_from_slice(&[0x01, 0x03, 0x02]);
    let l = BoardLayout::from_table(&t);
    assert_eq!((l.argb_headers, l.onboard, l.rgb_headers), (2, 1, 0));
    assert_eq!(l.modes_text(), "Gen1, Gen1");
    // Never more than four ARGB headers (direct channel 4 is the fixed one).
    let mut t = [0u8; TABLE_LEN];
    t[0x02] = 6;
    assert_eq!(BoardLayout::from_table(&t).argb_headers, 4);
    assert_eq!(BoardLayout::from_table(&[0; TABLE_LEN]).modes_text(), "none");
}

#[test]
fn the_users_board_gets_its_zones() {
    let (dev, _b) = user_board(Some(B760F));
    let zones: Vec<_> = dev
        .zones()
        .iter()
        .map(|z| (z.name.as_str(), z.led_count, z.resizable))
        .collect();
    assert_eq!(
        zones,
        [
            ("Onboard LEDs", 3, None),
            ("RGB_HEADER1", 1, None),
            ("ADD_GEN2_1", 0, Some([0, 500])),
            ("ADD_GEN2_2", 0, Some([0, 500])),
            ("ADD_GEN2_3", 0, Some([0, 500])),
        ]
    );
    assert_eq!(dev.info().product.as_deref(), Some("asus.rog_strix_x670e_e"));
    // A board Candela doesn't know with the same table: no 12 V rails made up from
    // 0x1D, four onboard LEDs (the last ones may be 12 V headers, the note says).
    let b = Board::new("AULA3-AR32-0309", USER, Some(B760F));
    let dev = opened(&b, meta(0x19AF));
    let names: Vec<_> = dev
        .zones()
        .iter()
        .map(|z| (z.name.as_str(), z.led_count))
        .collect();
    assert_eq!(
        names,
        [
            ("Onboard LEDs", 4),
            ("ARGB header 1", 0),
            ("ARGB header 2", 0),
            ("ARGB header 3", 0)
        ]
    );
    assert!(dev.capabilities().notes.iter().any(|n| n.contains("12 V")));
}

// ---------------------------------------------------------------------------
// Opening and the channel descriptions (sections 4.6, 7 and 13)

#[test]
fn opening_asks_name_table_and_each_channel_until_the_list_ends() {
    let b = Board::new("AULA3-AR32-0309", USER, Some(B760F));
    let dev = AuraUsb::new(b.clone(), user_meta()).unwrap();
    let mut expected = vec![packet("EC 82"), packet("EC B0")];
    for cc in 0..=6u8 {
        expected.push(packet(&format!("EC 31 {cc:02X}")));
        expected.push(packet("EC B1"));
    }
    assert_eq!(b.writes(), expected);
    assert_eq!(dev.info().firmware.as_deref(), Some("AULA3-AR32-0309"));
    assert_eq!(
        dev.effects,
        EffectMap {
            fixed: vec![0, 1, 2],
            headers: vec![Some(3), Some(4), Some(5)],
            described: true,
        }
    );
    assert_eq!(dev.options()[1].value, json!("Colour cycle (hardware effect)"));
}

#[test]
fn descriptions_are_read_as_section_13_gives_them() {
    let fixed = |cc: u8| {
        Description::Channel(Described {
            channel: cc,
            kind: Kind::Fixed,
        })
    };
    // Fixed: any low nibble, any limit byte.
    for t in [0x10, 0x11, 0x1F] {
        for limit in [0x00, 0x01, 0x78, 0xFF] {
            let reply = packet(&format!("EC 31 01 {t:02X} 00 {limit:02X}"));
            assert_eq!(parse_description(&reply, 1), fixed(1));
        }
    }
    // Types 20, 21, 22: ARGB headers 1, 2, 3 (counted from 0 in the type).
    for (cc, t, header) in [(3, 0x20, 0), (4, 0x21, 1), (5, 0x22, 2)] {
        let reply = packet(&format!("EC 31 {cc:02X} {t:02X} 00 78"));
        assert_eq!(
            parse_description(&reply, cc),
            Description::Channel(Described {
                channel: cc,
                kind: Kind::Header(header),
            })
        );
    }
    // Type 00: the end of the list.
    assert_eq!(parse_description(&packet("EC 31 06 00"), 6), Description::End);
    // A reply for another channel ends it too.
    assert_eq!(
        parse_description(&packet("EC 31 02 10 00 01"), 3),
        Description::Other(2)
    );
    // A type nobody has described is listed, never driven.
    assert_eq!(
        parse_description(&packet("EC 31 07 30 00 00"), 7),
        Description::Channel(Described {
            channel: 7,
            kind: Kind::Other,
        })
    );
    let map = EffectMap::from_descriptions(
        &[
            Described {
                channel: 0,
                kind: Kind::Other,
            },
            Described {
                channel: 1,
                kind: Kind::Header(1),
            },
        ],
        3,
    )
    .unwrap();
    assert_eq!(
        map,
        EffectMap {
            fixed: vec![],
            headers: vec![None, Some(1), None],
            described: true,
        }
    );
    assert_eq!(EffectMap::from_descriptions(&[], 3), None);
}

#[test]
fn both_numberings_come_from_the_descriptions() {
    // Like the B760-F (fixed 0-2, headers 3-5): six mode messages, 00 to 05.
    let (mut dev, b) = user_board(Some(B760F));
    size_headers(&mut dev, &[20, 20, 20]);
    dev.start().unwrap();
    assert_eq!(b.writes(), modes(0..=5));
    // Headers 0-2 and the fixed LEDs on 3: the same bytes for channels 0 to 3 only.
    let (mut dev, b) = user_board(Some(HEADERS_FIRST));
    assert_eq!(
        dev.effects,
        EffectMap {
            fixed: vec![3],
            headers: vec![Some(0), Some(1), Some(2)],
            described: true,
        }
    );
    size_headers(&mut dev, &[20, 20, 20]);
    dev.start().unwrap();
    assert_eq!(b.writes(), modes(0..=3));
}

#[test]
fn without_descriptions_the_firmware_name_decides() {
    let l = BoardLayout::from_table(&table(USER));
    let guess = |fw: &str, l: &BoardLayout| EffectMap::guess(fw, l);
    // AULA3-AR32: headers 0-2, the fixed LEDs on 3.
    assert_eq!(
        guess("AULA3-AR32-0309", &l),
        EffectMap {
            fixed: vec![3],
            headers: vec![Some(0), Some(1), Some(2)],
            described: false,
        }
    );
    // Other names: the fixed LEDs on 0, headers 1-3.
    for fw in ["AULA3-6K75-0207", "AULA3-AR42-0222", ""] {
        assert_eq!(
            guess(fw, &l),
            EffectMap {
                fixed: vec![0],
                headers: vec![Some(1), Some(2), Some(3)],
                described: false,
            }
        );
    }
    // No fixed LEDs: headers from 0 either way.
    let mut t = table(USER);
    t[0x1B] = 0;
    let bare = BoardLayout::from_table(&t);
    for fw in ["AULA3-AR32-0309", "AULA3-6K75-0207"] {
        assert_eq!(
            guess(fw, &bare),
            EffectMap {
                fixed: vec![],
                headers: vec![Some(0), Some(1), Some(2)],
                described: false,
            }
        );
    }
}

#[test]
fn a_controller_that_describes_nothing_gets_the_guess_and_no_hardware_effect() {
    let b = Board::new("AULA3-AR32-0309", USER, None);
    let mut dev = AuraUsb::new(b.clone(), user_meta()).unwrap();
    // Channel 0 asked twice (section 5), then the guess from the firmware name.
    assert_eq!(
        b.writes(),
        [
            packet("EC 82"),
            packet("EC B0"),
            packet("EC 31 00"),
            packet("EC B1"),
            packet("EC 31 00"),
            packet("EC B1"),
        ]
    );
    assert!(!dev.effects.described);
    b.clear();
    size_headers(&mut dev, &[30, 0, 0]);
    dev.start().unwrap();
    assert_eq!(b.writes(), modes([0, 1, 2, 3]));
    // Never a hardware effect on guessed channels, whatever is chosen.
    assert_eq!(dev.options()[1].value, json!("Keep the last colours"));
    assert_eq!(dev.options()[1].default, json!("Keep the last colours"));
    assert!(dev.options()[1].help.contains("didn't say"));
    dev.set_option(OPTION_ON_EXIT, &json!("Rainbow (hardware effect)"))
        .unwrap();
    b.clear();
    dev.stop().unwrap();
    assert!(b.writes().is_empty());
    let sleep = dev.sleep_lighting();
    assert!(sleep.off_and_dim && sleep.effects.is_empty());
    assert!(dev.show_sleep(&SleepShow::Effect("rainbow")).is_err());
    assert!(b.writes().is_empty());
    assert!(dev.capabilities().notes.iter().any(|n| n.contains("guesses")));
}

#[test]
fn the_list_ends_at_type_00_silence_another_channel_or_16() {
    let open = |b: &Board| AuraUsb::new(b.clone(), user_meta()).unwrap();
    let asked = |b: &Board| b.writes().iter().filter(|w| w[1] == CMD_SELECT).count();
    // Silent from channel 4: asked twice, then the channels described so far.
    let b = Board::new("AULA3-AR32-0309", USER, Some(B760F));
    b.state().silent_from = Some(4);
    let dev = open(&b);
    assert_eq!(asked(&b), 4 + 2);
    assert_eq!(dev.effects.headers, [Some(3), None, None]);
    assert!(dev.effects.described);
    // Channel 2's reply names channel 0: the list ends there.
    let b = Board::new("AULA3-AR32-0309", USER, Some(B760F));
    b.state().misnumbered = Some(2);
    let dev = open(&b);
    assert_eq!(asked(&b), 3);
    assert_eq!(dev.effects.fixed, [0, 1]);
    // Nothing but channels: 16 asked, no more.
    let b = Board::new("AULA3-AR32-0309", USER, Some(&[0x10; 20]));
    let dev = open(&b);
    assert_eq!(asked(&b), 16);
    assert_eq!(dev.effects.fixed, (0..16).collect::<Vec<u8>>());
    // The first reply says "no such channel": nothing described, the guess.
    let b = Board::new("AULA3-AR32-0309", USER, Some(&[]));
    let dev = open(&b);
    assert_eq!(asked(&b), 1);
    assert!(!dev.effects.described);
}

#[test]
fn stale_and_unrelated_reports_are_dropped() {
    // Every description comes twice: the late copy would pass for the next one.
    let b = Board::new("AULA3-AR32-0309", USER, Some(B760F));
    b.state().twice = true;
    let dev = AuraUsb::new(b.clone(), user_meta()).unwrap();
    assert_eq!(dev.effects.fixed, [0, 1, 2]);
    assert_eq!(dev.effects.headers, [Some(3), Some(4), Some(5)]);
    // Reports before the replies: another report id, and an Aura report of
    // another kind.
    let b = Board::new("AULA3-AR32-0218", USER, Some(B760F));
    b.state().noise = vec![vec![0x01, 0x02, 0x03], packet("EC 99")];
    let dev = AuraUsb::new(b.clone(), meta(0x18F3)).unwrap();
    assert_eq!(b.writes().len(), 2 + 2 * 7);
    assert_eq!(dev.info().firmware.as_deref(), Some("AULA3-AR32-0218"));
}

#[test]
fn the_log_line_has_every_answer_and_the_map() {
    let (mut dev, _b) = user_board(Some(B760F));
    let survey = dev.survey().unwrap();
    assert_eq!(
        survey.text(),
        "ec 31 00 10 00 78 | ec 31 01 13 00 78 | ec 31 02 1f 00 78 | ec 31 03 20 00 78 | \
         ec 31 04 21 00 78 | ec 31 05 22 00 78 | ec 31 06 00 00 78 (end)"
    );
    assert_eq!(
        dev.effects.text(&dev.layout),
        "fixed LEDs on 0, 1, 2; ARGB header 1 on 3; ARGB header 2 on 4; ARGB header 3 on 5"
    );
    let (dev, _b) = user_board(None);
    assert_eq!(
        dev.effects.text(&dev.layout),
        "fixed LEDs on 3; ARGB header 1 on 0; ARGB header 2 on 1; ARGB header 3 on 2"
    );
    let silent = Survey {
        end: "no reply for channel 0".into(),
        ..Survey::default()
    };
    assert_eq!(silent.text(), "(no reply for channel 0)");
    let map = EffectMap {
        fixed: vec![],
        headers: vec![None],
        described: true,
    };
    assert_eq!(
        map.text(&dev.layout),
        "fixed LEDs on no channel; ARGB header 1 on no channel"
    );
    assert_eq!(trimmed(&packet("EC 31 06")), bytes("EC 31 06 00 00 00"));
}

#[test]
fn missing_firmware_name_and_table() {
    // No firmware name: the guess of the other names (when nothing is described).
    let b = Board::new("", USER, None);
    b.state().firmware = None;
    let dev = AuraUsb::new(b.clone(), meta(0x19AF)).unwrap();
    assert_eq!(dev.info().firmware, None);
    assert_eq!(dev.effects.fixed, [0]);
    assert_eq!(&b.writes()[..3], [packet("EC 82"), packet("EC 82"), packet("EC B0")]);
    // No config table: the controller isn't opened, and nothing hangs.
    let b = Board::new("AULA3-AR32-0309", USER, Some(B760F));
    b.state().table = None;
    let err = AuraUsb::new(b.clone(), meta(0x19AF)).err().unwrap();
    assert!(err.to_string().contains("EC B0"), "{err}");
    assert_eq!(b.writes(), [packet("EC 82"), packet("EC B0"), packet("EC B0")]);
}

// ---------------------------------------------------------------------------
// Taking control and the frames (sections 7, 13 and 14.3)

#[test]
fn start_takes_every_fixed_channel_and_all_headers_once_one_has_leds() {
    let (mut dev, b) = user_board(Some(B760F));
    dev.start().unwrap();
    // The fixed channels 0-2. No header has LEDs: they are left to the board and keep
    // its own effect, as the note says.
    assert_eq!(b.writes(), modes([0, 1, 2]));
    assert!(dev.capabilities().notes[0].contains("left at 0 LEDs"));
    b.clear();
    dev.write_frame(&[Rgb::WHITE; 4]).unwrap();
    assert!(b.writes().iter().all(|w| w[1] == CMD_DIRECT && w[2] & 0x0F == 4));
    // Header 2 given LEDs while running: every header's channel takes direct mode with
    // the next frame, before the colours.
    b.clear();
    size_headers(&mut dev, &[0, 25, 0]);
    dev.write_frame(&[Rgb::BLACK; 4 + 25]).unwrap();
    let w = b.writes();
    assert_eq!(w[..3], modes([3, 4, 5])[..]);
    assert!(w[3..].iter().all(|w| w[1] == CMD_DIRECT));
    assert!(dev.write_frame(&[Rgb::BLACK; 5]).is_err(), "wrong length");
}

#[test]
fn a_board_without_fixed_leds_takes_its_headers_only() {
    let mut t = table(USER);
    t[0x1B..0x1E].copy_from_slice(&[0x00, 0x03, 0x03]);
    let hex: Vec<String> = t.iter().map(|b| format!("{b:02X}")).collect();
    let b = Board::new("AULA3-AR32-0309", &hex.join(" "), Some(&[0x20, 0x21, 0x22]));
    let mut dev = opened(&b, meta(0x19AF));
    assert_eq!(dev.zones().len(), 3);
    size_headers(&mut dev, &[5, 0, 5]);
    dev.start().unwrap();
    assert_eq!(b.writes(), modes([0, 1, 2]));
}

#[test]
fn a_group_the_controller_lists_no_channel_for_gets_no_mode_message_and_a_note() {
    // Fixed LEDs on 0, ARGB headers 1 and 2 on 1 and 2; header 3 isn't listed.
    let (mut dev, b) = user_board(Some(&[0x10, 0x20, 0x21]));
    size_headers(&mut dev, &[5, 5, 5]);
    dev.start().unwrap();
    assert_eq!(b.writes(), modes([0, 1, 2]));
    let notes = dev.capabilities().notes;
    assert!(
        notes.iter().any(|n| n.contains("lists no channel for ARGB header 3,")),
        "{notes:?}"
    );
    // A controller that lists every group gets no such note.
    let (dev, _) = user_board(Some(B760F));
    assert!(!dev.capabilities().notes.iter().any(|n| n.contains("lists no channel")));
}

#[test]
fn frames_on_the_users_board_match_section_13() {
    let (mut dev, b) = user_board(Some(B760F));
    size_headers(&mut dev, &[30, 0, 300]);
    dev.start().unwrap();
    assert_eq!(b.writes(), modes(0..=5));
    b.clear();
    // Board LEDs red, green, blue, the 12 V header white.
    let mut frame = vec![
        Rgb::new(0xFF, 0, 0),
        Rgb::new(0, 0xFF, 0),
        Rgb::new(0, 0, 0xFF),
        Rgb::WHITE,
    ];
    let header1: Vec<Rgb> = (0..30u8).map(|i| Rgb::new(i, 2 * i, 3 * i)).collect();
    let header3: Vec<Rgb> = (0..300usize)
        .map(|i| Rgb::new((i % 256) as u8, 7, (i / 256) as u8))
        .collect();
    frame.extend(&header1);
    frame.extend(&header3);
    dev.write_frame(&frame).unwrap();
    let mut w = b.writes();
    // ARGB header 2, without LEDs: six black packets the first time, once.
    let idle: Vec<_> = w.extract_if(.., |w| w[2] & 0x0F == 1).collect();
    assert_eq!(idle.len(), 6);
    assert!(idle.iter().all(|w| w[1] == CMD_DIRECT && w[5..].iter().all(|&x| x == 0)));
    assert_eq!(w.len(), 1 + 2 + 15);
    assert_eq!(w[0], packet("EC 40 84 00 04 FF 00 00 00 FF 00 00 00 FF FF FF FF"));
    // ARGB header 1, 30 LEDs: 20, then 10 with the show bit.
    assert_eq!(w[1], colours("EC 40 00 00 14", &header1[..20]));
    assert_eq!(w[2], colours("EC 40 80 14 0A", &header1[20..]));
    // ARGB header 3, 300 LEDs: thirteen packets from 0 to 240, then 260 as 256 + 4,
    // the last (280) with the show bit.
    for k in 0..13 {
        let head = format!("EC 40 02 {:02X} 14", 20 * k);
        assert_eq!(w[3 + k], colours(&head, &header3[20 * k..20 * k + 20]));
    }
    assert_eq!(w[16], colours("EC 40 12 04 14", &header3[260..280]));
    assert_eq!(w[17], colours("EC 40 92 18 14", &header3[280..]));
    // Unchanged: nothing; one LED changed: that channel only.
    b.clear();
    dev.write_frame(&frame).unwrap();
    assert!(b.writes().is_empty());
    frame[4 + 29] = Rgb::new(1, 1, 1);
    dev.write_frame(&frame).unwrap();
    let w = b.writes();
    assert_eq!(w.len(), 2, "header 1's two packets");
    assert_eq!(&w[1][..5], &bytes("EC 40 80 14 0A")[..]);
    assert_eq!(&w[1][32..35], &[1, 1, 1]);
}

#[test]
fn offsets_past_255_use_the_high_start_flag() {
    let colors = vec![Rgb::new(1, 2, 3); 300];
    let packets = direct_packets(2, &colors);
    assert_eq!(packets.len(), 15);
    assert_eq!(&packets[12][..5], &[0xEC, 0x40, 0x02, 240, 20]);
    assert_eq!(&packets[13][..5], &[0xEC, 0x40, 0x12, 4, 20]);
    assert_eq!(&packets[14][..5], &[0xEC, 0x40, 0x92, 24, 20]);
    assert_eq!(&packets[14][5..8], &[1, 2, 3]);
}

#[test]
fn mode_messages_go_again_in_the_first_30_s_and_never_after() {
    let (mut dev, b) = user_board(Some(B760F));
    size_headers(&mut dev, &[20, 20, 20]);
    let t0 = Instant::now();
    let at = |s: u64| t0 + Duration::from_secs(s);
    dev.start_at(t0).unwrap();
    assert_eq!(b.writes(), modes(0..=5));
    // Moving lighting, a frame every second: the six mode messages go again at 5, 15
    // and 30 s, each time before the colours, and never after: the LEDs flicker with
    // each (an X870E Extreme, 0.2.0-beta.6).
    let mut repeats = Vec::new();
    for s in 1..=400u64 {
        b.clear();
        dev.frame_at(&[Rgb::new(s as u8, 0, 0); 64], at(s)).unwrap();
        let w = b.writes();
        if effect_messages(&b) > 0 {
            assert_eq!(w[..6], modes(0..=5)[..]);
            assert_eq!(w.len(), 6 + 4, "and every channel's colours");
            repeats.push(s);
        } else {
            assert_eq!(w.len(), 4);
        }
    }
    assert_eq!(repeats, [5, 15, 30]);
    // Still lighting: an unchanged frame sends nothing, and one the service writes
    // again (after `forget_shown`) every colour, without the mode messages.
    let still = [Rgb::new(400u64 as u8, 0, 0); 64];
    b.clear();
    dev.frame_at(&still, at(401)).unwrap();
    assert!(b.writes().is_empty());
    for s in [406, 411, 416] {
        dev.forget_shown();
        dev.frame_at(&still, at(s)).unwrap();
        assert_eq!((b.writes().len(), effect_messages(&b)), (4, 0));
        b.clear();
        dev.frame_at(&still, at(s + 1)).unwrap();
        assert!(b.writes().is_empty(), "once per resend");
    }
    // Woken (stopped, then started again): the 30 s begin afresh (no table read: the
    // Gen 1 switch is off). A board opened again after it vanished gets a start of
    // its own.
    dev.set_option(OPTION_ON_EXIT, &json!("Keep the last colours"))
        .unwrap();
    dev.stop().unwrap();
    b.clear();
    let t1 = at(500);
    dev.start_at(t1).unwrap();
    assert_eq!(b.writes(), modes(0..=5));
    b.clear();
    dev.frame_at(&still, t1 + Duration::from_secs(1)).unwrap();
    assert_eq!(effect_messages(&b), 0);
    dev.frame_at(&[Rgb::WHITE; 64], t1 + Duration::from_secs(5))
        .unwrap();
    assert_eq!(effect_messages(&b), 6);
}

#[test]
fn the_repeat_schedule() {
    let t0 = Instant::now();
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let mut r = ModeRepeat::new(t0);
    assert!(!r.due(at(4_999)));
    assert!(r.due(at(5_000)));
    r.sent(at(5_300));
    assert!(!r.due(at(14_999)));
    assert!(r.due(at(15_000)));
    // Frames that came late: one time for all that is over, then never again.
    r.sent(at(31_000));
    assert!(!r.due(at(31_001)) && !r.due(at(300_000)));
    let mut late = ModeRepeat::new(t0);
    assert!(late.due(at(60_000)));
    late.sent(at(60_000));
    assert!(!late.due(at(600_000)));
}

#[test]
fn zone_sizes_are_validated() {
    let b = Board::new("AULA3-6K75-0207", USER, Some(HEADERS_FIRST));
    let mut dev = opened(&b, meta(0x1AA6));
    assert!(dev.set_zone_size(0, 3).is_err(), "the onboard LEDs are fixed");
    assert!(dev.set_zone_size(1, 501).is_err());
    assert!(dev.set_zone_size(4, 1).is_err());
    dev.set_zone_size(3, 500).unwrap();
    assert_eq!(dev.total_leds(), 504);
    // Unknown boards: a generic drawing, the chains below the board.
    let drawing = dev.drawing().unwrap();
    assert!(!drawing.exact);
    assert_eq!(drawing.leds.len(), 504);
    assert_eq!(dev.info().product, None);
}

#[test]
fn known_boards_get_their_documented_12_v_header_count() {
    // A Prime X870-P has no 12 V header: its three fixed LEDs are onboard LEDs.
    let b = Board::new("AULA3-AR32-0309", "00 00 03", Some(&[0x10, 0x20, 0x21, 0x22]));
    b.state().table.as_mut().unwrap()[0x1B..0x1E].copy_from_slice(&[3, 6, 3]);
    let spec = board::find("PRIME X870-P WIFI");
    assert_eq!(spec.unwrap().product, "asus.prime_x870_p");
    let dev = opened(&b, Meta { spec, ..meta(0x19AF) });
    let names: Vec<&str> = dev.zones().iter().map(|z| z.name.as_str()).collect();
    assert_eq!(names, ["Onboard LEDs", "ADD_GEN2_1", "ADD_GEN2_2", "ADD_GEN2_3"]);
    assert_eq!(dev.zones()[0].led_count, 3);
    assert_eq!(dev.zones()[1].resizable, Some([0, 500]));
    assert!(
        !dev.capabilities().notes.iter().any(|n| n.contains("together")),
        "no combined limit known"
    );
    // The split never changes the fixed channel's LED count.
    let l = BoardLayout::from_table(&[0; TABLE_LEN]);
    assert_eq!(l.with_rgb_headers(1), l, "no room for a 12 V header: unchanged");
}

#[test]
fn the_gen1_switch_brings_its_limit_per_header() {
    let b = Board::new("AULA3-AR32-0309", X870A_GEN2, Some(&[0x10, 0x20, 0x21, 0x22]));
    let mut dev = opened(&b, meta(0x19AF));
    size_headers(&mut dev, &[144]);
    // Not while a header has more LEDs than Gen 1 takes.
    let e = dev.set_option(OPTION_GEN1, &json!(true)).unwrap_err().to_string();
    assert!(e.contains("120"), "{e}");
    assert_eq!(dev.options()[0].value, json!(false));
    size_headers(&mut dev, &[120]);
    dev.set_option(OPTION_GEN1, &json!(true)).unwrap();
    assert_eq!(dev.zones()[1].resizable, Some([0, 120]));
    assert!(dev.set_zone_size(1, 121).is_err());
    dev.set_option(OPTION_GEN1, &json!(false)).unwrap();
    size_headers(&mut dev, &[144]);
}

#[test]
fn leds_past_the_end_of_a_shortened_header_get_black_once() {
    let (mut dev, b) = user_board(Some(B760F));
    size_headers(&mut dev, &[30, 10]);
    dev.start().unwrap();
    dev.write_frame(&[Rgb::WHITE; 4 + 40]).unwrap();
    // Header 1 from 30 to 25 LEDs: the last five go dark with the next frame.
    size_headers(&mut dev, &[25]);
    b.clear();
    dev.write_frame(&[Rgb::WHITE; 4 + 35]).unwrap();
    let mut end = vec![Rgb::WHITE; 5];
    end.resize(10, Rgb::BLACK);
    assert_eq!(
        b.writes(),
        [
            colours("EC 40 00 00 14", &[Rgb::WHITE; 20]),
            colours("EC 40 80 14 0A", &end)
        ]
    );
    // Once: the next frame carries the header's own LEDs only.
    b.clear();
    dev.forget_shown();
    dev.write_frame(&[Rgb::WHITE; 4 + 35]).unwrap();
    assert!(b.writes().contains(&colours("EC 40 80 14 05", &[Rgb::WHITE; 5])));
    // To 0 while running: all of it dark, then nothing more.
    size_headers(&mut dev, &[0]);
    b.clear();
    dev.write_frame(&[Rgb::WHITE; 4 + 10]).unwrap();
    assert_eq!(
        b.writes(),
        [
            colours("EC 40 00 00 14", &[Rgb::BLACK; 20]),
            colours("EC 40 80 14 05", &[Rgb::BLACK; 5])
        ]
    );
    b.clear();
    dev.write_frame(&[Rgb::WHITE; 4 + 10]).unwrap();
    assert!(b.writes().is_empty());
    // (Header 1 gets a black packet whenever another header's colours change.)
    dev.write_frame(&[Rgb::BLACK; 4 + 10]).unwrap();
    assert!(b.writes().contains(&colours("EC 40 80 00 14", &[Rgb::BLACK; 20])));
    // To 0 while stopped: the header is the board's again and gets nothing.
    dev.stop().unwrap();
    size_headers(&mut dev, &[0, 0]);
    dev.start().unwrap();
    b.clear();
    dev.write_frame(&[Rgb::WHITE; 4]).unwrap();
    assert!(b.writes().iter().all(|w| w[2] & 0x0F == 4), "the fixed channel only");
}

#[test]
fn the_x870e_extreme_gets_its_header_names_and_limits() {
    let b = Board::new("AULA3-AR32-0218", "00 00 04", Some(&[0x20, 0x21, 0x22, 0x23]));
    let spec = board::find("ROG CROSSHAIR X870E EXTREME");
    let mut dev = opened(&b, Meta { spec, ..meta(0x1AA6) });
    let names: Vec<&str> = dev.zones().iter().map(|z| z.name.as_str()).collect();
    assert_eq!(
        names,
        ["ADD_GEN2_12 · plug 1", "ADD_GEN2_12 · plug 2", "ADD_GEN2_3", "ADD_GEN2_4"]
    );
    assert_eq!(dev.zones()[0].resizable, Some([0, 120]));
    assert!(dev.set_zone_size(2, 121).is_err(), "120 per header (Gen1)");
    dev.set_zone_size(2, 120).unwrap();
    dev.set_zone_size(0, 30).unwrap();
    assert_eq!(dev.total_leds(), 150);
    let drawing = dev.drawing().unwrap();
    assert!(drawing.exact);
    assert_eq!(drawing.product.id, "asus.rog_crosshair_x870e_extreme");
    assert_eq!(drawing.leds.len(), 150);
    assert_eq!(
        dev.info().product.as_deref(),
        Some("asus.rog_crosshair_x870e_extreme")
    );
    assert!(dev.capabilities().notes.iter().any(|n| n.contains("120")));
    // ADD_GEN2_3 is direct channel 2 (the header order is a guess from the manual):
    // 120 LEDs in 6 packets.
    dev.start().unwrap();
    assert_eq!(b.writes(), modes([0, 1, 2, 3]));
    dev.write_frame(&vec![Rgb::WHITE; 150]).unwrap();
    let direct: Vec<u8> = b
        .writes()
        .iter()
        .filter(|w| w[1] == CMD_DIRECT)
        .map(|w| w[2] & 0x0F)
        .collect();
    assert_eq!(direct.iter().filter(|&&c| c == 2).count(), 6);
    assert_eq!(direct.iter().filter(|&&c| c == 0).count(), 2);
}

// ---------------------------------------------------------------------------
// The Gen 1 switch is the user's choice, off by default, at most once per open
// (asus-save-semantics.md question 1: whether the board stores it is unknown).

/// How many Gen 1 switches went out.
fn gen1_sent(b: &Board) -> usize {
    b.writes().iter().filter(|w| w[1] == 0x52).count()
}

#[test]
fn the_users_board_gets_no_gen1_switch() {
    let (mut dev, b) = user_board(Some(B760F));
    size_headers(&mut dev, &[20, 20, 20]);
    dev.set_option(OPTION_GEN1, &json!(true)).unwrap();
    dev.start().unwrap();
    dev.stop().unwrap();
    dev.start().unwrap();
    assert_eq!(gen1_sent(&b), 0);
    // The allow-list wouldn't let it out either: the table says Gen 1.
    assert!(dev.write(&packet("EC 52 53 00 01").try_into().unwrap()).is_err());
    assert_eq!(gen1_sent(&b), 0);
}

#[test]
fn no_gen1_switch_without_the_users_option() {
    let b = Board::new("AULA3-AR32-0309", X870A_GEN2, Some(&[0x10, 0x20, 0x21, 0x22]));
    let mut dev = opened(&b, meta(0x19AF));
    let option = &dev.options()[0];
    assert_eq!(option.key, OPTION_GEN1);
    assert_eq!(option.label, "Switch the ARGB headers to Gen 1");
    assert_eq!(option.value, json!(false));
    assert_eq!(option.default, json!(false));
    assert!(option.help.contains("may store this switch"));
    assert!(option.help.contains("can't undo it"));
    // Every header in Gen 2 and driven: direct mode and frames as before, no switch,
    // and no table read for it at the next start either.
    size_headers(&mut dev, &[20, 20, 20]);
    dev.start().unwrap();
    assert_eq!(b.writes(), modes([0, 1, 2, 3]));
    dev.write_frame(&[Rgb::WHITE; 63]).unwrap();
    dev.stop().unwrap();
    b.clear();
    dev.start().unwrap();
    assert_eq!(b.writes(), modes([0, 1, 2, 3]));
    assert_eq!(gen1_sent(&b), 0);
    // The allow-list refuses it while the option is off, Gen 2 or not.
    assert!(matches!(
        dev.write(&packet("EC 52 53 00 01").try_into().unwrap()),
        Err(DeviceError::Protocol(_))
    ));
    assert_eq!(gen1_sent(&b), 0);
    // A value saved under the old key (on by default, no warning) is ignored.
    dev.set_option("argb_gen1", &json!(true)).unwrap();
    dev.stop().unwrap();
    dev.start().unwrap();
    assert_eq!(gen1_sent(&b), 0);
    assert_eq!(dev.options()[0].value, json!(false));
}

#[test]
fn the_gen1_switch_goes_out_once_when_turned_on_and_a_driven_header_reports_gen2() {
    let b = Board::new("AULA3-AR32-0309", X870A_GEN2, Some(&[0x10, 0x20, 0x21, 0x22]));
    let mut dev = opened(&b, meta(0x19AF));
    // Restored before the start: nothing goes out yet.
    dev.set_option(OPTION_GEN1, &json!(true)).unwrap();
    assert!(b.writes().is_empty());
    // Gen 2 headers, but none with LEDs: no switch.
    dev.start().unwrap();
    assert_eq!(b.writes(), modes([0]));
    dev.stop().unwrap();
    // ARGB header 1 given LEDs: the table again, the switch, 50 ms, the table once
    // more to see it took, the channels again, then direct mode.
    size_headers(&mut dev, &[20]);
    b.clear();
    dev.start().unwrap();
    let mut expected = vec![packet("EC B0"), packet("EC 52 53 00 01"), packet("EC B0")];
    for cc in 0..=4u8 {
        expected.push(packet(&format!("EC 31 {cc:02X}")));
        expected.push(packet("EC B1"));
    }
    expected.extend(modes([0, 1, 2, 3]));
    assert_eq!(b.writes(), expected);
    let times = b.state().times.clone();
    assert!(times[2] - times[1] >= GEN1_SETTLE, "{:?}", times[2] - times[1]);
    assert_eq!(dev.layout.modes_text(), "Gen1, Gen1, Gen1");
    // Not again: the next start reads no table, and the allow-list refuses it.
    dev.stop().unwrap();
    b.clear();
    dev.start().unwrap();
    assert_eq!(b.writes(), modes([0, 1, 2, 3]));
    assert!(dev.write(&packet("EC 52 53 00 01").try_into().unwrap()).is_err());
    // After wake the board is back in Gen 2 mode: still not again (once per open),
    // not even through the allow-list.
    dev.stop().unwrap();
    b.state().table = Some(table(X870A_GEN2));
    dev.gate.set_gen2(true);
    b.clear();
    dev.start().unwrap();
    dev.write_frame(&[Rgb::WHITE; 23]).unwrap();
    assert_eq!(gen1_sent(&b), 0);
    assert!(dev.write(&packet("EC 52 53 00 01").try_into().unwrap()).is_err());
    assert_eq!(gen1_sent(&b), 0);
}

#[test]
fn a_gen1_switch_that_doesnt_take_isnt_repeated() {
    let b = Board::new("AULA3-AR32-0309", X870A_GEN2, Some(&[0x10, 0x20, 0x21, 0x22]));
    b.state().switch_takes = false;
    let mut dev = opened(&b, meta(0x19AF));
    dev.set_option(OPTION_GEN1, &json!(true)).unwrap();
    size_headers(&mut dev, &[20, 20, 20]);
    dev.start().unwrap();
    assert_eq!(gen1_sent(&b), 1);
    // Still Gen 2: neither a frame nor the next start sends it again.
    dev.write_frame(&[Rgb::WHITE; 63]).unwrap();
    dev.stop().unwrap();
    dev.start().unwrap();
    assert_eq!(gen1_sent(&b), 1);
    // Unless the user turns the option off and on again while it runs.
    dev.set_option(OPTION_GEN1, &json!(false)).unwrap();
    assert_eq!(gen1_sent(&b), 1, "turning it off sends nothing");
    dev.set_option(OPTION_GEN1, &json!(true)).unwrap();
    assert_eq!(gen1_sent(&b), 2);
}

#[test]
fn a_gen1_switch_while_running_takes_every_channel_again() {
    let b = Board::new("AULA3-AR32-0309", X870A_GEN2, Some(&[0x10, 0x20, 0x21, 0x22]));
    let mut dev = opened(&b, meta(0x19AF));
    dev.set_option(OPTION_GEN1, &json!(true)).unwrap();
    let t0 = Instant::now();
    let at = |s: u64| t0 + Duration::from_secs(s);
    // Gen 2 headers, none with LEDs: the fixed channel only, no switch.
    dev.start_at(t0).unwrap();
    dev.frame_at(&[Rgb::WHITE; 3], at(1)).unwrap();
    // ARGB header 1 given LEDs past the first 30 s: the switch first, then direct
    // mode on every driven channel (the fixed one again too) and every group's
    // colours, with that frame.
    size_headers(&mut dev, &[20]);
    b.clear();
    dev.frame_at(&[Rgb::WHITE; 3 + 20], at(40)).unwrap();
    dev.frame_at(&[Rgb::WHITE; 3 + 20], at(40)).unwrap();
    let w = b.writes();
    assert_eq!(w[0], packet("EC 52 53 00 01"));
    // (Then headers 2 and 3, without LEDs, go dark: six packets each.)
    let last = &w[w.len() - 6 - 12..];
    assert_eq!(last[..4], modes([0, 1, 2, 3])[..]);
    assert_eq!(last[4][..5], bytes("EC 40 84 00 03")[..]);
    assert_eq!(last[5][..5], bytes("EC 40 80 00 14")[..]);
    assert!(last[6..].iter().all(|w| w[1] == CMD_DIRECT && w[5..].iter().all(|&x| x == 0)));
    // The repeats start over: again 5 s later.
    b.clear();
    dev.frame_at(&[Rgb::BLACK; 3 + 20], at(45)).unwrap();
    assert_eq!(effect_messages(&b), 4);
}

#[test]
fn turning_the_gen1_option_on_while_running_sends_it_at_once() {
    let b = Board::new("AULA3-AR32-0309", X870A_GEN2, Some(&[0x10, 0x20, 0x21, 0x22]));
    let mut dev = opened(&b, meta(0x19AF));
    size_headers(&mut dev, &[20]);
    // Restored before the start: nothing goes out.
    dev.set_option(OPTION_GEN1, &json!(true)).unwrap();
    dev.set_option(OPTION_GEN1, &json!(false)).unwrap();
    assert!(b.writes().is_empty());
    assert_eq!(dev.options()[0].value, json!(false));
    dev.start().unwrap();
    assert_eq!(b.writes(), modes([0, 1, 2, 3]));
    // Turned on while running: the table again and the switch, at once.
    b.clear();
    dev.set_option(OPTION_GEN1, &json!(true)).unwrap();
    assert_eq!(&b.writes()[..3], [packet("EC B0"), packet("EC 52 53 00 01"), packet("EC B0")]);
    assert_eq!(gen1_sent(&b), 1);
    // Turned off: nothing goes out to undo it.
    b.clear();
    dev.set_option(OPTION_GEN1, &json!(false)).unwrap();
    assert!(b.writes().is_empty());
}

// ---------------------------------------------------------------------------
// Stopping and sleep (sections 7 and 14.3 step 6)

#[test]
fn stop_runs_the_exit_effect_on_described_channels_and_never_commits() {
    let (mut dev, b) = user_board(Some(B760F));
    size_headers(&mut dev, &[0, 1, 0]);
    dev.start().unwrap();
    dev.write_frame(&[Rgb::WHITE; 5]).unwrap();
    b.clear();
    dev.stop().unwrap();
    // Colour cycle from RAM: EC 35 cc 00 00 04 on the channels taken.
    let cycle: Vec<_> = (0u8..=5)
        .map(|cc| packet(&format!("EC 35 {cc:02X} 00 00 04")))
        .collect();
    assert_eq!(b.writes(), cycle);
    // A second stop has nothing left to release.
    b.clear();
    dev.stop().unwrap();
    assert!(b.writes().is_empty());
    // Starting again takes them back.
    dev.start().unwrap();
    assert_eq!(b.writes(), modes(0..=5));
    assert!(b.writes().iter().all(|w| w[1] != 0x3F && w[1] != 0x3E));
    // Off: EC 35 cc 00 00 00.
    dev.set_option(OPTION_ON_EXIT, &json!("Off")).unwrap();
    b.clear();
    dev.stop().unwrap();
    assert_eq!(b.writes()[0], packet("EC 35 00 00 00 00"));
}

#[test]
fn its_sleep_effects_run_from_ram_and_the_next_start_takes_the_channels_back() {
    let (mut dev, b) = user_board(Some(B760F));
    let ids: Vec<String> = dev.sleep_lighting().effects.into_iter().map(|e| e.id).collect();
    assert_eq!(ids, ["rainbow", "colour-cycle"]);
    size_headers(&mut dev, &[0, 1, 0]);
    dev.start().unwrap();
    dev.write_frame(&[Rgb::WHITE; 5]).unwrap();
    b.clear();
    dev.show_sleep(&SleepShow::Effect("rainbow")).unwrap();
    let rainbow: Vec<_> = (0u8..=5)
        .map(|cc| packet(&format!("EC 35 {cc:02X} 00 00 05")))
        .collect();
    assert_eq!(b.writes(), rainbow, "no commit");
    // Waking: stop has nothing left to release, start takes the channels again.
    b.clear();
    dev.stop().unwrap();
    assert!(b.writes().is_empty());
    dev.start().unwrap();
    dev.write_frame(&[Rgb::WHITE; 5]).unwrap();
    assert!(b.writes().iter().any(|w| w[1] == CMD_DIRECT), "colours again");
    // Off is a black frame.
    b.clear();
    dev.show_sleep(&SleepShow::Off).unwrap();
    assert!(
        b.writes()
            .iter()
            .all(|w| w[1] == CMD_DIRECT && w[5..].iter().all(|&x| x == 0))
    );
    assert!(dev.show_sleep(&SleepShow::Effect("sparkles")).is_err());
}

#[test]
fn controller_0x1bed_keeps_the_last_colours_and_offers_no_sleep_effects() {
    let b = Board::new("AULA3-6K75-0207", USER, Some(HEADERS_FIRST));
    let mut dev = opened(&b, meta(PID_1BED));
    let option = &dev.options()[1];
    assert_eq!(option.value, json!("Keep the last colours"));
    assert_eq!(option.default, json!("Keep the last colours"));
    assert!(option.help.contains("0x1BED"));
    let choices = dev.sleep_lighting();
    assert!(choices.off_and_dim && choices.effects.is_empty());
    assert!(choices.note.unwrap().contains("0x1BED"));
    dev.start().unwrap();
    b.clear();
    assert!(dev.show_sleep(&SleepShow::Effect("rainbow")).is_err());
    dev.stop().unwrap();
    assert!(b.writes().is_empty());
    assert!(dev.capabilities().notes.iter().any(|n| n.contains("0x1BED")));
}

#[test]
fn exit_option_can_be_changed() {
    let (mut dev, b) = user_board(Some(B760F));
    assert_eq!(dev.options()[1].value, json!("Colour cycle (hardware effect)"));
    assert!(dev.set_option(OPTION_ON_EXIT, &json!("Sparkles")).is_err());
    assert!(dev.set_option("power", &json!(1)).is_err());
    dev.set_option(OPTION_ON_EXIT, &json!("Keep the last colours"))
        .unwrap();
    assert_eq!(dev.options()[1].value, json!("Keep the last colours"));
    dev.start().unwrap();
    b.clear();
    dev.stop().unwrap();
    assert!(b.writes().is_empty());
}

/// Errors as the operating system reports them.
const BROKEN_PIPE: &str = "Broken pipe (os error 32)";
const GONE: &str = "hidapi error: unexpected poll error (device disconnected)";

#[test]
fn a_failed_start_releases_the_channels_it_took() {
    let (mut dev, b) = user_board(Some(B760F));
    size_headers(&mut dev, &[10]);
    // Channel 0 takes direct mode, channel 1 fails.
    b.fail_write(2, BROKEN_PIPE);
    assert!(dev.start().is_err());
    assert_eq!(
        b.writes(),
        [packet("EC 35 00 00 00 FF"), packet("EC 35 00 00 00 04")]
    );
    assert!(dev.taken.is_empty() && dev.repeat.is_none());
    // Unplugged: nothing more is tried.
    b.clear();
    b.fail_write(1, GONE);
    assert!(matches!(dev.start(), Err(DeviceError::Disconnected)));
    assert!(b.writes().is_empty());
}

#[test]
fn firmware_names_are_cleaned() {
    let reply = |name: &str| {
        let mut r = packet("EC 02");
        r[2..2 + name.len()].copy_from_slice(name.as_bytes());
        r
    };
    assert_eq!(parse_firmware(&reply("AULA3-AR32-0207 ")), "AULA3-AR32-0207");
    let mut r = reply("AULA3");
    r[8] = 0xFF; // garbage after the NUL is ignored
    assert_eq!(parse_firmware(&r), "AULA3");
    assert_eq!(parse_firmware(&[0xEC, 0x02]), "");
}

#[test]
fn disconnect_errors_are_recognised() {
    assert!(matches!(
        classify(DeviceError::Io(GONE.into())),
        DeviceError::Disconnected
    ));
    let gone = if cfg!(windows) {
        "The device is not connected. (os error 1167)"
    } else {
        "No such device (os error 19)"
    };
    assert!(matches!(
        classify(DeviceError::Io(gone.into())),
        DeviceError::Disconnected
    ));
    assert!(matches!(
        classify(DeviceError::Io(BROKEN_PIPE.into())),
        DeviceError::Io(_)
    ));
    assert!(matches!(
        classify(DeviceError::Timeout),
        DeviceError::Timeout
    ));
    assert_eq!(hid_util::os_error_code("x (os error 110)"), Some(110));
    assert_eq!(hid_util::os_error_code("no code"), None);
}

// ---------------------------------------------------------------------------
// The allow-list (sections 6 and 11)

/// Every request of section 11, as its table writes them, and Gen 2 addressing.
fn forbidden() -> Vec<Vec<u8>> {
    let mut list: Vec<Vec<u8>> = [
        "EC 3F 55",
        "EC 3F AA",
        "EC 3E 52 53",
        // asus-save-semantics.md section 13: must never go out.
        "EC 3E 52 53 00 00 00 00",
        "EC 3E 52 53 01 00 00 00",
        "EC 35 00 00 01 05",
        "EC 3B 05 01 F4",
        "EC 38 01 01",
        "EC 38 00 01",
        "EC 38 01 00",
        "EC 38 00 00",
        "EC C1",
        "EC 83",
        "EC 32",
        "EC B2",
        "EC 3D",
        "EC BD",
        "EC 36 00 01 00 FF 00 00",
        "EC 36 00 01 01 FF 00 00",
        // Gen 2 effect channels (0x10 and up) and the Gen 2 count flag.
        "EC 35 10 00 00 FF",
        "EC 31 10",
        "EC 40 00 00 21 FF 00 00",
    ]
    .iter()
    .map(|h| packet(h))
    .collect();
    // The soft-off effect, on any channel and with any mode.
    for cc in [0x00, 0x03, 0x0F] {
        for mm in [0x00, 0x01, 0x04, 0x05, 0xFF] {
            list.push(packet(&format!("EC 35 {cc:02X} 00 01 {mm:02X}")));
        }
    }
    list
}

#[test]
fn section_11_is_refused() {
    for gen2 in [false, true] {
        for allowed in [false, true] {
            let mut gate = Gate::new();
            gate.set_gen2(gen2);
            gate.allow_gen1(allowed);
            for p in forbidden() {
                assert!(gate.check(&p).is_err(), "{p:02X?}");
            }
        }
    }
    // The Gen 1 switch only while the user's option allows it and the last table
    // read says a header is in Gen 2.
    let mut gate = Gate::new();
    assert!(gate.check(&packet("EC 52 53 00 01")).is_err());
    gate.set_gen2(true);
    assert!(gate.check(&packet("EC 52 53 00 01")).is_err(), "option off");
    gate.set_gen2(false);
    gate.allow_gen1(true);
    assert!(gate.check(&packet("EC 52 53 00 01")).is_err(), "no Gen 2 header");
    gate.set_gen2(true);
    assert!(gate.check(&packet("EC 52 53 00 01")).is_ok());
    assert!(gate.check(&packet("EC 52 53 00 02")).is_err());
    assert!(gate.check(&packet("EC 52 53 00 01 01")).is_err());
    // The driver refuses them too: nothing reaches the controller.
    let (mut dev, b) = user_board(Some(B760F));
    for p in forbidden() {
        let p: [u8; PACKET_LEN] = p.try_into().unwrap();
        assert!(matches!(dev.write(&p), Err(DeviceError::Protocol(_))));
    }
    assert!(b.writes().is_empty());
}

#[test]
fn only_the_requests_of_section_6_pass() {
    let mut gate = Gate::new();
    gate.set_gen2(true);
    gate.allow_gen1(true);
    for cmd in 0..=u8::MAX {
        let shapes = [
            format!("EC {cmd:02X}"),
            format!("EC {cmd:02X} 03"),
            format!("EC {cmd:02X} 00 00 00 FF"),
            format!("EC {cmd:02X} 53 00 01"),
            format!("EC {cmd:02X} 00 00 01 FF FF FF"),
        ];
        let passes = shapes.iter().any(|s| gate.check(&packet(s)).is_ok());
        let known = [0x82, 0xB0, 0x31, 0xB1, 0x35, 0x40, 0x52].contains(&cmd);
        assert_eq!(passes, known, "command {cmd:02X}");
    }
    for ok in [
        "EC 82",
        "EC B0",
        "EC B1",
        "EC 31 00",
        "EC 31 0F",
        "EC 35 00 00 00 FF",
        "EC 35 0F 00 00 00",
        "EC 35 03 00 00 04",
        "EC 35 03 00 00 05",
        "EC 40 84 00 04 FF 00 00 00 FF 00 00 00 FF FF FF FF",
        "EC 40 92 18 01 01 02 03",
    ] {
        assert!(gate.check(&packet(ok)).is_ok(), "{ok}");
    }
    let mut long = bytes("EC 40 00 00 14");
    long.resize(PACKET_LEN, 0xAB);
    assert!(gate.check(&long).is_ok(), "20 LEDs fill the packet");
    for bad in [
        "EC 82 01",
        "EC B0 00 00 01",
        "EC 31 03 01",
        "EC 35 00 00 00 01",
        "EC 35 00 00 00 FF 01",
        "EC 35 00 01 00 FF",
        "EC 40 05 00 01 FF FF FF",
        "EC 40 40 00 01 FF FF FF",
        "EC 40 00 00 00",
        "EC 40 00 00 15 FF FF FF",
        "EC 40 00 00 01 01 02 03 04",
    ] {
        assert!(gate.check(&packet(bad)).is_err(), "{bad}");
    }
    // Other report ids and lengths never.
    let mut other = packet("EC 82");
    other[0] = 0x00;
    assert!(gate.check(&other).is_err());
    assert!(gate.check(&packet("EC 82")[..64]).is_err());
    assert!(gate.check(&[0xEC, 0x82]).is_err());
}

#[test]
fn detection_reports_the_layout_read_at_open_and_sends_nothing() {
    // The "Detect connected devices" button (attached-device-detection.md 4.7): the
    // user's table says how many headers the board has, not what is on them.
    let (mut dev, b) = user_board(None);
    b.clear();
    assert_eq!(dev.detection(), Detection::BOTH);
    let found = dev.detect_attached().unwrap();
    assert!(b.writes().is_empty(), "nothing is sent");
    let channels: Vec<(&str, Option<usize>, bool)> =
        found.channels.iter().map(|c| (c.name.as_str(), c.leds, c.unknown)).collect();
    assert_eq!(&channels[..2], [("Onboard LEDs", Some(3), false), ("12 V RGB header 1", Some(1), false)]);
    assert_eq!(channels.len(), 5);
    assert!(channels[2..].iter().all(|(_, leds, unknown)| leds.is_none() && *unknown));
    assert!(found.notes[0].contains("3 ARGB headers"), "{:?}", found.notes);
}

// ---------------------------------------------------------------------------
// Parts on the ARGB headers (the shared channel setup): only the LED counts reach
// the controller, through the same resize as before.

/// The X870E Extreme (120 LEDs per header, 500 together), opened.
fn extreme() -> (AuraUsb<Board>, Board) {
    let b = Board::new("AULA3-AR32-0218", "00 00 04", Some(&[0x20, 0x21, 0x22, 0x23]));
    let spec = board::find("ROG CROSSHAIR X870E EXTREME");
    (opened(&b, Meta { spec, ..meta(0x1AA6) }), b)
}

/// What a start and one frame send.
fn start_and_frame(dev: &mut dyn Device, b: &Board) -> Vec<Vec<u8>> {
    b.clear();
    dev.start().unwrap();
    let colors: Vec<Rgb> = (0..dev.total_leds()).map(|i| Rgb::new(i as u8, (i / 256) as u8, 9)).collect();
    dev.write_frame(&colors).unwrap();
    b.writes()
}

#[test]
fn parts_on_the_headers_send_what_their_led_counts_sent() {
    // As before: plug 1 at 30 LEDs, ADD_GEN2_3 at 60.
    let (mut plain, pb) = extreme();
    plain.set_zone_size(0, 30).unwrap();
    plain.set_zone_size(2, 60).unwrap();
    let want = start_and_frame(&mut plain, &pb);

    let (dev, b) = extreme();
    let mut dev = with_parts(dev);
    let setup = dev.setup().unwrap();
    assert_eq!(setup.kind, "led_channels");
    assert_eq!(setup.limits["channels"], json!(["ADD_GEN2_12 · plug 1", "ADD_GEN2_12 · plug 2", "ADD_GEN2_3", "ADD_GEN2_4"]));
    assert_eq!(setup.limits["channel_leds"], 120);
    assert_eq!(setup.limits["total_leds"], 500);
    b.clear();
    dev.set_setup(&json!({ "channels": [
        { "devices": [{ "component": "generic.argb.fan120_8", "count": 2 }, { "leds": 14 }] },
        { "devices": [] },
        { "devices": [{ "component": "corsair.rgb.ll120", "count": 3 }, { "component": "generic.argb.fan140_12" }] },
    ] }))
    .unwrap();
    assert!(b.writes().is_empty(), "choosing parts sends nothing");
    let zones: Vec<(&str, usize)> = dev.zones().iter().map(|z| (z.name.as_str(), z.led_count)).collect();
    assert_eq!(
        zones,
        [
            ("ADD_GEN2_12 · plug 1 · 1 · ARGB fan 120 mm, 8 LEDs", 8),
            ("ADD_GEN2_12 · plug 1 · 2 · ARGB fan 120 mm, 8 LEDs", 8),
            ("ADD_GEN2_12 · plug 1 · 3 · LED strip (14 LEDs)", 14),
            ("ADD_GEN2_12 · plug 2", 0),
            ("ADD_GEN2_3 · 1 · LL120 RGB", 16),
            ("ADD_GEN2_3 · 2 · LL120 RGB", 16),
            ("ADD_GEN2_3 · 3 · LL120 RGB", 16),
            ("ADD_GEN2_3 · 4 · ARGB fan 140 mm, 12 LEDs", 12),
            ("ADD_GEN2_4", 0),
        ]
    );
    let drawing = dev.drawing().unwrap();
    assert_eq!(drawing.product.id, "asus.rog_crosshair_x870e_extreme", "the board's own drawing, with the parts");
    assert_eq!(drawing.leds.len(), 90);
    assert_eq!(start_and_frame(dev.as_mut(), &b), want, "the same packets as 30 and 60 LEDs set by hand");

    // The header's limit, by how much; nothing changes.
    let e = dev
        .set_setup(&json!({ "channels": [{}, {}, { "devices": [{ "component": "corsair.rgb.ll120", "count": 8 }] }] }))
        .unwrap_err()
        .to_string();
    assert!(e.contains("128 LEDs: 8 over the 120"), "{e}");
    assert_eq!(dev.total_leds(), 90);
    assert!(dev.set_zone_size(0, 10).is_err(), "the setup decides now");
}

#[test]
fn a_header_sized_by_hand_still_works_and_shows_as_a_plain_run() {
    let (dev, _b) = extreme();
    let mut dev = with_parts(dev);
    // As the service restores a saved zone size.
    dev.set_zone_size(2, 40).unwrap();
    assert_eq!(dev.zones()[2].name, "ADD_GEN2_3");
    assert_eq!(dev.zones()[2].led_count, 40);
    assert_eq!(dev.zones()[2].resizable, Some([0, 120]));
    assert_eq!(dev.setup().unwrap().value["channels"][2], json!({ "devices": [{ "leds": 40 }] }));
    assert!(dev.set_zone_size(2, 121).is_err(), "the driver's own limit");
    // A board with no ARGB headers gets no setup.
    let b = Board::new("AULA3-AR32-0309", "00 00 00", Some(&[0x10]));
    b.state().table.as_mut().unwrap()[0x1B] = 3;
    let none = with_parts(opened(&b, meta(0x19AF)));
    assert!(none.setup().is_none());
}

/// Counting a header's LEDs lights it to its limit for a moment, which must not set
/// off the Gen 1 switch the board may keep: with that option on, it isn't offered.
#[test]
fn counting_a_headers_leds_never_sends_the_gen1_switch() {
    let b = Board::new("AULA3-AR32-0309", X870A_GEN2, Some(&[0x10, 0x20, 0x21, 0x22]));
    let mut dev = opened(&b, meta(0x19AF));
    assert_eq!(dev.lend_ports(), Ok(usize::MAX));
    dev.set_option(OPTION_GEN1, &json!(true)).unwrap();
    assert!(dev.lend_ports().unwrap_err().contains("Gen 1"));
    dev.set_option(OPTION_GEN1, &json!(false)).unwrap();
    let mut dev = with_parts(dev);
    dev.start().unwrap();
    assert!(dev.count_ports().iter().all(|p| p.cant.is_none() && p.max > 0));
    dev.count_leds(Some((0, 9))).unwrap();
    dev.count_leds(None).unwrap();
    assert_eq!(gen1_sent(&b), 0);
    // Only colours and the direct mode of the channels it lit.
    assert!(b.writes().iter().all(|w| [0x35, 0x36, 0x40, 0xB0].contains(&w[1])), "{:02X?}", b.writes().iter().map(|w| w[1]).collect::<Vec<_>>());
}

/// Up to 0.2.0-beta.5 a part on ADD_GEN2_4 alone took only its own channel, and the
/// X870E Extreme showed nothing on it until a part on plug 1 added that header's
/// direct mode and colours (the only packets that part sent). Now both go out from the
/// start, whichever header the parts are on.
#[test]
fn a_part_on_the_last_header_takes_them_all_and_header_1_gets_every_frame() {
    const RED: Rgb = Rgb::new(255, 0, 0);
    let (dev, b) = extreme();
    let mut dev = with_parts(dev);
    dev.set_setup(&json!({ "channels": [{}, {}, {}, { "devices": [{ "leds": 40 }] }] })).unwrap();
    b.clear();
    dev.start().unwrap();
    assert_eq!(b.writes(), modes([0, 1, 2, 3]));
    // First the headers without LEDs go dark as a whole (120 LEDs), then ADD_GEN2_4's.
    b.clear();
    dev.write_frame(&[Rgb::WHITE; 40]).unwrap();
    let w = b.writes();
    assert_eq!(w.len(), 3 * 6 + 2);
    assert!(w[..18].iter().all(|w| w[1] == CMD_DIRECT && w[5..].iter().all(|&x| x == 0)));
    assert_eq!(w[5], colours("EC 40 80 64 14", &[Rgb::BLACK; 20]), "shown up to LED 120");
    assert_eq!(w[18..], [
        colours("EC 40 03 00 14", &[Rgb::WHITE; 20]),
        colours("EC 40 83 14 14", &[Rgb::WHITE; 20]),
    ]);
    // Every frame after that carries one black packet for header 1.
    b.clear();
    dev.write_frame(&[RED; 40]).unwrap();
    assert_eq!(b.writes(), [
        colours("EC 40 80 00 14", &[Rgb::BLACK; 20]),
        colours("EC 40 03 00 14", &[RED; 20]),
        colours("EC 40 83 14 14", &[RED; 20]),
    ]);
    // Written again by the service: the same packets, no mode message.
    b.clear();
    dev.forget_shown();
    dev.write_frame(&[RED; 40]).unwrap();
    let w = b.writes();
    assert_eq!(effect_messages(&b), 0);
    let direct: Vec<u8> = w.iter().map(|w| w[2]).collect();
    assert_eq!(direct, [0x80, 0x03, 0x83]);
    // Taken off while running: that header goes dark, and nothing follows.
    dev.set_setup(&json!({ "channels": [{}, {}, {}, {}] })).unwrap();
    b.clear();
    dev.write_frame(&[]).unwrap();
    assert!(b.writes().iter().all(|w| w[2] & 0x0F == 3 && w[5..].iter().all(|&x| x == 0)));
    b.clear();
    dev.write_frame(&[]).unwrap();
    assert!(b.writes().is_empty());
}
