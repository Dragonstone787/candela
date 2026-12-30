//! One OpenRGB controller as a Candela [`Device`], with its own connection.

use crate::connection::{ConnError, Connection, ServerVersion};
use crate::description::{ControllerDescription, Mode, Zone};
use crate::mapping::{self, Identity};
use crate::wire::ack_status;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceResult, OutputMode, Rgb, ZoneInfo,
};
use candela_core::Resend;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::Duration;

/// How to reach the server, shared by the connections of one [`crate::connect`].
#[derive(Clone, Debug)]
pub(crate) struct Session {
    pub host: String,
    pub port: u16,
    pub timeout: Duration,
    pub client_name: String,
    /// Highest protocol version to ask for.
    pub max_protocol: u32,
    /// What the discovery connection learned about the server's version.
    pub server: ServerVersion,
    pub originals: Originals,
}

/// What discovery learned about one controller.
pub(crate) struct Plan {
    /// Its address when discovered (an index before protocol 6).
    pub dev_id: u32,
    pub identity: Identity,
    pub stable_id: String,
}

/// The mode and colours a controller had before we drove it, restored by `stop`.
#[derive(Clone, Debug)]
struct Original {
    index: usize,
    mode: Mode,
    colors: Vec<u32>,
}

/// What controllers showed before Candela took them over, by device id: kept from
/// `start` until a `stop` puts it back, across connections. A controller opened
/// again after a timeout or an OpenRGB restart shows Candela's Direct mode (or
/// OpenRGB's default), so what it shows then is not what to put back on quit: the
/// first mode it had that wasn't the Direct one is.
#[derive(Clone, Debug, Default)]
pub struct Originals(Arc<Mutex<HashMap<String, (Identity, Original)>>>);

