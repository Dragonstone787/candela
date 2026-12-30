//! OpenRGB SDK client: drives the controllers of an [OpenRGB](https://openrgb.org)
//! server as Candela devices.
//!
//! Candela uses OpenRGB to reach hardware it has no native driver for yet, mainly
//! GPUs and RAM on the I²C/SMBus (an ASUS ROG Astral RTX 5090's ENE controller,
//! Corsair Dominator Titanium DDR5). Only device I/O goes through OpenRGB: Candela
//! renders every frame itself and sends it as per-LED colours; OpenRGB's effects
//! are not used.
//!
//! # Setting up OpenRGB for Candela
//!
//! 1. **Run OpenRGB's SDK server.** Without a window: `openrgb --server` (add
//!    `--server-port PORT` for a port other than 6742; use `--server-host` only if
//!    Candela runs on another machine). With the GUI: open the *SDK Server* tab
//!    and press *Start Server*, or let OpenRGB start it from its settings. Then
//!    give Candela the server (`candela --openrgb 127.0.0.1:6742`, or the
//!    `openrgb` list in its settings). Start Candela, or rescan its devices, after
//!    OpenRGB has finished detecting hardware. On Linux, OpenRGB needs access to
//!    the I²C buses for GPUs and RAM (the `i2c-dev` module and OpenRGB's udev
//!    rules; see OpenRGB's documentation).
//! 2. **Stop OpenRGB's own effects.** Candela switches each controller to its
//!    *Direct* mode and streams colours to it; anything else writing to the same
//!    LEDs fights with it and flickers. Stop the effects of OpenRGB's Effects
//!    plugin (and its effect autostart), don't load OpenRGB profiles while Candela
//!    runs, and close other SDK clients that drive the same devices. A hardware
//!    mode chosen in OpenRGB is fine: Candela replaces it while it runs and puts
//!    it back when it stops.
//! 3. **Leave enabled in OpenRGB only devices Candela has no native driver for.**
//!    In OpenRGB's *Settings → Supported Devices*, untick the detectors for
//!    hardware Candela drives itself (Corsair Lighting Node Core/Pro and LS100,
//!    Lian Li UNI HUB SL-INF, ASUS Aura USB controllers, ASUS ROG mice, Keychron
//!    keyboards; the *Supported hardware* list on Candela's devices page, or
//!    `GET /api/supported`, has them all), then rescan in OpenRGB. Two
//!    programs writing to one device make it flicker, and OpenRGB keeps the USB
//!    devices it found open. Keep the detectors for everything else, typically the
//!    GPU (*ENE SMBus*) and the RAM (*Corsair DRAM*). Candela also skips OpenRGB
//!    devices whose location is a device one of its own drivers opened, but
//!    disabling them in OpenRGB is cleaner.
//!
//! Controllers hidden in OpenRGB are skipped. Controllers without a per-LED mode
//! appear as effects-only devices that Candela leaves alone.
//!
//! # How the client works
//!
//! - **Protocol.** [`connect`] asks for protocol [`PROTOCOL_VERSION`], the highest
//!   this client implements, and uses the server's version if that is lower.
//!   Servers from before protocol versions (OpenRGB 0.4) ignore the question:
//!   after one second (or the timeout, if shorter) the client speaks protocol 0,
//!   like OpenRGB's own client. Protocol 6 was still changing in OpenRGB's
//!   development builds, so if a server's protocol 6 data doesn't parse, the
//!   client reconnects asking for protocol 5. It sends its name, but no client
//!   flags, so a protocol 6 server doesn't echo every LED update back to it.
//! - **One TCP connection per device.** A first connection lists the controllers;
//!   then every device gets its own connection, owned by the device and so by its
//!   worker thread. Nothing is shared, so no locks: a slow request on one device
//!   (a description, a resize) never delays another device's frames, and a broken
//!   or confused stream takes down one device, not all of them. Replies need no
//!   routing between devices. The cost is a few sockets to a local server; each
//!   shows in OpenRGB's client list as "*client name*: *device*".
//! - **Ids.** A device's id is built from the server's host and port plus the
//!   controller's serial number, or its location when the serial is missing or
//!   shared, never from its index (indices change when devices come and go).
//!   Before protocol 6 controllers are addressed by index, so when OpenRGB reports
//!   a device-list change the device finds its controller again by name,
//!   location and serial; on protocol 6 it does the same when its id stops being
//!   valid.
//! - **Output.** `start` sends OpenRGB's custom-mode request, which switches to
//!   the controller's *Direct* mode (else *Custom* or *Static*, the way OpenRGB's
//!   SDK clients take control). `write_frame` sends one update-LEDs packet.
//!   `stop` restores the mode that was active when we connected with an
//!   update-mode request, plus that mode's colours if it shows per-LED colours.
//!   After a reconnect (a timeout, OpenRGB restarted) the controller shows our
//!   Direct mode or OpenRGB's default, so the first mode it had before we took it
//!   over is kept by device id until a `stop` puts it back ([`Originals`]).
//!   The save-mode request, which writes the device's memory, is never sent.
//! - **Frame rate.** [`SMBUS_MAX_FPS`] for I²C/SMBus devices, [`DEFAULT_MAX_FPS`]
//!   for the rest, stated in each device's notes. OpenRGB writes only the newest
//!   colours, so a higher rate would add bus traffic, not smoothness. The engine
//!   reads the rate once when a device starts, so changing it would mean
//!   reopening the device; it is not a device option.
//! - **Timeouts.** Connecting and every read and write are bounded by
//!   [`OpenRgbOptions::timeout`]; replies are matched by packet id and anything
//!   unsolicited in between (device-list changes, notices, acknowledgements) is
//!   handled or skipped. Before each frame the socket is drained without waiting,
//!   so a server that went away yields [`DeviceError::Disconnected`] at once
//!   instead of frames vanishing into the socket buffer.
//!
//! [`DeviceError::Disconnected`]: candela_core::DeviceError::Disconnected

