//! A receiver over raw USB (section 3): usbfs on Linux, WinUSB on Windows, both
//! through `nusb`.
//!
//! Its only interface is claimed as it is. Nothing is detached, configured or reset:
//! the description asks for none of it.
//!
//! A message that fails goes out once more 100 ms later. The maker's program closes the
//! device and opens it again in between (section 7). Here only a halt is taken off the
//! endpoint, which is what would make every later message fail too: the interface stays
//! claimed, so no other program can slip in, and the replies still waiting aren't lost.

use crate::hid_util::HidIo;
use crate::lianli_wireless::IN_USE;
use candela_core::{DeviceError, DeviceResult};
use nusb::descriptors::TransferType;
use nusb::transfer::{Buffer, Bulk, In, Interrupt, Out, TransferError};
use nusb::{DeviceInfo, Endpoint, ErrorKind, Interface, MaybeFuture};
use std::time::Duration;

const OUT: u8 = 0x01;
const IN: u8 = 0x81;

/// How long a message may take, and how long at the second try or after one that took
/// longer (section 8).
const WRITE: Duration = Duration::from_secs(2);
const WRITE_AGAIN: Duration = Duration::from_millis(200);
/// The pause before the second try (section 7).
const PAUSE: Duration = Duration::from_millis(100);

/// Reads kept waiting, so that replies can be fetched without blocking: more than the
/// messages of one frame (11 at most).
const READS: usize = 16;

/// Where messages go.
trait Outlet {
    fn send(&mut self, data: &[u8], limit: Duration) -> Result<usize, TransferError>;
    /// Makes it ready for another try.
    fn recover(&mut self);
}

/// The description doesn't give the OUT endpoint's type.
enum Messages {
    Interrupt(Endpoint<Interrupt, Out>),
    Bulk(Endpoint<Bulk, Out>),
}

impl Outlet for Messages {
    fn send(&mut self, data: &[u8], limit: Duration) -> Result<usize, TransferError> {
        let buffer = Buffer::from(data.to_vec());
        let done = match self {
            Self::Interrupt(e) => e.transfer_blocking(buffer, limit),
            Self::Bulk(e) => e.transfer_blocking(buffer, limit),
        };
        done.status.map(|()| done.actual_len)
    }

    fn recover(&mut self) {
        std::thread::sleep(PAUSE);
        // Nothing may be pending on the endpoint: a transfer always ends in `send`.
        let cleared = match self {
            Self::Interrupt(e) => e.clear_halt().wait(),
            Self::Bulk(e) => e.clear_halt().wait(),
        };
        // The second try shows whether it helped.
        if let Err(e) = cleared {
            tracing::debug!("{}: clearing its halt: {e}", super::DRIVER);
        }
    }
}

/// Sends `data`, and once more if that fails, unless the receiver is gone.
fn deliver(out: &mut impl Outlet, data: &[u8], limit: Duration) -> Result<usize, TransferError> {
    match out.send(data, limit) {
        Err(e) if e != TransferError::Disconnected => {
            tracing::debug!("{}: a message failed ({e}), once more", super::DRIVER);
            out.recover();
            out.send(data, WRITE_AGAIN)
        }
        sent => sent,
    }
}

pub struct Receiver {
    messages: Messages,
    replies: Endpoint<Interrupt, In>,
    /// Bytes each read asks for.
    read_len: usize,
    /// The last message took too long, both times.
    stuck: bool,
    // Keeps the interface claimed as long as its endpoints are open.
    _interface: Interface,
}

impl Receiver {
    /// Opens and claims it, sending nothing. The error is for the user.
    pub fn open(info: &DeviceInfo) -> Result<Self, String> {
        let device = info.open().wait().map_err(|e| failed(&e))?;
        let layout = "it isn't laid out as described, so it is left alone";
        let number = device
            .active_configuration()
            .ok()
            .and_then(|c| {
                let mut interfaces = c.interfaces();
                let only = interfaces.next()?.interface_number();
                interfaces.next().is_none().then_some(only)
            })
            .ok_or(layout)?;
        let interface = device
            .claim_interface(number)
            .wait()
            .map_err(|e| failed(&e))?;
        let kind = |address: u8| {
            let endpoints = interface.descriptor()?;
            let endpoint = endpoints.endpoints().find(|e| e.address() == address)?;
            Some(endpoint.transfer_type())
        };
        let messages = match kind(OUT) {
            Some(TransferType::Interrupt) => {
                Messages::Interrupt(interface.endpoint(OUT).map_err(|e| failed(&e))?)
            }
            Some(TransferType::Bulk) => {
                Messages::Bulk(interface.endpoint(OUT).map_err(|e| failed(&e))?)
            }
            _ => return Err(layout.into()),
        };
        if kind(IN) != Some(TransferType::Interrupt) {
            return Err(layout.into());
        }
        let replies: Endpoint<Interrupt, In> = interface.endpoint(IN).map_err(|e| failed(&e))?;
        // Whole packets, at least one reply long.
        let packet = replies.max_packet_size().max(1);
        let mut receiver = Self {
            messages,
            read_len: super::wire::LEN.div_ceil(packet) * packet,
            replies,
            stuck: false,
            _interface: interface,
        };
        for _ in 0..READS {
            receiver.replies.submit(Buffer::new(receiver.read_len));
        }
        Ok(receiver)
    }
}

