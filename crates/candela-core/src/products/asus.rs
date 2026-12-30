//! ASUS: Aura USB motherboards (the AM5 X670/X870 families), the ROG Astral RTX
//! 5090, the TUF Gaming Radeon RX 7900 XTX and the ROG Harpe II mice.
//!
//! Sources are in the research notes `asus-keychron.md` and `asus-am5-radeon-ram.md`
//! (ASUS spec pages and the X870E Extreme manual, reviews, linux-hardware.org
//! probes, and OpenRGB, SignalRGB and G-Helper as facts only).

use super::catalog::{ARGB_CHAIN, ASTRAL_5090, HARPE2_ACE, HARPE2_EE20, X870E_EXTREME};
use super::drawing::{DrawPath, Drawing, HeaderItem, LedSpec, Model, ModelBuilder, PathRole, ProductModel, ScreenSpot, SlotSpot, ZoneSpec};
use super::generic;
use super::svg::{self, Path, thick_polyline};
use crate::device::{DeviceError, DeviceOption, DeviceResult, OPTION_GROUP_LAYOUT, ZoneInfo};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// An Aura USB motherboard: its onboard LEDs (if any), 12 V RGB headers and ARGB
/// headers, as the controller's configuration table reports them.
///
/// ARGB headers drive fans and strips somewhere in the case, not LEDs on the board,
/// so each header with LEDs is drawn as its own chain ("rail") hanging below the
/// board, outside its box, and is an item of its own on the canvas.
pub mod board {
    use super::*;