mod connection;
mod description;
mod device;
mod mapping;
mod wire;

#[cfg(test)]
mod fake_server;
#[cfg(feature = "fuzzing")]
#[doc(hidden)]
pub mod fuzzing;
#[cfg(test)]
mod props;
#[cfg(test)]
mod tests;

pub use connection::PROTOCOL_VERSION;
pub use device::Originals;
pub use mapping::{DEFAULT_MAX_FPS, SMBUS_MAX_FPS};

use candela_core::with_parts::{Ports, WithParts};
use candela_core::Device;
use connection::{ConnError, Connection, ServerVersion};
use description::ControllerDescription;
use device::{OpenRgbDevice, Plan, Session};
use std::time::Duration;

/// Where the OpenRGB server is.
#[derive(Clone, Debug)]
pub struct OpenRgbOptions {
    /// Host name or IP address of the machine running OpenRGB's SDK server.
    pub host: String,
    /// The SDK server's TCP port (OpenRGB's default is 6742).
    pub port: u16,
    /// Name shown in OpenRGB's client list. Each device's connection appends the
    /// device's name.
    pub client_name: String,
    /// Timeout for connecting and for each request.
    pub timeout: Duration,
    /// The modes to put back on quit, kept across connections (see [`Originals`]).
    /// The default is the whole process's; a connection gets its own only to keep
    /// it apart from the rest (tests).
    pub originals: Originals,
}

impl Default for OpenRgbOptions {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".into(),
            port: 6742,
            client_name: "Candela".into(),
            timeout: Duration::from_secs(2),
            originals: Originals::shared(),
        }
    }
}

/// Connects and returns one device per remote controller.
///
/// Fails if the server can't be reached or doesn't speak the SDK protocol. A
/// controller that can't be opened is skipped with a warning in the log (the
/// call fails only if that leaves no device at all).
pub fn connect(opts: &OpenRgbOptions) -> anyhow::Result<Vec<Box<dyn Device>>> {
    let devices = open_devices(opts)?;
    // Parts on the zones that take an LED count (an ARGB header, a strip
    // channel): the shared channel setup, each zone's size set through OpenRGB's
    // own resize, as before.
    Ok(devices
        .into_iter()
        .map(|d| WithParts::wrap(Box::new(d), Ports::resizable()))
        .collect())
}

