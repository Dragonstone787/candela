//! Linux: `/dev/i2c-N` through the kernel's i2c-dev interface.
//!
//! Buses are recognised by the adapter names their kernel drivers give them:
//! `"NVIDIA i2c adapter 1 at 1:00.0"` (the proprietary NVIDIA driver; port 1 is the
//! one RGB controllers sit on, matching NVAPI's port 1 on Windows),
//! `"AMDGPU DM i2c OEM bus"` (amdgpu since Linux 6.15: the OEM line board makers
//! put RGB controllers on, ADL's OEM line on Windows; `"AMDGPU i2c bit bus OEM
//! 0x97"` on GPUs without the display core),
//! `"Synopsys DesignWare I2C adapter"` of an Intel graphics card (the processor's own
//! adapters carry that name too, so the PCI ids decide) and
//! `"SMBus PIIX4 adapter port 0 at 0b00"` (`i2c-piix4` on AMD chipsets). Each
//! transaction is an `I2C_SLAVE` ioctl (never `I2C_SLAVE_FORCE`, so addresses a
//! kernel driver owns are left alone) followed by `I2C_SMBUS` or `I2C_RDWR`.

/// Port number of an NVIDIA I²C adapter name.
pub fn nvidia_adapter_port(name: &str) -> Option<u8> {
    adapter_port(name, "NVIDIA i2c adapter ")
}

/// Whether `name` is amdgpu's OEM I²C bus, where ASUS Radeon cards have their
/// lighting controller. The kernel adds it since Linux 6.15; older kernels have no
/// way to reach it.
pub fn is_amdgpu_oem_adapter(name: &str) -> bool {
    name.starts_with("AMDGPU DM i2c OEM bus") || name.starts_with("AMDGPU i2c bit bus OEM")
}

/// Whether `name` is an adapter as Intel's graphics driver adds one for an Arc
/// card. Other Intel hardware has adapters of that name: only the PCI ids tell.
pub fn is_designware_adapter(name: &str) -> bool {
    name.starts_with("Synopsys DesignWare I2C adapter")
}

/// Port number of an AMD PIIX4 SMBus adapter name.
pub fn piix4_adapter_port(name: &str) -> Option<u8> {
    adapter_port(name, "SMBus PIIX4 adapter port ")
}

/// Whether a PCI function's `driver` link in sysfs (`/sys/bus/pci/devices/…/driver`)
/// leads to NVIDIA's own driver, `nvidia`, which some cards are opened with only
/// ([`crate::evga_gpu::needs_nvidias_driver`]). `None`: the function has no driver.
pub fn is_nvidias_driver(driver_link: Option<&std::path::Path>) -> bool {
    driver_link.and_then(std::path::Path::file_name).is_some_and(|name| name == "nvidia")
}

/// The number after `prefix` in names like `"<prefix>1 at ..."`.
fn adapter_port(name: &str, prefix: &str) -> Option<u8> {
    let (port, rest) = name.strip_prefix(prefix)?.split_once(' ')?;
    if !rest.starts_with("at ") {
        return None;
    }
    port.parse().ok()
}

#[cfg(target_os = "linux")]
pub(crate) use backend::{detect, nvidia_rgb_ports, open_port};

#[cfg(target_os = "linux")]
mod backend {
    use super::{
        is_amdgpu_oem_adapter, is_designware_adapter, is_nvidias_driver, nvidia_adapter_port, piix4_adapter_port,
    };
    use crate::bus::{Bus, Op, Reply, SMBUS_BLOCK_MAX, SharedBus};
    use crate::pci::{PciAddress, PciIds, parse_sysfs_hex};
    use crate::{DetectOptions, Detected, GpuDrivers, asrock_gpu, corsair_dram, dram_lighting, ene, nvapi};
    use candela_core::{DeviceError, DeviceResult};
    use std::ffi::{c_int, c_ulong};
    use std::fs::{File, OpenOptions};
    use std::os::fd::AsRawFd;
    use std::path::{Path, PathBuf};

    unsafe extern "C" {
        fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    }