    /// A board's form factor; it sets the drawing's size and parts layout. Boards
    /// are drawn upright, as they sit in a tower seen through its side panel: the
    /// I/O panel at the top left, the slots below the socket.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Form {
        /// 277 wide × 305 mm high (ASUS's "E-ATX" for the Extreme boards: 30.5 ×
        /// 27.7 cm).
        Eatx,
        /// 244 × 305 mm (30.5 × 24.4 cm).
        Atx,
        /// 244 × 244 mm.
        MicroAtx,
        /// 170 × 170 mm.
        MiniItx,
    }

    impl Form {
        pub const ALL: [Form; 4] = [Form::Eatx, Form::Atx, Form::MicroAtx, Form::MiniItx];

        /// Width and height, millimetres, upright.
        pub const fn size_mm(self) -> [f32; 2] {
            match self {
                Form::Eatx => [277.0, 305.0],
                Form::Atx => [244.0, 305.0],
                Form::MicroAtx => [244.0, 244.0],
                Form::MiniItx => [170.0, 170.0],
            }
        }

        pub const fn label(self) -> &'static str {
            match self {
                Form::Eatx => "E-ATX",
                Form::Atx => "ATX",
                Form::MicroAtx => "Micro-ATX",
                Form::MiniItx => "Mini-ITX",
            }
        }
    }

    /// Where a board without a drawing of its own has a screen.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ScreenAt {
        #[default]
        None,
        /// On the I/O cover, upright: ASUS's 5" 720 × 1280 panel (ROG Crosshair
        /// X870E Extreme and Glacial, Maximus Z890 Extreme), MAXSUN's 3.4" one.
        IoCover,
        /// On the VRM heatsink above the socket, lying: Gigabyte's 5" LCD Edge View
        /// (X870E Aorus Xtreme X3D AI TOP), MSI's 3.99" 800 × 480 dashboard by the
        /// VRM heatsinks (MEG Godlike). Not on Mini-ITX boards (no room): those
        /// take it on the I/O cover.
        Vrm,
        /// On the chipset heatsink, lying (no current board found with one; see
        /// docs/research/board-layouts.md).
        Chipset,
    }

    /// What a board Candela doesn't know by name looks like, as the user describes
    /// it (Devices › the board, or the layout): its drawing is made from this. Any
    /// brand: ASUS boards Candela has no spec for, MSI, Gigabyte, ASRock, a board
    /// through OpenRGB.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct BoardShape {
        pub form: Form,
        pub screen: ScreenAt,
        /// A lit I/O cover (a light strip or logo on it).
        pub io_rgb: bool,
        /// A lit chipset heatsink.
        pub chipset_rgb: bool,
        /// Memory slots: 2 or 4 (Mini-ITX boards have 2).
        pub dimms: u8,
    }

    impl Default for BoardShape {
        fn default() -> Self {
            Self {
                form: Form::Atx,
                screen: ScreenAt::None,
                io_rgb: false,
                chipset_rgb: false,
                dimms: 4,
            }
        }
    }

    impl BoardShape {
        /// The shape as it is drawn: 2 or 4 memory slots, 2 on Mini-ITX.
        pub fn normalised(self) -> Self {
            let dimms = if self.form == Form::MiniItx || self.dimms <= 2 { 2 } else { 4 };
            let screen = if self.form == Form::MiniItx && self.screen == ScreenAt::Vrm { ScreenAt::IoCover } else { self.screen };
            Self { dimms, screen, ..self }
        }

        /// In words: "ATX, 4 memory slots, a screen on the I/O cover".
        pub fn describe(&self) -> String {
            let s = self.normalised();
            let mut words = vec![s.form.label().to_string(), format!("{} memory slots", s.dimms)];
            match s.screen {
                ScreenAt::IoCover => words.push("a screen on the I/O cover".into()),
                ScreenAt::Vrm => words.push("a screen on the VRM heatsink".into()),
                ScreenAt::Chipset => words.push("a screen on the chipset".into()),
                ScreenAt::None => {}
            }
            if s.io_rgb {
                words.push("lit I/O cover".into());
            }
            if s.chipset_rgb {
                words.push("lit chipset".into());
            }
            words.join(", ")
        }
    }

    /// Where a board's own LEDs are, as far as ASUS's pages say.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Lights {
        /// In the I/O cover (Polymo panel, lit logo or shroud strip).
        IoCover,
        /// Behind the VRM heatsink, above the socket.
        Vrm,
        /// Not documented: drawn as a row near the bottom edge.
        Unknown,
    }

    /// What Candela knows about one board model.
    #[derive(Debug, PartialEq)]
    pub struct BoardSpec {
        pub product: &'static str,
        /// Board names as DMI/SMBIOS report them (baseboard product), upper case.
        /// A name also matches longer names that start with it word for word
        /// ("ROG STRIX X870E-E GAMING" matches "ROG STRIX X870E-E GAMING WIFI").
        pub names: &'static [&'static str],
        pub form: Form,
        /// Memory slots: 4, or 2 on Apex, Gene and Mini-ITX boards.
        pub dimms: usize,
        /// ARGB header labels in the controller's channel order.
        pub header_names: &'static [&'static str],
        /// 12 V RGB headers on the board, from ASUS's spec page. The controller's
        /// config table doesn't hold this count (the byte once read as it isn't: a
        /// Prime X870-P has 3 there and no header), so the Aura driver takes it from
        /// here when the fixed LEDs leave room for it.
        pub rgb_headers: usize,
        /// Most LEDs per ARGB header, and on all of them together when the manual
        /// gives a limit.
        pub header_max: usize,
        pub total_max: Option<usize>,
        pub lights: Lights,
        /// The board's LCD picture area, `[x, y, w, h]`.
        pub screen: Option<[f32; 4]>,
        /// LCD id prefix to find the board's screen among the running ones.
        pub lcd_match: Option<&'static str>,
    }

    impl BoardSpec {
        pub const fn size_mm(&self) -> [f32; 2] {
            self.form.size_mm()
        }
    }

    const GEN2_1: &[&str] = &["ADD_GEN2_1"];
    const GEN2_2: &[&str] = &["ADD_GEN2_1", "ADD_GEN2_2"];
    const GEN2_3: &[&str] = &["ADD_GEN2_1", "ADD_GEN2_2", "ADD_GEN2_3"];
    /// The Extreme and Glacial boards: a 6-pin header with a 1-to-2 cable, then two
    /// 3-pin headers.
    const GEN2_EXTREME: &[&str] = &["ADD_GEN2_12 · plug 1", "ADD_GEN2_12 · plug 2", "ADD_GEN2_3", "ADD_GEN2_4"];

    /// A board from ASUS's spec page: header counts are facts, the header labels
    /// follow ASUS's `ADD_GEN2_n` naming and the channel order is assumed to follow
    /// the numbers [guess]. A limit for all headers together only where the board's
    /// manual gives one.
    const fn spec(
        product: &'static str,
        names: &'static [&'static str],
        form: Form,
        dimms: usize,
        header_names: &'static [&'static str],
        rgb_headers: usize,
        lights: Lights,
    ) -> BoardSpec {
        BoardSpec {
            product,
            names,
            form,
            dimms,
            header_names,
            rgb_headers,
            header_max: GENERIC_HEADER_MAX,
            total_max: None,
            lights,
            screen: None,
            lcd_match: None,
        }
    }

    /// ROG Crosshair X870E Extreme, E-ATX 30.5 × 27.7 cm [src: ASUS spec].
    ///
    /// - No 12 V header; four ARGB Gen2 outputs: the 6-pin `ADD_GEN2_12` on the
    ///   right edge with the bundled 1-to-2 cable (two plugs), and the 3-pin
    ///   `ADD_GEN2_3` and `ADD_GEN2_4` on the bottom edge [src: manual pp. 16, 18,
    ///   30]. Channels 0 and 1 are taken for the 6-pin's plugs, 2 and 3 for the
    ///   3-pin headers; channel 3 is `ADD_GEN2_4`, as an owner saw by walking the
    ///   LEDs (2026-12-28), the others follow the manual's order.
    /// - 120 LEDs per header in Gen1 mode, 500 combined in Gen2 mode [src: manual];
    ///   Candela allows the smaller of both.
    /// - Polymo Lighting II in the I/O cover [src: ASUS overview], next to the 5″
    ///   720 × 1280 LCD (not an Aura zone); their places here are approximate.
    pub const X870E_EXTREME_SPEC: BoardSpec = BoardSpec {
        product: X870E_EXTREME,
        names: &["ROG CROSSHAIR X870E EXTREME"],
        form: Form::Eatx,
        dimms: 4,
        header_names: GEN2_EXTREME,
        rgb_headers: 0,
        header_max: 120,
        total_max: Some(500),
        lights: Lights::IoCover,
        screen: Some([12.0, 22.0, 62.3, 110.75]),
        lcd_match: Some("asus_rog_lcd:0b05:"),
    };

    /// ROG Crosshair X870E Glacial: the Extreme's layout (E-ATX, 5″ LCD, 2 + a
    /// 6-pin split in two ARGB Gen2, no 12 V) [src: ASUS spec]; header labels and
    /// limits taken from the Extreme [guess].
    pub const X870E_GLACIAL_SPEC: BoardSpec = BoardSpec {
        product: "asus.rog_crosshair_x870e_glacial",
        names: &["ROG CROSSHAIR X870E GLACIAL"],
        ..X870E_EXTREME_SPEC
    };

    /// Boards with a drawing: ASUS's AM5 X670 and X870 boards. Header counts,
    /// form factor and memory slots are from ASUS's spec pages; the Aura controller
    /// ids seen on them (0x18F3, 0x19AF, 0x1AA6, 0x1BED) are all handled by the
    /// driver, which reads the real header counts from the controller.
    /// Sources: the research note `asus-am5-radeon-ram.md`.
    pub const BOARDS: &[&BoardSpec] = &[
        &X870E_EXTREME_SPEC,
        &X870E_GLACIAL_SPEC,
        &spec("asus.rog_crosshair_x870e_hero", &["ROG CROSSHAIR X870E HERO"], Form::Atx, 4, GEN2_3, 0, Lights::IoCover),
        &spec("asus.rog_crosshair_x870e_dark_hero", &["ROG CROSSHAIR X870E DARK HERO"], Form::Atx, 4, GEN2_3, 0, Lights::IoCover),
        &spec("asus.rog_crosshair_x870e_apex", &["ROG CROSSHAIR X870E APEX"], Form::Atx, 2, GEN2_3, 0, Lights::IoCover),
        &BoardSpec {
            total_max: Some(GEN2_TOTAL_MAX),
            ..spec("asus.rog_crosshair_x670e_extreme", &["ROG CROSSHAIR X670E EXTREME"], Form::Eatx, 4, GEN2_3, 1, Lights::IoCover)
        },
        &spec("asus.rog_crosshair_x670e_hero", &["ROG CROSSHAIR X670E HERO"], Form::Atx, 4, GEN2_3, 1, Lights::IoCover),
        &spec("asus.rog_crosshair_x670e_gene", &["ROG CROSSHAIR X670E GENE"], Form::MicroAtx, 2, GEN2_2, 1, Lights::Vrm),
        &spec("asus.rog_strix_x870e_e", &["ROG STRIX X870E-E GAMING"], Form::Atx, 4, GEN2_3, 0, Lights::IoCover),
        &spec("asus.rog_strix_x870e_a", &["ROG STRIX X870E-A GAMING"], Form::Atx, 4, GEN2_3, 0, Lights::IoCover),
        &spec("asus.rog_strix_x870e_h", &["ROG STRIX X870E-H GAMING"], Form::Atx, 4, GEN2_3, 0, Lights::IoCover),
        &spec("asus.rog_strix_x870_f", &["ROG STRIX X870-F GAMING"], Form::Atx, 4, GEN2_3, 0, Lights::IoCover),
        &spec("asus.rog_strix_x870_a", &["ROG STRIX X870-A GAMING"], Form::Atx, 4, GEN2_3, 0, Lights::IoCover),
        &spec("asus.rog_strix_x870_i", &["ROG STRIX X870-I GAMING"], Form::MiniItx, 2, GEN2_2, 0, Lights::IoCover),
        &spec("asus.rog_strix_x670e_e", &["ROG STRIX X670E-E GAMING"], Form::Atx, 4, GEN2_3, 1, Lights::IoCover),
        &spec("asus.rog_strix_x670e_f", &["ROG STRIX X670E-F GAMING"], Form::Atx, 4, GEN2_3, 1, Lights::IoCover),
        &spec("asus.rog_strix_x670e_a", &["ROG STRIX X670E-A GAMING"], Form::Atx, 4, GEN2_3, 1, Lights::IoCover),
        &spec("asus.rog_strix_x670e_i", &["ROG STRIX X670E-I GAMING"], Form::MiniItx, 2, GEN2_1, 1, Lights::IoCover),
        &spec("asus.tuf_gaming_x870e_plus", &["TUF GAMING X870E-PLUS"], Form::Atx, 4, GEN2_3, 0, Lights::Unknown),
        &spec("asus.tuf_gaming_x870_plus", &["TUF GAMING X870-PLUS"], Form::Atx, 4, GEN2_3, 0, Lights::Unknown),
        &spec("asus.tuf_gaming_x870_pro", &["TUF GAMING X870-PRO"], Form::Atx, 4, GEN2_3, 0, Lights::Unknown),
        &spec("asus.tuf_gaming_x670e_plus", &["TUF GAMING X670E-PLUS"], Form::Atx, 4, GEN2_3, 1, Lights::Unknown),
        &spec("asus.prime_x870_p", &["PRIME X870-P"], Form::Atx, 4, GEN2_3, 0, Lights::Unknown),
        &spec("asus.prime_x670e_pro", &["PRIME X670E-PRO"], Form::Atx, 4, GEN2_2, 1, Lights::Unknown),
        &spec("asus.prime_x670_p", &["PRIME X670-P"], Form::Atx, 4, GEN2_3, 2, Lights::Unknown),
        &spec("asus.proart_x870e_creator", &["PROART X870E-CREATOR"], Form::Atx, 4, GEN2_3, 0, Lights::Unknown),
        &spec("asus.proart_x670e_creator", &["PROART X670E-CREATOR"], Form::Atx, 4, GEN2_3, 1, Lights::Unknown),
    ];

    /// The board spec for a DMI/SMBIOS board name, if Candela knows it: an exact
    /// name, else the longest known name the board's name starts with word for word.
    pub fn find(board_name: &str) -> Option<&'static BoardSpec> {
        let name = board_name.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase();
        let mut best: Option<(&'static BoardSpec, usize)> = None;
        for b in BOARDS.iter().copied() {
            for n in b.names {
                let fits = name == *n || name.strip_prefix(n).is_some_and(|rest| rest.starts_with(' '));
                if fits && best.is_none_or(|(_, len)| n.len() > len) {
                    best = Some((b, n.len()));
                }
            }
        }
        best.map(|(b, _)| b)
    }

    /// Size of an unknown board: ATX. Its drawing has the board at the top left at
    /// this size (with header chains below it, for an Aura board), which is what
    /// [`dress`] redraws in the user's [`BoardShape`].
    pub const GENERIC_SIZE: [f32; 2] = Form::Atx.size_mm();
    /// Most LEDs per ARGB header on an unknown board (OpenRGB's limit).
    pub const GENERIC_HEADER_MAX: usize = 500;
    /// Most LEDs on all ARGB headers of a board together [src: X870E Extreme manual
    /// p. 30, X670E Extreme manual p. 1-18].
    const GEN2_TOTAL_MAX: usize = 500;
    /// Most LEDs per ARGB header in Gen 1 mode [src: X870E Extreme manual p. 30, ASUS
    /// FAQ 1056087].
    pub const GEN1_HEADER_MAX: usize = 120;
    const RAIL_GAP: f32 = 18.0;
    const RAIL_H: f32 = 10.0;
    const RAIL_INSET: f32 = 12.0;

    /// The area of the chain on header `rail`, below a board `board` big (mm). The
    /// place doesn't depend on which other headers have LEDs.
    pub(crate) fn rail_mm(board: [f32; 2], rail: usize) -> [f32; 4] {
        [RAIL_INSET, board[1] + 4.0 + rail as f32 * RAIL_GAP, board[0] - 2.0 * RAIL_INSET, RAIL_H]
    }

    /// The outline of a chain at `rect` (see [`rail_mm`]).
    pub(crate) fn rail_outline([x, y, w, h]: [f32; 4]) -> String {
        Path::new().round_rect(x, y + 1.0, w, h - 2.0, 4.0).build()
    }

    /// `leds` LEDs along a chain at `rect`.
    fn rail_leds([x, y, w, h]: [f32; 4], leds: usize) -> Vec<LedSpec> {
        let pitch = w / leds.max(1) as f32;
        let d = (pitch * 0.7).clamp(1.5, 5.0);
        (0..leds).map(|k| LedSpec::dot(x + (k as f32 + 0.5) * pitch, y + h / 2.0, d)).collect()
    }

    /// The item of header `name`, its zone `zone`, with nothing said about what is on it.
    pub(crate) fn plain_header(name: &str, zone: usize) -> HeaderItem {
        HeaderItem {
            name: name.to_string(),
            header: name.to_string(),
            label: name.to_string(),
            zone: u16::try_from(zone).unwrap_or(u16::MAX),
            zones: 1,
        }
    }

    /// A board's LED outputs and their LED counts.
    #[derive(Clone, Debug, PartialEq)]
    pub struct AuraBoard {
        pub spec: Option<&'static BoardSpec>,
        /// Onboard LEDs (12 V headers not counted).
        pub onboard: usize,
        pub rgb_headers: usize,
        /// LEDs on each ARGB header (user-set; the controller can't tell).
        pub argb: Vec<usize>,
        /// The user has the ARGB headers switched to Gen 1 mode.
        pub gen1: bool,
        /// The board's LCD id, when known.
        pub lcd: Option<String>,
    }

    impl AuraBoard {
        pub fn new(spec: Option<&'static BoardSpec>, onboard: usize, rgb_headers: usize, argb_headers: usize) -> Self {
            Self {
                spec,
                onboard,
                rgb_headers,
                argb: vec![0; argb_headers],
                gen1: false,
                lcd: None,
            }
        }

        /// Index of the first ARGB zone.
        pub fn first_argb_zone(&self) -> usize {
            usize::from(self.onboard > 0) + self.rgb_headers
        }

        /// Most LEDs on one ARGB header.
        pub fn header_max(&self) -> usize {
            let max = self.spec.map_or(GENERIC_HEADER_MAX, |s| s.header_max);
            if self.gen1 { max.min(GEN1_HEADER_MAX) } else { max }
        }

        /// The name of ARGB header `i`.
        pub fn header_name(&self, i: usize) -> String {
            self.spec
                .and_then(|s| s.header_names.get(i))
                .map_or_else(|| format!("ARGB header {}", i + 1), |n| n.to_string())
        }

        /// The name of 12 V RGB header `i`.
        pub fn rgb_header_name(&self, i: usize) -> String {
            match self.spec {
                Some(_) => format!("RGB_HEADER{}", i + 1),
                None => format!("12 V RGB header {}", i + 1),
            }
        }
    }

    impl ProductModel for AuraBoard {
        fn model(&self) -> Model {
            let [w, h] = self.spec.map_or(GENERIC_SIZE, |s| s.size_mm());
            let rails = self.rgb_headers + self.argb.len();
            let mut b = match self.spec {
                Some(s) => ModelBuilder::new(s.product, [w, h]),
                None => ModelBuilder::generic("generic.motherboard", "Generic motherboard", [w, h]),
            };
            b.old_mm((rails > 0).then_some([w, h + 4.0 + rails as f32 * RAIL_GAP]));
            let total: usize = self.argb.iter().sum();
            b.variant(format!(
                "{}{} ARGB header{} · {total} LEDs set",
                self.spec.map_or(String::new(), |s| format!("{} · ", s.form.label())),
                self.argb.len(),
                if self.argb.len() == 1 { "" } else { "s" }
            ));
            b.path(PathRole::Body, 1, Path::new().round_rect(0.0, 0.0, w, h, 3.0).build());
            let parts = self.spec.map(|s| {
                let p = Parts::of(s.form);
                p.draw(&mut b, s.dimms, SOCKET_NAME);
                p
            });
            if self.spec.is_none() {
                // An unknown board is drawn as an ATX board (the user can describe it,
                // see `dress`).
                Parts::of(Form::Atx).draw(&mut b, 4, generic::SOCKET_NAME);
            }
            if let Some(spec) = self.spec
                && let Some(r) = spec.screen
            {
                b.path(PathRole::Screen, 1, Path::new().round_rect(r[0], r[1], r[2], r[3], 1.5).build());
                b.screen(ScreenSpot {
                    lcd: self.lcd.clone(),
                    rect_mm: r,
                    lcd_match: spec.lcd_match.map(str::to_string),
                    pairs_with: Vec::new(),
                });
            }
            if self.onboard > 0 {
                let n = self.onboard as f32;
                let lights = self.spec.map_or(Lights::Unknown, |s| s.lights);
                let (rect, leds): ([f32; 4], Vec<LedSpec>) = match (lights, parts) {
                    // A column down the I/O cover, below the LCD if there is one.
                    (Lights::IoCover, Some(p)) => {
                        let [x, y, cw, ch] = p.io;
                        let top = self.spec.and_then(|s| s.screen).map_or(y + 8.0, |r| r[1] + r[3] + 4.0);
                        let len = (y + ch - 6.0 - top).max(6.0);
                        let cx = x + cw - 7.0;
                        let leds = (0..self.onboard)
                            .map(|i| LedSpec::dot(cx, top + (i as f32 + 0.5) * len / n, 3.0))
                            .collect();
                        ([cx - 3.0, top, 6.0, len], leds)
                    }
                    // A row above the socket.
                    (Lights::Vrm, Some(p)) => {
                        let [x, y, sw, _] = p.socket;
                        let leds = (0..self.onboard)
                            .map(|i| LedSpec::dot(x + (i as f32 + 0.5) * sw / n, y - 12.0, 3.0))
                            .collect();
                        ([x, y - 16.0, sw, 8.0], leds)
                    }
                    // Not known: a row near the bottom of the board.
                    _ => {
                        let leds = (0..self.onboard)
                            .map(|i| LedSpec::dot(20.0 + (i as f32 + 0.5) * (w - 40.0) / n, h - 25.0, 4.0))
                            .collect();
                        ([20.0, h - 30.0, w - 40.0, 10.0], leds)
                    }
                };
                b.zone(ZoneSpec::new("Onboard LEDs", rect, leds));
            }
            // 12 V headers: always one LED, whether or not something is on them, so they
            // stay on the board, along its bottom edge.
            for i in 0..self.rgb_headers {
                let y = h - 14.0 - i as f32 * RAIL_H;
                let rect = [RAIL_INSET, y, w - 2.0 * RAIL_INSET, RAIL_H];
                let zi = b.zone(ZoneSpec::new(self.rgb_header_name(i), rect, rail_leds(rect, 1)).product(ARGB_CHAIN));
                b.zone_path(zi, PathRole::Detail, 2, Path::new().rect(w / 2.0 - 6.0, y + 2.0, 12.0, RAIL_H - 4.0).build());
            }
            let max = self.header_max();
            for (i, &leds) in self.argb.iter().enumerate() {
                let rect = rail_mm([w, h], self.rgb_headers + i);
                let zi = b.zone(ZoneSpec::new(self.header_name(i), rect, rail_leds(rect, leds)).product(ARGB_CHAIN).resizable(0, max));
                if leds > 0 {
                    b.zone_path(zi, PathRole::Outline, 1, rail_outline(rect));
                    b.header(plain_header(&self.header_name(i), zi));
                }
            }
            b.build()
        }

        fn resize(&mut self, zone: usize, leds: usize) -> DeviceResult<()> {
            let Some(header) = zone
                .checked_sub(self.first_argb_zone())
                .filter(|i| *i < self.argb.len())
            else {
                return Err(DeviceError::Unsupported("zone is not resizable".into()));
            };
            let max = self.header_max();
            if leds > max {
                return Err(DeviceError::Unsupported(format!(
                    "an ARGB header takes at most {max} LEDs"
                )));
            }
            if let Some(total_max) = self.spec.and_then(|s| s.total_max) {
                let others: usize = self.argb.iter().enumerate().filter(|(i, _)| *i != header).map(|(_, n)| n).sum();
                if others + leds > total_max {
                    return Err(DeviceError::Unsupported(format!(
                        "the ARGB headers take at most {total_max} LEDs together ({others} are set on the others)"
                    )));
                }
            }
            self.argb[header] = leds;
            Ok(())
        }
    }

    /// Memory slot names on four-slot boards, from the CPU socket outwards [guess:
    /// the order isn't in the sources read].
    const DIMM_NAMES: [&str; 4] = ["DIMM_A1", "DIMM_A2", "DIMM_B1", "DIMM_B2"];
    /// Two-slot boards (Apex, Gene, Mini-ITX); their labels weren't found [guess].
    const DIMM_NAMES_2: [&str; 2] = ["DIMM_A", "DIMM_B"];
    /// Distance between memory slots (as on the memory kit drawing).
    const DIMM_PITCH: f32 = 9.5;
    /// The CPU socket's name: every board here is an AM5 board.
    const SOCKET_NAME: &str = "AM5";

    /// The slot kind of a PCIe x16 slot, where a graphics card goes (as
    /// `DeviceKind` names it, like `"memory"` for memory slots).
    pub const PCIE_X16: &str = "gpu";

    /// Where a board's main parts are drawn, `[x, y, w, h]` in millimetres, on the
    /// upright board. The positions are typical of each form factor, not measured
    /// from the boards: expansion slots are 20.32 mm apart, the first x16 slot is
    /// the second slot down, a second one three slots lower.
    #[derive(Clone, Copy, Debug)]
    struct Parts {
        size: [f32; 2],
        io: [f32; 4],
        socket: [f32; 4],
        /// The first (socket-side) memory slot.
        dimm: [f32; 4],
        /// The PCIe x16 slots, from the top.
        pcie: &'static [[f32; 4]],
        chipset: [f32; 4],
    }

    impl Parts {
        fn of(form: Form) -> Self {
            let size = form.size_mm();
            match form {
                Form::Eatx => Parts {
                    size,
                    io: [4.0, 6.0, 74.0, 150.0],
                    socket: [100.0, 50.0, 52.0, 58.0],
                    dimm: [184.0, 14.0, 5.5, 134.0],
                    pcie: &[[46.0, 170.0, 89.0, 6.5], [46.0, 211.0, 89.0, 6.5], [46.0, 252.0, 89.0, 6.5]],
                    chipset: [160.0, 176.0, 104.0, 108.0],
                },
                Form::Atx => Parts {
                    size,
                    io: [4.0, 6.0, 58.0, 150.0],
                    socket: [82.0, 50.0, 52.0, 58.0],
                    dimm: [160.0, 14.0, 5.5, 134.0],
                    pcie: &[[42.0, 170.0, 89.0, 6.5], [42.0, 231.0, 89.0, 6.5]],
                    chipset: [146.0, 176.0, 88.0, 108.0],
                },
                Form::MicroAtx => Parts {
                    size,
                    io: [4.0, 6.0, 58.0, 138.0],
                    socket: [82.0, 44.0, 52.0, 58.0],
                    dimm: [160.0, 12.0, 5.5, 126.0],
                    pcie: &[[42.0, 158.0, 89.0, 6.5], [42.0, 219.0, 89.0, 6.5]],
                    chipset: [146.0, 160.0, 88.0, 72.0],
                },
                Form::MiniItx => Parts {
                    size,
                    io: [4.0, 6.0, 30.0, 100.0],
                    socket: [50.0, 22.0, 52.0, 58.0],
                    dimm: [140.0, 8.0, 5.5, 128.0],
                    pcie: &[[14.0, 150.0, 89.0, 6.5]],
                    chipset: [40.0, 98.0, 72.0, 40.0],
                },
            }
        }

        /// Where a screen goes: upright on the I/O cover (9:16, ASUS's 5" panel is
        /// 62 × 111 mm), lying on the VRM heatsink above the socket (16:9, as big as
        /// fits there, at most 5": 111 × 62 mm), or lying on the chipset.
        fn screen(&self, at: ScreenAt) -> Option<[f32; 4]> {
            match at {
                ScreenAt::None => None,
                ScreenAt::Vrm => {
                    let [x, _, w, _] = self.io;
                    let [sx, sy, _, _] = self.socket;
                    let left = x + w + 4.0;
                    let room = [self.dimm[0] - 6.0 - left, sy - 8.0];
                    let sw = room[0].min(room[1] * 16.0 / 9.0).min(110.7);
                    let sh = sw * 9.0 / 16.0;
                    (sh >= 20.0).then(|| [left + ((sx - left).max(0.0)).min(room[0] - sw) * 0.5, 4.0, sw, sh])
                }
                ScreenAt::IoCover => {
                    let [x, y, w, h] = self.io;
                    let sw = w - 12.0;
                    let sh = (sw * 16.0 / 9.0).min(h - 24.0);
                    Some([x + 6.0, y + 14.0, sw, sh])
                }
                ScreenAt::Chipset => {
                    let [x, y, w, h] = self.chipset;
                    let sw = (w - 16.0).min((h - 14.0) * 16.0 / 9.0);
                    let sh = sw * 9.0 / 16.0;
                    Some([x + (w - sw) / 2.0, y + (h - sh) / 2.0, sw, sh])
                }
            }
        }

        /// The board's main parts as lines: I/O cover, VRM heatsinks, CPU socket
        /// and memory slots (both named, so the layout can put an AIO's pump head
        /// and memory sticks on them), PCIe x16 slots (named too, for a graphics
        /// card), the chipset cover, the power connector and an M.2 cover.
        fn draw(&self, b: &mut ModelBuilder, dimms: usize, socket_name: &str) {
            let [bw, _] = self.size;
            let [x, y, w, h] = self.io;
            b.path(PathRole::Detail, 2, Path::new().round_rect(x, y, w, h, 4.0).build());
            // The VRM heatsinks: above the socket, and down its left side (joined to
            // the I/O cover on most boards).
            let [sx, sy, sw, sh] = self.socket;
            let top = [x + w + 4.0, (sy - 26.0).max(4.0), sx + sw - (x + w + 4.0), 18.0];
            if top[2] > 10.0 {
                b.path(PathRole::Detail, 2, Path::new().round_rect(top[0], top[1], top[2], top[3], 3.0).build());
            }
            let left = [x + w + 4.0, top[1] + top[3] + 4.0, (sx - 6.0 - (x + w + 4.0)).max(0.0), sh + 8.0];
            if left[2] > 6.0 {
                b.path(PathRole::Detail, 3, Path::new().round_rect(left[0], left[1], left[2], left[3], 3.0).build());
            }
            draw_socket(b, self.socket);
            b.slot("cpu", socket_name, self.socket);
            let names: &[&str] = if dimms == 2 { &DIMM_NAMES_2 } else { &DIMM_NAMES };
            let mut paths = Path::new();
            let [dx, dy, dw, dh] = self.dimm;
            for (i, name) in names.iter().enumerate() {
                let rect = [dx + i as f32 * DIMM_PITCH, dy, dw, dh];
                paths = paths.rect(rect[0], rect[1], rect[2], rect[3]);
                b.slot("memory", *name, rect);
            }
            b.path(PathRole::Detail, 2, paths.build());
            // The 24-pin power connector, on the right edge beside the memory.
            let last = dx + (names.len() - 1) as f32 * DIMM_PITCH + dw;
            if bw - last > 18.0 {
                let px = (last + 6.0).max(bw - 16.0);
                b.path(PathRole::Detail, 3, Path::new().rect(px, dy + 30.0, 9.0, 52.0).build());
            }
            let mut slots = Path::new();
            for (i, r) in self.pcie.iter().enumerate() {
                slots = slots.rect(r[0], r[1], r[2], r[3]);
                // The latch at the slot's far end.
                slots = slots.rect(r[0] + r[2] - 4.0, r[1] - 1.0, 4.0, r[3] + 2.0);
                b.slot(PCIE_X16, format!("PCIEX16_{}", i + 1), *r);
            }
            b.path(PathRole::Detail, 2, slots.build());
            // An M.2 cover between the socket and the first x16 slot.
            let [px, py, pw, _] = self.pcie[0];
            let m2 = [px, sy + sh + 12.0, pw.min(80.0), (py - 8.0) - (sy + sh + 12.0)];
            if m2[3] > 10.0 && m2[1] > y + h + 2.0 {
                b.path(PathRole::Detail, 3, Path::new().round_rect(m2[0], m2[1], m2[2], m2[3], 2.0).build());
            }
            let [cx, cy, cw, ch] = self.chipset;
            b.path(PathRole::Detail, 2, Path::new().round_rect(cx, cy, cw, ch, 6.0).build());
        }
    }

    /// The drawing of a board shaped `shape`: its outline and parts, its slots
    /// (CPU socket, memory, PCIe x16), its screen if it has one, and the light
    /// guides of a lit I/O cover or chipset. Paths belong to no zone.
    pub fn art(shape: &BoardShape) -> (Vec<DrawPath>, Vec<SlotSpot>, Option<[f32; 4]>) {
        let shape = shape.normalised();
        let size = shape.form.size_mm();
        let mut b = ModelBuilder::generic("generic.motherboard", "Generic motherboard", size);
        b.path(PathRole::Body, 1, Path::new().round_rect(0.0, 0.0, size[0], size[1], 3.0).build());
        let parts = Parts::of(shape.form);
        parts.draw(&mut b, usize::from(shape.dimms), generic::SOCKET_NAME);
        if shape.io_rgb {
            // A light strip down the I/O cover's inner edge and a lit badge.
            let [x, y, w, h] = parts.io;
            b.path(PathRole::Diffuser, 1, Path::new().round_rect(x + w - 7.0, y + 8.0, 3.5, h - 16.0, 1.75).build());
            let r = (w * 0.18).clamp(5.0, 11.0);
            let below = parts.screen(shape.screen).map_or(y + h * 0.62, |s| (s[1] + s[3] + y + h) / 2.0);
            if shape.screen != ScreenAt::IoCover || below + r < y + h - 4.0 {
                b.path(PathRole::Diffuser, 1, Path::new().circle(x + (w - 7.0) / 2.0, below, r).build());
            }
        }
        if shape.chipset_rgb {
            let [x, y, w, h] = parts.chipset;
            b.path(PathRole::Diffuser, 1, Path::new().round_rect(x + 4.0, y + 4.0, w - 8.0, h - 8.0, 5.0).build());
        }
        let screen = parts.screen(shape.screen);
        if let Some([x, y, w, h]) = screen {
            b.path(PathRole::Screen, 1, Path::new().round_rect(x, y, w, h, 1.5).build());
        }
        let d = b.build().drawing;
        (d.paths, d.slots, screen)
    }

    /// `drawing` of a board Candela doesn't know by name (the board at the top left
    /// at [`GENERIC_SIZE`], as generic drawings and Aura boards without a spec
    /// have it), redrawn in `shape`: the board's outline, parts, slots and screen
    /// as `shape` has them, and the LEDs on it stretched with it, so each stays where
    /// it is in the board's box. What hangs on its headers keeps its real size, below
    /// the board (the zones follow: [`place_hanging`]).
    pub fn dress(drawing: &Drawing, shape: &BoardShape) -> Drawing {
        let shape = shape.normalised();
        let [ow, oh] = GENERIC_SIZE;
        let [nw, nh] = shape.form.size_mm();
        let (kx, ky) = (nw / ow, nh / oh);
        // LEDs keep their shape: round dots stay round.
        let k = kx.min(ky);
        let (paths, slots, screen) = art(&shape);
        let mut out = drawing.clone();
        out.size_mm = [drawing.size_mm[0] * kx, drawing.size_mm[1] * ky];
        out.old_mm = drawing.old_mm.map(|[w, h]| [w * kx, h * ky]);
        let down = out.size_mm[1] - drawing.size_mm[1];
        out.paths = paths;
        out.paths.extend(drawing.paths.iter().filter_map(|p| {
            let hangs = drawing.hangs(usize::from(p.zone?));
            Some(DrawPath {
                d: if hangs { svg::shift(&p.d, 0.0, down) } else { svg::scale(&p.d, kx, ky) },
                ..p.clone()
            })
        }));
        for l in &mut out.leds {
            if drawing.hangs(usize::from(l.zone)) {
                l.y += down;
                for c in &mut l.copies {
                    c[1] += down;
                }
                continue;
            }
            l.x *= kx;
            l.y *= ky;
            l.w *= k;
            l.h *= k;
            for c in &mut l.copies {
                c[0] *= kx;
                c[1] *= ky;
            }
        }
        for (zi, z) in out.zones.iter_mut().enumerate() {
            let [x, y, w, h] = z.rect_mm;
            z.rect_mm = if drawing.hangs(zi) { [x, y + down, w, h] } else { [x * kx, y * ky, w * kx, h * ky] };
        }
        out.measure();
        out.slots = slots;
        out.screen = screen.map(|rect_mm| ScreenSpot {
            lcd: drawing.screen.as_ref().and_then(|s| s.lcd.clone()),
            rect_mm,
            lcd_match: drawing.screen.as_ref().and_then(|s| s.lcd_match.clone()),
            pairs_with: drawing.screen.as_ref().map(|s| s.pairs_with.clone()).unwrap_or_default(),
        });
        let variant = drawing.product.variant.as_deref().filter(|v| !v.is_empty());
        out.product.variant = Some(match variant {
            Some(v) => format!("{} · {v}", shape.describe()),
            None => shape.describe(),
        });
        out
    }

    /// A board's zones as `drawing` (perhaps redrawn by [`dress`]) has them: those
    /// hanging on its headers where the drawing has them below the board.
    pub fn place_hanging(zones: &mut [ZoneInfo], drawing: &Drawing) {
        let [w, h] = drawing.size_mm;
        for (zi, z) in zones.iter_mut().enumerate() {
            if drawing.hangs(zi) {
                let [x, y, zw, zh] = drawing.zones[zi].rect_mm;
                z.rect = Some([x / w, y / h, zw / w, zh / h]);
            }
        }
    }

    /// How far a board's socket, first memory slot and first x16 slot moved (mm, in
    /// the board's drawing) since boards were drawn lying on their side: an E-ATX or
    /// ATX board was drawn 305 mm across with the rear I/O at the top left and the
    /// socket at (128, 52), the first memory slot at (214, 18), the first x16 slot at
    /// (26, 168). Layouts saved then put memory sticks, pump heads and cards there.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct LegacyShift {
        /// The board's old size without what hangs below it (ARGB chains), mm.
        pub board_mm: [f32; 2],
        pub socket: [f32; 2],
        pub dimm: [f32; 2],
        pub pcie: [f32; 2],
    }

    /// The shift for a board whose drawing was `old_mm` big (its header chains below
    /// it) and is `new_mm` now, if that is a board drawn lying on its side then and
    /// upright now (Micro-ATX and Mini-ITX boards are square: they stayed as they were).
    pub fn legacy_shift(old_mm: [f32; 2], new_mm: [f32; 2]) -> Option<LegacyShift> {
        let near = |a: f32, b: f32| (a - b).abs() < 0.5;
        [Form::Eatx, Form::Atx].into_iter().find_map(|form| {
            let [w, h] = form.size_mm();
            (near(new_mm[0], w) && near(new_mm[1], h) && near(old_mm[0], h) && old_mm[1] > w - 0.5).then(|| {
                let p = Parts::of(form);
                LegacyShift {
                    board_mm: [h, w],
                    socket: [p.socket[0] - 128.0, p.socket[1] - 52.0],
                    dimm: [p.dimm[0] - 214.0, p.dimm[1] - 18.0],
                    pcie: [p.pcie[0][0] - 26.0, p.pcie[0][1] - 168.0],
                }
            })
        })
    }

    /// Whether `drawing` is of a motherboard Candela doesn't know by name: a
    /// generic one, which [`dress`] can redraw.
    pub fn is_unknown_board(drawing: &Drawing) -> bool {
        !drawing.exact && drawing.product.id == "generic.motherboard"
    }

    /// A CPU socket's outline at `[x, y, w, h]` mm: its frame and the CPU in it.
    fn draw_socket(b: &mut ModelBuilder, [x, y, w, h]: [f32; 4]) {
        b.path(PathRole::Detail, 2, Path::new().round_rect(x, y, w, h, 3.0).build());
        b.path(PathRole::Detail, 3, Path::new().rect(x + 8.0, y + 9.0, w - 16.0, h - 18.0).build());
    }
}

