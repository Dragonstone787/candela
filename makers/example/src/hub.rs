//! The module of the Hub Pro, a made-up product with two strips, a fan, a pump and a small
//! screen.
//!
//! The hub takes reports of 65 bytes, the first one 0 (it has no report ids): `80` asks for
//! its firmware, `81` for speeds and temperature, `A0` sets the colours of up to 20 LEDs,
//! `A1` shows them, `A2` switches between its own lighting and Candela's, `A4` sets a fan,
//! `A5` runs the pump at full speed for a minute, `5A` keeps a colour for when the PC is
//! off.
//!
//! Its screen has a USB connection of its own, which isn't HID: a picture goes there as
//! `PIC`, its length and a JPEG. `C0` sets the screen's brightness, `FF` gives it back its
//! own picture.
//!
//! New firmware goes into its second slot, while it runs on: `B0` makes room, `B1` writes 56
//! bytes, `B2` asks for the sum of all, `B3` starts it. If that one doesn't start, the hub
//! goes back to the first.

use candela_sdk::*;

const LEDS_PER_REPORT: usize = 20;
/// The current of an LED at full white, in amperes.
const PER_LED: f32 = 0.05;
/// What each strip's connector can carry.
const MOST: f32 = 6.0;
/// Where the bars of its drawing area begin, and how wide they are.
const LEFT: f32 = 6.0;
const WIDE: f32 = 308.0;

#[derive(Debug)]
struct Hub {
    firmware: String,
    /// LEDs on the two strips.
    leds: [usize; 2],
    /// The highest brightness, in percent.
    limit: u32,
    /// The current of each strip in the last picture.
    amps: [f32; 2],
}

impl Default for Hub {
    fn default() -> Self {
        Self { firmware: String::new(), leds: [60; 2], limit: 100, amps: [0.0; 2] }
    }
}

/// Sends `data` in a report of the hub's length.
fn send(data: &[u8]) -> Result {
    let mut report = [0u8; 65];
    report[1..=data.len()].copy_from_slice(data);
    hid::output(&report)
}

/// Asks the hub and waits for the answer to that question. (The hub has no report ids, so
/// an answer comes without one: 64 bytes, the question first.)
fn ask(question: u8) -> Result<[u8; 64]> {
    send(&[question])?;
    wait_for(question, 200)
}

fn wait_for(question: u8, ms: u32) -> Result<[u8; 64]> {
    let mut answer = [0u8; 64];
    for _ in 0..5 {
        hid::input(&mut answer, ms)?;
        if answer[0] == question {
            return Ok(answer);
        }
    }
    Err(Kind::TimedOut.into())
}

impl Hub {
    fn describe(&self) -> Description {
        Description::new()
            .firmware(&self.firmware)
            .fps(60.0)
            .zone(Zone::row("Strip 1", self.leds[0]).between(1, 120))
            .zone(Zone::row("Strip 2", self.leds[1]).between(1, 120))
            .setting(
                Setting::number("brightness", "Highest brightness", 10.0..=100.0, 5.0, "%", self.limit as f32)
                    .default_number(100.0)
                    .help("Limits the strips' power.")
                    .group(Group::Output),
            )
            .setting(Setting::colour("off_colour", "Colour while the PC is off", Rgb::BLACK).kept_by_device(false).group(Group::Lighting))
    }
}

impl Device for Hub {
    fn open(&mut self, _: &Opened) -> Result<Description> {
        let a = ask(0x80).say("The hub didn't answer")?;
        self.firmware = format!("{}.{}.{}", a[1], a[2], a[3]);
        Ok(self.describe())
    }

    fn start(&mut self) -> Result {
        send(&[0xA2, 1]).say("The hub didn't take Candela's lighting")
    }

    fn stop(&mut self) -> Result {
        send(&[0xA2, 0]).say("The hub didn't take its own lighting back")
    }

