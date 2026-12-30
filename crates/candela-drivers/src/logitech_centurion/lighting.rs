//! The G522's eight LEDs, driven live in host mode (feature 0x0620 version 1,
//! sections 4.13, 7 "Lighting" and 9). Nothing about the lighting is ever saved
//! on the headset: colours go out with the frame end of type 1, the headset's own
//! effect stops while Candela has the lighting and comes back when Candela gives
//! it back (or the headset is switched off).

use super::port::{Fail, Port};
use super::protocol::{FRAME_END, ZONES};
use crate::hid_util::HidIo;
use candela_core::{Rgb, ZoneInfo, ZoneLayout};
use std::time::{Duration, Instant};

/// At most one frame per 50 ms (section 8: 20 frames a second).
pub(super) const FRAME_GAP: Duration = Duration::from_millis(50);
pub(super) const FPS: f32 = 20.0;

/// The zone id of each LED, in the order frames carry them: the left earcup's
/// top row and bottom row, then the right earcup's, each row from left to right
/// as seen from outside the earcup (section 9).
pub(super) const LEDS: [u8; 8] = [8, 7, 4, 3, 6, 5, 2, 1];

/// The two earcups, each a 2 × 2 grid, side by side.
pub(super) fn zones() -> Vec<ZoneInfo> {
    let grid = || ZoneLayout::Matrix {
        width: 2,
        height: 2,
        map: (0..4).map(Some).collect(),
    };
    let names = || {
        ["Top left", "Top right", "Bottom left", "Bottom right"]
            .map(String::from)
            .to_vec()
    };
    let mut left = ZoneInfo::new("Left earcup", 4, grid()).with_rect([0.0, 0.0, 0.45, 1.0]);
    left.led_names = names();
    let mut right = ZoneInfo::new("Right earcup", 4, grid()).with_rect([0.55, 0.0, 0.45, 1.0]);
    right.led_names = names();
    vec![left, right]
}

/// The colours of zones 1 to 8, from a frame in [`LEDS`] order.
fn by_zone(colors: &[Rgb]) -> [Rgb; 8] {
    let mut out = [Rgb::default(); 8];
    for (&zone, &c) in LEDS.iter().zip(colors) {
        out[usize::from(zone - 1)] = c;
    }
    out
}

/// The parameters of a colour request (function 4): the number of ranges, then
/// `first last R G B` for each run of neighbouring zones of one colour.
pub(super) fn ranges(zones: &[Rgb; 8]) -> Vec<u8> {
    let mut runs: Vec<(u8, u8, Rgb)> = Vec::new();
    for (&id, &c) in ZONES.iter().zip(zones) {
        match runs.last_mut() {
            Some(run) if run.2 == c => run.1 = id,
            _ => runs.push((id, id, c)),
        }
    }
    let mut p = vec![runs.len() as u8];
    for (first, last, c) in runs {
        p.extend_from_slice(&[first, last, c.r, c.g, c.b]);
    }
    p
}

/// Who has the lighting and what it shows.
#[derive(Debug)]
pub(super) struct Lighting {
    /// The feature's index on the headset that is here (version 1, with the zone
    /// list of section 9); `None` while it is away or doesn't fit.
    pub(super) index: Option<u8>,
    /// Whether Candela has taken it (host mode).
    pub(super) taken: bool,
    /// The colours of zones 1 to 8 the headset shows.
    shown: Option<[Rgb; 8]>,
    /// The last frame Candela was given, sent again when the headset comes back.
    pub(super) frame: Option<[Rgb; 8]>,
    last_sent: Option<Instant>,
}

impl Lighting {
    pub(super) fn new() -> Self {
        Self {
            index: None,
            taken: false,
            shown: None,
            frame: None,
            last_sent: None,
        }
    }

    /// The headset went away: host mode went with it.
    pub(super) fn away(&mut self) {
        self.index = None;
        self.taken = false;
        self.shown = None;
    }

    /// Sends what the headset shows again with the next frame.
    pub(super) fn forget_shown(&mut self) {
        self.shown = None;
    }