/// ROG Astral GeForce RTX 5090: one "indirect" ARGB light bar along the card's top
/// edge (the edge seen through the side window), straight from end to end [src:
/// ASUS, TechPowerUp's photos; the owner's card: no slant at the power-connector
/// end, as an earlier drawing had]. The visible edge is
/// 357.6 × 76 mm with the I/O bracket on the left [src: ASUS spec]. The LED count and
/// groups come from the card's ENE controller at run time; the path is read off
/// photos and which end is LED 1 is unknown [guess], hence the `led1_at` option.
pub mod astral_rtx5090 {
    use super::*;

    pub const WIDTH: f32 = 357.6;
    pub const HEIGHT: f32 = 76.0;
    /// The light bar in the edge's unit box: straight along the edge.
    const PATH: [[f32; 2]; 2] = [[0.03, 0.72], [0.97, 0.72]];
    pub const OPT_LED1: &str = "led1_at";
    const BRACKET_END: &str = "Bracket end";
    const POWER_END: &str = "Power-connector end";
    const LED1_HELP: &str = "Which end of the light bar the controller's first LED is at. \
        Not documented: light a single LED (Walk in LED layout) and set it to match.";

    /// The card's light bar for the controller's LED groups.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Astral5090 {
        /// LEDs per group, in register order (each group gets a stretch of the bar).
        pub groups: Vec<usize>,
        pub led1_at_power_end: bool,
    }

    impl Astral5090 {
        pub fn new(groups: Vec<usize>) -> Self {
            Self {
                groups,
                led1_at_power_end: false,
            }
        }

        /// The card round its light bar, as ASUS's photo of this edge shows it: the
        /// frame with the backplate at the top, cut out where the power connector
        /// sits; the fin stack in the opening between, the edge of the circuit
        /// board above it; the shroud's face below the bar, with its metal strip.
        fn card(b: &mut ModelBuilder) {
            let (w, h) = (WIDTH, HEIGHT);
            b.path(PathRole::Trim, 1, Path::new().rect(0.0, 3.0, 2.5, h - 6.0).build());
            // The frame, from the bracket: the notch for the power cable lies right
            // of the fan connectors.
            let frame = [
                [2.5, 4.0], [5.5, 0.0], [224.0, 0.0], [227.0, 6.5], [246.0, 6.5], [249.0, 0.0],
                [w - 4.5, 0.0], [w, 5.0], [w, h - 5.0], [w - 4.5, h], [5.5, h], [2.5, h - 4.0],
            ];
            b.path(PathRole::Body, 1, Path::new().polygon(&frame).build());
            // The opening, lower at the far end, where the frame is thicker.
            let opening = [
                [13.0, 6.5], [250.0, 6.5], [250.0, 13.5], [w - 15.0, 13.5], [w - 7.5, 22.0], [w - 7.5, 59.5], [7.5, 59.5], [7.5, 12.0],
            ];
            b.path(PathRole::Recess, 1, Path::new().polygon(&opening).build());
            // The fin stack: every second fin only where there is room for all.
            let fins = |from: f32, step: f32| {
                let mut p = Path::new();
                let mut x = from;
                while x < w - 14.0 {
                    let top = if x < 250.0 { 16.0 } else { 17.5 };
                    p = p.line([x, top], [x, 48.5]);
                    x += step;
                }
                p.build()
            };
            b.path(PathRole::Detail, 2, fins(14.0, 6.0));
            b.path(PathRole::Detail, 3, fins(17.0, 6.0));
            // The circuit board's edge with the fan connectors, and the 12V-2x6
            // socket in the notch.
            b.path(PathRole::Detail, 2, Path::new().line([13.0, 11.0], [250.0, 11.0]).build());
            b.path(PathRole::Body, 3, Path::new().rect(197.0, 8.0, 10.0, 7.0).rect(209.5, 8.0, 10.0, 7.0).build());
            b.path(PathRole::Trim, 2, Path::new().round_rect(227.5, 5.0, 18.0, 11.0, 1.0).build());
            let mut pins = Path::new();
            for i in 0..12 {
                pins = pins.rect(229.4 + (i % 6) as f32 * 2.5, 6.8 + (i / 6) as f32 * 3.6, 1.6, 2.2);
            }
            b.path(PathRole::Recess, 3, pins.build());
            // The metal strip on the shroud's face, slanted at its start.
            b.path(PathRole::Trim, 1, Path::new().polygon(&[[183.0, 61.8], [w - 8.0, 61.8], [w - 8.0, 67.6], [188.5, 67.6]]).build());
            b.path(PathRole::Detail, 3, Path::new().line([2.5, 72.0], [w, 72.0]).build());
        }

        fn path_mm() -> Vec<[f32; 2]> {
            PATH.iter().map(|[u, v]| [u * WIDTH, v * HEIGHT]).collect()
        }

        /// The point at distance `s` along the bar from the bracket end.
        fn along(path: &[[f32; 2]], mut s: f32) -> [f32; 2] {
            for seg in path.windows(2) {
                let (dx, dy) = (seg[1][0] - seg[0][0], seg[1][1] - seg[0][1]);
                let len = (dx * dx + dy * dy).sqrt();
                if s <= len || seg[1] == path[path.len() - 1] {
                    let t = (s / len.max(1e-6)).clamp(0.0, 1.0);
                    return [seg[0][0] + dx * t, seg[0][1] + dy * t];
                }
                s -= len;
            }
            path[0]
        }

        fn length(path: &[[f32; 2]]) -> f32 {
            path.windows(2)
                .map(|s| ((s[1][0] - s[0][0]).powi(2) + (s[1][1] - s[0][1]).powi(2)).sqrt())
                .sum()
        }

        /// The bar's points between `s0` and `s1` from the bracket end.
        fn stretch(path: &[[f32; 2]], s0: f32, s1: f32) -> Vec<[f32; 2]> {
            let mut pts = vec![Self::along(path, s0)];
            let mut acc = 0.0;
            for seg in path.windows(2) {
                acc += ((seg[1][0] - seg[0][0]).powi(2) + (seg[1][1] - seg[0][1]).powi(2)).sqrt();
                if acc > s0 && acc < s1 {
                    pts.push(seg[1]);
                }
            }
            pts.push(Self::along(path, s1));
            pts
        }
    }

    impl ProductModel for Astral5090 {
        fn model(&self) -> Model {
            let mut b = ModelBuilder::new(ASTRAL_5090, [WIDTH, HEIGHT]);
            let total: usize = self.groups.iter().sum();
            b.variant(format!(
                "light bar · {total} LEDs · LED 1 at the {}",
                if self.led1_at_power_end { "power-connector end" } else { "bracket end" }
            ));
            Self::card(&mut b);
            let path = Self::path_mm();
            let length = Self::length(&path);
            let n = total.max(1) as f32;
            // The bar is one diffuser: its LEDs' stretches meet.
            let cell = 0.97 * length / n;
            let mut first = 0;
            for (gi, &count) in self.groups.iter().enumerate() {
                let name = match (self.groups.len(), gi) {
                    (1, _) => "Light bar".to_string(),
                    (2, 0) => "Light bar".to_string(),
                    (2, _) => "Light bar (end)".to_string(),
                    (_, i) => format!("Light bar (part {})", i + 1),
                };
                // Distance from the bracket end of LED `i` of the whole bar.
                let s = |i: usize| {
                    let from_bracket = (i as f32 + 0.5) / n * length;
                    if self.led1_at_power_end { length - from_bracket } else { from_bracket }
                };
                let leds: Vec<LedSpec> = (first..first + count)
                    .map(|i| {
                        let [x, y] = Self::along(&path, s(i));
                        LedSpec::rect(x, y, cell, 4.6)
                    })
                    .collect();
                // The zone's stretch of the bar, as its area and its diffuser.
                let (a, z) = (first as f32 / n * length, (first + count) as f32 / n * length);
                let (s0, s1) = if self.led1_at_power_end { (length - z, length - a) } else { (a, z) };
                let pts = Self::stretch(&path, s0, s1);
                let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
                for p in &pts {
                    lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                    hi = [hi[0].max(p[0]), hi[1].max(p[1])];
                }
                let rect = [lo[0] - 3.0, lo[1] - 3.0, hi[0] - lo[0] + 6.0, hi[1] - lo[1] + 6.0];
                let zone = b.zone(
                    ZoneSpec::new(name, rect, leds)
                        .names((first..first + count).map(|i| format!("LED {}", i + 1)).collect()),
                );
                if count > 0 {
                    b.zone_path(zone, PathRole::Diffuser, 1, Path::new().polygon(&thick_polyline(&pts, 5.6)).build());
                }
                first += count;
            }
            b.build()
        }

        fn options(&self) -> Vec<DeviceOption> {
            let value = if self.led1_at_power_end { POWER_END } else { BRACKET_END };
            vec![
                DeviceOption::choice(OPT_LED1, "LED 1 at", LED1_HELP, &[BRACKET_END, POWER_END], value, BRACKET_END)
                    .in_group(OPTION_GROUP_LAYOUT),
            ]
        }

        fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
            if key != OPT_LED1 {
                return Err(DeviceError::Unsupported(format!("no option {key}")));
            }
            let v = self.options()[0].check(value)?;
            self.led1_at_power_end = v.as_str() == Some(POWER_END);
            Ok(())
        }
    }
}

