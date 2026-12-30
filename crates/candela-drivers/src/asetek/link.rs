//! The cooler's connection as the driver uses it: one vendor control request to the
//! USB bridge, a bulk write and a bulk read with a time limit, inside an exchange
//! that takes the cooler and lets go of it again (through Silicon Labs' library, an
//! opening may last for several exchanges: [`Link::hold`]).
//!
//! Nothing here knows how the cooler is reached: raw USB through `nusb` ([`super::usb`],
//! usbfs on Linux, WinUSB on Windows where the user bound it), or on Windows Silicon
//! Labs' library over Corsair's driver ([`super::library`]). Every byte a [`Link`] sends
//! comes from [`super::gate::Port`], which asks the allow-list first.

use candela_core::DeviceError;
use std::time::Duration;

/// What went wrong on the way to the cooler, or with its answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    /// Another program has the cooler (its interface is claimed): nothing was sent.
    InUse,
    /// Another program kept the lock Corsair programs share: nothing was sent.
    Busy,
    /// No answer in time.
    Timeout,
    /// The cooler went away.
    Gone,
    /// The allow-list refused the message: nothing was sent (a bug: nothing else
    /// asks for such a message).
    Refused(String),
    /// A call to Silicon Labs' library was given up, or the library is stuck in an
    /// earlier one: the cooler is opened afresh, from the identity on, once it can be.
    Stuck(String),
    /// One of Corsair's programs runs (the text says which): nothing was sent.
    LeftTo(String),
    /// An answer that isn't the one the message gets (no echo, wrong length).
    Odd(String),
    /// Anything else the connection reports.
    Other(String),
}

pub(crate) type LinkResult<T> = Result<T, Fault>;

/// What a link to the cooler can do. A [`Link`] reports only [`Fault::InUse`],
/// [`Fault::Timeout`], [`Fault::Gone`], [`Fault::Stuck`] and [`Fault::Other`]; the
/// rest come from the driver.
pub(crate) trait Link: Send {
    /// Takes the cooler for one exchange (raw USB: claims interface 0, without taking
    /// it from anybody; the library: opens it): [`Fault::InUse`] when another program
    /// has it. Taking it while it is taken changes nothing.
    fn take(&mut self) -> LinkResult<()>;
    /// Lets go of it after an exchange, so other programs can have it in between; not
    /// while it is held ([`Link::hold`]).
    fn give_back(&mut self);
    /// Keeps the cooler taken by the next [`Link::take`] until [`Link::unhold`], so the
    /// exchanges in between share one opening: through Silicon Labs' library, whose
    /// driver sends requests of its own at each opening and closing (`corsair-axi.md`
    /// 3.5.2), the cooler is opened once for a round of readings or a setting. Raw USB
    /// claims it for each exchange all the same.
    fn hold(&mut self) {}
    /// Ends [`Link::hold`]: the cooler is let go of now if it is taken.
    fn unhold(&mut self) {}
    /// Whether the bridge's control requests go out on this way. Silicon Labs' library
    /// has no call for one: Corsair's driver sets the bridge up itself, and the link
    /// empties both buffers before every write ([`super::library`]).
    fn takes_requests(&self) -> bool {
        true
    }
    /// One vendor control request: host to device, vendor, to the device; `request`,
    /// `value` and `index`, no data.
    fn vendor_out(&mut self, request: u8, value: u16, index: u16) -> LinkResult<()>;
    /// One bulk write of all of `data` to the OUT endpoint.
    fn write(&mut self, data: &[u8]) -> LinkResult<()>;
    /// One bulk read from the IN endpoint into `buf`, waiting at most `limit`: the
    /// bytes read.
    fn read(&mut self, buf: &mut [u8], limit: Duration) -> LinkResult<usize>;
}

/// What a user is told when another program has the cooler: on Linux liquidctl, OpenRGB
/// or Open Link Hub may have it, on Windows iCUE or FanControl through Corsair's driver,
/// liquidctl through WinUSB (`asetek.md` 3.3).
pub(crate) const IN_USE: &str = if cfg!(windows) {
    "in use by another program (iCUE, FanControl or liquidctl, for example): Candela doesn't take it from that \
     program. Close it to let Candela drive the cooler"
} else {
    "in use by another program (liquidctl, OpenRGB or Open Link Hub, for example): Candela doesn't take it from \
     that program. Close it to let Candela drive the cooler"
};

impl From<Fault> for DeviceError {
    fn from(f: Fault) -> Self {
        match f {
            Fault::InUse => DeviceError::Io(IN_USE.into()),
            Fault::Busy => DeviceError::Io("another program kept the lock Corsair programs share".into()),
            Fault::Timeout => DeviceError::Timeout,
            Fault::Gone => DeviceError::Disconnected,
            Fault::Refused(why) => DeviceError::Protocol(why),
            Fault::Odd(why) => DeviceError::Protocol(why),
            Fault::Stuck(why) | Fault::LeftTo(why) | Fault::Other(why) => DeviceError::Io(why),
        }
    }
}
