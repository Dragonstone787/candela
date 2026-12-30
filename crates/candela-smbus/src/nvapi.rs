//! NVIDIA's NVAPI ([`library`], on Windows and Linux) and a graphics card's I²C
//! port through it on Windows.
//!
//! `nvapi64.dll` (installed with the NVIDIA driver) exports a single function,
//! `nvapi_QueryInterface`, which returns the address of every other function by
//! a 32-bit id. NVAPI runs in user mode; no extra driver is needed. On Linux,
//! NVIDIA's driver 525 and newer ships the same interface as
//! `libnvidia-api.so.1`; Candela uses it for the lighting zones
//! ([`crate::nvidia_illumination`]), not for I²C.
//!
//! Function ids, `NV_I2C_INFO_V3` and the status codes come from NVIDIA's MIT
//! licensed NVAPI headers (github.com/NVIDIA/nvapi: `nvapi.h`,
//! `nvapi_interface.h`, `nvapi_lite_common.h`). The public `NvAPI_I2CRead/Write`
//! only reach display (DDC) ports, so like OpenRGB, Candela uses the undocumented
//! `NvAPI_I2CReadEx/WriteEx` (same structure plus an extra out parameter); their ids
//! are not in NVIDIA's headers and are the ones OpenRGB uses. Port 1, the
//! non-DDC port and the default speed are chosen the way OpenRGB does for RGB
//! controllers.

use crate::bus::{Bus, Op, Reply};
use candela_core::{DeviceError, DeviceResult};

pub const ID_INITIALIZE: u32 = 0x0150_E828;
pub const ID_UNLOAD: u32 = 0xD22B_DD7E;
pub const ID_ENUM_PHYSICAL_GPUS: u32 = 0xE5AC_921F;
pub const ID_GPU_GET_PCI_IDENTIFIERS: u32 = 0x2DDF_B66E;
pub const ID_GPU_GET_BUS_ID: u32 = 0x1BE0_B8E5;
pub const ID_GPU_GET_BUS_SLOT_ID: u32 = 0x2A0A_350F;
/// Not in NVIDIA's public headers (id as used by OpenRGB).
pub const ID_I2C_READ_EX: u32 = 0x4D7B_0709;
/// Not in NVIDIA's public headers (id as used by OpenRGB).
pub const ID_I2C_WRITE_EX: u32 = 0x283A_C65A;

pub const MAX_PHYSICAL_GPUS: usize = 64;
/// `i2cSpeed` must hold this since NV_I2C_INFO_V2.
pub const I2C_SPEED_DEPRECATED: u32 = 0xFFFF;
/// `NVAPI_I2C_SPEED_DEFAULT`: keep the port's current speed.
pub const I2C_SPEED_DEFAULT: u32 = 0;
/// `NVAPI_I2C_SPEED_100KHZ` (`NV_I2C_SPEED` in `nvapi.h`).
pub const I2C_SPEED_100KHZ: u32 = 4;
/// The port ASUS (and other) cards wire their RGB controllers to.
pub const RGB_PORT: u8 = 1;

/// `NV_I2C_INFO_V3` from NVIDIA's `nvapi.h`.
#[repr(C)]
#[derive(Debug)]
pub struct NvI2cInfoV3 {
    pub version: u32,
    pub display_mask: u32,
    pub is_ddc_port: u8,
    /// 7-bit address shifted left by one.
    pub i2c_dev_address: u8,
    pub i2c_reg_address: *mut u8,
    pub reg_addr_size: u32,
    pub data: *mut u8,
    pub size: u32,
    pub i2c_speed: u32,
    /// `NV_I2C_SPEED` (a C enum).
    pub i2c_speed_khz: u32,
    pub port_id: u8,
    pub is_port_id_set: u32,
}

/// `MAKE_NVAPI_VERSION(NV_I2C_INFO_V3, 3)`.
pub const NV_I2C_INFO_VER3: u32 = size_of::<NvI2cInfoV3>() as u32 | (3 << 16);

impl NvI2cInfoV3 {
    /// A transfer to `addr` on [`RGB_PORT`]: the non-DDC port, default speed, and
    /// a one-byte register address when `register` is given. The pointers refer to
    /// `register` and `data`, which must outlive the call that uses the structure.
    pub fn for_transfer(addr: u8, register: Option<&mut u8>, data: &mut [u8]) -> Self {
        let (reg_ptr, reg_size) = match register {
            Some(r) => (r as *mut u8, 1),
            None => (std::ptr::null_mut(), 0),
        };
        Self {
            version: NV_I2C_INFO_VER3,
            display_mask: 0,
            is_ddc_port: 0,
            i2c_dev_address: addr << 1,
            i2c_reg_address: reg_ptr,
            reg_addr_size: reg_size,
            data: data.as_mut_ptr(),
            size: data.len() as u32,
            i2c_speed: I2C_SPEED_DEPRECATED,
            i2c_speed_khz: I2C_SPEED_DEFAULT,
            port_id: RGB_PORT,
            is_port_id_set: 1,
        }
    }
}

