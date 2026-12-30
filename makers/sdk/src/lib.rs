//! What a manufacturer's module for [Candela](https://github.com/Dragonstone787/candela) is
//! written with. Under the plain Apache License 2.0, without conditions of Candela's.
//!
//! A module is one type that is a [`Device`], and one line that hands it to Candela:
//!
//! ```
//! use candela_sdk::*;
//!
//! #[derive(Default)]
//! struct Strip;
//!
//! impl Device for Strip {
//!     fn open(&mut self, _: &Opened) -> Result<Description> {
//!         Ok(Description::new().zone(Zone::row("Strip", 30)))
//!     }
//!
//!     fn frame(&mut self, colours: &[Rgb]) -> Result {
//!         let mut report = [0u8; 91];
//!         for (to, colour) in report[1..].chunks_mut(3).zip(colours) {
//!             to.copy_from_slice(&[colour.r, colour.g, colour.b]);
//!         }
//!         hid::output(&report).say("The strip didn't take the colours")
//!     }
//! }
//!
//! candela_sdk::device!(Strip);
//! ```
//!
//! On your own PC the same code runs against a pretended device ([`testing`]), so
//! `cargo test` needs neither Candela nor hardware.

mod canvas;
mod describe;
mod device;
mod error;
mod host;
mod json;
mod report;
#[cfg(not(target_arch = "wasm32"))]
pub mod testing;

#[doc(hidden)]
pub mod run;

pub use canvas::{Align, Canvas, Paint};
pub use describe::{Description, Group, Setting, Zone};
pub use device::{Device, Opened, Rgb, Speed, Touch, TouchKind, Update};
pub use error::{Error, Kind, Result, Say};
pub use report::{Report, Unit};

/// Reports of a HID device. What is sent begins with the report id, 0 if the device has
/// none. What is received begins with it only if the device has report ids.
pub mod hid {
    use crate::{Result, host};

    /// Sends an output report.
    pub fn output(report: &[u8]) -> Result {
        host::send(0, report)
    }

    /// Sends a feature report.
    pub fn feature(report: &[u8]) -> Result {
        host::send(1, report)
    }

    /// Sends an output report on the control pipe.
    pub fn output_control(report: &[u8]) -> Result {
        host::send(2, report)
    }

    /// Waits at most `ms` milliseconds for an input report. Gives its length.
    pub fn input(buffer: &mut [u8], ms: u32) -> Result<usize> {
        host::receive(0, buffer, ms)
    }

    /// Reads the feature report whose id is the buffer's first byte. Gives its length.
    pub fn read_feature(buffer: &mut [u8]) -> Result<usize> {
        host::receive(1, buffer, 1000)
    }

    /// Asks for the input report whose id is the buffer's first byte.
    pub fn read_input(buffer: &mut [u8], ms: u32) -> Result<usize> {
        host::receive(2, buffer, ms)
    }
}

/// Bytes to and from a device that is connected by `bulk` or `serial`.
pub mod data {
    use crate::{Result, host};

    pub fn send(bytes: &[u8]) -> Result {
        host::send(3, bytes)
    }

    /// Waits at most `ms` milliseconds for something. Gives how much came.
    pub fn receive(buffer: &mut [u8], ms: u32) -> Result<usize> {
        host::receive(3, buffer, ms)
    }
}

/// Waits, at most 2 seconds at once.
pub fn wait(ms: u32) {
    host::wait(ms);
}

/// Milliseconds since the module began.
pub fn now() -> u64 {
    host::now()
}

/// Writes a line to Candela's log.
pub fn log(line: &str) {
    host::log(line);
}

/// Hands your device to Candela. The type needs [`Default`]: Candela makes a new one each
/// time it opens the device.
#[macro_export]
macro_rules! device {
    ($device:ty) => {
        const _: () = {
            static CANDELA: $crate::run::Slot<$device> = $crate::run::Slot::new();

            #[unsafe(no_mangle)]
            extern "C" fn candela_buffer(len: usize) -> *mut u8 {
                CANDELA.room(len)
            }
            #[unsafe(no_mangle)]
            extern "C" fn candela_open(len: usize) -> i32 {
                CANDELA.open(len)
            }
            #[unsafe(no_mangle)]
            extern "C" fn candela_start() -> i32 {
                CANDELA.start()
            }
            #[unsafe(no_mangle)]
            extern "C" fn candela_frame(len: usize) -> i32 {
                CANDELA.frame(len)
            }
            #[unsafe(no_mangle)]
            extern "C" fn candela_stop() -> i32 {
                CANDELA.stop()
            }
            #[unsafe(no_mangle)]
            extern "C" fn candela_keepalive() -> i32 {
                CANDELA.keepalive()
            }
            #[unsafe(no_mangle)]
            extern "C" fn candela_option(len: usize) -> i32 {
                CANDELA.option(len)
            }
            #[unsafe(no_mangle)]
            extern "C" fn candela_resize(zone: usize, leds: usize) -> i32 {
                CANDELA.resize(zone, leds)
            }
            #[unsafe(no_mangle)]
            extern "C" fn candela_poll() -> i32 {
                CANDELA.poll()
            }
            #[unsafe(no_mangle)]
            extern "C" fn candela_fan(fan: usize, percent: i32) -> i32 {
                CANDELA.fan(fan, percent)
            }
            #[unsafe(no_mangle)]
            extern "C" fn candela_press(len: usize) -> i32 {
                CANDELA.press(len)
            }
            #[unsafe(no_mangle)]
            extern "C" fn candela_draw(len: usize) -> i32 {
                CANDELA.draw(len)
            }
            #[unsafe(no_mangle)]
            extern "C" fn candela_touch(len: usize) -> i32 {
                CANDELA.touch(len)
            }
            #[unsafe(no_mangle)]
            extern "C" fn candela_picture(len: usize, screen: usize) -> i32 {
                CANDELA.picture(len, screen)
            }
            #[unsafe(no_mangle)]
            extern "C" fn candela_screen(screen: usize, brightness: i32) -> i32 {
                CANDELA.screen(screen, brightness)
            }
            #[unsafe(no_mangle)]
            extern "C" fn candela_update(len: usize) -> i32 {
                CANDELA.update(len)
            }
        };
    };
}
