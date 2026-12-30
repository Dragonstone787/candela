//! What `device!` calls: from Candela's numbers and bytes to [`Device`] and back.

use crate::{Canvas, Device, Error, Kind, Opened, Result, Rgb, Speed, Touch, Update, host};
use core::cell::RefCell;

/// The device and the place where Candela puts what it hands over.
pub struct Slot<T> {
    device: RefCell<Option<T>>,
    buffer: RefCell<Vec<u8>>,
}

// A module has one thread.
unsafe impl<T> Sync for Slot<T> {}

/// 0 for Candela, or a number and the sentence that says what went wrong.
fn done(result: Result) -> i32 {
    match result {
        Ok(()) => 0,
        Err(e) => {
            if !e.said.is_empty() {
                host::fail(&e.said);
            }
            e.kind as i32 + 1
        }
    }
}

impl<T: Device + Default> Slot<T> {
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self { device: RefCell::new(None), buffer: RefCell::new(Vec::new()) }
    }

    pub fn room(&self, len: usize) -> *mut u8 {
        let mut buffer = self.buffer.borrow_mut();
        let had = buffer.len();
        buffer.resize(had.max(len), 0);
        buffer.as_mut_ptr()
    }

    fn with(&self, f: impl FnOnce(&mut T) -> Result) -> i32 {
        match self.device.borrow_mut().as_mut() {
            Some(device) => done(f(device)),
            None => done(Err(Kind::Wrong.into())),
        }
    }

    fn with_bytes(&self, len: usize, f: impl FnOnce(&mut T, &[u8]) -> Result) -> i32 {
        let buffer = self.buffer.borrow();
        let bytes = &buffer[..len.min(buffer.len())];
        self.with(|device| f(device, bytes))
    }

    fn with_text(&self, len: usize, f: impl FnOnce(&mut T, &str) -> Result) -> i32 {
        self.with_bytes(len, |device, bytes| f(device, core::str::from_utf8(bytes).unwrap_or_default()))
    }

    pub fn open(&self, len: usize) -> i32 {
        *self.device.borrow_mut() = Some(T::default());
        self.with_text(len, |device, lines| {
            device.open(&Opened::read(lines)).map(|description| description.tell())
        })
    }

    pub fn start(&self) -> i32 {
        self.with(T::start)
    }

    pub fn frame(&self, len: usize) -> i32 {
        self.with_bytes(len, |device, bytes| {
            // An `Rgb` is three bytes in this order.
            let colours = unsafe { core::slice::from_raw_parts(bytes.as_ptr().cast::<Rgb>(), bytes.len() / 3) };
            device.frame(colours)
        })
    }

    pub fn stop(&self) -> i32 {
        self.with(T::stop)
    }

    pub fn keepalive(&self) -> i32 {
        self.with(T::keepalive)
    }

    pub fn option(&self, len: usize) -> i32 {
        self.with_text(len, |device, text| {
            let (key, value) = text.split_once('=').ok_or(Error::from(Kind::Wrong))?;
            device.setting(key, value)
        })
    }

    pub fn resize(&self, zone: usize, leds: usize) -> i32 {
        self.with(|device| device.resize(zone, leds))
    }

    pub fn poll(&self) -> i32 {
        self.with(|device| device.poll().map(|r| host::report(&r.json())))
    }

    pub fn fan(&self, fan: usize, percent: i32) -> i32 {
        let speed = if percent < 0 { Speed::Device } else { Speed::Percent(percent.min(100) as u8) };
        self.with(|device| device.fan(fan, speed))
    }

    pub fn press(&self, len: usize) -> i32 {
        self.with_text(len, T::press)
    }

    pub fn draw(&self, len: usize) -> i32 {
        self.with_text(len, |device, area| {
            let mut canvas = Canvas::new();
            device.draw(area, &mut canvas)?;
            host::draw(&canvas.json());
            Ok(())
        })
    }

    pub fn touch(&self, len: usize) -> i32 {
        self.with_text(len, |device, lines| device.touch(&Touch::read(lines).ok_or(Error::from(Kind::Wrong))?))
    }

    pub fn update(&self, len: usize) -> i32 {
        self.device.borrow_mut().get_or_insert_default();
        self.with_text(len, |device, lines| device.update(&Update::read(lines).ok_or(Error::from(Kind::Wrong))?))
    }

    pub fn picture(&self, len: usize, screen: usize) -> i32 {
        self.with_bytes(len, |device, picture| device.picture(screen, picture))
    }

    pub fn screen(&self, screen: usize, brightness: i32) -> i32 {
        self.with(|device| device.screen(screen, (brightness >= 0).then_some(brightness.min(100) as u8)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;

    #[derive(Default)]
    struct Hub {
        colours: Vec<Rgb>,
        touched: Option<Touch>,
    }

    impl Device for Hub {
        fn open(&mut self, o: &Opened) -> Result<Description> {
            assert_eq!((o.product.as_str(), o.vid, o.pid, o.serial.as_str()), ("hub", 0x1209, 1, "S 1"));
            Ok(Description::new()
                .firmware("1.0")
                .fps(60.0)
                .zone(Zone::row("A \"quoted\" name", 2).between(1, 9))
                .zone(Zone::grid("Keys", 2, &[Some(0), None]))
                .setting(Setting::number("power", "Power", 10.0..=100.0, 5.0, "%", 50.0).default_number(100.0).help("Why."))
                .setting(Setting::choice("mode", "Mode", &["Quiet", "Loud"], "Quiet").group(Group::Output))
                .setting(Setting::colour("off", "Off", Rgb::new(255, 0, 16)).kept_by_device(false)))
        }

        fn frame(&mut self, colours: &[Rgb]) -> Result {
            self.colours = colours.to_vec();
            hid::output(&[0, colours[0].r]).say("It didn't take the colours")
        }

        fn poll(&mut self) -> Result<Report> {
            Ok(Report::new().fan("fan", Some(900), None).sensor("water", "Water", Unit::Temperature, 31.5).sensor(
                "odd",
                "Odd",
                Unit::Other,
                f64::NAN,
            ))
        }

        fn draw(&mut self, area: &str, canvas: &mut Canvas) -> Result {
            assert_eq!(area, "curve");
            canvas.line(&[[0.0, 1.26], [5.0, 2.0]], Paint::Accent, 2.0).text("50 %", [4.0, 5.0], 12.0, Align::Center, Paint::Text);
            Ok(())
        }

        fn touch(&mut self, touch: &Touch) -> Result {
            self.touched = Some(touch.clone());
            Ok(())
        }

        fn picture(&mut self, screen: usize, picture: &[u8]) -> Result {
            data::send(&[&[screen as u8], picture].concat())
        }

        fn screen(&mut self, _: usize, brightness: Option<u8>) -> Result {
            hid::feature(&[brightness.unwrap_or(0xFF)])
        }
    }

    fn put(slot: &Slot<Hub>, bytes: &[u8]) -> usize {
        let at = slot.room(bytes.len());
        unsafe { core::slice::from_raw_parts_mut(at, bytes.len()) }.copy_from_slice(bytes);
        bytes.len()
    }

    #[test]
    fn candelas_calls_reach_the_device() {
        let slot = Slot::<Hub>::new();
        assert_ne!(slot.start(), 0, "nothing is open yet");
        assert_eq!(slot.open(put(&slot, b"product=hub\nvid=1209\npid=0001\nserial=S 1")), 0);
        let told = testing::told();
        assert_eq!(
            told[0],
            concat!(
                r#"{"firmware":"1.0","fps":60,"zones":[{"name":"A \"quoted\" name","leds":2,"layout":{"type":"linear"},"between":[1,9]},"#,
                r#"{"name":"Keys","leds":1,"layout":{"type":"matrix","width":2,"height":1,"map":[0,null]}}],"options":["#,
                r#"{"key":"power","label":"Power","type":"number","min":10,"max":100,"step":5,"unit":"%","value":50,"default":100,"help":"Why."},"#,
                r#"{"key":"mode","label":"Mode","type":"choice","options":["Quiet","Loud"],"value":"Quiet","default":"Quiet","group":"output"},"#,
                r##"{"key":"off","label":"Off","type":"color","value":null,"default":"#ff0010","on_device":true}],"notes":[]}"##
            )
        );
        assert_eq!(slot.frame(put(&slot, &[1, 2, 3, 4, 5, 6])), 0);
        assert_eq!(slot.device.borrow().as_ref().unwrap().colours, [Rgb::new(1, 2, 3), Rgb::new(4, 5, 6)]);
        assert_eq!(testing::sent(), [[0, 1]]);
        assert_eq!(slot.poll(), 0);
        assert_eq!(slot.draw(put(&slot, b"curve")), 0);
        assert_eq!(slot.touch(put(&slot, b"area=curve\nwhat=move\nx=1.5\ny=2")), 0);
        let touched = Touch { area: "curve".into(), what: TouchKind::Move, x: 1.5, y: 2.0 };
        assert_eq!(slot.device.borrow().as_ref().unwrap().touched, Some(touched));
        assert_eq!(
            testing::told(),
            [
                r#"{"fans":[{"id":"fan","rpm":900}],"sensors":[{"id":"water","name":"Water","kind":"temperature","value":31.5}]}"#,
                concat!(
                    r#"[{"is":"path","points":[[0,1.3],[5,2]],"line":"accent","width":2},"#,
                    r#"{"is":"text","text":"50 %","at":[4,5],"size":12,"align":"center","fill":"text"}]"#
                )
            ]
        );
        assert_eq!((slot.screen(1, 40), slot.picture(put(&slot, b"jpeg"), 1), slot.screen(1, -1)), (0, 0, 0));
        assert_eq!(testing::sent(), [&[40][..], b"\x01jpeg", &[0xFF]]);
        // What it doesn't do it says, and an unplugged device is one.
        assert_ne!(slot.press(put(&slot, b"fill")), 0);
        testing::unplug();
        assert_eq!(slot.frame(put(&slot, &[9, 9, 9])), Kind::Gone as i32 + 1);
        assert_eq!(testing::told(), ["There is no button fill", "It didn't take the colours"]);
    }

    #[test]
    fn colours_are_read_and_dimmed() {
        assert_eq!(Rgb::parse("#ff8000").unwrap().at(50), Rgb::new(127, 64, 0));
        assert_eq!(Rgb::parse("ff8000"), None);
        assert_eq!(Rgb::parse("#ff80é"), None);
    }
}