/// How one [`Op`] maps onto an NVAPI transfer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub read: bool,
    /// One-byte register address (the SMBus command), if any.
    pub register: Option<u8>,
    /// Bytes to write, or a buffer of the length to read.
    pub data: Vec<u8>,
}

/// Maps an SMBus/I²C transaction onto an NVAPI transfer the way OpenRGB's NVAPI
/// bus does: the command becomes the register address, words go low byte first,
/// and an SMBus block write sends its length byte as the first data byte.
pub fn request(op: &Op) -> DeviceResult<Request> {
    let write = |register: Option<u8>, data: Vec<u8>| Request {
        read: false,
        register,
        data,
    };
    let read = |register: Option<u8>, len: usize| Request {
        read: true,
        register,
        data: vec![0; len],
    };
    Ok(match op {
        Op::ReadByte { .. } => read(None, 1),
        Op::ReadByteData { cmd, .. } => read(Some(*cmd), 1),
        Op::WriteByteData { cmd, value, .. } => write(Some(*cmd), vec![*value]),
        Op::ReadWordData { cmd, .. } => read(Some(*cmd), 2),
        Op::WriteWordData { cmd, value, .. } => write(Some(*cmd), value.to_le_bytes().to_vec()),
        Op::ReadBlockData { .. } => {
            return Err(DeviceError::Unsupported(
                "SMBus block reads over NVAPI".into(),
            ));
        }
        Op::WriteBlockData { cmd, data, .. } => {
            let mut bytes = Vec::with_capacity(data.len() + 1);
            bytes.push(data.len() as u8);
            bytes.extend_from_slice(data);
            write(Some(*cmd), bytes)
        }
        Op::I2cRead { len, .. } => read(None, *len),
        Op::I2cWrite { data, .. } => write(None, data.clone()),
        Op::ReadI2cBlock { cmd, len, .. } => read(Some(*cmd), *len),
    })
}

/// Decodes the bytes a read returned.
pub fn reply(op: &Op, data: &[u8]) -> DeviceResult<Reply> {
    let short = || DeviceError::Protocol(format!("NVAPI returned {} bytes for {op:?}", data.len()));
    Ok(match op {
        Op::ReadByte { .. } | Op::ReadByteData { .. } => {
            Reply::Byte(*data.first().ok_or_else(short)?)
        }
        Op::ReadWordData { .. } => match data {
            [lo, hi, ..] => Reply::Word(u16::from_le_bytes([*lo, *hi])),
            _ => return Err(short()),
        },
        Op::I2cRead { .. } | Op::ReadI2cBlock { .. } => Reply::Block(data.to_vec()),
        _ => Reply::Done,
    })
}

/// A failed NVAPI status as a device error.
pub fn status_error(status: i32) -> DeviceError {
    let name = match status {
        -1 => "NVAPI_ERROR (often: no acknowledge)",
        -3 => "NVAPI_NO_IMPLEMENTATION",
        -4 => "NVAPI_API_NOT_INITIALIZED",
        -5 => "NVAPI_INVALID_ARGUMENT",
        -6 => "NVAPI_NVIDIA_DEVICE_NOT_FOUND",
        -9 => "NVAPI_INCOMPATIBLE_STRUCT_VERSION",
        -10 => "NVAPI_HANDLE_INVALIDATED",
        -101 => "NVAPI_EXPECTED_PHYSICAL_GPU_HANDLE",
        -104 => "NVAPI_NOT_SUPPORTED",
        -116 => "NVAPI_ARGUMENT_EXCEED_MAX_SIZE",
        _ => "",
    };
    match status {
        -6 | -10 => DeviceError::Disconnected,
        _ => DeviceError::Io(
            format!("NVAPI I2C status {status} {name}")
                .trim_end()
                .to_string(),
        ),
    }
}

/// Why NVAPI no longer reaches the card, for a status [`status_error`] turns into
/// [`DeviceError::Disconnected`]; `None` for any other status.
pub fn lost_because(status: i32) -> Option<String> {
    match status {
        -6 => Some("the NVIDIA driver no longer finds the card (NVAPI status -6, device not found)".into()),
        -10 => Some(
            "the NVIDIA driver invalidated its handle to the card (NVAPI status -10, handle invalidated), \
             as it does when it restarts"
                .into(),
        ),
        _ => None,
    }
}

/// The two NVAPI I²C calls: the real ones on Windows, a fake in tests.
pub trait NvI2c: Send {
    fn read_ex(&mut self, info: &mut NvI2cInfoV3) -> i32;
    fn write_ex(&mut self, info: &mut NvI2cInfoV3) -> i32;
}