/// TUF Gaming Radeon RX 7900 XTX (OC Edition): ASUS lists "AURA SYNC: ARGB" and
/// 352.9 × 158.2 × 72.6 mm, 3.63 slots [src: ASUS spec]. The drawing is the card's
/// top edge, as seen through the side window (352.9 × 72.6 mm, I/O bracket on the
/// left), like the Astral's. The ARGB element is a short light bar on the raised
/// block at the far end of that edge, near the fan side, about 83 % to 97 % of the
/// length [src: ASUS's product pictures; the block's emblem lights too in them, and
/// whether it has LEDs of its own isn't known]; the LED count and groups come from
/// the card's ENE controller at run time, and which end is LED 1 is the `led1_at`
/// option [guess].
pub mod tuf_rx7900xtx {
    use super::*;
    use crate::products::catalog::TUF_RX7900XTX;

    pub const WIDTH: f32 = 352.9;
    pub const HEIGHT: f32 = 72.6;
    /// The light bar along the edge, as fractions of the length, and its height.
    const BAR: [f32; 2] = [0.835, 0.965];
    const BAR_Y: f32 = 0.80;
    pub const OPT_LED1: &str = "led1_at";
    const BRACKET_END: &str = "Bracket end";
    const FAR_END: &str = "Far end";
    const LED1_HELP: &str = "Which end of the light bar the controller's first LED is at. \
        Not documented: light a single LED (Walk in LED layout) and set it to match.";