/// What the first connection learned.
struct Discovery {
    session: Session,
    /// Every controller with its address, in the server's order.
    controllers: Vec<(u32, ControllerDescription)>,
}

/// A failed discovery, with the protocol version it was using.
struct DiscoveryError {
    error: ConnError,
    protocol: u32,
}

/// Opens one device per controller (see [`connect`]).
pub(crate) fn open_devices(opts: &OpenRgbOptions) -> Result<Vec<OpenRgbDevice>, ConnError> {
    let disc = match discover(opts, PROTOCOL_VERSION) {
        Ok(d) => d,
        Err(f) if f.protocol >= 6 && matches!(f.error, ConnError::Protocol(_)) => {
            tracing::warn!(
                "OpenRGB {:?}:{}: {}; retrying with protocol 5",
                opts.host,
                opts.port,
                f.error
            );
            discover(opts, 5).map_err(|f| f.error)?
        }
        Err(f) => return Err(f.error),
    };

    let descs: Vec<&ControllerDescription> = disc.controllers.iter().map(|(_, d)| d).collect();
    let ids = mapping::stable_ids(&opts.host, opts.port, &descs);
    let identities = mapping::identities(&descs);
    let mut devices = Vec::with_capacity(descs.len());
    let mut first_error = None;
    for (((dev_id, desc), stable_id), identity) in disc.controllers.iter().zip(ids).zip(identities)
    {
        let name = mapping::controller_name(desc);
        if mapping::hidden(desc) {
            tracing::info!("OpenRGB: skipping {name:?}, which is hidden in OpenRGB");
            continue;
        }
        let plan = Plan {
            dev_id: *dev_id,
            identity,
            stable_id,
        };
        match OpenRgbDevice::open(&disc.session, plan, name) {
            Ok(Some(d)) => devices.push(d),
            Ok(None) => tracing::warn!("OpenRGB: {name:?} disappeared during the scan"),
            Err(e) => {
                tracing::warn!("OpenRGB: cannot open {name:?}: {e}");
                first_error.get_or_insert(e);
            }
        }
    }
    match first_error {
        Some(e) if devices.is_empty() => Err(e),
        _ => Ok(devices),
    }
}

/// Connects, negotiates the protocol (asking for at most `max_protocol`) and
/// reads every controller's description.
fn discover(opts: &OpenRgbOptions, max_protocol: u32) -> Result<Discovery, DiscoveryError> {
    let mut conn = Connection::open(&opts.host, opts.port, opts.timeout)
        .map_err(|error| DiscoveryError { error, protocol: 0 })?;
    let server = conn
        .handshake(&opts.client_name, max_protocol, ServerVersion::Unknown)
        .map_err(|error| DiscoveryError { error, protocol: 0 })?;
    let protocol = conn.protocol();
    let fail = |error| DiscoveryError { error, protocol };

    // A list that changes while we read it may have shifted indices: read it again.
    let mut attempt = 0;
    let controllers = loop {
        attempt += 1;
        match list_controllers(&mut conn) {
            Ok(list) if !conn.take_list_changed() || attempt >= 3 => break list,
            Ok(_) => {}
            // Before protocol 6 a request for an index that just vanished goes
            // unanswered; a list change explains that.
            Err(ConnError::Timeout(_)) if conn.take_list_changed() && attempt < 3 => {}
            Err(e) => return Err(fail(e)),
        }
        tracing::debug!("OpenRGB's device list changed while reading it; reading it again");
    };
    tracing::info!(
        "OpenRGB {:?}:{}: protocol {protocol}, {} controllers",
        opts.host,
        opts.port,
        controllers.len()
    );
    Ok(Discovery {
        session: Session {
            host: opts.host.clone(),
            port: opts.port,
            timeout: opts.timeout,
            client_name: opts.client_name.clone(),
            max_protocol,
            server,
            originals: opts.originals.clone(),
        },
        controllers,
    })
}

/// Every controller's address and description.
fn list_controllers(conn: &mut Connection) -> Result<Vec<(u32, ControllerDescription)>, ConnError> {
    let ids = conn.controller_ids()?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        match conn.controller_data(id) {
            Ok(d) => out.push((id, d)),
            Err(ConnError::NoSuchController(_)) => {} // removed meanwhile (protocol 6)
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}