/// One graphics card's RGB I²C port.
pub struct NvapiBus<A: NvI2c> {
    api: A,
    label: String,
    /// `NV_I2C_SPEED` of every transfer: [`I2C_SPEED_DEFAULT`] unless set.
    speed: u32,
    /// Why the card was lost, after a status that means it ([`lost_because`]).
    lost: Option<String>,
}

impl<A: NvI2c> NvapiBus<A> {
    pub fn new(api: A, label: impl Into<String>) -> Self {
        Self {
            api,
            label: label.into(),
            speed: I2C_SPEED_DEFAULT,
            lost: None,
        }
    }

    /// Transfers at this `NV_I2C_SPEED` (such as [`I2C_SPEED_100KHZ`]) instead of
    /// the port's current speed.
    pub fn with_speed(mut self, speed: u32) -> Self {
        self.speed = speed;
        self
    }
}

impl<A: NvI2c> Bus for NvapiBus<A> {
    fn describe(&self) -> String {
        self.label.clone()
    }

    fn lost_because(&self) -> Option<String> {
        self.lost.clone()
    }

    fn execute(&mut self, op: &Op) -> DeviceResult<Reply> {
        let mut req = request(op)?;
        let mut register = req.register.unwrap_or(0);
        let reg = req.register.is_some().then_some(&mut register);
        let mut info = NvI2cInfoV3::for_transfer(op.addr(), reg, &mut req.data);
        info.i2c_speed_khz = self.speed;
        let status = if req.read {
            self.api.read_ex(&mut info)
        } else {
            self.api.write_ex(&mut info)
        };
        if status != 0 {
            if let Some(why) = lost_because(status) {
                self.lost = Some(why);
            }
            return Err(status_error(status));
        }
        if req.read {
            let n = (info.size as usize).min(req.data.len());
            reply(op, &req.data[..n])
        } else {
            Ok(Reply::Done)
        }
    }
}

/// The note for an NVAPI without the I²C functions ENE cards need.
pub const NO_I2C_NOTE: &str =
    "this NVIDIA driver lacks the NVAPI I2C functions Candela needs: GPU lighting unavailable";

/// `NvAPI_GPU_GetFullName`.
pub const ID_GPU_GET_FULL_NAME: u32 = 0xCEEE_8E9F;
/// `NVAPI_SHORT_STRING_MAX`: the size of an `NvAPI_ShortString`.
pub const SHORT_STRING_MAX: usize = 64;