    /// The card's light bar for the controller's LED groups.
    #[derive(Clone, Debug, PartialEq)]
    pub struct TufRx7900Xtx {
        /// LEDs per group, in register order (each group gets a stretch of the bar).
        pub groups: Vec<usize>,
        pub led1_at_far_end: bool,
    }

    impl TufRx7900Xtx {
        pub fn new(groups: Vec<usize>) -> Self {
            Self { groups, led1_at_far_end: false }
        }

        /// The card round its light bar, after ASUS's pictures of this edge: the
        /// shroud's broad top along the fan side, the backplate opposite, the fin
        /// stack open between them with the three 8-pin sockets at the circuit
        /// board's end, and the raised block at the far end that carries the light.
        fn card(b: &mut ModelBuilder) {
            let (w, h) = (WIDTH, HEIGHT);
            b.path(PathRole::Trim, 1, Path::new().rect(0.0, 3.0, 2.5, h - 6.0).build());
            b.path(PathRole::Body, 1, Path::new().polygon(&[[2.5, 4.0], [6.5, 0.0], [w - 5.0, 0.0], [w, 5.0], [w, h - 5.0], [w - 5.0, h], [6.5, h], [2.5, h - 4.0]]).build());
            b.path(PathRole::Recess, 1, Path::new().polygon(&[[22.0, 7.0], [272.0, 7.0], [272.0, 34.0], [262.0, 43.0], [36.0, 43.0], [22.0, 31.0]]).build());
            let fins = |from: f32, step: f32| {
                let mut p = Path::new();
                let mut x = from;
                while x < 266.0 {
                    p = p.line([x, if (170.0..236.0).contains(&x) { 22.0 } else { 13.0 }], [x, if x < 36.0 { 30.0 } else { 40.5 }]);
                    x += step;
                }
                p.build()
            };
            b.path(PathRole::Detail, 2, fins(26.0, 6.0));
            b.path(PathRole::Detail, 3, fins(29.0, 6.0));
            // The three 8-pin sockets, at the end of the circuit board.
            let (mut plugs, mut pins) = (Path::new(), Path::new());
            for i in 0..3 {
                let x = 172.0 + i as f32 * 21.0;
                plugs = plugs.round_rect(x, 9.0, 19.5, 11.0, 1.0);
                for k in 0..8 {
                    pins = pins.rect(x + 1.6 + (k % 4) as f32 * 4.3, 10.6 + (k / 4) as f32 * 4.2, 3.2, 3.2);
                }
            }
            b.path(PathRole::Trim, 2, plugs.build());
            b.path(PathRole::Recess, 3, pins.build());
            // The block at the far end, and the seams of the shroud's face.
            b.path(PathRole::Trim, 1, Path::new().polygon(&[[280.0, h - 7.0], [292.0, 24.0], [w - 12.0, 24.0], [w - 5.0, 32.0], [w - 5.0, h - 7.0]]).build());
            b.path(PathRole::Detail, 2, Path::new().line([36.0, 47.5], [262.0, 47.5]).line([2.5, 65.5], [280.0, 65.5]).build());
        }
    }