    const I2C_SLAVE: c_ulong = 0x0703;
    const I2C_RDWR: c_ulong = 0x0707;
    const I2C_SMBUS: c_ulong = 0x0720;
    const I2C_M_RD: u16 = 0x0001;
    const SMBUS_READ: u8 = 1;
    const SMBUS_WRITE: u8 = 0;
    const SIZE_BYTE: u32 = 1;
    const SIZE_BYTE_DATA: u32 = 2;
    const SIZE_WORD_DATA: u32 = 3;
    const SIZE_BLOCK_DATA: u32 = 5;
    /// `I2C_SMBUS_I2C_BLOCK_DATA`: a command, then a block without a length byte.
    const SIZE_I2C_BLOCK_DATA: u32 = 8;
    const EOPNOTSUPP: i32 = 95;
    const ETIMEDOUT: i32 = 110;
    const EBUSY: i32 = 16;

    /// `union i2c_smbus_data`: a byte, a native-endian word, or a block with
    /// its length first.
    #[repr(C, align(2))]
    struct SmbusData([u8; SMBUS_BLOCK_MAX + 2]);

    /// `struct i2c_smbus_ioctl_data`.
    #[repr(C)]
    struct SmbusIoctl {
        read_write: u8,
        command: u8,
        size: u32,
        data: *mut SmbusData,
    }

    /// `struct i2c_msg`.
    #[repr(C)]
    struct I2cMsg {
        addr: u16,
        flags: u16,
        len: u16,
        buf: *mut u8,
    }

    /// `struct i2c_rdwr_ioctl_data`.
    #[repr(C)]
    struct RdwrIoctl {
        msgs: *mut I2cMsg,
        nmsgs: u32,
    }

    fn os_error(what: &str) -> DeviceError {
        let e = std::io::Error::last_os_error();
        match e.raw_os_error() {
            Some(EOPNOTSUPP) => DeviceError::Unsupported(format!("{what}: {e}")),
            Some(ETIMEDOUT) => DeviceError::Timeout,
            Some(EBUSY) => DeviceError::Io(format!("{what}: address in use by a kernel driver")),
            _ => DeviceError::Io(format!("{what}: {e}")),
        }
    }

    /// An open `/dev/i2c-N`.
    pub(crate) struct I2cDev {
        file: File,
        label: String,
    }

    impl I2cDev {
        fn open(number: u32, label: String) -> std::io::Result<Self> {
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .open(format!("/dev/i2c-{number}"))?;
            Ok(Self { file, label })
        }

        fn target(&self, addr: u8) -> DeviceResult<()> {
            // SAFETY: I2C_SLAVE takes the address by value.
            let rc = unsafe { ioctl(self.file.as_raw_fd(), I2C_SLAVE, c_ulong::from(addr)) };
            if rc < 0 {
                return Err(os_error(&format!("select address 0x{addr:02x}")));
            }
            Ok(())
        }

        fn smbus(
            &self,
            addr: u8,
            read_write: u8,
            command: u8,
            size: u32,
            data: &mut SmbusData,
        ) -> DeviceResult<()> {
            self.target(addr)?;
            let mut args = SmbusIoctl {
                read_write,
                command,
                size,
                data,
            };
            // SAFETY: `args` and the data it points to outlive the call.
            let rc = unsafe {
                ioctl(
                    self.file.as_raw_fd(),
                    I2C_SMBUS,
                    &mut args as *mut SmbusIoctl,
                )
            };
            if rc < 0 {
                return Err(os_error("SMBus transfer"));
            }
            Ok(())
        }

        fn rdwr(&self, addr: u8, read: bool, buf: &mut [u8]) -> DeviceResult<()> {
            let mut msg = I2cMsg {
                addr: u16::from(addr),
                flags: if read { I2C_M_RD } else { 0 },
                len: buf.len() as u16,
                buf: buf.as_mut_ptr(),
            };
            let mut args = RdwrIoctl {
                msgs: &mut msg,
                nmsgs: 1,
            };
            // SAFETY: the message and its buffer outlive the call.
            let rc = unsafe { ioctl(self.file.as_raw_fd(), I2C_RDWR, &mut args as *mut RdwrIoctl) };
            if rc < 0 {
                return Err(os_error("I2C transfer"));
            }
            Ok(())
        }
    }

    impl Bus for I2cDev {
        fn describe(&self) -> String {
            self.label.clone()
        }