    fn frame(&mut self, mut colours: &[Rgb]) -> Result {
        for (strip, leds) in self.leds.into_iter().enumerate() {
            let mine = colours.split_off(..leds.min(colours.len())).unwrap_or_default();
            let mut light = 0;
            for (i, part) in mine.chunks(LEDS_PER_REPORT).enumerate() {
                let mut data = [0u8; 64];
                data[..4].copy_from_slice(&[0xA0, strip as u8, (i * LEDS_PER_REPORT) as u8, part.len() as u8]);
                for (to, colour) in data[4..].chunks_exact_mut(3).zip(part) {
                    let c = colour.at(self.limit);
                    to.copy_from_slice(&[c.r, c.g, c.b]);
                    light += u32::from(c.r) + u32::from(c.g) + u32::from(c.b);
                }
                send(&data).say("The hub didn't take the colours")?;
            }
            self.amps[strip] = light as f32 / 765.0 * PER_LED;
        }
        send(&[0xA1]).say("The hub didn't show the colours")
    }

    fn resize(&mut self, zone: usize, leds: usize) -> Result {
        if let Some(l) = self.leds.get_mut(zone) {
            *l = leds;
        }
        Ok(())
    }

    fn setting(&mut self, key: &str, value: &str) -> Result {
        match key {
            "brightness" => {
                self.limit = value.parse().unwrap_or(100);
                Ok(())
            }
            "off_colour" => {
                let c = Rgb::parse(value).unwrap_or_default();
                send(&[0x5A, c.r, c.g, c.b]).say("The hub didn't keep the colour")
            }
            _ => Err(Error::new("There is no such setting")),
        }
    }

    /// The answer: two speeds in turns a minute with their percent, then the water's
    /// temperature.
    fn poll(&mut self) -> Result<Report> {
        let a = ask(0x81).say("The hub doesn't tell its speeds")?;
        let word = |i: usize| Some(u32::from(u16::from_be_bytes([a[i], a[i + 1]])));
        Ok(Report::new()
            .fan("fan", word(1), Some(a[3].into()))
            .fan("pump", word(4), Some(a[6].into()))
            .sensor("water", "Water", Unit::Temperature, a[7].into()))
    }

    fn fan(&mut self, fan: usize, speed: Speed) -> Result {
        let speed = match speed {
            Speed::Percent(p) => p,
            Speed::Device => 0xFF,
        };
        send(&[0xA4, fan as u8, speed]).say("The hub didn't take the speed")
    }

    fn press(&mut self, button: &str) -> Result {
        match button {
            "fill" => send(&[0xA5]).say("The hub didn't start the pump"),
            _ => Err(Error::new("There is no such button")),
        }
    }

    /// The current of both strips, and the limit as a line that can be dragged.
    fn draw(&mut self, _: &str, canvas: &mut Canvas) -> Result {
        for (i, amps) in self.amps.into_iter().enumerate() {
            let y = 14.0 + 40.0 * i as f32;
            let share = (amps / MOST).min(1.0);
            canvas.rect([LEFT, y, WIDE, 16.0], 4.0, Paint::Panel);
            if share > 0.01 {
                canvas.rect([LEFT, y, WIDE * share, 16.0], 4.0, if share > 0.9 { Paint::Warn } else { Paint::Accent });
            }
            canvas.text(&format!("Strip {}", i + 1), [LEFT, y - 4.0], 11.0, Align::Left, Paint::Dim);
            canvas.text(&format!("{amps:.1} A"), [LEFT + WIDE - 8.0, y - 4.0], 11.0, Align::Right, Paint::Text);
        }
        let x = LEFT + WIDE * self.limit as f32 / 100.0;
        canvas.line(&[[x, 10.0], [x, 74.0]], Paint::Text, 2.0);
        canvas.disc([x, 78.0, 5.0], Paint::Text);
        Ok(())
    }

    fn touch(&mut self, touch: &Touch) -> Result {
        self.limit = (((touch.x - LEFT) / WIDE * 20.0).round() as u32 * 5).clamp(10, 100);
        if touch.what == TouchKind::Up {
            // The setting moved: Candela shows it.
            self.describe().tell();
        }
        Ok(())
    }

