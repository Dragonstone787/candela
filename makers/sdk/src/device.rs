use crate::{Canvas, Description, Error, Report, Result, host};

/// A colour of an LED.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const BLACK: Self = Self::new(0, 0, 0);

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Reads `#ff8800`, as a colour setting gives it.
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#').filter(|d| d.len() == 6)?;
        let [_, r, g, b] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
        Some(Self { r, g, b })
    }

    /// The same colour at `percent` of its brightness.
    pub fn at(self, percent: u32) -> Self {
        let dim = |v: u8| (u32::from(v) * percent.min(100) / 100) as u8;
        Self { r: dim(self.r), g: dim(self.g), b: dim(self.b) }
    }
}

/// The device that was opened.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Opened {
    /// The product's id in `maker.json`.
    pub product: String,
    pub vid: u16,
    pub pid: u16,
    pub serial: String,
}

impl Opened {
    /// For tests: a device of this product.
    pub fn product(id: &str) -> Self {
        Self { product: id.into(), ..Self::default() }
    }

    pub(crate) fn read(lines: &str) -> Self {
        let mut o = Self::default();
        for (key, value) in lines.lines().filter_map(|l| l.split_once('=')) {
            match key {
                "product" => o.product = value.into(),
                "vid" => o.vid = u16::from_str_radix(value, 16).unwrap_or(0),
                "pid" => o.pid = u16::from_str_radix(value, 16).unwrap_or(0),
                "serial" => o.serial = value.into(),
                _ => {}
            }
        }
        o
    }
}

/// How a fan or pump is to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speed {
    /// In percent, already within the limits of `maker.json`.
    Percent(u8),
    /// Back to the device's own control. Only for one that `hands_back`.
    Device,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchKind {
    Down,
    Move,
    Up,
}

/// A click or drag on a drawing area, in the area's own units.
#[derive(Clone, Debug, PartialEq)]
pub struct Touch {
    pub area: String,
    pub what: TouchKind,
    pub x: f32,
    pub y: f32,
}

impl Touch {
    pub(crate) fn read(lines: &str) -> Option<Self> {
        let value = |key: &str| lines.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
        let what = match value("what")? {
            "down" => TouchKind::Down,
            "move" => TouchKind::Move,
            _ => TouchKind::Up,
        };
        Some(Self { area: value("area")?.into(), what, x: value("x")?.parse().ok()?, y: value("y")?.parse().ok()? })
    }
}

/// New firmware that the user wants on the device. The bytes are the ones of your list of
/// firmware: Candela has checked its signature and theirs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    /// The product's id in `maker.json`.
    pub product: String,
    pub vid: u16,
    pub pid: u16,
    /// The device is waiting in update mode; `false`: it runs as always.
    pub waiting: bool,
    /// The version it is to have.
    pub to: String,
    /// How many bytes the firmware has.
    pub size: usize,
}

impl Update {
    pub(crate) fn read(lines: &str) -> Option<Self> {
        let value = |key: &str| lines.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
        let id = |key: &str| u16::from_str_radix(value(key)?, 16).ok();
        Some(Self {
            product: value("product")?.into(),
            vid: id("vid")?,
            pid: id("pid")?,
            waiting: value("mode")? == "update",
            to: value("to")?.into(),
            size: value("size")?.parse().ok()?,
        })
    }

    /// Fills `buffer` with the firmware's bytes from `offset` on. Gives how many there were;
    /// 0 at its end.
    pub fn bytes(&self, offset: usize, buffer: &mut [u8]) -> Result<usize> {
        host::firmware(offset, buffer)
    }

    /// Says how much of it is on the device.
    pub fn done(&self, bytes: usize) {
        host::progress((bytes * 100).checked_div(self.size).unwrap_or(100).min(100) as i32);
    }
}

/// Your device. Candela calls these functions, one at a time. Only [`open`](Self::open) has
/// to be there; write those that your device needs.
pub trait Device {
    /// The device was opened: ask it what Candela should know, and describe it.
    fn open(&mut self, opened: &Opened) -> Result<Description>;

    /// Candela takes over the lighting.
    fn start(&mut self) -> Result {
        Ok(())
    }

    /// One picture: the colours of all LEDs, zone after zone.
    fn frame(&mut self, colours: &[Rgb]) -> Result {
        let _ = colours;
        Ok(())
    }

    /// The device goes back to its own lighting.
    fn stop(&mut self) -> Result {
        Ok(())
    }

    /// Nothing was sent for as long as [`Description::keepalive`] says.
    fn keepalive(&mut self) -> Result {
        Ok(())
    }

    /// The user changed a setting. `value` is plain text: `80`, `true`, `Quiet`, `#ff8800`.
    fn setting(&mut self, key: &str, value: &str) -> Result {
        let _ = value;
        Err(Error::new(format!("There is no setting {key}")))
    }

    /// The user said how many LEDs a zone has.
    fn resize(&mut self, zone: usize, leds: usize) -> Result {
        let _ = (zone, leds);
        Ok(())
    }

    /// About once a second: read what changes by itself.
    fn poll(&mut self) -> Result<Report> {
        Ok(Report::new())
    }

    /// Set a fan or pump. `fan` is its place in `maker.json`, from 0.
    fn fan(&mut self, fan: usize, speed: Speed) -> Result {
        let _ = (fan, speed);
        Err(Error::new("This device has no fans"))
    }

    /// A button of the device's page was pressed.
    fn press(&mut self, button: &str) -> Result {
        Err(Error::new(format!("There is no button {button}")))
    }

    /// Draw what an area of the device's page shows now.
    fn draw(&mut self, area: &str, canvas: &mut Canvas) -> Result {
        let _ = (area, canvas);
        Ok(())
    }

    /// A click or drag on such an area.
    fn touch(&mut self, touch: &Touch) -> Result {
        let _ = touch;
        Ok(())
    }

    /// A picture for a screen, in the format of `maker.json`. `screen` is its place there.
    fn picture(&mut self, screen: usize, picture: &[u8]) -> Result {
        let _ = (screen, picture);
        Err(Error::new("This device has no screen"))
    }

    /// Candela takes over a screen, or changes its brightness: in percent, 0 turns it off.
    /// `None`: it goes back to its own picture.
    fn screen(&mut self, screen: usize, brightness: Option<u8>) -> Result {
        let _ = (screen, brightness);
        Ok(())
    }

    /// Install new firmware, by the `update` in `maker.json`. This runs in a copy of your
    /// module of its own: nothing else was called before, and there it may only send what
    /// `update` lists. Return when the device has everything and restarts, or when it has
    /// left for update mode: Candela waits for it, calls this again if it is waiting there,
    /// and is content when [`open`](Self::open) says the new version.
    fn update(&mut self, update: &Update) -> Result {
        let _ = update;
        Err(Error::new("This device's firmware can't be updated here"))
    }
}