    impl ProductModel for TufRx7900Xtx {
        fn model(&self) -> Model {
            let mut b = ModelBuilder::new(TUF_RX7900XTX, [WIDTH, HEIGHT]);
            let total: usize = self.groups.iter().sum();
            b.variant(format!(
                "light bar · {total} LEDs · LED 1 at the {}",
                if self.led1_at_far_end { "far end" } else { "bracket end" }
            ));
            Self::card(&mut b);
            let (x0, x1) = (BAR[0] * WIDTH, BAR[1] * WIDTH);
            let y = BAR_Y * HEIGHT;
            let n = total.max(1) as f32;
            let pitch = (x1 - x0) / n;
            // Position along the bar from the bracket end of LED `i` of the whole bar.
            let x = |i: f32| {
                let from_start = (i + 0.5) * pitch;
                if self.led1_at_far_end { x1 - from_start } else { x0 + from_start }
            };
            let mut first = 0;
            for (gi, &count) in self.groups.iter().enumerate() {
                let name = if self.groups.len() == 1 { "Light bar".to_string() } else { format!("Light bar (part {})", gi + 1) };
                let leds: Vec<LedSpec> = (first..first + count).map(|i| LedSpec::rect(x(i as f32), y, 0.97 * pitch, 5.0)).collect();
                let (a, z) = (x(first as f32 - 0.5), x((first + count) as f32 - 0.5));
                let (lo, hi) = (a.min(z), a.max(z));
                let zone = b.zone(
                    ZoneSpec::new(name, [lo, y - 4.0, (hi - lo).max(1.0), 8.0], leds)
                        .names((first..first + count).map(|i| format!("LED {}", i + 1)).collect()),
                );
                if count > 0 {
                    b.zone_path(zone, PathRole::Diffuser, 1, Path::new().round_rect(lo - 0.6, y - 3.1, hi - lo + 1.2, 6.2, 1.2).build());
                }
                first += count;
            }
            b.build()
        }

        fn options(&self) -> Vec<DeviceOption> {
            let value = if self.led1_at_far_end { FAR_END } else { BRACKET_END };
            vec![
                DeviceOption::choice(OPT_LED1, "LED 1 at", LED1_HELP, &[BRACKET_END, FAR_END], value, BRACKET_END)
                    .in_group(OPTION_GROUP_LAYOUT),
            ]
        }

        fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
            if key != OPT_LED1 {
                return Err(DeviceError::Unsupported(format!("no option {key}")));
            }
            let v = self.options()[0].check(value)?;
            self.led1_at_far_end = v.as_str() == Some(FAR_END);
            Ok(())
        }
    }
}

/// ROG Harpe II mice, top view with the nose at the top: 63.9 × 126.1 mm [src:
/// ASUS spec for the Extreme Edition 20]. The Extreme Edition 20's one RGB LED lights
/// the 20th-anniversary logo under the clear palm shell, at about 76 % of the length
/// [guess, from Armoury Crate's drawing]; the Harpe II Ace's lights its scroll wheel
/// [src: G-Helper's zone; its size is assumed equal].
pub mod harpe2 {
    use super::*;

    pub const WIDTH: f32 = 63.9;
    pub const LENGTH: f32 = 126.1;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Mouse {
        ExtremeEdition20,
        Ace,
    }

    /// The mouse's shape and LED.
    #[derive(Clone, Debug, PartialEq)]
    pub struct HarpeIi {
        pub mouse: Mouse,
    }

    /// The outline: a symmetric shape, front edge at the top, widest at the palm.
    fn outline() -> String {
        let cx = WIDTH / 2.0;
        let side = |s: f32| {
            // Points of the right side (s = 1) or left side (s = -1).
            [
                [cx + s * 27.5, 6.0],
                [cx + s * 29.3, 45.0],
                [cx + s * 31.95, 88.0],
            ]
        };
        let [r1, r2, r3] = side(1.0);
        let [l1, l2, l3] = side(-1.0);
        Path::new()
            .m(cx, 0.0)
            .c([cx + 12.0, 0.0], [cx + 24.0, 0.5], r1[0], r1[1])
            .c([cx + 31.0, 14.0], [cx + 30.0, 30.0], r2[0], r2[1])
            .c([cx + 28.8, 60.0], [cx + 31.95, 72.0], r3[0], r3[1])
            .c([cx + 31.9, 108.0], [cx + 20.0, LENGTH], cx, LENGTH)
            .c([cx - 20.0, LENGTH], [cx - 31.9, 108.0], l3[0], l3[1])
            .c([cx - 31.95, 72.0], [cx - 28.8, 60.0], l2[0], l2[1])
            .c([cx - 30.0, 30.0], [cx - 31.0, 14.0], l1[0], l1[1])
            .c([cx - 24.0, 0.5], [cx - 12.0, 0.0], cx, 0.0)
            .z()
            .build()
    }