    fn picture(&mut self, _: usize, picture: &[u8]) -> Result {
        let length = (picture.len() as u32).to_be_bytes();
        data::send(&[b"PIC", &length[..], picture].concat()).say("The hub's screen didn't take the picture")
    }

    fn screen(&mut self, _: usize, brightness: Option<u8>) -> Result {
        send(&[0xC0, brightness.unwrap_or(0xFF)]).say("The hub's screen didn't take its brightness")
    }

    fn update(&mut self, update: &Update) -> Result {
        send(&[&[0xB0], &(update.size as u32).to_be_bytes()[..]].concat())?;
        wait_for(0xB0, 5000).say("The hub didn't make room for the firmware")?;
        let mut sum = 0u32;
        let mut at = 0;
        loop {
            let mut data = [0u8; 62];
            let n = update.bytes(at, &mut data[6..])?;
            if n == 0 {
                break;
            }
            (data[0], data[5]) = (0xB1, n as u8);
            data[1..5].copy_from_slice(&(at as u32).to_be_bytes());
            send(&data).say("The hub didn't take the firmware")?;
            sum = data[6..][..n].iter().fold(sum, |sum, b| sum.rotate_left(5).wrapping_add((*b).into()));
            at += n;
            update.done(at);
        }
        send(&[0xB2])?;
        let answer = wait_for(0xB2, 5000).say("The hub doesn't say what it got")?;
        if answer[1..5] != sum.to_be_bytes() {
            return Err(Error::new("The firmware didn't arrive whole. The hub goes on with the old one"));
        }
        send(&[0xB3]).say("The hub didn't start the new firmware")
    }
}

candela_sdk::device!(Hub);

#[cfg(test)]
mod tests {
    use super::*;

    fn opened() -> Hub {
        testing::answer(&[0, 0x80], &[0x80, 1, 3, 0]);
        testing::answer(&[0, 0x81], &[0x81, 0x04, 0xB0, 50, 0x0A, 0xF0, 80, 31]);
        let mut hub = Hub::default();
        hub.open(&Opened::product("hub_pro")).unwrap();
        testing::sent();
        hub
    }

    #[test]
    fn colours_go_out_in_reports_of_twenty() {
        let mut hub = opened();
        hub.setting("brightness", "50").unwrap();
        hub.frame(&[Rgb::new(200, 100, 0); 120]).unwrap();
        let sent = testing::sent();
        assert_eq!(sent.len(), 7);
        assert_eq!(sent[4][1..8], [0xA0, 1, 20, 20, 100, 50, 0]);
    }

    #[test]
    fn a_picture_goes_out_whole() {
        let mut hub = opened();
        hub.screen(0, Some(80)).unwrap();
        hub.picture(0, &[7; 300]).unwrap();
        let sent = testing::sent();
        assert_eq!((&sent[0][..3], &sent[1][..8], sent[1].len()), (&[0, 0xC0, 80][..], &b"PIC\0\0\x01\x2c\x07"[..], 307));
    }

    #[test]
    fn firmware_goes_out_in_parts_and_is_checked() {
        let update = testing::update("hub_pro", "1.4.0", &[7; 100]);
        testing::answer(&[0, 0xB0], &[0xB0, 1]);
        testing::answer(&[0, 0xB2], &[0xB2, 0, 0, 0, 0]);
        assert!(Hub::default().update(&update).unwrap_err().said.contains("didn't arrive whole"));
        let sent = testing::sent();
        assert_eq!(sent.iter().map(|m| m[1]).collect::<Vec<_>>(), [0xB0, 0xB1, 0xB1, 0xB2]);
        assert_eq!((&sent[0][2..6], &sent[2][2..9]), (&[0, 0, 0, 100][..], &[0, 0, 0, 56, 44, 7, 7][..]));
        assert_eq!(testing::told(), ["56 %", "100 %"]);
    }

    #[test]
    fn a_silent_hub_is_said() {
        assert_eq!(Hub::default().open(&Opened::product("hub_pro")).unwrap_err().said, "The hub didn't answer");
    }
}