    /// Takes the lighting (section 7, "Lighting", start): who has it, take it,
    /// then the zone list, which must be the eight zones of section 9. Anything
    /// else gives it back and leaves the lighting alone.
    pub(super) fn take<I: HidIo>(&mut self, port: &mut Port<I>, name: &str) -> Result<(), Fail> {
        let Some(index) = self.index else {
            return Ok(());
        };
        if self.taken {
            return Ok(());
        }
        // [0x01]: the host has it (section 4.13), another program then; section 7
        // takes it all the same.
        if port.headset(index, 7, &[])?.first() == Some(&0x01) {
            tracing::info!("{name}: another program had the lighting; Candela takes it");
        }
        port.headset(index, 8, &[0x01])?;
        self.taken = true;
        self.shown = None;
        // A zone list that can't be read counts as a wrong one.
        let list = match port.headset(index, 1, &[]) {
            Ok(list) => list,
            Err(e @ (Fail::Away | Fail::Io(_) | Fail::Timeout)) => return Err(e),
            Err(e) => {
                tracing::debug!("{name}: reading the zone list: {e}");
                Vec::new()
            }
        };
        if list.first() != Some(&(ZONES.len() as u8)) || list.get(1..) != Some(&ZONES[..]) {
            tracing::warn!(
                "{name}: its zone list reads {list:02X?}, not the eight zones Candela knows: the \
                 lighting is left to the headset"
            );
            self.give_back(port)?;
            self.index = None;
        }
        Ok(())
    }

    /// Gives the lighting back: the headset's own effect comes back.
    pub(super) fn give_back<I: HidIo>(&mut self, port: &mut Port<I>) -> Result<(), Fail> {
        let (Some(index), true) = (self.index, self.taken) else {
            return Ok(());
        };
        self.taken = false;
        self.shown = None;
        port.headset(index, 8, &[0x00]).map(|_| ())
    }

    /// Keeps `colors` (a frame in [`LEDS`] order) as the frame to show.
    pub(super) fn keep(&mut self, colors: &[Rgb]) {
        if colors.len() == LEDS.len() {
            self.frame = Some(by_zone(colors));
        }
    }

    /// Shows the last frame kept, if Candela has the lighting and the headset
    /// doesn't show it already; no sooner than [`FRAME_GAP`] after the last.
    pub(super) fn send<I: HidIo>(&mut self, port: &mut Port<I>) -> Result<(), Fail> {
        let (Some(index), true, Some(frame)) = (self.index, self.taken, self.frame) else {
            return Ok(());
        };
        if self.shown == Some(frame) {
            return Ok(());
        }
        if let Some(t) = self.last_sent {
            let next = t + FRAME_GAP;
            let now = port.clock.now();
            if now < next {
                port.clock.sleep(next - now);
            }
        }
        self.last_sent = Some(port.clock.now());
        port.headset(index, 4, &ranges(&frame))?;
        port.headset(index, 6, &FRAME_END)?;
        self.shown = Some(frame);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbours_of_one_colour_share_a_range() {
        let red = Rgb::new(0xFF, 0, 0);
        assert_eq!(ranges(&[red; 8]), [0x01, 0x01, 0x08, 0xFF, 0x00, 0x00]);
        let purple = Rgb::new(0x80, 0x00, 0xFF);
        let green = Rgb::new(0x00, 0xFF, 0x00);
        let two = [purple, purple, purple, purple, green, green, green, green];
        assert_eq!(
            ranges(&two),
            [
                0x02, 0x01, 0x04, 0x80, 0x00, 0xFF, 0x05, 0x08, 0x00, 0xFF, 0x00
            ]
        );
        // Alternating colours: one range per zone, never more than eight.
        let mixed = [red, green, red, green, red, green, red, green];
        let p = ranges(&mixed);
        assert_eq!(p[0], 8);
        assert_eq!(p.len(), 1 + 8 * 5);
    }

    #[test]
    fn leds_map_to_the_zone_ids_of_section_9() {
        // A frame whose LED i has red i: zone z gets the red of the LED it is.
        let frame: Vec<Rgb> = (0..8).map(|i| Rgb::new(i, 0, 0)).collect();
        let z = by_zone(&frame);
        // Left cup: top row 8, 7; bottom row 4, 3. Right cup: 6, 5; 2, 1.
        assert_eq!(z[7].r, 0);
        assert_eq!(z[6].r, 1);
        assert_eq!(z[3].r, 2);
        assert_eq!(z[2].r, 3);
        assert_eq!(z[5].r, 4);
        assert_eq!(z[4].r, 5);
        assert_eq!(z[1].r, 6);
        assert_eq!(z[0].r, 7);
        let zones = zones();
        assert_eq!(zones.iter().map(|z| z.led_count).sum::<usize>(), LEDS.len());
        let mut ids = LEDS.to_vec();
        ids.sort_unstable();
        assert_eq!(ids, ZONES);
    }
}