    impl ProductModel for HarpeIi {
        fn model(&self) -> Model {
            let id = match self.mouse {
                Mouse::ExtremeEdition20 => HARPE2_EE20,
                Mouse::Ace => HARPE2_ACE,
            };
            let mut b = ModelBuilder::new(id, [WIDTH, LENGTH]);
            let cx = WIDTH / 2.0;
            b.path(PathRole::Body, 1, outline());
            // Button split, wheel, where the buttons end, side buttons.
            b.path(PathRole::Detail, 2, Path::new().line([cx, 0.5], [cx, 44.0]).build());
            b.path(PathRole::Detail, 2, Path::new().round_rect(cx - 3.5, 14.0, 7.0, 18.0, 3.0).build());
            b.path(PathRole::Detail, 2, Path::new().m(cx - 29.0, 47.0).c([cx - 15.0, 43.0], [cx + 15.0, 43.0], cx + 29.0, 47.0).build());
            b.path(PathRole::Detail, 3, Path::new().round_rect(1.2, 52.0, 2.2, 11.0, 1.0).round_rect(1.2, 65.0, 2.2, 11.0, 1.0).build());
            match self.mouse {
                Mouse::ExtremeEdition20 => {
                    let (x, y) = (cx, 0.76 * LENGTH);
                    let z = b.zone(ZoneSpec::new("Logo", [x - 10.0, y - 10.0, 20.0, 20.0], vec![LedSpec::dot(x, y, 14.0)]));
                    b.zone_path(z, PathRole::Diffuser, 1, Path::new().circle(x, y, 9.5).build());
                }
                Mouse::Ace => {
                    let z = b.zone(ZoneSpec::new("Scroll wheel", [cx - 4.0, 13.0, 8.0, 20.0], vec![LedSpec::rect(cx, 23.0, 6.0, 16.0)]));
                    b.zone_path(z, PathRole::Diffuser, 1, Path::new().round_rect(cx - 3.0, 15.0, 6.0, 16.0, 2.5).build());
                }
            }
            b.build()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::astral_rtx5090::Astral5090;
    use super::board::*;
    use super::harpe2::*;
    use super::*;
    use crate::products::testing::assert_consistent;
    use serde_json::json;

    #[test]
    fn the_x870e_extreme_has_four_named_header_chains_below_the_board() {
        let spec = find("rog crosshair x870e extreme ").unwrap();
        assert_eq!(spec.product, "asus.rog_crosshair_x870e_extreme");
        assert_eq!(find("ROG CROSSHAIR X870E HERO").unwrap().product, "asus.rog_crosshair_x870e_hero");
        let mut board = AuraBoard::new(Some(spec), 0, 0, 4);
        board.lcd = Some("virtual_lcd:motherboard".into());
        let m = board.model();
        assert_consistent(&m);
        let names: Vec<&str> = m.zones.iter().map(|z| z.name.as_str()).collect();
        assert_eq!(names, ["ADD_GEN2_12 · plug 1", "ADD_GEN2_12 · plug 2", "ADD_GEN2_3", "ADD_GEN2_4"]);
        assert!(m.zones.iter().all(|z| z.led_count == 0 && z.resizable == Some([0, 120])));
        assert!(m.drawing.exact);
        assert_eq!(m.drawing.screen.as_ref().unwrap().lcd.as_deref(), Some("virtual_lcd:motherboard"));
        // Its memory slots, where the layout puts RAM sticks.
        // Its CPU socket, where the layout puts an AIO's pump head, and its memory
        // slots, where it puts RAM sticks.
        let slots: Vec<(&str, &str)> = m.drawing.slots.iter().map(|s| (s.kind.as_str(), s.name.as_str())).collect();
        assert_eq!(
            slots,
            [
                ("cpu", "AM5"),
                ("memory", "DIMM_A1"),
                ("memory", "DIMM_A2"),
                ("memory", "DIMM_B1"),
                ("memory", "DIMM_B2"),
                ("gpu", "PCIEX16_1"),
                ("gpu", "PCIEX16_2"),
                ("gpu", "PCIEX16_3")
            ]
        );
        let dimms: Vec<_> = m.drawing.slots.iter().filter(|s| s.kind == "memory").collect();
        assert!(dimms.windows(2).all(|w| w[1].rect_mm[0] > w[0].rect_mm[0]), "from the socket outwards");
        assert!(dimms.iter().all(|s| s.rect_mm[3] > 120.0 && s.rect_mm[2] < 8.0), "upright and long");
        assert!(dimms[0].rect_mm[0] > m.drawing.slots[0].rect_mm[0] + m.drawing.slots[0].rect_mm[2], "right of the socket");
        // The box is the board, and headers without LEDs show nothing.
        assert_eq!((m.drawing.size_mm, m.drawing.full_mm), ([277.0, 305.0], None));
        assert_eq!(m.drawing.old_mm, Some([277.0, 305.0 + 4.0 + 4.0 * 18.0]), "as 0.2.0-beta.1 had it");
        assert!(m.drawing.headers.is_empty() && m.drawing.paths.iter().all(|p| p.zone.is_none()));
        // The chains are below the board, not on it.
        assert!(m.drawing.zones.iter().all(|z| z.rect_mm[1] > 305.0));

        board.resize(2, 120).unwrap();
        board.resize(3, 120).unwrap();
        board.resize(0, 120).unwrap();
        let err = board.resize(1, 121).unwrap_err().to_string();
        assert!(err.contains("120"), "120 per header (Gen1): {err}");
        // 4 × 120 stays under the 500 combined (Gen2).
        board.resize(1, 120).unwrap();
        assert!(board.resize(4, 1).is_err());
        let m = board.model();
        assert_consistent(&m);
        assert_eq!(m.zones[2].led_count, 120);
        assert_eq!(m.drawing.headers.len(), 4, "one item per header with LEDs");
        assert_eq!((m.drawing.headers[2].name.as_str(), m.drawing.headers[2].zone), ("ADD_GEN2_3", 2));
        assert_eq!(m.drawing.size_mm, [277.0, 305.0]);
        assert_eq!(m.drawing.full_mm, Some([277.0, 305.0 + 4.0 + 3.0 * 18.0 + 10.0]));
        assert!(m.drawing.leds.windows(2).filter(|w| w[0].zone == w[1].zone).all(|w| w[1].x > w[0].x));
    }

    #[test]
    fn the_am5_family_is_found_by_its_dmi_names_and_drawn_by_form_factor() {
        // DMI names carry suffixes (WIFI, WIFI7, NEO, BTF); whole words only.
        let id = |n: &str| find(n).map(|s| s.product);
        assert_eq!(id("ROG STRIX X870E-E GAMING WIFI7 NEO"), Some("asus.rog_strix_x870e_e"));
        assert_eq!(id("ROG CROSSHAIR X870E HERO BTF"), Some("asus.rog_crosshair_x870e_hero"));
        assert_eq!(id("ROG CROSSHAIR X870E DARK HERO"), Some("asus.rog_crosshair_x870e_dark_hero"));
        assert_eq!(id("  tuf gaming  x670e-plus wifi "), Some("asus.tuf_gaming_x670e_plus"));
        assert_eq!(id("PRIME X670-P"), Some("asus.prime_x670_p"));
        assert_eq!(id("PRIME X670-PRO"), None, "not a word-for-word prefix");
        assert_eq!(id("ROG STRIX B850-F GAMING WIFI"), None);
        for spec in BOARDS {
            let entry = crate::products::catalog::find(spec.product).expect(spec.product);
            assert_eq!(entry.vendor, "ASUS");
            assert_eq!(find(spec.names[0]).map(|s| s.product), Some(spec.product), "{}", spec.product);
            let mut board = AuraBoard::new(Some(spec), 3, spec.rgb_headers, spec.header_names.len());
            board.resize(board.first_argb_zone(), 40).unwrap();
            let m = board.model();
            assert_consistent(&m);
            let [w, h] = spec.size_mm();
            assert_eq!(m.drawing.size_mm[0], w);
            let count = |kind: &str| m.drawing.slots.iter().filter(|s| s.kind == kind).count();
            assert_eq!((count("cpu"), count("memory")), (1, spec.dimms), "{}", spec.product);
            for s in &m.drawing.slots {
                let [x, y, sw, sh] = s.rect_mm;
                assert!(x >= 0.0 && y >= 0.0 && x + sw <= w && y + sh <= h, "{}: slot on the board", spec.product);
            }
            let onboard = &m.drawing.zones[0];
            let [x, y, zw, zh] = onboard.rect_mm;
            assert!(x >= 0.0 && y >= 0.0 && x + zw <= w && y + zh <= h, "{}: onboard LEDs on the board", spec.product);
            let names: Vec<&str> = m.zones.iter().map(|z| z.name.as_str()).collect();
            if spec.rgb_headers > 0 {
                assert_eq!(names[1], "RGB_HEADER1");
            }
            assert_eq!(names[names.len() - 1], *spec.header_names.last().unwrap());
            assert!(m.drawing.product.variant.as_deref().unwrap().starts_with(spec.form.label()));
        }
        let itx = find("ROG STRIX X870-I GAMING WIFI").unwrap();
        assert_eq!((itx.form, itx.dimms), (Form::MiniItx, 2));
        let slots = AuraBoard::new(Some(itx), 0, 0, 2).model().drawing.slots;
        let names: Vec<&str> = slots.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["AM5", "DIMM_A", "DIMM_B", "PCIEX16_1"]);
    }

    #[test]
    fn a_limit_for_all_headers_where_the_manual_gives_one_and_gen1_one_for_each() {
        let mut board = AuraBoard::new(find("ROG CROSSHAIR X670E EXTREME"), 0, 0, 3);
        board.resize(0, 300).unwrap();
        board.resize(1, 200).unwrap();
        let err = board.resize(2, 1).unwrap_err().to_string();
        assert!(err.contains("500 LEDs together"), "{err}");
        // No manual read for this one: a setup over it keeps working.
        let mut hero = AuraBoard::new(find("ROG CROSSHAIR X670E HERO"), 0, 0, 3);
        hero.resize(0, 300).unwrap();
        hero.resize(1, 300).unwrap();
        for mut board in [AuraBoard::new(None, 0, 0, 3), AuraBoard::new(find("ROG CROSSHAIR X670E EXTREME"), 0, 0, 3)] {
            board.gen1 = true;
            assert!(board.resize(0, 121).is_err());
            board.resize(0, 120).unwrap();
            assert_eq!(board.model().zones[0].resizable, Some([0, 120]));
        }
    }

    #[test]
    fn unknown_boards_get_generic_drawings_and_the_old_limit() {
        let mut board = AuraBoard::new(None, 5, 1, 3);
        assert_eq!(board.first_argb_zone(), 2);
        board.resize(2, 300).unwrap();
        assert!(board.resize(1, 3).is_err(), "12 V headers are fixed");
        let m = board.model();
        assert_consistent(&m);
        assert!(!m.drawing.exact);
        assert_eq!(m.drawing.product.id, "generic.motherboard");
        let names: Vec<&str> = m.zones.iter().map(|z| z.name.as_str()).collect();
        assert_eq!(names, ["Onboard LEDs", "12 V RGB header 1", "ARGB header 1", "ARGB header 2", "ARGB header 3"]);
        assert_eq!(m.zones[2].resizable, Some([0, 500]));
        assert!(m.drawing.screen.is_none());
        // Drawn as ATX, with the socket where ATX boards have it.
        let slots: Vec<(&str, &str)> = m.drawing.slots.iter().map(|s| (s.kind.as_str(), s.name.as_str())).collect();
        assert_eq!(slots[0], ("cpu", "CPU"));
        assert_eq!(slots.iter().filter(|s| s.0 == "memory").count(), 4);
        assert_eq!(slots.iter().filter(|s| s.0 == "gpu").count(), 2);
        assert_eq!(m.drawing.slots[0].rect_mm, generic::ATX_SOCKET_MM);
        assert!(is_unknown_board(&m.drawing));
    }

    /// Every shape a user can pick, for the tests.
    fn every_shape() -> Vec<BoardShape> {
        let mut out = Vec::new();
        for form in Form::ALL {
            for screen in [ScreenAt::None, ScreenAt::IoCover, ScreenAt::Vrm, ScreenAt::Chipset] {
                for (io_rgb, chipset_rgb) in [(false, false), (true, false), (false, true), (true, true)] {
                    for dimms in [2, 4] {
                        out.push(BoardShape { form, screen, io_rgb, chipset_rgb, dimms });
                    }
                }
            }
        }
        out
    }

    fn inside(r: [f32; 4], [w, h]: [f32; 2]) -> bool {
        r[0] >= 0.0 && r[1] >= 0.0 && r[0] + r[2] <= w + 1e-3 && r[1] + r[3] <= h + 1e-3
    }

    fn overlap(a: [f32; 4], b: [f32; 4]) -> bool {
        a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
    }

    #[test]
    fn every_board_shape_has_its_slots_on_the_board_and_apart() {
        for shape in every_shape() {
            let size = shape.form.size_mm();
            let (paths, slots, screen) = art(&shape);
            let count = |kind: &str| slots.iter().filter(|s| s.kind == kind).count();
            let pcie = match shape.form {
                Form::Eatx => 3,
                Form::Atx | Form::MicroAtx => 2,
                Form::MiniItx => 1,
            };
            let dimms = if shape.form == Form::MiniItx { 2 } else { usize::from(shape.dimms) };
            assert_eq!((count("cpu"), count("memory"), count(PCIE_X16)), (1, dimms, pcie), "{shape:?}");
            for s in &slots {
                assert!(inside(s.rect_mm, size), "{shape:?}: {} on the board", s.name);
            }
            for (i, a) in slots.iter().enumerate() {
                for b in &slots[i + 1..] {
                    assert!(!overlap(a.rect_mm, b.rect_mm), "{shape:?}: {} and {} apart", a.name, b.name);
                }
            }
            // The x16 slots lie across the board, below the socket, from the top down.
            let x16: Vec<_> = slots.iter().filter(|s| s.kind == PCIE_X16).collect();
            assert!(x16.iter().all(|s| s.rect_mm[2] > 80.0 && s.rect_mm[3] < 8.0));
            assert!(x16.windows(2).all(|w| w[1].rect_mm[1] > w[0].rect_mm[1] + 20.0));
            assert!(x16[0].rect_mm[1] > slots[0].rect_mm[1] + slots[0].rect_mm[3]);
            assert_eq!(x16[0].name, "PCIEX16_1");
            assert_eq!(screen.is_some(), shape.screen != ScreenAt::None);
            if let Some(r) = screen {
                assert!(inside(r, size), "{shape:?}: screen {r:?}");
                assert!(slots.iter().all(|s| !overlap(s.rect_mm, r)), "{shape:?}: screen clear of the slots");
                let screens = paths.iter().filter(|p| p.role == PathRole::Screen).count();
                assert_eq!(screens, 1);
            }
            let glows = paths.iter().filter(|p| p.role == PathRole::Diffuser).count();
            assert_eq!(glows > 0, shape.io_rgb || shape.chipset_rgb, "{shape:?}");
            assert!(paths.iter().all(|p| p.zone.is_none()));
            assert_eq!(paths[0].role, PathRole::Body);
        }
    }

