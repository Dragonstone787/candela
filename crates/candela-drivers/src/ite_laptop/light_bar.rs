//! The light bar: one colour. Whether it stores what it is told isn't known
//! (section 6), so it only gets lighting that stands still.

use super::gate::{Gate, Out};
use super::messages::{FULL_BAR, bar_colour, bar_show};
use super::{NOTE_OTHERS, Port, Variant};
use crate::hid_util::HidIo;
use candela_core::sleep::{NOTE_SAVES_EVERY_COMMAND, SleepLighting, SleepShow};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceResult, Resend, Rgb, StillWear, ZoneInfo,
    ZoneLayout,
};
use std::time::Duration;

/// The least time between two colours: as for other lights that may store them.
pub(super) const EVERY: Duration = Duration::from_secs(1);

pub(super) struct LightBar<I> {
    port: Port<I>,
    info: DeviceInfo,
    zones: [ZoneInfo; 1],
    /// The colour it was last sent; `None`: not known.
    shown: Option<Rgb>,
}

impl<I: HidIo> LightBar<I> {
    /// Nothing is sent before there is a colour: the light bar answers no reads
    /// (section 10).
    pub(super) fn new(io: I, info: DeviceInfo) -> Self {
        Self {
            port: Port::new(io, Gate::new(Variant::LightBar)),
            info,
            zones: [ZoneInfo::new("Light bar", 1, ZoneLayout::Single)],
            shown: None,
        }
    }
}

impl<I: HidIo> Device for LightBar<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::still(EVERY)
            .with_note("Still colours only: whether the light bar saves them isn't known.")
            .with_note("Keeps the last colour when Candela stops.")
            .with_note(NOTE_OTHERS)
    }

    /// Nothing goes out before there is a colour.
    fn start(&mut self) -> DeviceResult<()> {
        self.shown = None;
        self.port.gate.open();
        Ok(())
    }

    /// Section 7.3: the colour, then the show message. Black is colour 00 00 00, as
    /// the sources disagree on its off message (section 11).
    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let &[want] = colors else {
            return Err(DeviceError::Protocol(
                "a frame of the wrong length for one light".into(),
            ));
        };
        if self.shown == Some(want) {
            return Ok(());
        }
        self.shown = None;
        self.port.send(Out::Feature(&bar_colour(want)))?;
        self.port.send(Out::Feature(&bar_show(FULL_BAR)))?;
        self.shown = Some(want);
        Ok(())
    }

    /// Never: a colour goes out only when it changes.
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    /// A change is two messages that may each be stored (the colour and the show
    /// message): two writes, so the service's pace for it is half the usual.
    fn still_wear(&self) -> StillWear {
        StillWear::MAY_STORE.costing(2)
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none(NOTE_SAVES_EVERY_COMMAND)
    }

    /// Never, as it may be saved.
    fn show_sleep(&mut self, _: &SleepShow<'_>) -> DeviceResult<()> {
        Err(DeviceError::Unsupported(
            "it may save every change, so nothing is sent for the sleep".into(),
        ))
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.port.gate.close();
        self.shown = None;
        Ok(())
    }
}
