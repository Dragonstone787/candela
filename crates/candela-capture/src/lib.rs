//! Device capture: what a maker's app sends to a
//! device while the user changes its settings one labelled step at a time, so a
//! developer can trace which command changed which setting.
//!
//! - [`format`]: the capture document, `.candela-capture.json`: the devices, the
//!   steps and the packets, versioned. Everything below reads or writes it.
//! - Sources of USB traffic, all turned into [`event::UsbEvent`]s:
//!   - Windows: its own USB tracing (ETW), with nothing to install ([`etw`]);
//!   - Linux: usbmon's binary interface ([`backend`]);
//!   - pcap and pcapng files from Wireshark, with USBPcap or usbmon link types
//!     ([`import`]).
//! - [`session`]: turns those events into packets of the selected devices
//!   ([`assemble`] pairs requests with their completions and learns descriptors),
//!   through the [`privacy`] filter, which is always on: other devices' traffic and
//!   the input reports of keyboards and mice are dropped in memory and only counted.
//! - [`recorder`]: Candela's own HID traffic ([`recorder::RecordingIo`] around any
//!   `HidIo`, and [`recorder::DryIo`], which records writes without sending them), in
//!   the same format.
//! - [`export`]: pcapng with the USBPcap link type (Wireshark opens it), and the
//!   JSON lines the driver replay tests read.
//! - [`diff`]: the change list: per step, which bytes of which command changed.
//!
//! Nothing here opens a device to list it; only a running capture starts Windows'
//! USB tracing or opens usbmon's capture device, and only on the user's request.

pub mod assemble;
pub mod backend;
pub mod devices;
pub mod diff;
pub mod etw;
pub mod event;
pub mod export;
pub mod format;
pub mod hex;
pub mod hid;
pub mod import;
pub mod pcap;
pub mod pcapng;
pub mod privacy;
pub mod recorder;
pub mod session;
pub mod time;
pub mod usb;
pub mod usbmon;
pub mod usbpcap;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
pub mod windows;

pub use format::{Capture, CaptureDevice, Dropped, Packet, Step};