    #[test]
    fn boards_drawn_on_their_side_before_say_how_far_their_slots_moved() {
        let m = AuraBoard::new(Some(&X870E_EXTREME_SPEC), 0, 0, 4);
        let now = m.model().drawing.size_mm;
        assert_eq!(now, [277.0, 305.0], "the board alone");
        // Four header chains hung below it, in its box.
        let below = 76.0;
        let shift = legacy_shift([305.0, 277.0 + below], now).expect("an E-ATX board drawn lying before");
        assert_eq!(shift.board_mm, [305.0, 277.0]);
        assert_eq!(shift.socket, [100.0 - 128.0, 50.0 - 52.0]);
        assert_eq!(shift.dimm, [184.0 - 214.0, 14.0 - 18.0]);
        assert_eq!(legacy_shift(now, now), None, "nothing to do once upright");
        assert_eq!(legacy_shift([244.0, 244.0], [244.0, 244.0]), None);
    }

    #[test]
    fn board_shapes_read_with_defaults_and_round_trip() {
        let s: BoardShape = serde_json::from_value(json!({ "form": "mini_itx", "screen": "io_cover" })).unwrap();
        assert_eq!((s.form, s.screen, s.io_rgb, s.dimms), (Form::MiniItx, ScreenAt::IoCover, false, 4));
        // No room above a Mini-ITX board's socket: its screen goes on the I/O cover.
        let itx: BoardShape = serde_json::from_value(json!({ "form": "mini_itx", "screen": "vrm" })).unwrap();
        assert_eq!(itx.normalised().screen, ScreenAt::IoCover);
        let atx: BoardShape = serde_json::from_value(json!({ "screen": "vrm" })).unwrap();
        assert_eq!(atx.normalised().screen, ScreenAt::Vrm);
        assert_eq!(s.normalised().dimms, 2, "Mini-ITX boards have two");
        assert_eq!(serde_json::from_value::<BoardShape>(json!({})).unwrap(), BoardShape::default());
        for shape in every_shape() {
            let back: BoardShape = serde_json::from_value(serde_json::to_value(shape).unwrap()).unwrap();
            assert_eq!(back, shape);
        }
        assert_eq!(serde_json::to_value(Form::Eatx).unwrap(), json!("eatx"));
        assert_eq!(serde_json::to_value(Form::MicroAtx).unwrap(), json!("micro_atx"));
        assert!(serde_json::from_value::<BoardShape>(json!({ "form": "xl_atx" })).is_err());
        let words = BoardShape { form: Form::Eatx, screen: ScreenAt::Chipset, chipset_rgb: true, ..Default::default() }.describe();
        assert_eq!(words, "E-ATX, 4 memory slots, a screen on the chipset, lit chipset");
    }

    /// LED `i` of a drawing in the device's own space.
    fn local(d: &Drawing, i: usize) -> [f32; 2] {
        [d.leds[i].x / d.size_mm[0], d.leds[i].y / d.size_mm[1]]
    }

    #[test]
    fn a_dressed_board_keeps_every_led_where_the_engine_has_it() {
        use crate::device::{DeviceKind, ZoneInfo, ZoneLayout};
        // An Aura board without a spec (header chains below it), and a board with
        // no drawing at all (MSI, Gigabyte, ASRock, OpenRGB): bands over the board.
        let mut aura = AuraBoard::new(None, 4, 1, 2);
        aura.resize(aura.first_argb_zone(), 30).unwrap();
        let aura = aura.model().drawing;
        let zones = vec![ZoneInfo::new("JRAINBOW1", 40, ZoneLayout::Linear).resizable(0, 240), ZoneInfo::new("Onboard", 6, ZoneLayout::Linear)];
        let plain = generic::drawing(DeviceKind::Motherboard, &zones);
        assert_eq!(plain.size_mm, GENERIC_SIZE);
        assert!(is_unknown_board(&aura) && is_unknown_board(&plain));
        assert_eq!(art(&BoardShape::default()).1, plain.slots, "undressed, an unknown board is the default shape");
        for shape in every_shape() {
            for d in [&aura, &plain] {
                let dressed = dress(d, &shape);
                let [nw, nh] = shape.form.size_mm();
                assert!((dressed.size_mm[0] / d.size_mm[0] - nw / GENERIC_SIZE[0]).abs() < 1e-4);
                assert!((dressed.size_mm[1] / d.size_mm[1] - nh / GENERIC_SIZE[1]).abs() < 1e-4);
                assert_eq!(dressed.leds.len(), d.leds.len());
                for i in 0..d.leds.len() {
                    // What hangs on a header keeps its real size, as far below the board.
                    if d.hangs(usize::from(d.leds[i].zone)) {
                        let (l, m) = (&d.leds[i], &dressed.leds[i]);
                        assert_eq!((l.x, l.w), (m.x, m.w));
                        assert!((m.y - nh - (l.y - GENERIC_SIZE[1])).abs() < 1e-3, "{shape:?}: LED {i}");
                        continue;
                    }
                    let (a, b) = (local(d, i), local(&dressed, i));
                    assert!((a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4, "{shape:?}: LED {i}");
                    assert!((dressed.leds[i].w - dressed.leds[i].h).abs() < 1e-3 || (d.leds[i].w - d.leds[i].h).abs() > 1e-3, "round stays round");
                }
                // The board's own slots, the zones' outlines kept.
                assert_eq!(dressed.slots, art(&shape).1);
                assert_eq!(dressed.paths.iter().filter(|p| p.zone.is_some()).count(), d.paths.iter().filter(|p| p.zone.is_some()).count());
                assert_eq!(dressed.screen.is_some(), shape.screen != ScreenAt::None);
                assert!(dressed.product.variant.as_deref().unwrap().starts_with(shape.form.label()));
                assert!(!dressed.exact);
            }
        }
        // The zones follow a board drawn smaller: the engine and the drawing agree.
        let small = dress(&plain, &BoardShape { form: Form::MiniItx, ..Default::default() });
        let mut placed = generic::board_zones(&zones);
        place_hanging(&mut placed, &small);
        assert_consistent(&crate::products::Model { zones: placed, drawing: small });
        // The chains stay below the board.
        let itx = dress(&aura, &BoardShape { form: Form::MiniItx, ..Default::default() });
        assert!(itx.zones.iter().skip(2).all(|z| z.rect_mm[1] > 170.0), "{:?}", itx.zones);
        assert!(itx.zones[1].rect_mm[1] + itx.zones[1].rect_mm[3] <= 170.0, "a 12 V header stays on the board");
    }

    #[test]
    fn the_astral_light_bar_runs_straight_along_the_edge() {
        let mut gpu = Astral5090::new(vec![20, 4]);
        let m = gpu.model();
        assert_consistent(&m);
        assert_eq!(m.drawing.size_mm, [357.6, 76.0]);
        let names: Vec<&str> = m.zones.iter().map(|z| z.name.as_str()).collect();
        assert_eq!(names, ["Light bar", "Light bar (end)"]);
        let leds = &m.drawing.leds;
        assert_eq!(leds.len(), 24);
        assert!(leds[0].x < 30.0 && (leds[0].y - 0.72 * 76.0).abs() < 0.01, "LED 1 at the bracket end");
        assert!(leds[23].x > 330.0, "the last LED at the power end");
        assert!(leds.windows(2).all(|w| w[1].x > w[0].x && w[1].y == w[0].y), "straight, no slant at the end");
        assert!(leds.windows(2).all(|w| w[1].x - w[0].x - w[0].w < 1.0), "one bar: the LEDs' stretches meet");
        let opts = gpu.options();
        assert_eq!(opts[0].group.as_deref(), Some("layout"));
        gpu.set_option("led1_at", &json!("Power-connector end")).unwrap();
        let m = gpu.model();
        assert_consistent(&m);
        assert!(m.drawing.leds[0].x > 330.0, "flipped: LED 1 at the power end");
        assert!(gpu.set_option("led1_at", &json!("middle")).is_err());
        assert!(gpu.set_option("reverse", &json!(true)).is_err());
        let three = Astral5090::new(vec![10, 10, 4]).model();
        assert_consistent(&three);
        assert_eq!(three.zones[2].name, "Light bar (part 3)");
    }

    #[test]
    fn the_tuf_7900_xtx_light_bar_lies_along_its_top_edge() {
        use super::tuf_rx7900xtx::TufRx7900Xtx;
        let mut gpu = TufRx7900Xtx::new(vec![8]);
        let m = gpu.model();
        assert_consistent(&m);
        assert_eq!(m.drawing.size_mm, [352.9, 72.6]);
        assert_eq!(m.drawing.product.id, "asus.tuf_rx7900xtx");
        assert_eq!(m.zones[0].name, "Light bar");
        let leds = &m.drawing.leds;
        assert!(leds.windows(2).all(|w| w[1].x > w[0].x && w[1].y == w[0].y), "LED 1 at the bracket end");
        assert!(leds.iter().all(|l| l.x > 0.8 * 352.9 && l.y > 50.0), "on the block at the far end, by the fans");
        gpu.set_option("led1_at", &json!("Far end")).unwrap();
        let m = gpu.model();
        assert_consistent(&m);
        assert!(m.drawing.leds.windows(2).all(|w| w[1].x < w[0].x));
        assert!(gpu.set_option("led1_at", &json!("middle")).is_err());
        let two = TufRx7900Xtx::new(vec![6, 0, 4]).model();
        assert_consistent(&two);
        assert_eq!(two.zones[2].name, "Light bar (part 3)");
    }

    #[test]
    fn the_harpe_lights_its_logo_or_its_wheel() {
        let ee = HarpeIi { mouse: Mouse::ExtremeEdition20 }.model();
        assert_consistent(&ee);
        assert_eq!(ee.drawing.size_mm, [63.9, 126.1]);
        assert_eq!(ee.zones[0].name, "Logo");
        let l = &ee.drawing.leds[0];
        assert!((l.x - 31.95).abs() < 0.01 && (l.y - 0.76 * 126.1).abs() < 0.01);
        let ace = HarpeIi { mouse: Mouse::Ace }.model();
        assert_consistent(&ace);
        assert_eq!(ace.zones[0].name, "Scroll wheel");
        assert_eq!(ace.drawing.product.id, "asus.rog_harpe2_ace");
        assert!(ace.drawing.leds[0].y < 40.0);
    }
}