/// The text of an `NvAPI_ShortString`: up to its NUL, trimmed; `None` when empty.
pub fn short_string(buf: &[u8; SHORT_STRING_MAX]) -> Option<String> {
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let text = String::from_utf8_lossy(&buf[..end]).trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// NVIDIA's NVAPI library, loaded at runtime and initialised: `nvapi64.dll` on
/// Windows, `libnvidia-api.so.1` (NVIDIA's driver 525 and newer) on Linux. Both
/// export only `nvapi_QueryInterface`, which gives every other function by id.
///
/// The Linux loader is ported from nvidia_FE_lighting
/// (<https://github.com/intel00000/nvidia_FE_lighting>, commit fdb3e03692, MIT;
/// licence text in the docs of [`crate::nvidia_illumination`]):
/// `linux/src/nvapi_loader.c` (`nv_open`, `nv_close`: the two library names, the
/// `dlopen` flags, `NvAPI_Unload` before the library is closed).
#[cfg(any(windows, target_os = "linux"))]
pub(crate) mod library {
    use super::*;
    use crate::pci::{PciAddress, PciIds};
    use std::ffi::c_void;
    use std::sync::Arc;

    pub(super) type QueryFn = unsafe extern "C" fn(u32) -> *mut c_void;
    type StatusFn = unsafe extern "C" fn() -> i32;
    type EnumFn = unsafe extern "C" fn(*mut *mut c_void, *mut u32) -> i32;
    type PciFn = unsafe extern "C" fn(*mut c_void, *mut u32, *mut u32, *mut u32, *mut u32) -> i32;
    type U32Fn = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
    type NameFn = unsafe extern "C" fn(*mut c_void, *mut u8) -> i32;
    #[cfg(windows)]
    pub(super) type I2cFn = unsafe extern "C" fn(*mut c_void, *mut NvI2cInfoV3, *mut u32) -> i32;

    /// NVAPI, loaded and initialised. Dropping it calls `NvAPI_Unload`, then
    /// unloads the library.
    ///
    /// Everything in this process that needs NVAPI (the search for a card's lighting
    /// port, NVIDIA's lighting zones, the Power Detector+ reader, the sensors'
    /// monitor) holds the same one ([`Api::shared`]), so letting go of it never pulls
    /// NVAPI from under the others, and a repeated look for a card doesn't load the
    /// library again: loading and unloading it left 15 to 21 graphics handles behind
    /// each time (measured; what [`crate::card_bus`] is about). A card opened afresh
    /// after its bus was lost enumerates the cards again: the header's remedy for
    /// `NVAPI_HANDLE_INVALIDATED` (-10) is to "discard all handles, and re-enumerate
    /// them"; it asks for no unload.
    pub(crate) struct Api {
        query: QueryFn,
        unload: Option<StatusFn>,
        enum_gpus: EnumFn,
        pci_ids: PciFn,
        bus_id: Option<U32Fn>,
        slot_id: Option<U32Fn>,
        full_name: Option<NameFn>,
        /// `NvAPI_I2CReadEx` and `NvAPI_I2CWriteEx`, when the driver has them (see
        /// [`super::win::Port`]).
        #[cfg(windows)]
        pub(super) i2c: Option<(I2cFn, I2cFn)>,
        /// Unloaded after `drop` has called `NvAPI_Unload` (fields drop after it).
        _module: module::Module,
    }

    // NVAPI may be called from any thread; each card's port is used by one bus thread.
    unsafe impl Send for Api {}
    unsafe impl Sync for Api {}

    impl Drop for Api {
        fn drop(&mut self) {
            if let Some(unload) = self.unload {
                // SAFETY: NvAPI_Initialize succeeded in `load`; the library is
                // still loaded (`_module` is dropped after this).
                unsafe { unload() };
            }
        }
    }

    /// A physical GPU handle.
    #[derive(Clone, Copy)]
    pub(crate) struct GpuHandle(*mut c_void);

    // Handles are opaque values that stay valid while NVAPI is loaded.
    unsafe impl Send for GpuHandle {}

    impl GpuHandle {
        /// The handle as NVAPI functions take it.
        pub(crate) fn raw(self) -> *mut c_void {
            self.0
        }
    }

    pub(crate) struct Gpu {
        pub index: usize,
        pub handle: GpuHandle,
        pub ids: Option<PciIds>,
        pub address: Option<PciAddress>,
    }

    /// The process's NVAPI while anybody holds it.
    static SHARED: std::sync::Mutex<std::sync::Weak<Api>> = std::sync::Mutex::new(std::sync::Weak::new());

    impl Api {
        /// The NVAPI already loaded in this process, else a newly loaded one. It is
        /// unloaded when its last holder lets go of it. `Err` is a note for the user.
        pub(crate) fn shared() -> Result<Arc<Api>, String> {
            let mut held = SHARED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(api) = held.upgrade() {
                return Ok(api);
            }
            let api = Self::load()?;
            *held = Arc::downgrade(&api);
            Ok(api)
        }

        /// Loads and initialises NVAPI. `Err` is a note for the user.
        pub(crate) fn load() -> Result<Arc<Api>, String> {
            // Dropped (the library unloaded) on every early return below.
            let (module, query) = module::open()?;
            // SAFETY: the query function of the loaded library; ids from NVIDIA's
            // interface table.
            let get = |id: u32| {
                let p = unsafe { query(id) };
                (!p.is_null()).then_some(p)
            };
            // SAFETY (all transmutes below): each pointer is the NVAPI function with
            // that id, whose C signature (cdecl) matches the type.
            let Some(init) = get(ID_INITIALIZE) else {
                return Err("NVAPI has no NvAPI_Initialize: GPU lighting unavailable".into());
            };
            let init = unsafe { std::mem::transmute::<*mut c_void, StatusFn>(init) };
            let status = unsafe { init() };
            if status != 0 {
                return Err(format!(
                    "NvAPI_Initialize failed ({status}): GPU lighting unavailable"
                ));
            }
            let unload =
                get(ID_UNLOAD).map(|p| unsafe { std::mem::transmute::<*mut c_void, StatusFn>(p) });
            let (Some(enum_gpus), Some(pci_ids)) =
                (get(ID_ENUM_PHYSICAL_GPUS), get(ID_GPU_GET_PCI_IDENTIFIERS))
            else {
                if let Some(unload) = unload {
                    unsafe { unload() };
                }
                return Err(
                    "this NVIDIA driver cannot list its graphics cards through NVAPI: GPU lighting unavailable"
                        .into(),
                );
            };
            Ok(Arc::new(unsafe {
                Api {
                    query,
                    unload,
                    enum_gpus: std::mem::transmute::<*mut c_void, EnumFn>(enum_gpus),
                    pci_ids: std::mem::transmute::<*mut c_void, PciFn>(pci_ids),
                    bus_id: get(ID_GPU_GET_BUS_ID)
                        .map(|p| std::mem::transmute::<*mut c_void, U32Fn>(p)),
                    slot_id: get(ID_GPU_GET_BUS_SLOT_ID)
                        .map(|p| std::mem::transmute::<*mut c_void, U32Fn>(p)),
                    full_name: get(ID_GPU_GET_FULL_NAME)
                        .map(|p| std::mem::transmute::<*mut c_void, NameFn>(p)),
                    #[cfg(windows)]
                    i2c: get(ID_I2C_READ_EX).zip(get(ID_I2C_WRITE_EX)).map(|(r, w)| {
                        (
                            std::mem::transmute::<*mut c_void, I2cFn>(r),
                            std::mem::transmute::<*mut c_void, I2cFn>(w),
                        )
                    }),
                    _module: module,
                }
            }))
        }

        /// Whether the driver has the I²C functions ENE cards are reached through.
        #[cfg(windows)]
        pub(crate) fn has_i2c(&self) -> bool {
            self.i2c.is_some()
        }

        /// The NVAPI function with interface id `id`, if this driver has it. The
        /// caller casts it to the function's C signature.
        pub(crate) fn function(&self, id: u32) -> Option<*mut c_void> {
            // SAFETY: the query function of the loaded, initialised library.
            let p = unsafe { (self.query)(id) };
            (!p.is_null()).then_some(p)
        }

        /// The card's name as the driver gives it (`NvAPI_GPU_GetFullName`), such
        /// as "NVIDIA GeForce RTX 5090".
        pub(crate) fn full_name(&self, gpu: GpuHandle) -> Option<String> {
            let f = self.full_name?;
            let mut buf = [0u8; SHORT_STRING_MAX];
            // SAFETY: valid handle; room for an NvAPI_ShortString.
            let status = unsafe { f(gpu.0, buf.as_mut_ptr()) };
            if status != 0 {
                return None;
            }
            // NVAPI ends the name with a NUL; the last byte is cleared in case.
            buf[SHORT_STRING_MAX - 1] = 0;
            short_string(&buf)
        }

        /// Every physical GPU with its PCI ids and address, where NVAPI reports them.
        pub(crate) fn gpus(&self) -> Result<Vec<Gpu>, String> {
            let mut handles = [std::ptr::null_mut::<c_void>(); MAX_PHYSICAL_GPUS];
            let mut count = 0u32;
            // SAFETY: room for NVAPI_MAX_PHYSICAL_GPUS handles.
            let status = unsafe { (self.enum_gpus)(handles.as_mut_ptr(), &mut count) };
            if status != 0 {
                return Err(format!(
                    "NvAPI_EnumPhysicalGPUs failed ({status}): GPU lighting unavailable"
                ));
            }
            let count = (count as usize).min(MAX_PHYSICAL_GPUS);
            Ok(handles[..count]
                .iter()
                .enumerate()
                .map(|(index, &h)| {
                    let (mut dev, mut sub, mut rev, mut ext) = (0u32, 0u32, 0u32, 0u32);
                    // SAFETY: valid handle and out pointers.
                    let ok =
                        unsafe { (self.pci_ids)(h, &mut dev, &mut sub, &mut rev, &mut ext) } == 0;
                    let ids = ok.then_some(PciIds {
                        vendor: dev as u16,
                        device: (dev >> 16) as u16,
                        subsystem_vendor: sub as u16,
                        subsystem_device: (sub >> 16) as u16,
                    });
                    let value = |f: Option<U32Fn>| {
                        f.and_then(|f| {
                            let mut v = 0u32;
                            // SAFETY: valid handle and out pointer.
                            (unsafe { f(h, &mut v) } == 0).then_some(v)
                        })
                    };
                    let address = match (value(self.bus_id), value(self.slot_id)) {
                        (Some(bus), Some(slot)) => Some(PciAddress {
                            bus: bus as u8,
                            device: slot as u8,
                            function: 0,
                        }),
                        _ => None,
                    };
                    Gpu {
                        index,
                        handle: GpuHandle(h),
                        ids,
                        address,
                    }
                })
                .collect())
        }
    }

    #[cfg(windows)]
    mod module {
        use super::QueryFn;
        use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
        use windows_sys::Win32::System::LibraryLoader::{
            GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
        };

        /// `nvapi64.dll`, freed when dropped.
        pub(super) struct Module(HMODULE);

        impl Drop for Module {
            fn drop(&mut self) {
                // SAFETY: loaded by `open`, freed once.
                unsafe { FreeLibrary(self.0) };
            }
        }

        /// Loads `nvapi64.dll` from System32 and finds `nvapi_QueryInterface`.
        pub(super) fn open() -> Result<(Module, QueryFn), String> {
            let name: Vec<u16> = "nvapi64.dll".encode_utf16().chain(Some(0)).collect();
            // SAFETY: NUL-terminated name, looked up in System32 only.
            let handle = unsafe {
                LoadLibraryExW(
                    name.as_ptr(),
                    std::ptr::null_mut(),
                    LOAD_LIBRARY_SEARCH_SYSTEM32,
                )
            };
            if handle.is_null() {
                return Err(
                    "nvapi64.dll not found (is the NVIDIA driver installed?): GPU lighting unavailable"
                        .into(),
                );
            }
            let module = Module(handle);
            // SAFETY: NUL-terminated name; the module is loaded.
            let Some(query) =
                (unsafe { GetProcAddress(module.0, c"nvapi_QueryInterface".as_ptr().cast()) })
            else {
                return Err(
                    "nvapi64.dll has no nvapi_QueryInterface: GPU lighting unavailable".into(),
                );
            };
            // SAFETY: nvapi_QueryInterface takes an id and returns a function address.
            let query = unsafe {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, QueryFn>(query)
            };
            Ok((module, query))
        }
    }

    #[cfg(target_os = "linux")]
    mod module {
        use super::QueryFn;
        use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};

        /// `libnvidia-api.so.1`, closed when dropped.
        pub(super) struct Module {
            _library: Library,
        }

        /// Loads NVIDIA's library as felight's `nv_open` does (`libnvidia-api.so.1`,
        /// then `libnvidia-api.so`, `RTLD_NOW | RTLD_LOCAL`) and finds
        /// `nvapi_QueryInterface`.
        pub(super) fn open() -> Result<(Module, QueryFn), String> {
            let mut error = None;
            for name in ["libnvidia-api.so.1", "libnvidia-api.so"] {
                // SAFETY: NVIDIA's own library from the driver's install, looked up
                // the way the dynamic linker does; nothing else is loaded.
                let library = match unsafe { Library::open(Some(name), RTLD_NOW | RTLD_LOCAL) } {
                    Ok(library) => library,
                    Err(e) => {
                        error.get_or_insert_with(|| e.to_string());
                        continue;
                    }
                };
                // SAFETY: nvapi_QueryInterface takes an id and returns a function address.
                let query = match unsafe { library.get::<QueryFn>(b"nvapi_QueryInterface\0") } {
                    Ok(symbol) => *symbol,
                    Err(_) => {
                        return Err(format!(
                            "{name} has no nvapi_QueryInterface: NVIDIA lighting zones unavailable"
                        ));
                    }
                };
                return Ok((Module { _library: library }, query));
            }
            Err(format!(
                "libnvidia-api.so.1 could not be loaded ({}); it comes with NVIDIA's driver 525 \
                 and newer: NVIDIA lighting zones unavailable",
                error.unwrap_or_default()
            ))
        }
    }
}