impl Originals {
    /// The whole process's, the default of [`crate::OpenRgbOptions`].
    pub(crate) fn shared() -> Self {
        static SHARED: LazyLock<Originals> = LazyLock::new(Originals::default);
        SHARED.clone()
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, (Identity, Original)>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// An OpenRGB controller driven through its own SDK connection.
pub(crate) struct OpenRgbDevice {
    conn: Connection,
    /// Address on the server: the controller id on protocol 6, else its index.
    dev_id: u32,
    identity: Identity,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    modes: Vec<Mode>,
    /// Colours the server expects in an update.
    color_count: usize,
    /// The per-LED mode we switch to, if the controller has one.
    direct_mode: Option<usize>,
    max_fps: f32,
    on_smbus: bool,
    original: Option<Original>,
    originals: Originals,
    started: bool,
    /// OpenRGB's view of this controller needs checking before the next request.
    needs_relocate: bool,
    /// A permanent problem; every call reports it.
    failure: Option<String>,
}

/// Colours on the wire: red in the lowest byte.
fn wire_color(c: Rgb) -> u32 {
    u32::from(c.r) | (u32::from(c.g) << 8) | (u32::from(c.b) << 16)
}

fn non_empty(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

/// Finds the controller with `identity` on the server: first at `hint`, its last
/// known address, then by asking for every controller. `Ok(None)` when it is gone.
fn locate(
    conn: &mut Connection,
    identity: &Identity,
    hint: u32,
) -> Result<Option<(u32, ControllerDescription)>, ConnError> {
    let ids = conn.controller_ids()?;
    let mut hinted = None;
    if ids.contains(&hint) {
        match conn.controller_data(hint) {
            // A matching name, location and serial at its old address is ours.
            Ok(d) if identity.matches(&d) => return Ok(Some((hint, d))),
            Ok(d) => hinted = Some(d),
            Err(ConnError::NoSuchController(_)) => {}
            Err(e) => return Err(e),
        }
    }
    let mut seen = 0;
    for id in ids {
        let d = match hinted.take_if(|_| id == hint) {
            Some(d) => d,
            None => match conn.controller_data(id) {
                Ok(d) => d,
                Err(ConnError::NoSuchController(_)) => continue,
                Err(e) => return Err(e),
            },
        };
        if identity.matches(&d) {
            if seen == identity.ordinal {
                return Ok(Some((id, d)));
            }
            seen += 1;
        }
    }
    Ok(None)
}

impl OpenRgbDevice {
    /// Opens a dedicated connection for the controller in `plan` and reads its
    /// description over it. `Ok(None)` if the controller has disappeared since
    /// discovery.
    pub(crate) fn open(
        session: &Session,
        plan: Plan,
        name: &str,
    ) -> Result<Option<Self>, ConnError> {
        let mut conn = Connection::open(&session.host, session.port, session.timeout)?;
        conn.handshake(
            &format!("{}: {name}", session.client_name),
            session.max_protocol,
            session.server,
        )?;
        let Some((dev_id, desc)) = locate(&mut conn, &plan.identity, plan.dev_id)? else {
            return Ok(None);
        };
        // A change announced while we looked may have moved it again: check before
        // the first request.
        let changed = conn.take_list_changed();
        let originals = session.originals.clone();
        let mut dev = Self::new(conn, dev_id, plan.identity, plan.stable_id, desc, originals);
        dev.needs_relocate = changed;
        Ok(Some(dev))
    }

    fn new(
        conn: Connection,
        dev_id: u32,
        identity: Identity,
        id: String,
        desc: ControllerDescription,
        originals: Originals,
    ) -> Self {
        let info = DeviceInfo {
            id,
            name: mapping::controller_name(&desc).to_string(),
            vendor: desc.vendor.clone(),
            kind: mapping::device_kind(desc.device_type),
            driver: "openrgb".into(),
            location: desc.location.clone(),
            serial: non_empty(&desc.serial),
            firmware: non_empty(&desc.version),
            product: None,
        };
        let mut dev = Self {
            conn,
            dev_id,
            identity,
            info,
            zones: Vec::new(),
            modes: Vec::new(),
            color_count: 0,
            direct_mode: mapping::direct_mode_index(&desc.modes),
            max_fps: mapping::max_fps(&desc),
            on_smbus: mapping::on_smbus(&desc),
            original: None,
            originals,
            started: false,
            needs_relocate: false,
            failure: None,
        };
        dev.adopt(desc, true);
        dev
    }

    /// The negotiated SDK protocol version.
    #[cfg(test)]
    pub(crate) fn protocol(&self) -> u32 {
        self.conn.protocol()
    }

    /// The controller's current address on the server.
    #[cfg(test)]
    pub(crate) fn dev_id(&self) -> u32 {
        self.dev_id
    }

    /// Takes over a fresh description. `capture` also records it as the state to
    /// restore on `stop`, which is right whenever we have not driven the LEDs yet
    /// on this connection, unless an earlier connection took the controller over
    /// and never gave it back (see [`Originals`]).
    fn adopt(&mut self, desc: ControllerDescription, capture: bool) {
        self.zones = mapping::zones(&desc);
        self.color_count = desc.colors.len();
        if capture {
            let shown = usize::try_from(desc.active_mode)
                .ok()
                .filter(|&i| i < desc.modes.len())
                .map(|index| Original {
                    index,
                    mode: desc.modes[index].clone(),
                    colors: desc.colors.clone(),
                });
            self.original = self.remembered().or(shown);
        }
        self.modes = desc.modes;
    }

    /// What an earlier connection took over and didn't put back, if anything.
    fn remembered(&self) -> Option<Original> {
        let memory = self.originals.lock();
        let (who, original) = memory.get(&self.info.id)?;
        (*who == self.identity).then(|| original.clone())
    }

    /// Keeps what `stop` is to restore for later connections, unless one is kept
    /// already or it is the Direct mode (ours, or OpenRGB's default).
    fn remember(&self) {
        let Some(original) = self.original.as_ref().filter(|o| Some(o.index) != self.direct_mode) else {
            return;
        };
        let mut memory = self.originals.lock();
        if memory.get(&self.info.id).is_none_or(|(who, _)| *who != self.identity) {
            memory.insert(self.info.id.clone(), (self.identity.clone(), original.clone()));
        }
    }

    /// Forgets the kept state once `stop` has put it back.
    fn forget(&self) {
        let mut memory = self.originals.lock();
        if memory.get(&self.info.id).is_some_and(|(who, _)| *who == self.identity) {
            memory.remove(&self.info.id);
        }
    }

    fn check_failure(&self) -> DeviceResult<()> {
        match &self.failure {
            Some(msg) => Err(DeviceError::Protocol(msg.clone())),
            None => Ok(()),
        }
    }

    /// Reads what the server sent since the last request and, if OpenRGB's device
    /// list changed or it rejected one of our requests, finds our controller again.
    fn sync(&mut self) -> DeviceResult<()> {
        self.check_failure()?;
        self.conn.poll()?;
        self.note_server_flags();
        if self.needs_relocate {
            self.relocate()?;
        }
        Ok(())
    }

    fn note_server_flags(&mut self) {
        if self.conn.take_list_changed() {
            self.needs_relocate = true;
        }
        if let Some(n) = self.conn.take_nack() {
            tracing::warn!(
                "{:?}: OpenRGB rejected request {}: {}",
                self.info.name,
                n.request,
                ack_status::name(n.status)
            );
            if matches!(n.status, ack_status::INVALID_ID | ack_status::INVALID_DATA) {
                self.needs_relocate = true;
            }
        }
    }

    /// Finds our controller after a device-list change: indices shift (protocol
    /// < 6) and rescans recreate controllers under new ids (protocol 6).
    fn relocate(&mut self) -> DeviceResult<()> {
        for _ in 0..3 {
            self.needs_relocate = false;
            let found = locate(&mut self.conn, &self.identity, self.dev_id);
            self.note_server_flags();
            let found = match found {
                Ok(f) => f,
                Err(e) => {
                    self.needs_relocate = true;
                    return Err(e.into());
                }
            };
            if self.needs_relocate {
                continue; // It changed again while we looked: what we found may be stale.
            }
            let Some((dev_id, desc)) = found else {
                tracing::info!("{:?}: no longer listed by OpenRGB", self.info.name);
                self.needs_relocate = true;
                return Err(DeviceError::Disconnected);
            };
            if dev_id != self.dev_id {
                tracing::info!(
                    "{:?}: OpenRGB moved it from {} to {dev_id}",
                    self.info.name,
                    self.dev_id
                );
                self.dev_id = dev_id;
            }
            self.check_layout(&desc)?;
            let active = usize::try_from(desc.active_mode).ok();
            self.modes = desc.modes;
            // A rescan recreates controllers in their default mode: take it back.
            if self.started && self.direct_mode.is_some() && active != self.direct_mode {
                self.conn.set_custom_mode(self.dev_id)?;
            }
            return Ok(());
        }
        self.needs_relocate = true;
        Err(DeviceError::Protocol(
            "OpenRGB's device list keeps changing; will retry".into(),
        ))
    }

    /// Fails for good if the controller's LEDs no longer match our zones: the
    /// engine keeps sending frames of the old size until the devices are rescanned.
    fn check_layout(&mut self, desc: &ControllerDescription) -> DeviceResult<()> {
        let same = desc.colors.len() == self.color_count
            && desc.zones.len() == self.zones.len()
            && desc
                .zones
                .iter()
                .zip(&self.zones)
                .all(|(z, ours)| z.color_count() == ours.led_count);
        if same {
            return Ok(());
        }
        let msg = "its LED layout changed in OpenRGB; rescan devices".to_string();
        tracing::warn!("{:?}: {msg}", self.info.name);
        self.failure = Some(msg.clone());
        Err(DeviceError::Protocol(msg))
    }

    fn fps_note(&self) -> String {
        if self.on_smbus {
            format!(
                "Up to {} fps: OpenRGB drives this device over I²C/SMBus, which is slow and \
                 shared with sensors.",
                self.max_fps
            )
        } else {
            format!("Up to {} fps through OpenRGB.", self.max_fps)
        }
    }
}

impl Device for OpenRgbDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let Some(direct) = self.direct_mode else {
            return Capabilities {
                output: OutputMode::EffectsOnly,
                keepalive_ms: None,
                notes: vec![
                    "OpenRGB lists no per-LED (Direct) mode for this device, so Candela leaves \
                     its own effects running."
                        .into(),
                ],
            };
        };
        let mut caps = Capabilities::live(self.max_fps).with_note(self.fps_note());
        let saves = |i: usize| self.modes.get(i).is_some_and(mapping::saves_automatically);
        if saves(direct) || self.original.as_ref().is_some_and(|o| saves(o.index)) {
            caps = caps.with_note(
                "The device stores mode changes itself, so starting and stopping Candela each \
                 write its memory once.",
            );
        }
        caps
    }

    /// Over I²C or the SMBus (memory, graphics cards) the bus is slow and the
    /// sensors read it too: a still frame goes out again a second after the last
    /// change, then every 30 s.
    fn resend(&self) -> Resend {
        if self.on_smbus { Resend::SLOW } else { Resend::DEFAULT }
    }

    /// OpenRGB saves its settings file with every new size.
    fn lend_ports(&self) -> Result<usize, String> {
        Err("OpenRGB would save the changed LED count; set the count here and look at the lights instead".into())
    }

    fn set_zone_size(&mut self, zone: usize, led_count: usize) -> DeviceResult<()> {
        let z = self
            .zones
            .get(zone)
            .ok_or_else(|| DeviceError::Unsupported(format!("no zone {zone}")))?;
        let Some([min, max]) = z.resizable else {
            return Err(DeviceError::Unsupported("zone is not resizable".into()));
        };
        if !(min..=max).contains(&led_count) {
            return Err(DeviceError::Unsupported(format!(
                "LED count must be {min}..={max}"
            )));
        }
        if led_count == z.led_count {
            return Ok(()); // OpenRGB saves its configuration on every resize: skip no-ops.
        }
        let (zone_arg, size_arg) = (
            i32::try_from(zone).map_err(|_| DeviceError::Unsupported("zone index".into()))?,
            i32::try_from(led_count).map_err(|_| DeviceError::Unsupported("LED count".into()))?,
        );
        self.sync()?;
        self.conn.resize_zone(self.dev_id, zone_arg, size_arg)?;
        let desc = self.conn.controller_data(self.dev_id)?;
        let resized = desc.zones.get(zone).map(Zone::color_count);
        // Before `start` nothing of ours is on the LEDs: the resized colours are
        // still the ones to restore.
        self.adopt(desc, !self.started);
        match resized {
            Some(n) if n == led_count => Ok(()),
            _ => Err(DeviceError::Unsupported(
                "OpenRGB did not resize the zone".into(),
            )),
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.check_failure()?;
        let Some(direct) = self.direct_mode else {
            return Ok(()); // Effects only: leave the device alone.
        };
        self.sync()?;
        self.conn.set_custom_mode(self.dev_id)?;
        // From here on the device is ours: `stop` must restore it, on this
        // connection or, after a reconnect, on the next one.
        self.started = true;
        self.remember();
        // Read back, as OpenRGB's own client does after this request, to see the
        // switch happened.
        let desc = self.conn.controller_data(self.dev_id)?;
        self.note_server_flags();
        self.check_layout(&desc)?;
        self.modes = desc.modes;
        let active = usize::try_from(desc.active_mode).ok();
        let Some(mode) = self.modes.get(direct).cloned() else {
            return Err(DeviceError::Protocol(
                "its modes changed in OpenRGB; rescan devices".into(),
            ));
        };
        // Protocol 6 servers apply the custom mode on the spot. For older ones
        // that is not certain, and a server may have picked another mode: then
        // activate the direct mode explicitly, as OpenRGB's own mode picker does.
        if self.conn.protocol() < 6 || active != Some(direct) {
            if active != Some(direct) {
                tracing::info!(
                    "{:?}: OpenRGB chose mode {} for the custom-mode request; selecting {} \
                     directly",
                    self.info.name,
                    desc.active_mode,
                    mode.name
                );
            }
            let index = i32::try_from(direct).unwrap_or(i32::MAX);
            self.conn.update_mode(self.dev_id, index, &mode)?;
        }
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if self.direct_mode.is_none() {
            return Err(DeviceError::Unsupported(
                "this OpenRGB device only runs its own effects".into(),
            ));
        }
        if colors.len() != self.total_leds() {
            return Err(DeviceError::Protocol(format!(
                "expected {} colours, got {}",
                self.total_leds(),
                colors.len()
            )));
        }
        self.sync()?;
        // The colour buffer and our zones agree for every sane server; if not,
        // pad or cut so the server still accepts the update.
        let wire = colors
            .iter()
            .map(|&c| wire_color(c))
            .chain(std::iter::repeat(0));
        self.conn.update_leds(self.dev_id, self.color_count, wire)?;
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        if !std::mem::take(&mut self.started) {
            return Ok(());
        }
        // The server or the controller is gone: there is nothing to restore.
        if self.conn.is_broken() {
            return Ok(());
        }
        let Some(original) = self.original.clone() else {
            return Ok(());
        };
        let layout_intact = self.failure.is_none();
        if layout_intact {
            match self.sync() {
                Err(DeviceError::Disconnected) => return Ok(()),
                r => r?,
            }
        }
        if self.modes.get(original.index).map(|m| &m.name) != Some(&original.mode.name) {
            tracing::warn!(
                "{:?}: its modes changed; not restoring {}",
                self.info.name,
                original.mode.name
            );
            return Ok(());
        }
        let index = i32::try_from(original.index).unwrap_or(i32::MAX);
        self.conn.update_mode(self.dev_id, index, &original.mode)?;
        // A mode that shows the colour buffer would show our last frame: put the
        // old colours back, unless the LEDs changed and they no longer fit.
        if original.mode.shows_led_colors() && layout_intact {
            let colors = original.colors.iter().copied().chain(std::iter::repeat(0));
            self.conn
                .update_leds(self.dev_id, self.color_count, colors)?;
        }
        // A round trip through the controller's queue on the server: when it
        // returns, the restore has been applied, so closing the socket can't lose it.
        self.conn.controller_data(self.dev_id)?;
        self.forget();
        Ok(())
    }
}
