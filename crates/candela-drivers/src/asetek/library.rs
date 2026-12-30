//! The cooler through Silicon Labs' library over Corsair's driver, on Windows
//! (section 3.3, wave 3; `corsair-axi.md` 3.4.2), as FanControl's Corsair plug-in
//! drives these coolers (the lead's decisions 1, 2 and 5):
//!
//! - **Opened once for a round of readings and once for a setting** (and once each for
//!   a stop, the opening with its identity and the rescue's messages: [`Link::hold`]),
//!   and closed at its end. Corsair's driver probably sends a set-up of its own at each
//!   opening (`40 00 FFFF` and a baud rate) and "not clear to send" (`40 02 0004`) at
//!   each closing, as the AXi's capture shows (`corsair-axi.md` 3.5.2): Candela can't
//!   prevent that, only open and close less often. Each opening is the library's whole
//!   opening order ([`LibPipe::open`]: listed, matched again, opened by index, listed
//!   once more, both time limits, both buffers emptied); no baud rate of Candela's.
//! - **The emergency service** doesn't run while the service lives: the hardware claim
//!   keeps it out, and the guard ends a service that has stopped beating before it
//!   rescues; Windows then closes the ended process's openings. A service whose library
//!   hangs stops beating for that ([`super::rescue_wanted`]). One opening of a device at
//!   a time under Corsair's driver is assumed (`corsair-axi.md` section 12).
//! - **Both buffers emptied before every write**, on both generations, as FanControl
//!   does. No control request goes out: the library has no call for one, and Corsair's
//!   driver sets the bridge up itself ([`Link::takes_requests`]).
//! - The driver's own time limits (1 s, section 8), set right before each write and read
//!   on the library's one thread; a read asks for the length its message is known to be
//!   answered with (section 6.2; 32 on G5), else only the bytes the driver checks
//!   ([`super::wire::Message::reply_len`]), and what came with "read timed out" counts.
//! - A call the library's thread was given up on ([`library::GIVEN_UP`], or the library
//!   stuck in an earlier call: [`library::STUCK`]) is [`Fault::Stuck`]: that opening is
//!   used no more, and the driver opens the cooler afresh, from the identity on
//!   (decision 6).
//!
//! Every message still comes from [`super::gate::Port`], which asks the allow-list
//! first; the library's calls themselves are only those `usbxpress::library` looks up.

// The library is loaded on Windows only; the tests use the loader's stand-in.
#![cfg_attr(not(windows), allow(dead_code))]

use super::link::{Fault, Link, LinkResult};
use crate::usbxpress::library::{self, LibPipe, Runner, Want};
use crate::usbxpress::{Chip, Pipe};
use candela_core::DeviceError;
use std::sync::Arc;
use std::time::Duration;

/// Bytes one read asks for at most: the longest answer, G5's 32-byte status (section
/// 3.1: liquidctl and FanControl read 32; liquidctl reads at most 32 on G6 too).
pub(crate) const ROOM: usize = 32;
/// How long a write may take (section 8: 1 s per transfer, as on Linux).
const WRITE: Duration = Duration::from_secs(1);

/// One cooler through the library: what opens it, and the opening under way.
pub(crate) struct LibLink {
    runner: Arc<Runner>,
    want: Want,
    pipe: Option<LibPipe>,
    /// The opening lasts until [`Link::unhold`].
    held: bool,
    /// Why the opening failed while held: not tried again before [`Link::unhold`].
    refused: Option<Fault>,
}

impl LibLink {
    /// The cooler with Windows' instance id `instance` and product id `pid`; nothing
    /// is opened yet. These coolers have no serial number: only the library's path of
    /// the device picks it.
    pub(crate) fn new(runner: Arc<Runner>, pid: u16, instance: String) -> Self {
        let want = Want {
            vid: super::models::CORSAIR,
            pid,
            instance,
            serial: None,
            alone: false,
            chip: Chip::Firmware,
            room: ROOM,
        };
        Self { runner, want, pipe: None, held: false, refused: None }
    }

    fn pipe(&mut self) -> LinkResult<&mut LibPipe> {
        self.pipe.as_mut().ok_or_else(|| Fault::Other("the cooler isn't open".into()))
    }

    /// A call's outcome: an opening whose call was given up is used no more (its close
    /// was queued behind that call), so the next exchange opens the cooler again.
    fn kept<T>(&mut self, r: LinkResult<T>) -> LinkResult<T> {
        if matches!(r, Err(Fault::Stuck(_))) {
            self.pipe = None;
        }
        r
    }
}

/// A call's error as the driver tells it.
fn fault(e: DeviceError) -> Fault {
    match e {
        DeviceError::Timeout => Fault::Timeout,
        DeviceError::Disconnected => Fault::Gone,
        DeviceError::Io(why) if why == library::GIVEN_UP || why.contains(library::STUCK) => Fault::Stuck(why),
        e => Fault::Other(e.to_string()),
    }
}

/// Why an opening failed, as the driver tells it: another program has it when the
/// driver didn't open it, gone when the library doesn't list it.
fn open_fault(why: String) -> Fault {
    if why.contains(library::STUCK) || why.contains(library::GIVEN_UP) {
        Fault::Stuck(why)
    } else if why.contains("didn't open it") {
        Fault::InUse
    } else if why.contains("doesn't list it") {
        Fault::Gone
    } else {
        Fault::Other(why)
    }
}

impl Link for LibLink {
    /// Opens the cooler unless it is open; while the opening is held, one that failed
    /// isn't tried again.
    fn take(&mut self) -> LinkResult<()> {
        if let Some(f) = &self.refused {
            return Err(f.clone());
        }
        if self.pipe.is_none() {
            match LibPipe::open(&self.runner, self.want.clone()).map_err(open_fault) {
                Ok(pipe) => self.pipe = Some(pipe),
                Err(f) => {
                    if self.held {
                        self.refused = Some(f.clone());
                    }
                    return Err(f);
                }
            }
        }
        Ok(())
    }

    /// The library's close, queued on its thread (behind a call that is stuck, if one
    /// is: then the close was queued already); not while the opening is held.
    fn give_back(&mut self) {
        if !self.held {
            self.pipe = None;
        }
    }

    fn hold(&mut self) {
        self.held = true;
    }

    fn unhold(&mut self) {
        (self.held, self.refused, self.pipe) = (false, None, None);
    }

    fn takes_requests(&self) -> bool {
        false
    }

    /// Never asked ([`Link::takes_requests`]); refused should it be.
    fn vendor_out(&mut self, request: u8, value: u16, _: u16) -> LinkResult<()> {
        Err(Fault::Refused(format!(
            "{}: no control request (40 {request:02X} {value:04X}) goes through Silicon Labs' library",
            super::DRIVER
        )))
    }

    fn write(&mut self, data: &[u8]) -> LinkResult<()> {
        let r = self.pipe().and_then(|pipe| {
            pipe.empty().map_err(fault)?;
            pipe.write(data, WRITE).map_err(fault)
        });
        self.kept(r)
    }

    /// Asks for `buf`'s length (the answer's, [`super::gate::Session::exchange`]), at
    /// most [`ROOM`].
    fn read(&mut self, buf: &mut [u8], limit: Duration) -> LinkResult<usize> {
        let room = buf.len().min(ROOM);
        let r = self.pipe().and_then(|pipe| match pipe.read(&mut buf[..room], limit).map_err(fault)? {
            0 => Err(Fault::Timeout),
            n => Ok(n),
        });
        self.kept(r)
    }
}