/// A graphics card's I²C port through NVAPI on Windows.
#[cfg(windows)]
pub(crate) mod win {
    pub(crate) use super::library::{Api, GpuHandle};
    use super::*;
    use std::sync::Arc;

    /// `NVAPI_NO_IMPLEMENTATION`, for a driver without the I²C functions.
    const NO_IMPLEMENTATION: i32 = -3;

    /// One card's I²C port through NVAPI.
    pub(crate) struct Port {
        api: Arc<Api>,
        gpu: GpuHandle,
    }

    impl Port {
        pub(crate) fn new(api: Arc<Api>, gpu: GpuHandle) -> Self {
            Self { api, gpu }
        }
    }

    impl NvI2c for Port {
        fn read_ex(&mut self, info: &mut NvI2cInfoV3) -> i32 {
            let Some((read_ex, _)) = self.api.i2c else {
                return NO_IMPLEMENTATION;
            };
            let mut unknown = 0u32;
            // SAFETY: valid handle; `info` points at live buffers (see NvapiBus).
            unsafe { read_ex(self.gpu.raw(), info, &mut unknown) }
        }

        fn write_ex(&mut self, info: &mut NvI2cInfoV3) -> i32 {
            let Some((_, write_ex)) = self.api.i2c else {
                return NO_IMPLEMENTATION;
            };
            let mut unknown = 0u32;
            // SAFETY: as above.
            unsafe { write_ex(self.gpu.raw(), info, &mut unknown) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;
    use std::sync::{Arc, Mutex};

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn nv_i2c_info_v3_has_nvidias_64_bit_layout() {
        assert_eq!(size_of::<NvI2cInfoV3>(), 64);
        assert_eq!(NV_I2C_INFO_VER3, 0x0003_0040);
        assert_eq!(offset_of!(NvI2cInfoV3, version), 0);
        assert_eq!(offset_of!(NvI2cInfoV3, display_mask), 4);
        assert_eq!(offset_of!(NvI2cInfoV3, is_ddc_port), 8);
        assert_eq!(offset_of!(NvI2cInfoV3, i2c_dev_address), 9);
        assert_eq!(offset_of!(NvI2cInfoV3, i2c_reg_address), 16);
        assert_eq!(offset_of!(NvI2cInfoV3, reg_addr_size), 24);
        assert_eq!(offset_of!(NvI2cInfoV3, data), 32);
        assert_eq!(offset_of!(NvI2cInfoV3, size), 40);
        assert_eq!(offset_of!(NvI2cInfoV3, i2c_speed), 44);
        assert_eq!(offset_of!(NvI2cInfoV3, i2c_speed_khz), 48);
        assert_eq!(offset_of!(NvI2cInfoV3, port_id), 52);
        assert_eq!(offset_of!(NvI2cInfoV3, is_port_id_set), 56);
        assert_eq!(align_of::<NvI2cInfoV3>(), 8);
    }

    #[test]
    fn interface_ids_match_nvidias_table() {
        // From nvapi_interface.h.
        assert_eq!(ID_INITIALIZE, 0x0150e828);
        assert_eq!(ID_UNLOAD, 0xd22bdd7e);
        assert_eq!(ID_ENUM_PHYSICAL_GPUS, 0xe5ac921f);
        assert_eq!(ID_GPU_GET_PCI_IDENTIFIERS, 0x2ddfb66e);
        assert_eq!(ID_GPU_GET_BUS_ID, 0x1be0b8e5);
        assert_eq!(ID_GPU_GET_BUS_SLOT_ID, 0x2a0a350f);
        assert_eq!(ID_GPU_GET_FULL_NAME, 0xceee8e9f);
    }

    #[test]
    fn a_short_string_ends_at_its_nul() {
        let mut buf = [0u8; SHORT_STRING_MAX];
        buf[..24].copy_from_slice(b"NVIDIA GeForce RTX 5090 ");
        assert_eq!(
            short_string(&buf).as_deref(),
            Some("NVIDIA GeForce RTX 5090")
        );
        assert_eq!(short_string(&[0; SHORT_STRING_MAX]), None);
        assert_eq!(
            short_string(&[b'A'; SHORT_STRING_MAX]).map(|s| s.len()),
            Some(64)
        );
    }

    /// What one call handed to NVAPI, copied out of the raw pointers.
    #[derive(Clone, Debug, PartialEq)]
    struct Seen {
        read: bool,
        version: u32,
        address: u8,
        ddc: u8,
        port: u8,
        port_set: u32,
        speed: u32,
        speed_khz: u32,
        register: Option<Vec<u8>>,
        data: Vec<u8>,
    }

    #[derive(Clone, Default)]
    struct FakeNv {
        seen: Arc<Mutex<Vec<Seen>>>,
        answer: Vec<u8>,
        status: i32,
    }

    impl FakeNv {
        fn record(&mut self, read: bool, info: &mut NvI2cInfoV3) -> i32 {
            // SAFETY: NvapiBus keeps the buffers alive for the call.
            let (register, data) = unsafe {
                let register = (!info.i2c_reg_address.is_null()).then(|| {
                    std::slice::from_raw_parts(info.i2c_reg_address, info.reg_addr_size as usize)
                        .to_vec()
                });
                let data = std::slice::from_raw_parts_mut(info.data, info.size as usize);
                if read {
                    for (d, a) in data.iter_mut().zip(&self.answer) {
                        *d = *a;
                    }
                }
                (register, data.to_vec())
            };
            self.seen.lock().unwrap().push(Seen {
                read,
                version: info.version,
                address: info.i2c_dev_address,
                ddc: info.is_ddc_port,
                port: info.port_id,
                port_set: info.is_port_id_set,
                speed: info.i2c_speed,
                speed_khz: info.i2c_speed_khz,
                register,
                data,
            });
            self.status
        }
    }

    impl NvI2c for FakeNv {
        fn read_ex(&mut self, info: &mut NvI2cInfoV3) -> i32 {
            self.record(true, info)
        }
        fn write_ex(&mut self, info: &mut NvI2cInfoV3) -> i32 {
            self.record(false, info)
        }
    }

    fn seen(read: bool, register: Option<&[u8]>, data: &[u8]) -> Seen {
        Seen {
            read,
            version: NV_I2C_INFO_VER3,
            address: 0x67 << 1,
            ddc: 0,
            port: 1,
            port_set: 1,
            speed: 0xFFFF,
            speed_khz: 0,
            register: register.map(<[u8]>::to_vec),
            data: data.to_vec(),
        }
    }

    #[test]
    fn ene_transactions_become_the_right_nvapi_calls() {
        let fake = FakeNv {
            answer: vec![0x42, 0x24],
            ..Default::default()
        };
        let log = Arc::clone(&fake.seen);
        let mut bus = NvapiBus::new(fake, "NVAPI GPU 0");
        assert_eq!(bus.describe(), "NVAPI GPU 0");
        // Register pointer 0x8020: word 0x2080, low byte first => 0x80, 0x20.
        bus.execute(&Op::WriteWordData {
            addr: 0x67,
            cmd: 0x00,
            value: 0x2080,
        })
        .unwrap();
        bus.execute(&Op::WriteByteData {
            addr: 0x67,
            cmd: 0x01,
            value: 0x01,
        })
        .unwrap();
        assert_eq!(
            bus.execute(&Op::ReadByteData {
                addr: 0x67,
                cmd: 0x81
            })
            .unwrap(),
            Reply::Byte(0x42)
        );
        bus.execute(&Op::WriteBlockData {
            addr: 0x67,
            cmd: 0x03,
            data: vec![1, 2, 3],
        })
        .unwrap();
        assert_eq!(
            bus.execute(&Op::ReadByte { addr: 0x67 }).unwrap(),
            Reply::Byte(0x42)
        );
        assert_eq!(
            bus.execute(&Op::ReadWordData {
                addr: 0x67,
                cmd: 0x05
            })
            .unwrap(),
            Reply::Word(0x2442)
        );
        bus.execute(&Op::I2cWrite {
            addr: 0x67,
            data: vec![9, 8],
        })
        .unwrap();
        assert_eq!(
            bus.execute(&Op::I2cRead { addr: 0x67, len: 2 }).unwrap(),
            Reply::Block(vec![0x42, 0x24])
        );
        assert_eq!(
            *log.lock().unwrap(),
            vec![
                seen(false, Some(&[0x00]), &[0x80, 0x20]),
                seen(false, Some(&[0x01]), &[0x01]),
                seen(true, Some(&[0x81]), &[0x42]),
                seen(false, Some(&[0x03]), &[3, 1, 2, 3]),
                seen(true, None, &[0x42]),
                seen(true, Some(&[0x05]), &[0x42, 0x24]),
                seen(false, None, &[9, 8]),
                seen(true, None, &[0x42, 0x24]),
            ]
        );
    }

    /// ASUS's Power Detector+ chip: a one-byte register address, then 24 bytes,
    /// at 100 kHz like the Windows tools that read it.
    #[test]
    fn i2c_block_reads_become_register_reads() {
        let fake = FakeNv {
            answer: (1..=24).collect(),
            ..Default::default()
        };
        let log = Arc::clone(&fake.seen);
        let mut bus = NvapiBus::new(fake, "NVAPI GPU 0").with_speed(I2C_SPEED_100KHZ);
        assert_eq!(
            bus.execute(&Op::ReadI2cBlock {
                addr: 0x2B,
                cmd: 0x80,
                len: 24
            })
            .unwrap(),
            Reply::Block((1..=24).collect())
        );
        let calls = log.lock().unwrap();
        assert_eq!(
            *calls,
            vec![Seen {
                address: 0x2B << 1,
                speed_khz: I2C_SPEED_100KHZ,
                ..seen(true, Some(&[0x80]), &(1..=24).collect::<Vec<u8>>())
            }]
        );
    }

    #[test]
    fn failures_and_unsupported_operations() {
        let fake = FakeNv {
            status: -1,
            ..Default::default()
        };
        let log = Arc::clone(&fake.seen);
        let mut bus = NvapiBus::new(fake, "gpu");
        assert!(matches!(
            bus.execute(&Op::ReadByteData { addr: 0x67, cmd: 0x81 }),
            Err(DeviceError::Io(m)) if m.contains("-1")
        ));
        assert!(matches!(
            bus.execute(&Op::ReadBlockData {
                addr: 0x67,
                cmd: 0x00
            }),
            Err(DeviceError::Unsupported(_))
        ));
        assert_eq!(log.lock().unwrap().len(), 1);
        assert!(matches!(status_error(-6), DeviceError::Disconnected));
    }

    #[test]
    fn a_lost_card_says_why_through_the_shared_bus() {
        for (status, words) in [(-10, "handle invalidated"), (-6, "device not found")] {
            let fake = FakeNv { status, ..Default::default() };
            let port = crate::ports::Locked::new(NvapiBus::new(fake, "gpu"), &format!("test-lost{status}"));
            let bus = crate::bus::SharedBus::spawn(Box::new(port), &[0x67]).unwrap();
            assert_eq!(bus.lost_because(), None, "nothing lost yet");
            assert!(matches!(bus.read_byte_data(0x67, 0x81), Err(DeviceError::Disconnected)));
            let why = bus.lost_because().unwrap();
            assert!(why.contains(&format!("NVAPI status {status}")) && why.contains(words), "{why}");
            // Every handle of the bus knows it.
            assert_eq!(bus.restricted(&[0x67]).lost_because(), Some(why));
        }
        // Another failure is no loss.
        let fake = FakeNv { status: -1, ..Default::default() };
        let bus = crate::bus::SharedBus::spawn(Box::new(NvapiBus::new(fake, "gpu")), &[0x67]).unwrap();
        assert!(bus.read_byte_data(0x67, 0x81).is_err());
        assert_eq!(bus.lost_because(), None);
    }

    #[test]
    fn short_reads_are_errors() {
        let op = Op::ReadWordData { addr: 1, cmd: 2 };
        assert!(reply(&op, &[1]).is_err());
        assert!(reply(&Op::ReadByte { addr: 1 }, &[]).is_err());
        assert_eq!(
            reply(
                &Op::WriteByteData {
                    addr: 1,
                    cmd: 2,
                    value: 3
                },
                &[]
            )
            .unwrap(),
            Reply::Done
        );
    }
}