        fn execute(&mut self, op: &Op) -> DeviceResult<Reply> {
            let mut d = SmbusData([0; SMBUS_BLOCK_MAX + 2]);
            match op {
                Op::ReadByte { addr } => {
                    self.smbus(*addr, SMBUS_READ, 0, SIZE_BYTE, &mut d)?;
                    Ok(Reply::Byte(d.0[0]))
                }
                Op::ReadByteData { addr, cmd } => {
                    self.smbus(*addr, SMBUS_READ, *cmd, SIZE_BYTE_DATA, &mut d)?;
                    Ok(Reply::Byte(d.0[0]))
                }
                Op::WriteByteData { addr, cmd, value } => {
                    d.0[0] = *value;
                    self.smbus(*addr, SMBUS_WRITE, *cmd, SIZE_BYTE_DATA, &mut d)?;
                    Ok(Reply::Done)
                }
                Op::ReadWordData { addr, cmd } => {
                    self.smbus(*addr, SMBUS_READ, *cmd, SIZE_WORD_DATA, &mut d)?;
                    Ok(Reply::Word(u16::from_ne_bytes([d.0[0], d.0[1]])))
                }
                Op::WriteWordData { addr, cmd, value } => {
                    d.0[..2].copy_from_slice(&value.to_ne_bytes());
                    self.smbus(*addr, SMBUS_WRITE, *cmd, SIZE_WORD_DATA, &mut d)?;
                    Ok(Reply::Done)
                }
                Op::ReadBlockData { addr, cmd } => {
                    self.smbus(*addr, SMBUS_READ, *cmd, SIZE_BLOCK_DATA, &mut d)?;
                    let len = usize::from(d.0[0]).min(SMBUS_BLOCK_MAX);
                    Ok(Reply::Block(d.0[1..=len].to_vec()))
                }
                Op::WriteBlockData { addr, cmd, data } => {
                    d.0[0] = data.len() as u8;
                    d.0[1..=data.len()].copy_from_slice(data);
                    self.smbus(*addr, SMBUS_WRITE, *cmd, SIZE_BLOCK_DATA, &mut d)?;
                    Ok(Reply::Done)
                }
                Op::I2cRead { addr, len } => {
                    let mut buf = vec![0u8; *len];
                    self.rdwr(*addr, true, &mut buf)?;
                    Ok(Reply::Block(buf))
                }
                Op::I2cWrite { addr, data } => {
                    let mut buf = data.clone();
                    self.rdwr(*addr, false, &mut buf)?;
                    Ok(Reply::Done)
                }
                Op::ReadI2cBlock { addr, cmd, len } => {
                    // The length to read goes in front; the kernel puts the length
                    // it read there.
                    d.0[0] = (*len).min(SMBUS_BLOCK_MAX) as u8;
                    self.smbus(*addr, SMBUS_READ, *cmd, SIZE_I2C_BLOCK_DATA, &mut d)?;
                    let n = usize::from(d.0[0]).min(*len).min(SMBUS_BLOCK_MAX);
                    Ok(Reply::Block(d.0[1..=n].to_vec()))
                }
            }
        }
    }

    struct Adapter {
        number: u32,
        name: String,
        /// The PCI function the adapter belongs to.
        pci_dir: Option<PathBuf>,
    }

    fn read_trimmed(path: &Path) -> Option<String> {
        std::fs::read_to_string(path)
            .ok()
            .map(|s| s.trim().to_string())
    }

    /// Every I²C adapter in sysfs. Only reads sysfs; opens no device node.
    fn adapters() -> Vec<Adapter> {
        let Ok(entries) = std::fs::read_dir("/sys/bus/i2c/devices") else {
            return Vec::new();
        };
        let mut out: Vec<Adapter> = entries
            .flatten()
            .filter_map(|entry| {
                let file_name = entry.file_name();
                let number: u32 = file_name.to_str()?.strip_prefix("i2c-")?.parse().ok()?;
                let dir = entry.path();
                let name = read_trimmed(&dir.join("name"))?;
                let real = std::fs::canonicalize(&dir).ok();
                let pci_dir = real.and_then(|p| {
                    p.ancestors()
                        .skip(1)
                        .take(6)
                        .find(|a| a.join("vendor").is_file() && a.join("device").is_file())
                        .map(Path::to_path_buf)
                });
                Some(Adapter {
                    number,
                    name,
                    pci_dir,
                })
            })
            .collect();
        out.sort_by_key(|a| a.number);
        out
    }