impl HidIo for Receiver {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let limit = if self.stuck { WRITE_AGAIN } else { WRITE };
        let sent = deliver(&mut self.messages, data, limit);
        self.stuck = sent == Err(TransferError::Cancelled);
        sent.map_err(fault)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        let limit = Duration::from_millis(u64::try_from(timeout_ms).unwrap_or(0));
        let done = self
            .replies
            .wait_next_complete(limit)
            .ok_or(DeviceError::Timeout)?;
        self.replies.submit(Buffer::new(self.read_len));
        done.status.map_err(fault)?;
        let n = done.actual_len.min(buf.len());
        buf[..n].copy_from_slice(&done.buffer[..n]);
        Ok(n)
    }

    fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
        Err(no_reports())
    }

    fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
        Err(no_reports())
    }
}

fn no_reports() -> DeviceError {
    DeviceError::Unsupported("a receiver has no feature reports".into())
}

fn fault(e: TransferError) -> DeviceError {
    match e {
        TransferError::Cancelled => DeviceError::Timeout,
        TransferError::Disconnected => DeviceError::Disconnected,
        e => DeviceError::Io(e.to_string()),
    }
}

/// Why it couldn't be opened, for the user.
fn failed(e: &nusb::Error) -> String {
    describe(e.kind(), e.os_error(), &e.to_string())
}

fn describe(kind: ErrorKind, os_error: Option<u32>, text: &str) -> String {
    // Windows says "access denied" or "sharing violation" when another program has it.
    let taken =
        cfg!(windows) && (kind == ErrorKind::PermissionDenied || matches!(os_error, Some(5 | 32)));
    if taken || kind == ErrorKind::Busy {
        return IN_USE.into();
    }
    match kind {
        ErrorKind::PermissionDenied => {
            "no permission: install the udev rule in docs/linux-permissions.md".into()
        }
        ErrorKind::Unsupported => "Windows doesn't give it the WinUSB driver".into(),
        ErrorKind::Disconnected => "it was unplugged".into(),
        _ => format!("it can't be opened: {text}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What each try comes to, and what was done in turn: a try with its limit, or
    /// `None` for [`Outlet::recover`].
    struct Script(Vec<Result<usize, TransferError>>, Vec<Option<Duration>>);

    impl Outlet for Script {
        fn send(&mut self, _: &[u8], limit: Duration) -> Result<usize, TransferError> {
            self.1.push(Some(limit));
            self.0.remove(0)
        }
        fn recover(&mut self) {
            self.1.push(None);
        }
    }

    #[test]
    fn a_message_that_fails_goes_out_once_more() {
        use TransferError::{Cancelled, Disconnected, Stall};
        let (first, again) = (Some(WRITE), Some(WRITE_AGAIN));
        let twice = vec![first, None, again];
        for (tries, comes_to, does) in [
            (vec![Ok(64)], Ok(64), vec![first]),
            (vec![Err(Disconnected)], Err(Disconnected), vec![first]),
            (vec![Err(Stall), Ok(64)], Ok(64), twice.clone()),
            (vec![Err(Cancelled), Ok(64)], Ok(64), twice.clone()),
            (
                vec![Err(Stall), Err(Cancelled)],
                Err(Cancelled),
                twice.clone(),
            ),
            (
                vec![Err(Cancelled), Err(Disconnected)],
                Err(Disconnected),
                twice,
            ),
        ] {
            let mut out = Script(tries, Vec::new());
            assert_eq!(deliver(&mut out, &[], WRITE), comes_to);
            assert_eq!(out.1, does);
        }
        assert_eq!(
            (
                WRITE.as_millis(),
                WRITE_AGAIN.as_millis(),
                PAUSE.as_millis()
            ),
            (2000, 200, 100)
        );
    }

    #[test]
    fn what_went_wrong_is_said_in_words() {
        let said = |kind, os| describe(kind, os, "code");
        assert!(said(ErrorKind::Busy, None).contains("L-Connect"));
        assert!(said(ErrorKind::Unsupported, None).contains("WinUSB"));
        assert!(said(ErrorKind::Disconnected, None).contains("unplugged"));
        let denied = said(ErrorKind::PermissionDenied, None);
        let other = said(ErrorKind::Other, Some(5));
        if cfg!(windows) {
            assert!(denied.contains("L-Connect") && other.contains("L-Connect"));
        } else {
            assert!(denied.contains("udev") && other.contains("code"));
        }
    }
}
