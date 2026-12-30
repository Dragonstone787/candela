//! The 4-zone keyboards: Candela's colours, or one of the firmware's effects.

use super::messages::{Effect, Gate, SPEEDS, Speaks, zones};
use super::{Port, frame_of};
use crate::hid_util::HidIo;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceOption, DeviceResult,
    OPTION_GROUP_LIGHTING, Resend, Rgb, ZoneInfo, ZoneLayout,
};
use std::time::Duration;

/// Other software sends a report every 20 ms without trouble.
const MAX_FPS: f32 = 30.0;

const OPTION_EFFECT: &str = "effect";
const OPTION_SPEED: &str = "speed";
const OPTION_BRIGHTNESS: &str = "brightness";
const OPTION_COLOUR: &str = "colour";

const EFFECTS: [(&str, Effect); 5] = [
    ("Candela", Effect::Static),
    ("Breathing", Effect::Breathing),
    ("Wave, left to right", Effect::WaveRight),
    ("Wave, right to left", Effect::WaveLeft),
    ("Colour cycle", Effect::Cycle),
];
const LOW: &str = "Low";
const HIGH: &str = "High";
const WHITE: Rgb = Rgb::new(0xFF, 0xFF, 0xFF);

const NOTE: &str = "Candela saves nothing on the keyboard. When Candela stops, the last colours \
    stay until Fn+Space or a restart. Lenovo Vantage and Legion Space must not set the lighting \
    at the same time.";

pub(super) struct FourZoneKeyboard<I> {
    port: Port<I>,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    effect: Effect,
    speed: u8,
    bright: bool,
    colour: Rgb,
    /// Whether the chosen firmware effect runs. It isn't sent again and again, as
    /// that may restart its animation (section 14, question 15).
    running: bool,
}

impl<I: HidIo> FourZoneKeyboard<I> {
    pub(super) fn new(io: I, info: DeviceInfo) -> Self {
        let mut keys = ZoneInfo::new("Keyboard", 4, ZoneLayout::Linear);
        keys.led_names = ["Left", "Centre left", "Centre right", "Right"]
            .map(String::from)
            .to_vec();
        Self {
            port: Port {
                io,
                gate: Gate::new(Speaks::Zones),
                retry: Duration::ZERO,
            },
            info,
            zones: vec![keys],
            effect: Effect::Static,
            speed: *SPEEDS.start(),
            bright: true,
            colour: WHITE,
            running: false,
        }
    }
}

impl<I: HidIo> Device for FourZoneKeyboard<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::live(MAX_FPS).with_note(NOTE)
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.running = false;
        self.port.gate.open();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        frame_of(colors.len(), 4)?;
        if self.effect == Effect::Static {
            let colours = [colors[0], colors[1], colors[2], colors[3]];
            return self
                .port
                .send(&zones(Effect::Static, self.speed, self.bright, colours));
        }
        if !self.running {
            self.port.send(&zones(
                self.effect,
                self.speed,
                self.bright,
                [self.colour; 4],
            ))?;
            self.running = true;
        }
        Ok(())
    }

    /// Every few seconds: Fn+Space replaces Candela's colours with a preset.
    fn resend(&self) -> Resend {
        Resend::DEFAULT
    }

    fn options(&self) -> Vec<DeviceOption> {
        let effects = EFFECTS.map(|e| e.0);
        let effect = EFFECTS
            .iter()
            .find(|e| e.1 == self.effect)
            .map_or(effects[0], |e| e.0);
        let bright = if self.bright { HIGH } else { LOW };
        let speeds = (f64::from(*SPEEDS.start()), f64::from(*SPEEDS.end()), 1.0);
        [
            DeviceOption::choice(
                OPTION_EFFECT,
                "Effect",
                "Candela's lighting, or an effect the keyboard plays by itself.",
                &effects,
                effect,
                effects[0],
            ),
            DeviceOption::number(
                OPTION_SPEED,
                "Speed",
                "How fast the keyboard's own effect runs.",
                speeds,
                "",
                f64::from(self.speed),
                speeds.0,
            ),
            DeviceOption::color(
                OPTION_COLOUR,
                "Colour",
                "The colour of the keyboard's own breathing effect.",
                self.colour,
                WHITE,
            ),
            DeviceOption::choice(
                OPTION_BRIGHTNESS,
                "Brightness",
                "The keyboard's own two brightness levels.",
                &[LOW, HIGH],
                bright,
                HIGH,
            ),
        ]
        .map(|o| o.in_group(OPTION_GROUP_LIGHTING))
        .to_vec()
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let bad = || DeviceError::Unsupported(format!("invalid value {value} for {key}"));
        let checked = self
            .options()
            .iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?
            .check(value)?;
        match key {
            OPTION_EFFECT => {
                self.effect = EFFECTS
                    .iter()
                    .find(|e| Some(e.0) == checked.as_str())
                    .ok_or_else(bad)?
                    .1;
            }
            OPTION_SPEED => {
                let speed = checked.as_f64().ok_or_else(bad)?.round() as u8;
                self.speed = speed.clamp(*SPEEDS.start(), *SPEEDS.end());
            }
            OPTION_COLOUR => self.colour = serde_json::from_value(checked).map_err(|_| bad())?,
            _ => self.bright = checked.as_str() == Some(HIGH),
        }
        self.running = false;
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.port.gate.close();
        Ok(())
    }
}