    fn pci_ids(dir: &Path) -> Option<PciIds> {
        let id = |file: &str| {
            read_trimmed(&dir.join(file))
                .as_deref()
                .and_then(parse_sysfs_hex)
        };
        Some(PciIds {
            vendor: id("vendor")?,
            device: id("device")?,
            subsystem_vendor: id("subsystem_vendor")?,
            subsystem_device: id("subsystem_device")?,
        })
    }

    fn open_note(path: &str, e: &std::io::Error) -> String {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            format!(
                "no permission to open {path}: see docs/linux-permissions.md (i2c group or udev rule)"
            )
        } else if e.kind() == std::io::ErrorKind::NotFound {
            format!("{path} does not exist: load the i2c-dev module (sudo modprobe i2c-dev)")
        } else {
            format!("cannot open {path}: {e}")
        }
    }

    pub(crate) fn detect(
        opts: &DetectOptions,
        gpu: GpuDrivers,
        corsair: bool,
        dram: bool,
        out: &mut Detected,
    ) {
        let adapters = adapters();
        if adapters.is_empty() {
            out.notes.push(
                "no I2C adapters found in /sys/bus/i2c/devices: GPU and RAM lighting unavailable"
                    .into(),
            );
            return;
        }
        if gpu.any() {
            detect_gpus(&adapters, opts, gpu, out);
        }
        // The memory bus is left alone while a device of either memory driver is
        // on it.
        if (corsair || dram) && !opts.skips_ram(crate::RAM_BUS) {
            detect_ram(&adapters, opts, corsair, dram, out);
        }
    }

    fn detect_gpus(adapters: &[Adapter], opts: &DetectOptions, on: GpuDrivers, out: &mut Detected) {
        let mut radeon_seen = false;
        for a in adapters {
            let nvidia = nvidia_adapter_port(&a.name) == Some(nvapi::RGB_PORT);
            let amd = is_amdgpu_oem_adapter(&a.name);
            let intel = is_designware_adapter(&a.name);
            if !nvidia && !amd && !intel {
                continue;
            }
            let Some(dir) = &a.pci_dir else { continue };
            let Some(ids) = pci_ids(dir) else { continue };
            if (nvidia && ids.vendor != ene::NVIDIA) || (amd && ids.vendor != ene::AMD)
                || (intel && ids.vendor != asrock_gpu::INTEL)
            {
                continue;
            }
            radeon_seen |= amd;
            let Some(card) = on.find(&ids) else {
                if !intel {
                    crate::unlisted_gpu(&ids, on, &mut out.notes);
                }
                continue;
            };
            let address = dir
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(PciAddress::parse);
            let key = address.map_or_else(|| format!("i2c-{}", a.number), |p| format!("pci-{p}"));
            if opts.skips(card.driver().id(), &key) {
                continue;
            }
            // As liquidctl asks for EVGA's GTX 10 cards (item 85), besides port 1.
            let driver = std::fs::read_link(dir.join("driver")).ok();
            if card.needs_nvidias_driver() && !is_nvidias_driver(driver.as_deref()) {
                out.notes.push(format!(
                    "{}: the card's driver isn't NVIDIA's own, which Candela needs for this card; left alone",
                    card.name()
                ));
                continue;
            }
            let path = format!("/dev/i2c-{}", a.number);
            let location = format!("{path} ({})", a.name);
            let dev = match I2cDev::open(a.number, location.clone()) {
                Ok(dev) => dev,
                Err(e) => {
                    out.notes
                        .push(format!("{}: {}", card.name(), open_note(&path, &e)));
                    continue;
                }
            };
            // Shares the port's lock with the Power Detector+ reader (crate::ports).
            let port = crate::ports::i2c_dev_key(a.number);
            if opts.fresh {
                crate::ports::unstick(&port, crate::ports::UNSTICK_PATIENCE);
            }
            let bus = match SharedBus::spawn(card.locked(dev, &port, None), &card.addresses()) {
                Ok(bus) => bus,
                Err(e) => {
                    out.notes.push(format!("{}: {e}", card.name()));
                    continue;
                }
            };
            match card.open(bus, key, location, &opts.settings) {
                Ok(dev) => out.devices.push(dev),
                Err(note) => out.notes.push(note),
            }
        }
        if on.drive(ene::AMD) && !radeon_seen {
            radeon_without_oem_bus(adapters, on, out);
        }
    }

    /// An NVIDIA card's RGB I²C port (port 1), as sysfs describes it.
    pub(crate) struct NvidiaPort {
        pub number: u32,
        pub name: String,
        pub ids: PciIds,
        pub address: Option<PciAddress>,
    }

    /// The RGB port of every NVIDIA card, with the card's PCI ids and address.
    /// Only reads sysfs; opens no device node.
    pub(crate) fn nvidia_rgb_ports() -> Vec<NvidiaPort> {
        let mut out = Vec::new();
        for a in adapters() {
            if nvidia_adapter_port(&a.name) != Some(nvapi::RGB_PORT) {
                continue;
            }
            let Some(dir) = &a.pci_dir else { continue };
            let Some(ids) = pci_ids(dir).filter(|ids| ids.vendor == ene::NVIDIA) else {
                continue;
            };
            let address = dir
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(PciAddress::parse);
            out.push(NvidiaPort {
                number: a.number,
                name: a.name.clone(),
                ids,
                address,
            });
        }
        out
    }

    /// Opens a port [`nvidia_rgb_ports`] found. `Err` is a note for the user.
    pub(crate) fn open_port(port: &NvidiaPort) -> Result<I2cDev, String> {
        let path = format!("/dev/i2c-{}", port.number);
        I2cDev::open(port.number, format!("{path} ({})", port.name))
            .map_err(|e| open_note(&path, &e))
    }

    /// A listed Radeon card whose kernel has no OEM I²C bus yet: say why it isn't
    /// found. Only reads sysfs.
    fn radeon_without_oem_bus(adapters: &[Adapter], on: GpuDrivers, out: &mut Detected) {
        let card = adapters.iter().find_map(|a| {
            let ids = pci_ids(a.pci_dir.as_deref()?)?;
            (ids.vendor == ene::AMD).then(|| on.find(&ids)).flatten()
        });
        if let Some(card) = card {
            out.notes.push(format!(
                "{}: its lighting controller sits on the graphics card's OEM I2C bus, which \
                 the amdgpu driver offers from Linux 6.15 (\"AMDGPU DM i2c OEM bus\"); this \
                 kernel has none",
                card.name()
            ));
        }
    }

    /// The memory SMBus: Corsair DDR5 sticks ([`corsair_dram`]) and the sticks of
    /// [`dram_lighting`], each driver through a handle for its own addresses.
    fn detect_ram(
        adapters: &[Adapter],
        opts: &DetectOptions,
        corsair: bool,
        dram: bool,
        out: &mut Detected,
    ) {
        let chipset = adapters.iter().find(|a| {
            piix4_adapter_port(&a.name) == Some(0)
                && a.pci_dir
                    .as_deref()
                    .and_then(pci_ids)
                    .is_some_and(|ids| ids.vendor == 0x1022 && ids.device == 0x790B)
        });
        let Some(a) = chipset else {
            if crate::intel_processor() {
                out.notes.push(format!("no AMD FCH SMBus found: {}", crate::INTEL_MEMORY_BUS));
                return;
            }
            out.notes.push(
                "no AMD FCH SMBus (\"SMBus PIIX4 adapter port 0\") found: RAM lighting unavailable \
                 (is i2c-piix4 loaded?)"
                    .into(),
            );
            return;
        };
        let path = format!("/dev/i2c-{}", a.number);
        let dev = match I2cDev::open(a.number, format!("{path} ({})", a.name)) {
            Ok(dev) => dev,
            Err(e) => {
                out.notes
                    .push(format!("RAM lighting: {}", open_note(&path, &e)));
                return;
            }
        };
        let corsair_addresses: Vec<u8> = corsair_dram::addresses().collect();
        let mut allowed = Vec::new();
        if corsair {
            allowed.extend(&corsair_addresses);
        }
        if dram {
            allowed.extend(dram_lighting::addresses());
        }
        let bus = match SharedBus::spawn_memory(Box::new(dev), &allowed) {
            Ok(bus) => bus,
            Err(e) => {
                out.notes.push(format!("RAM lighting: {e}"));
                return;
            }
        };
        // The firmware's memory table (the daemon's copy, or the kernel's,
        // readable by root only): the sticks' makers.
        let table = opts.memory_table.clone().or_else(dram_lighting::makers::read_table);
        if corsair {
            let corsair_bus = bus.restricted(&corsair_addresses);
            corsair_dram::detect_kit(&corsair_bus, crate::RAM_BUS, table.as_deref(), out);
        }
        if dram {
            // The makers from the memory table and the kernel's SPD files.
            let board =
                dram_lighting::board(table.as_deref(), dram_lighting::makers::read_files(a.number));
            dram_lighting::detect_on(&bus, crate::RAM_BUS, &opts.settings.dram_lighting, &board, out);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::mem::offset_of;

        #[cfg(target_pointer_width = "64")]
        #[test]
        fn ioctl_structures_match_the_kernel_headers() {
            // linux/i2c.h and linux/i2c-dev.h on 64-bit Linux. Nothing is opened.
            assert_eq!(size_of::<SmbusData>(), 34);
            assert_eq!(align_of::<SmbusData>(), 2);
            assert_eq!(size_of::<SmbusIoctl>(), 16);
            assert_eq!(offset_of!(SmbusIoctl, command), 1);
            assert_eq!(offset_of!(SmbusIoctl, size), 4);
            assert_eq!(offset_of!(SmbusIoctl, data), 8);
            assert_eq!(size_of::<I2cMsg>(), 16);
            assert_eq!(offset_of!(I2cMsg, len), 4);
            assert_eq!(offset_of!(I2cMsg, buf), 8);
            assert_eq!(size_of::<RdwrIoctl>(), 16);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_adapter_names() {
        assert_eq!(
            nvidia_adapter_port("NVIDIA i2c adapter 1 at 1:00.0"),
            Some(1)
        );
        assert_eq!(
            nvidia_adapter_port("NVIDIA i2c adapter 7 at 2b:00.0"),
            Some(7)
        );
        assert_eq!(nvidia_adapter_port("NVIDIA i2c adapter x at 1:00.0"), None);
        assert_eq!(nvidia_adapter_port("nvkm-0000:01:00.0-bus-0001"), None);
        assert_eq!(
            piix4_adapter_port("SMBus PIIX4 adapter port 0 at 0b00"),
            Some(0)
        );
        assert_eq!(
            piix4_adapter_port("SMBus PIIX4 adapter port 2 at 0b00"),
            Some(2)
        );
        assert_eq!(
            piix4_adapter_port("SMBus PIIX4 adapter port 1 at 0b20"),
            Some(1)
        );
        assert_eq!(piix4_adapter_port("SMBus I801 adapter at efa0"), None);
        assert!(is_amdgpu_oem_adapter("AMDGPU DM i2c OEM bus"));
        assert!(is_amdgpu_oem_adapter("AMDGPU i2c bit bus OEM 0x97"));
        assert!(!is_amdgpu_oem_adapter("AMDGPU DM i2c hw bus 0"));
        assert!(!is_amdgpu_oem_adapter("AMDGPU DM aux hw bus 0"));
        assert!(!is_amdgpu_oem_adapter("NVIDIA i2c adapter 1 at 1:00.0"));
        assert_eq!(piix4_adapter_port("SMBus PIIX4 adapter port 0"), None);
        assert!(is_designware_adapter("Synopsys DesignWare I2C adapter"));
        assert!(!is_designware_adapter("SMBus I801 adapter at efa0"));
    }

    /// Item 85: an EVGA GTX 10 card is opened only with NVIDIA's own driver.
    #[test]
    fn recognises_nvidias_driver() {
        use std::path::Path;
        let link = |to: &str| is_nvidias_driver(Some(Path::new(to)));
        assert!(link("../../../bus/pci/drivers/nvidia"));
        assert!(link("/sys/bus/pci/drivers/nvidia"));
        for other in ["../../../bus/pci/drivers/nouveau", "../../../bus/pci/drivers/vfio-pci", "../../../bus/pci/drivers/nvidia-drm", "nvidia/x", ""] {
            assert!(!link(other), "{other}");
        }
        assert!(!is_nvidias_driver(None), "no driver");
    }
}
