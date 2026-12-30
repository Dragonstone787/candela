//! Manufacturers' own packages.
//!
//! A manufacturer keeps its own repository and publishes one signed file per version,
//! `<maker>-<version>.candela-maker`. Candela downloads it from there; nothing of it is ever in
//! Candela's own repository. The package describes the manufacturer's products
//! ([`manifest`]) and may hold the code that drives them, as WebAssembly modules.
//!
//! What keeps this safe, from the outside in:
//! - [`signed`]: the file carries the manufacturer's key and its signature of
//!   everything else. Nothing of it is read before the signature fits. Which key is
//!   the right one is the service's decision: the key it saw first, or the one the
//!   public list ([`list`]) names.
//! - [`package`]: limits for the size, the number and the names of the files. They
//!   stay in memory; nothing is unpacked to the disk.
//! - [`sandbox`]: a module runs in an interpreter with limited memory and time. It has
//!   no files, no network, no clock of the day and no other device: it can only send
//!   messages to the one device it was opened for.
//! - [`messages`]: and of those only the ones the package lists, so what a package can
//!   do to a device can be read without reading its code. Messages the device stores
//!   are counted.
//! - [`device`]: Candela's own limits stay on top (a pump's lowest speed, the frame
//!   rate), and when a module crashes its fans get the package's safe messages, which
//!   need no code.
//!
//! - [`firmware`]: the maker's own list of firmware versions, signed too; [`update`]
//!   installs one, on devices that come back whatever happens.
//!
//! For manufacturers: `docs/makers/README.md`, and the kit, `candela-maker`
//! (`src/bin/candela-maker`).

pub mod connection;
pub mod device;
pub mod drawing;
pub mod firmware;
#[cfg(any(feature = "kit", test))]
pub mod folder;
pub mod list;
pub mod manifest;
pub mod messages;
pub mod package;
pub mod page;
pub mod pictures;
pub mod practice;
pub mod sandbox;
pub mod screen;
#[cfg(any(feature = "kit", test))]
pub mod sign;
pub mod signed;
pub mod texts;
pub mod update;
pub mod version;
pub mod wire;

pub use connection::Connection;
pub use device::MakerDevice;
pub use firmware::FirmwareList;
pub use list::{Listing, MakersList};
pub use manifest::{Manifest, Product, Screen, UsbMatch};
pub use package::{EXTENSION, Package};
pub use version::Version;

/// What the driver name of a package's devices begins with (`maker_example`), which
/// their ids begin with, too.
pub const DRIVER_PREFIX: &str = "maker_";

/// The driver name of maker `id`'s devices.
pub fn driver(id: &str) -> String {
    format!("{DRIVER_PREFIX}{id}")
}

/// The maker whose devices have the driver name `driver`.
pub fn maker_of(driver: &str) -> Option<&str> {
    driver.strip_prefix(DRIVER_PREFIX).filter(|id| !id.is_empty())
}

/// `text` as it may be shown: no control characters, at most `max` characters.
pub(crate) fn plain(text: &str, max: usize) -> String {
    text.chars().filter(|c| !c.is_control()).take(max).collect::<String>().trim().to_string()
}
