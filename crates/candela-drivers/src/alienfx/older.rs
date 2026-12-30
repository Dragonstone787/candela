//! The older Alienware controllers: 9- and 12-byte reports.

use super::maps::{Map, Model};
use super::messages::{Form, Gate, Speaks};
use super::{Port, Route, device_info, frame_of, pause};
use crate::hid_util::HidIo;
use crate::laptop_usb::Meta;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceResult, Resend, Rgb, ZoneInfo,
};
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub(super) struct Timing {
    /// Between two looks at the status.
    pub poll: Duration,
    /// After the controller has reset itself.
    pub restart: Duration,
}

pub(super) const TIMING: Timing = Timing {
    poll: Duration::from_millis(10),
    restart: Duration::from_secs(1),
};

/// Looks at the status before the controller counts as gone.
const POLLS: usize = 100;
/// Tries at one frame when the controller resets itself in the middle of it.
const TRIES: usize = 2;
/// A frame waits for the status twice, so this is more than they can do; no source
/// gives their highest rate.
const MAX_FPS: f32 = 10.0;

const NOTE: &str = "Candela stores nothing in the lighting controller. When Candela stops, the \
    last colours stay until the computer restarts. Alienware Command Center must not run at the \
    same time.";
const NOT_UNDERSTOOD: &str = "The lighting controller doesn't understand Candela's messages, so \
    Candela sends it nothing more. This model may need another protocol: please report it.";

/// The status byte's values.
const READY: u8 = 0x10;
const UNKNOWN_COMMAND: u8 = 0x12;
/// The report id asked for: a first byte left at it means that the controller has
/// reset itself.
const STATUS_ID: u8 = 0x01;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Settled {
    Ready,
    WasReset,
}

pub(super) struct Older<I> {
    port: Port<I>,
    form: Form,
    timing: Timing,
    info: DeviceInfo,
    map: Map,
    /// The colours it shows, as it can show them; `None`: unknown.
    shown: Option<Vec<Rgb>>,
    lost: Option<String>,
}

impl<I: HidIo> Older<I> {
    /// Asks for the status, the one thing such a controller tells.
    pub(super) fn connect(
        io: I,
        form: Form,
        model: &Model,
        meta: Meta,
        timing: Timing,
    ) -> Result<Self, String> {
        let map = Map::of(model, None);
        let mask = map.lights().iter().fold(0, |m, l| m | 1u32 << l);
        let mut older = Self {
            port: Port {
                io,
                route: Route::Output,
                gate: Gate::new(Speaks::Older { form, mask }),
            },
            form,
            timing,
            info: device_info(meta, model.name, model.kind, None),
            map,
            shown: None,
            lost: None,
        };
        match older.settle() {
            Ok(_) => Ok(older),
            Err(e) => Err(older.lost.unwrap_or_else(|| e.to_string())),
        }
    }

    /// Waits until the controller is ready for the next command.
    fn settle(&mut self) -> DeviceResult<Settled> {
        let mut last = DeviceError::Timeout;
        for _ in 0..POLLS {
            pause(self.timing.poll);
            let mut buf = vec![0u8; self.form.len()];
            buf[0] = STATUS_ID;
            let asked = self
                .port
                .send(&self.form.status())
                .and_then(|()| self.port.reply(&mut buf));
            match asked {
                Ok(_) => match buf[0] {
                    READY => return Ok(Settled::Ready),
                    STATUS_ID => return Ok(Settled::WasReset),
                    UNKNOWN_COMMAND => {
                        return Err(DeviceError::NotAnswering(NOT_UNDERSTOOD.to_string()));
                    }
                    _ => {}
                },
                Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                Err(e) => last = e,
            }
        }
        self.lost = Some(format!("the lighting controller didn't get ready ({last})"));
        Err(DeviceError::Disconnected)
    }

    /// The frame's commands: one block for each colour, then "show".
    fn frame(&self, colors: &[Rgb]) -> Vec<Vec<u8>> {
        let mut groups: Vec<(u32, Rgb)> = Vec::new();
        for (lights, &c) in self.map.leds.iter().zip(colors) {
            let mask = lights.iter().fold(0, |m, l| m | 1u32 << l);
            match groups.iter_mut().find(|g| g.1 == c) {
                Some(g) => g.0 |= mask,
                None => groups.push((mask, c)),
            }
        }
        let mut out = Vec::new();
        for (block, (mask, c)) in (1u8..).zip(groups) {
            out.push(self.form.colour(block, mask, c));
            out.push(self.form.end_of_block());
        }
        out.push(self.form.show());
        out
    }

    fn send_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        for _ in 0..TRIES {
            self.port.send(&self.form.reset())?;
            if self.settle()? == Settled::Ready {
                for report in self.frame(colors) {
                    self.port.send(&report)?;
                }
                if self.settle()? == Settled::Ready {
                    return Ok(());
                }
            }
            pause(self.timing.restart);
        }
        self.lost = Some("the lighting controller keeps resetting itself".to_string());
        Err(DeviceError::Disconnected)
    }
}

impl<I: HidIo> Device for Older<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.map.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::live(MAX_FPS).with_note(NOTE)
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.shown = None;
        self.port.gate.open();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        frame_of(colors.len(), self.map.leds.len())?;
        let colors: Vec<Rgb> = colors.iter().map(|&c| self.form.shown(c)).collect();
        if self.shown.as_ref() == Some(&colors) {
            return Ok(());
        }
        self.shown = None;
        self.send_frame(&colors)?;
        self.shown = Some(colors);
        Ok(())
    }

    /// Once after the lighting stops changing; the controller keeps its colours.
    fn resend(&self) -> Resend {
        Resend {
            every: None,
            ..Resend::DEFAULT
        }
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    fn lost_because(&self) -> Option<String> {
        self.lost.clone()
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.port.gate.close();
        self.shown = None;
        Ok(())
    }
}
