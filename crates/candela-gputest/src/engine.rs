//! The load on the card: a Vulkan 1.1 device with one compute queue, the
//! shader's pipeline, a large memory buffer in video memory and a few result
//! buffers the CPU reads, with one command buffer and fence each so that
//! several dispatches can be queued (description 8.2).
//!
//! The queue is the first that also draws where there is one (on desktop cards
//! the main engine, the one games use), so the rendered load (`render.rs`) runs
//! on the same queue; the device gets the one optional feature the rendered
//! load needs (blending set per render target) and, on Vulkan 1.2 devices that
//! have them, the ray query extensions, only when the card offers them. What a
//! card can't run is said in [`Caps`]; the compute load runs regardless.
//!
//! Every wait is bounded ([`Gpu::wait`]): a dispatch that doesn't finish in time
//! is a hang, the lost-device result is a lost device, and either ends the
//! worker; a wait that hangs inside the driver anyway is the service's watchdog's
//! to end (description 7.4).

use crate::kernel::{self, Push};
use crate::logs::PciAddr;
use crate::matching::{self, CardIdentity, DeviceType, Matched, VkDevice};
use crate::power::{self, MODE_POWER};
use crate::shader;
use crate::vk::{self, Dispatchable, DeviceFns, Fns, Handle, Loader};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

/// Why a call failed.
#[derive(Clone, Debug, PartialEq)]
pub enum GpuError {
    /// The lost-device result: the card or its driver gave up.
    Lost(String),
    /// A wait ran out of time.
    Timeout,
    /// Anything else (out of memory, a refused call).
    Other(String),
}

impl std::fmt::Display for GpuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GpuError::Lost(w) => write!(f, "device lost ({w})"),
            GpuError::Timeout => f.write_str("timed out"),
            GpuError::Other(w) => f.write_str(w),
        }
    }
}

pub(crate) fn check(r: vk::Result, what: &str) -> Result<(), GpuError> {
    match r {
        vk::SUCCESS => Ok(()),
        vk::ERROR_DEVICE_LOST => Err(GpuError::Lost(what.into())),
        e => Err(GpuError::Other(format!("{what} failed (result {e})"))),
    }
}

/// An instance, destroyed when dropped.
pub struct Instance {
    _loader: Loader,
    handle: Dispatchable,
    fns: Fns,
}

impl Instance {
    pub fn open() -> Result<Self, String> {
        let loader = Loader::open()?;
        let (handle, fns) = loader.instance()?;
        Ok(Self { _loader: loader, handle, fns })
    }

    /// The physical devices with what Vulkan says about each.
    pub fn devices(&self) -> Result<Vec<(Dispatchable, VkDevice)>, String> {
        let mut n = 0u32;
        // SAFETY: count query on a live instance.
        let r = unsafe { (self.fns.enumerate_physical_devices)(self.handle, &mut n, null_mut()) };
        if r != vk::SUCCESS {
            return Err(format!("Vulkan didn't list its devices (result {r})"));
        }
        let mut list = vec![null_mut(); n as usize];
        // SAFETY: room for `n` handles.
        let r = unsafe { (self.fns.enumerate_physical_devices)(self.handle, &mut n, list.as_mut_ptr()) };
        if r < 0 {
            return Err(format!("Vulkan didn't list its devices (result {r})"));
        }
        list.truncate(n as usize);
        Ok(list.into_iter().enumerate().map(|(i, pd)| (pd, self.describe(pd, i))).collect())
    }

    fn extensions(&self, pd: Dispatchable) -> Vec<String> {
        let mut n = 0u32;
        // SAFETY: count query.
        if unsafe { (self.fns.enumerate_device_extensions)(pd, null(), &mut n, null_mut()) } != vk::SUCCESS {
            return Vec::new();
        }
        let mut list: Vec<vk::ExtensionProperties> =
            (0..n).map(|_| vk::ExtensionProperties { extensionName: [0; 256], specVersion: 0 }).collect();
        // SAFETY: room for `n`.
        let r = unsafe { (self.fns.enumerate_device_extensions)(pd, null(), &mut n, list.as_mut_ptr()) };
        if r < 0 {
            return Vec::new();
        }
        list.truncate(n as usize);
        list.iter().map(|e| vk::text(&e.extensionName)).collect()
    }

    fn properties(&self, pd: Dispatchable) -> vk::PhysicalDeviceProperties {
        // SAFETY: plain data, zero is a valid start.
        let mut p: vk::PhysicalDeviceProperties = unsafe { std::mem::zeroed() };
        // SAFETY: a live physical device; the struct has room to spare.
        unsafe { (self.fns.get_properties)(pd, &mut p) };
        p
    }

    fn describe(&self, pd: Dispatchable, index: usize) -> VkDevice {
        let ext = self.extensions(pd);
        let has = |name: &str| ext.iter().any(|e| e == name);
        let core = self.properties(pd);
        let api_12 = core.apiVersion >= (1 << 22) | (2 << 12);
        // SAFETY (all three): plain data, zero is a valid start.
        let mut id: vk::PhysicalDeviceIDProperties = unsafe { std::mem::zeroed() };
        id.sType = vk::ST_PHYSICAL_DEVICE_ID_PROPERTIES;
        let mut driver: vk::PhysicalDeviceDriverProperties = unsafe { std::mem::zeroed() };
        driver.sType = vk::ST_PHYSICAL_DEVICE_DRIVER_PROPERTIES;
        let mut pci: vk::PhysicalDevicePciBusInfoProperties = unsafe { std::mem::zeroed() };
        pci.sType = vk::ST_PHYSICAL_DEVICE_PCI_BUS_INFO_PROPERTIES;
        // The chain: only structures the device knows.
        let want_driver = api_12 || has(vk::EXT_DRIVER_PROPERTIES);
        let want_pci = has(vk::EXT_PCI_BUS_INFO);
        let mut next: *mut c_void = null_mut();
        if want_pci {
            pci.pNext = next;
            next = (&raw mut pci).cast();
        }
        if want_driver {
            driver.pNext = next;
            next = (&raw mut driver).cast();
        }
        id.pNext = next;
        // SAFETY: plain data, zero is a valid start.
        let mut p2: vk::PhysicalDeviceProperties2 = unsafe { std::mem::zeroed() };
        p2.sType = vk::ST_PHYSICAL_DEVICE_PROPERTIES_2;
        p2.pNext = (&raw mut id).cast();
        // SAFETY: a chain of structures that live until the call returns.
        unsafe { (self.fns.get_properties2)(pd, &mut p2) };
        VkDevice {
            index,
            name: vk::text(&core.deviceName),
            vendor_id: core.vendorID,
            device_id: core.deviceID,
            kind: DeviceType::from_vk(core.deviceType),
            api_version: vk::version_text(core.apiVersion),
            uuid: matching::hex(&id.deviceUUID),
            luid: (id.deviceLUIDValid != 0).then(|| matching::hex(&id.deviceLUID)),
            pci: want_pci.then_some(PciAddr {
                domain: pci.pciDomain,
                bus: pci.pciBus as u8,
                device: pci.pciDevice as u8,
                function: Some(pci.pciFunction as u8),
            }),
            driver_id: want_driver.then_some(driver.driverID),
            driver_name: want_driver.then(|| vk::text(&driver.driverName)),
            driver_info: want_driver.then(|| vk::text(&driver.driverInfo)),
            fault_ext: has(vk::EXT_DEVICE_FAULT),
            budget_ext: has(vk::EXT_MEMORY_BUDGET),
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: every child was destroyed first (Gpu's drop).
        unsafe { (self.fns.destroy_instance)(self.handle, null()) };
    }
}

/// Lists the Vulkan devices (reads only).
pub fn list() -> Result<Vec<VkDevice>, String> {
    Ok(Instance::open()?.devices()?.into_iter().map(|(_, d)| d).collect())
}

/// A buffer and its memory.
pub(crate) struct Buf {
    pub(crate) buffer: Handle,
    pub(crate) memory: Handle,
    pub(crate) size: u64,
    pub(crate) ptr: *mut u32,
}

impl Buf {
    pub(crate) const NONE: Buf = Buf { buffer: vk::NULL, memory: vk::NULL, size: 0, ptr: null_mut() };
}

/// What the card can run besides the compute load, or why not.
#[derive(Clone, Debug, PartialEq)]
pub struct Caps {
    /// The rendered load: a queue that draws and computes, and blending set per
    /// render target.
    pub raster: Result<(), String>,
    /// The ray-traced load: Vulkan 1.2, the acceleration structure and ray query
    /// extensions and their features, enabled on the device.
    pub rays: Result<(), String>,
}

/// One queued dispatch's place: its result buffer, command buffer and fence.
pub struct Slot {
    buf: Buf,
    set: Handle,
    cb: Dispatchable,
    fence: Handle,
    /// What runs there now, and when it was submitted.
    pub pending: Option<(Push, Instant)>,
}

/// The shaders a load brings: the stability test's, or the benchmark's own
/// (`bench.rs`), which stay as they are when the test's change.
#[derive(Clone, Debug)]
pub struct Shaders {
    /// The compute load: bindings and push constants as `shader.rs` has them.
    pub compute: Vec<u32>,
    /// The rendered scene's fragment shader: inputs, outputs and push constants
    /// as `scene_shader.rs` has them.
    pub fragment: Vec<u32>,
}

impl Default for Shaders {
    fn default() -> Self {
        Self { compute: shader::build(), fragment: crate::scene_shader::scene_fragment() }
    }
}

/// How big the load is.
#[derive(Clone, Copy, Debug)]
pub struct Size {
    /// Jobs a full dispatch has.
    pub capacity: u32,
    /// Most memory buffer bytes.
    pub max_memory: u64,
    pub slots: usize,
}

/// The card, ready to run the load.
pub struct Gpu {
    inst: Instance,
    device: Dispatchable,
    d: DeviceFns,
    queue: Dispatchable,
    pub info: VkDevice,
    pub matched: Matched,
    pub caps: Caps,
    pub(crate) shaders: Shaders,
    pub(crate) ray_fns: Option<vk::RayFns>,
    pub(crate) mem_props: vk::PhysicalDeviceMemoryProperties,
    /// The rendered and ray-traced loads, once set up (destroyed before the rest).
    pub(crate) frames: Option<crate::render::Frames>,
    shader: Handle,
    set_layout: Handle,
    layout: Handle,
    pipeline: Handle,
    /// The full-power load's programs, one per mix (`power.rs`), once set up:
    /// shader and pipeline.
    power: Vec<(Handle, Handle)>,
    /// Something in the memory buffer was written since the last barrier the
    /// full-power dispatches had: the next one waits for it.
    written: bool,
    descriptor_pool: Handle,
    pub(crate) command_pool: Handle,
    family: u32,
    mem: Buf,
    /// Words in the memory buffer (a power of two).
    pub mem_words: u32,
    pub capacity: u32,
    pub slots: Vec<Slot>,
    lost: bool,
}

// SAFETY: the worker uses the GPU from one thread at a time; the raw pointers
// are its own mapped memory.
unsafe impl Send for Gpu {}

impl Gpu {
    /// Opens the card that matches `card` (or the CPU device in CPU mode) and
    /// builds the load.
    pub fn open(card: &CardIdentity, cpu_mode: bool, size: Size) -> Result<Gpu, (bool, String)> {
        Self::open_with(card, cpu_mode, size, Shaders::default())
    }

    /// [`Gpu::open`] with these shaders.
    pub fn open_with(card: &CardIdentity, cpu_mode: bool, size: Size, shaders: Shaders) -> Result<Gpu, (bool, String)> {
        let inst = Instance::open().map_err(|e| (false, e))?;
        let devices = inst.devices().map_err(|e| (false, e))?;
        let infos: Vec<VkDevice> = devices.iter().map(|d| d.1.clone()).collect();
        let (index, matched) = matching::pick(card, &infos, cpu_mode).map_err(|e| (true, e))?;
        let (pd, info) = devices[index].clone();
        Self::build(inst, pd, info, matched, size, shaders).map_err(|e| (false, e.to_string()))
    }

}

impl Instance {
    /// The optional features: blending per render target, and whether the ray
    /// query extensions and their features are there (`want_rays`: the
    /// extensions are listed and the device is Vulkan 1.2 or newer).
    fn features(&self, pd: Dispatchable, want_rays: bool) -> (bool, bool) {
        let blank = || vk::FeatureWords { sType: 0, pNext: null_mut(), words: [0; 5] };
        let mut bda = vk::FeatureWords { sType: vk::ST_PHYSICAL_DEVICE_BUFFER_DEVICE_ADDRESS_FEATURES, ..blank() };
        let mut accel = vk::FeatureWords { sType: vk::ST_PHYSICAL_DEVICE_AS_FEATURES, ..blank() };
        let mut query = vk::FeatureWords { sType: vk::ST_PHYSICAL_DEVICE_RAY_QUERY_FEATURES, ..blank() };
        let mut f2 = vk::PhysicalDeviceFeatures2 {
            sType: vk::ST_PHYSICAL_DEVICE_FEATURES_2,
            pNext: null_mut(),
            features: vk::PhysicalDeviceFeatures { words: [0; 55] },
        };
        if want_rays {
            accel.pNext = (&raw mut query).cast();
            bda.pNext = (&raw mut accel).cast();
            f2.pNext = (&raw mut bda).cast();
        }
        // SAFETY: a chain of structures that live until the call returns, each
        // with room for its members.
        unsafe { (self.fns.get_features2)(pd, &mut f2) };
        let blend = f2.features.words[vk::PhysicalDeviceFeatures::INDEPENDENT_BLEND] != 0;
        let rays = want_rays && bda.words[0] != 0 && accel.words[0] != 0 && query.words[0] != 0;
        (blend, rays)
    }
}

impl Gpu {
    fn build(inst: Instance, pd: Dispatchable, info: VkDevice, matched: Matched, size: Size, shaders: Shaders) -> Result<Gpu, GpuError> {
        let f = inst.fns;
        // A queue family that computes, the first that also draws if there is
        // one (on most cards the main engine, the one games use).
        let mut n = 0u32;
        // SAFETY: count query.
        unsafe { (f.get_queue_families)(pd, &mut n, null_mut()) };
        let mut fams = vec![vk::QueueFamilyProperties { queueFlags: 0, queueCount: 0, timestampValidBits: 0, minImageTransferGranularity: [0; 3] }; n as usize];
        // SAFETY: room for `n`.
        unsafe { (f.get_queue_families)(pd, &mut n, fams.as_mut_ptr()) };
        let both = vk::QUEUE_COMPUTE | vk::QUEUE_GRAPHICS;
        let draws = fams.iter().position(|q| q.queueFlags & both == both && q.queueCount > 0);
        let family = draws
            .or_else(|| fams.iter().position(|q| q.queueFlags & vk::QUEUE_COMPUTE != 0 && q.queueCount > 0))
            .ok_or_else(|| GpuError::Other("the device has no compute queue".into()))? as u32;
        let props = inst.properties(pd);
        let ext = inst.extensions(pd);
        let has = |name: &str| ext.iter().any(|e| e == name);
        let api_12 = props.apiVersion >= vk::API_1_2;
        let listed = [vk::EXT_ACCELERATION_STRUCTURE, vk::EXT_RAY_QUERY, vk::EXT_DEFERRED_HOST_OPERATIONS].iter().all(|e| has(e));
        let (blend, rays) = inst.features(pd, api_12 && listed);
        let raster = match (draws.is_some(), blend) {
            (true, true) => Ok(()),
            (false, _) => Err("the card has no queue that both draws and computes".to_string()),
            (true, false) => Err("the card can't blend each render target its own way (independent blend)".to_string()),
        };
        let mut rays_why = if rays {
            Ok(())
        } else if !api_12 {
            Err(format!("ray queries need Vulkan 1.2; the card's driver offers {}", vk::version_text(props.apiVersion)))
        } else if !listed {
            Err("the card's driver offers no ray queries (VK_KHR_ray_query and VK_KHR_acceleration_structure)".to_string())
        } else {
            Err("the card's driver lists ray queries but doesn't offer their features".to_string())
        };
        let device = match Self::create_device(&inst, pd, family, raster.is_ok(), rays_why.is_ok()) {
            Ok(d) => d,
            // With the ray query extensions refused, once more without them.
            Err(GpuError::Other(e)) if rays_why.is_ok() => {
                rays_why = Err(format!("the device couldn't be created with ray queries ({e})"));
                Self::create_device(&inst, pd, family, raster.is_ok(), false)?
            }
            Err(e) => return Err(e),
        };
        // SAFETY: the device was just created from this instance.
        let d = match unsafe { DeviceFns::load(&f, device) } {
            Ok(d) => d,
            Err(e) => return Err(GpuError::Other(e)),
        };
        let ray_fns = match rays_why {
            // SAFETY: created with the ray query extensions on Vulkan 1.2.
            Ok(()) => match unsafe { vk::RayFns::load(&f, device) } {
                Ok(r) => Some(r),
                Err(e) => {
                    rays_why = Err(e);
                    None
                }
            },
            Err(_) => None,
        };
        // SAFETY: plain data.
        let mut mem_props: vk::PhysicalDeviceMemoryProperties = unsafe { std::mem::zeroed() };
        // SAFETY: a live physical device.
        unsafe { (f.get_memory_properties)(pd, &mut mem_props) };
        let mut queue: Dispatchable = null_mut();
        // SAFETY: family and index exist.
        unsafe { (d.get_device_queue)(device, family, 0, &mut queue) };

        let mut gpu = Gpu {
            inst,
            device,
            d,
            queue,
            info,
            matched,
            caps: Caps { raster, rays: rays_why },
            shaders,
            ray_fns,
            mem_props,
            frames: None,
            shader: vk::NULL,
            set_layout: vk::NULL,
            layout: vk::NULL,
            pipeline: vk::NULL,
            power: Vec::new(),
            written: true,
            descriptor_pool: vk::NULL,
            command_pool: vk::NULL,
            family,
            mem: Buf { buffer: vk::NULL, memory: vk::NULL, size: 0, ptr: null_mut() },
            mem_words: 0,
            capacity: size.capacity,
            slots: Vec::new(),
            lost: false,
        };
        gpu.setup(pd, size)?;
        Ok(gpu)
    }

    /// The logical device with one queue of `family`; blending per render
    /// target when `blend`; the ray query extensions and their features when
    /// `rays`.
    fn create_device(inst: &Instance, pd: Dispatchable, family: u32, blend: bool, rays: bool) -> Result<Dispatchable, GpuError> {
        let priority = 1.0f32;
        let queue_info = vk::DeviceQueueCreateInfo {
            sType: vk::ST_DEVICE_QUEUE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            queueFamilyIndex: family,
            queueCount: 1,
            pQueuePriorities: &priority,
        };
        let mut features = vk::PhysicalDeviceFeatures { words: [0; 55] };
        features.words[vk::PhysicalDeviceFeatures::INDEPENDENT_BLEND] = u32::from(blend);
        let on = |s_type: u32| vk::FeatureWords { sType: s_type, pNext: null_mut(), words: [1, 0, 0, 0, 0] };
        let mut bda = on(vk::ST_PHYSICAL_DEVICE_BUFFER_DEVICE_ADDRESS_FEATURES);
        let mut accel = on(vk::ST_PHYSICAL_DEVICE_AS_FEATURES);
        let mut query = on(vk::ST_PHYSICAL_DEVICE_RAY_QUERY_FEATURES);
        accel.pNext = (&raw mut query).cast();
        bda.pNext = (&raw mut accel).cast();
        let names = [c"VK_KHR_acceleration_structure", c"VK_KHR_ray_query", c"VK_KHR_deferred_host_operations"];
        let ptrs: Vec<*const std::ffi::c_char> = names.iter().map(|n| n.as_ptr()).collect();
        let device_info = vk::DeviceCreateInfo {
            sType: vk::ST_DEVICE_CREATE_INFO,
            pNext: if rays { (&raw const bda).cast() } else { null() },
            flags: 0,
            queueCreateInfoCount: 1,
            pQueueCreateInfos: &queue_info,
            enabledLayerCount: 0,
            ppEnabledLayerNames: null(),
            enabledExtensionCount: if rays { ptrs.len() as u32 } else { 0 },
            ppEnabledExtensionNames: if rays { ptrs.as_ptr() } else { null() },
            pEnabledFeatures: (&raw const features).cast(),
        };
        let mut device: Dispatchable = null_mut();
        // SAFETY: valid create info; every structure it points to lives until
        // the call returns.
        check(unsafe { (inst.fns.create_device)(pd, &device_info, null(), &mut device) }, "creating the device")?;
        Ok(device)
    }

    pub(crate) fn device(&self) -> Dispatchable {
        self.device
    }

    pub(crate) fn fns(&self) -> &DeviceFns {
        &self.d
    }

    pub(crate) fn queue(&self) -> Dispatchable {
        self.queue
    }

    pub(crate) fn mark_lost(&mut self) {
        self.lost = true;
    }

    /// Memory types and the size the memory buffer may have.
    fn memory_plan(&self, pd: Dispatchable, max_memory: u64) -> (vk::PhysicalDeviceMemoryProperties, u64) {
        let f = &self.inst.fns;
        // SAFETY: plain data.
        let mut budget: vk::PhysicalDeviceMemoryBudgetProperties = unsafe { std::mem::zeroed() };
        budget.sType = vk::ST_PHYSICAL_DEVICE_MEMORY_BUDGET_PROPERTIES;
        // SAFETY: plain data.
        let mut props2: vk::PhysicalDeviceMemoryProperties2 = unsafe { std::mem::zeroed() };
        props2.sType = vk::ST_PHYSICAL_DEVICE_MEMORY_PROPERTIES_2;
        if self.info.budget_ext {
            props2.pNext = (&raw mut budget).cast();
        }
        // SAFETY: a chain that lives until the call returns.
        unsafe { (f.get_memory_properties2)(pd, &mut props2) };
        let props = props2.memoryProperties;
        // The largest device-local heap.
        let heap = (0..props.memoryHeapCount as usize)
            .filter(|&i| props.memoryHeaps[i].flags & 1 != 0)
            .max_by_key(|&i| props.memoryHeaps[i].size)
            .unwrap_or(0);
        let size = props.memoryHeaps[heap].size;
        // A sixth of the memory (B's cap), and what the budget leaves free with
        // 400 MiB to spare (F's), and at most `max_memory`.
        let mut bytes = (size / 6).min(max_memory);
        if self.info.budget_ext && budget.heapBudget[heap] > 0 {
            let free = budget.heapBudget[heap].saturating_sub(budget.heapUsage[heap]).saturating_sub(400 << 20);
            bytes = bytes.min(free);
        }
        (props, bytes)
    }

    pub(crate) fn find_type(props: &vk::PhysicalDeviceMemoryProperties, bits: u32, want: &[u32]) -> Option<u32> {
        for &flags in want {
            for i in 0..props.memoryTypeCount {
                if bits & (1 << i) != 0 && props.memoryTypes[i as usize].propertyFlags & flags == flags {
                    return Some(i);
                }
            }
        }
        None
    }

    fn buffer(&self, props: &vk::PhysicalDeviceMemoryProperties, bytes: u64, host: bool) -> Result<Buf, GpuError> {
        self.buffer_for(props, bytes, vk::BUFFER_USAGE_STORAGE, host, false)
    }

    /// A buffer of `usage` in device memory, or (`host`) in memory the CPU
    /// maps; `address`: its device address is asked for (acceleration
    /// structures and their inputs).
    pub(crate) fn buffer_for(&self, props: &vk::PhysicalDeviceMemoryProperties, bytes: u64, usage: u32, host: bool, address: bool) -> Result<Buf, GpuError> {
        let info = vk::BufferCreateInfo {
            sType: vk::ST_BUFFER_CREATE_INFO,
            pNext: null(),
            flags: 0,
            size: bytes,
            usage,
            sharingMode: 0,
            queueFamilyIndexCount: 0,
            pQueueFamilyIndices: null(),
        };
        let mut buffer = vk::NULL;
        // SAFETY: valid create info on a live device.
        check(unsafe { (self.d.create_buffer)(self.device, &info, null(), &mut buffer) }, "creating a buffer")?;
        let mut req = vk::MemoryRequirements::default();
        // SAFETY: the buffer was just created.
        unsafe { (self.d.get_buffer_memory_requirements)(self.device, buffer, &mut req) };
        let want: &[u32] = if host {
            // Readable by the CPU and cached, else at least readable.
            &[vk::MEMORY_HOST_VISIBLE | vk::MEMORY_HOST_COHERENT | vk::MEMORY_HOST_CACHED, vk::MEMORY_HOST_VISIBLE | vk::MEMORY_HOST_COHERENT]
        } else {
            &[vk::MEMORY_DEVICE_LOCAL]
        };
        let Some(kind) = Self::find_type(props, req.memoryTypeBits, want) else {
            // SAFETY: not bound yet.
            unsafe { (self.d.destroy_buffer)(self.device, buffer, null()) };
            return Err(GpuError::Other("no suitable memory type".into()));
        };
        let flags = vk::MemoryAllocateFlagsInfo { sType: vk::ST_MEMORY_ALLOCATE_FLAGS_INFO, pNext: null(), flags: vk::MEMORY_ALLOCATE_DEVICE_ADDRESS, deviceMask: 0 };
        let alloc = vk::MemoryAllocateInfo {
            sType: vk::ST_MEMORY_ALLOCATE_INFO,
            pNext: if address { (&raw const flags).cast() } else { null() },
            allocationSize: req.size,
            memoryTypeIndex: kind,
        };
        let mut memory = vk::NULL;
        // SAFETY: valid allocate info.
        if let Err(e) = check(unsafe { (self.d.allocate_memory)(self.device, &alloc, null(), &mut memory) }, "allocating memory") {
            // SAFETY: not bound.
            unsafe { (self.d.destroy_buffer)(self.device, buffer, null()) };
            return Err(e);
        }
        let mut buf = Buf { buffer, memory, size: bytes, ptr: null_mut() };
        // SAFETY: fresh buffer and memory of the right size and type.
        let bound = check(unsafe { (self.d.bind_buffer_memory)(self.device, buffer, memory, 0) }, "binding memory");
        let mapped = bound.and_then(|()| {
            if !host {
                return Ok(());
            }
            let mut p: *mut c_void = null_mut();
            // SAFETY: host-visible memory, mapped whole.
            check(unsafe { (self.d.map_memory)(self.device, memory, 0, vk::WHOLE_SIZE, 0, &mut p) }, "mapping memory")?;
            buf.ptr = p.cast();
            Ok(())
        });
        if let Err(e) = mapped {
            self.free(&buf);
            return Err(e);
        }
        Ok(buf)
    }

    pub(crate) fn free(&self, b: &Buf) {
        // SAFETY: the buffer and memory are this device's, no longer in use.
        unsafe {
            if !b.ptr.is_null() {
                (self.d.unmap_memory)(self.device, b.memory);
            }
            if b.buffer != vk::NULL {
                (self.d.destroy_buffer)(self.device, b.buffer, null());
            }
            if b.memory != vk::NULL {
                (self.d.free_memory)(self.device, b.memory, null());
            }
        }
    }

    fn setup(&mut self, pd: Dispatchable, size: Size) -> Result<(), GpuError> {
        let props = self.inst.properties(pd);
        // The largest storage buffer the shader may see; implausible values (the
        // structure read wrong) fall back to Vulkan's guaranteed minimum.
        let mut max_range = u64::from(props.limit(vk::LIMIT_MAX_STORAGE_BUFFER_RANGE));
        let push_max = props.limit(vk::LIMIT_MAX_PUSH_CONSTANTS_SIZE);
        if !(128..=65_536).contains(&push_max) || max_range < (1 << 27) {
            max_range = 1 << 27;
        }
        let (mem_props, mut bytes) = self.memory_plan(pd, size.max_memory);
        bytes = bytes.min(max_range).max(1 << 20);
        // A power of two of words.
        let mut words = 1u64 << (63 - (bytes / 4).leading_zeros());
        // Smaller until the allocation works.
        let mem = loop {
            match self.buffer(&mem_props, words * 4, false) {
                Ok(b) => break b,
                Err(GpuError::Lost(w)) => return Err(GpuError::Lost(w)),
                Err(_) if words > (1 << 18) => words /= 2,
                Err(e) => return Err(e),
            }
        };
        self.mem = mem;
        self.mem_words = words as u32;

        let out_bytes = (kernel::out_words(self.capacity) * 4) as u64;
        let mut bufs = Vec::new();
        for _ in 0..size.slots {
            bufs.push(self.buffer(&mem_props, out_bytes, true)?);
        }

        let bindings = [0u32, 1].map(|b| vk::DescriptorSetLayoutBinding {
            binding: b,
            descriptorType: vk::DESCRIPTOR_STORAGE_BUFFER,
            descriptorCount: 1,
            stageFlags: vk::STAGE_COMPUTE,
            pImmutableSamplers: null(),
        });
        let dsl = vk::DescriptorSetLayoutCreateInfo {
            sType: vk::ST_DESCRIPTOR_SET_LAYOUT_CREATE_INFO,
            pNext: null(),
            flags: 0,
            bindingCount: 2,
            pBindings: bindings.as_ptr(),
        };
        // SAFETY: valid create info.
        check(unsafe { (self.d.create_descriptor_set_layout)(self.device, &dsl, null(), &mut self.set_layout) }, "creating the set layout")?;
        let range = vk::PushConstantRange { stageFlags: vk::STAGE_COMPUTE, offset: 0, size: Push::SIZE };
        let pl = vk::PipelineLayoutCreateInfo {
            sType: vk::ST_PIPELINE_LAYOUT_CREATE_INFO,
            pNext: null(),
            flags: 0,
            setLayoutCount: 1,
            pSetLayouts: &self.set_layout,
            pushConstantRangeCount: 1,
            pPushConstantRanges: &range,
        };
        // SAFETY: valid create info.
        check(unsafe { (self.d.create_pipeline_layout)(self.device, &pl, null(), &mut self.layout) }, "creating the pipeline layout")?;
        (self.shader, self.pipeline) = self.program(&self.shaders.compute)?;
        let pool_size = vk::DescriptorPoolSize { kind: vk::DESCRIPTOR_STORAGE_BUFFER, descriptorCount: 2 * size.slots as u32 };
        let dp = vk::DescriptorPoolCreateInfo {
            sType: vk::ST_DESCRIPTOR_POOL_CREATE_INFO,
            pNext: null(),
            flags: 0,
            maxSets: size.slots as u32,
            poolSizeCount: 1,
            pPoolSizes: &pool_size,
        };
        // SAFETY: valid create info.
        check(unsafe { (self.d.create_descriptor_pool)(self.device, &dp, null(), &mut self.descriptor_pool) }, "creating the descriptor pool")?;
        let cpi = vk::CommandPoolCreateInfo {
            sType: vk::ST_COMMAND_POOL_CREATE_INFO,
            pNext: null(),
            flags: vk::COMMAND_POOL_RESET_BUFFER,
            queueFamilyIndex: self.family,
        };
        // SAFETY: valid create info.
        check(unsafe { (self.d.create_command_pool)(self.device, &cpi, null(), &mut self.command_pool) }, "creating the command pool")?;

        for buf in bufs {
            let mut set = vk::NULL;
            let alloc = vk::DescriptorSetAllocateInfo {
                sType: vk::ST_DESCRIPTOR_SET_ALLOCATE_INFO,
                pNext: null(),
                descriptorPool: self.descriptor_pool,
                descriptorSetCount: 1,
                pSetLayouts: &self.set_layout,
            };
            // SAFETY: the pool has room for one set per slot.
            check(unsafe { (self.d.allocate_descriptor_sets)(self.device, &alloc, &mut set) }, "allocating a descriptor set")?;
            let infos = [
                vk::DescriptorBufferInfo { buffer: buf.buffer, offset: 0, range: buf.size },
                vk::DescriptorBufferInfo { buffer: self.mem.buffer, offset: 0, range: self.mem.size },
            ];
            let writes: Vec<vk::WriteDescriptorSet> = (0..2)
                .map(|i| vk::WriteDescriptorSet {
                    sType: vk::ST_WRITE_DESCRIPTOR_SET,
                    pNext: null(),
                    dstSet: set,
                    dstBinding: i as u32,
                    dstArrayElement: 0,
                    descriptorCount: 1,
                    descriptorType: vk::DESCRIPTOR_STORAGE_BUFFER,
                    pImageInfo: null(),
                    pBufferInfo: &infos[i],
                    pTexelBufferView: null(),
                })
                .collect();
            // SAFETY: two valid writes into a fresh set.
            unsafe { (self.d.update_descriptor_sets)(self.device, 2, writes.as_ptr(), 0, null()) };
            let cba = vk::CommandBufferAllocateInfo {
                sType: vk::ST_COMMAND_BUFFER_ALLOCATE_INFO,
                pNext: null(),
                commandPool: self.command_pool,
                level: 0,
                commandBufferCount: 1,
            };
            let mut cb: Dispatchable = null_mut();
            // SAFETY: valid allocate info.
            check(unsafe { (self.d.allocate_command_buffers)(self.device, &cba, &mut cb) }, "allocating a command buffer")?;
            let fi = vk::FenceCreateInfo { sType: vk::ST_FENCE_CREATE_INFO, pNext: null(), flags: 0 };
            let mut fence = vk::NULL;
            // SAFETY: valid create info.
            check(unsafe { (self.d.create_fence)(self.device, &fi, null(), &mut fence) }, "creating a fence")?;
            self.slots.push(Slot { buf, set, cb, fence, pending: None });
        }
        Ok(())
    }

    /// A compute pipeline running `code` (SPIR-V words of `shader.rs`) with the
    /// load's layout: its shader and itself.
    fn program(&self, code: &[u32]) -> Result<(Handle, Handle), GpuError> {
        let module_info = vk::ShaderModuleCreateInfo {
            sType: vk::ST_SHADER_MODULE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            codeSize: code.len() * 4,
            pCode: code.as_ptr(),
        };
        let mut shader = vk::NULL;
        // SAFETY: valid SPIR-V words (shader.rs).
        check(unsafe { (self.d.create_shader_module)(self.device, &module_info, null(), &mut shader) }, "creating the shader")?;
        let entry = std::ffi::CString::new(shader::ENTRY).unwrap_or_default();
        let cp = vk::ComputePipelineCreateInfo {
            sType: vk::ST_COMPUTE_PIPELINE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            stage: vk::PipelineShaderStageCreateInfo {
                sType: vk::ST_PIPELINE_SHADER_STAGE_CREATE_INFO,
                pNext: null(),
                flags: 0,
                stage: vk::STAGE_COMPUTE,
                module: shader,
                pName: entry.as_ptr(),
                pSpecializationInfo: null(),
            },
            layout: self.layout,
            basePipelineHandle: vk::NULL,
            basePipelineIndex: -1,
        };
        let mut pipeline = vk::NULL;
        // SAFETY: valid create info.
        let built = check(
            unsafe { (self.d.create_compute_pipelines)(self.device, vk::NULL, 1, &cp, null(), &mut pipeline) },
            "building the compute pipeline",
        );
        if let Err(e) = built {
            // SAFETY: just created, in no pipeline.
            unsafe { (self.d.destroy_shader_module)(self.device, shader, null()) };
            return Err(e);
        }
        Ok((shader, pipeline))
    }

    /// Builds the full-power load's programs (`power.rs`).
    pub fn open_power(&mut self) -> Result<(), GpuError> {
        for mix in power::MIXES {
            let p = self.program(&shader::build_power(mix))?;
            self.power.push(p);
        }
        Ok(())
    }

    /// The memory buffer's size, bytes.
    pub fn memory_bytes(&self) -> u64 {
        self.mem.size
    }

    /// Slot `i`'s result buffer, as the CPU sees it.
    pub fn words(&self, i: usize) -> &[u32] {
        let s = &self.slots[i];
        // SAFETY: mapped, coherent, `size` bytes; the GPU isn't writing it (the
        // caller waited for its fence).
        unsafe { std::slice::from_raw_parts(s.buf.ptr, (s.buf.size / 4) as usize) }
    }

    /// Slot `i`'s result buffer, to clear the counters before a verify dispatch.
    pub fn words_mut(&mut self, i: usize) -> &mut [u32] {
        let s = &self.slots[i];
        // SAFETY: as `words`; nothing on the GPU uses this slot now.
        unsafe { std::slice::from_raw_parts_mut(s.buf.ptr, (s.buf.size / 4) as usize) }
    }

    /// Records and submits one dispatch of `push` in slot `i` (which must be free).
    pub fn submit(&mut self, i: usize, push: Push) -> Result<(), GpuError> {
        if self.lost {
            return Err(GpuError::Lost("earlier".into()));
        }
        let (pipeline, full_power) = match push.mode.checked_sub(MODE_POWER) {
            Some(mix) => {
                let p = self.power.get(mix as usize).ok_or_else(|| GpuError::Other("no such full-power mix".into()))?;
                (p.1, true)
            }
            None => (self.pipeline, false),
        };
        let groups = match push.mode {
            _ if full_power => kernel::compute_groups(push.jobs),
            kernel::MODE_COMPUTE => kernel::compute_groups(push.jobs),
            _ => push.threads.div_ceil(kernel::GROUP),
        }
        .max(1);
        let (cb, set, fence) = (self.slots[i].cb, self.slots[i].set, self.slots[i].fence);
        let d = self.d;
        let begin = vk::CommandBufferBeginInfo {
            sType: vk::ST_COMMAND_BUFFER_BEGIN_INFO,
            pNext: null(),
            flags: vk::COMMAND_BUFFER_ONE_TIME,
            pInheritanceInfo: null(),
        };
        // Earlier dispatches' writes (memory fills) before this one's reads.
        let before = vk::MemoryBarrier {
            sType: vk::ST_MEMORY_BARRIER,
            pNext: null(),
            srcAccessMask: vk::ACCESS_SHADER_WRITE,
            dstAccessMask: vk::ACCESS_SHADER_READ | vk::ACCESS_SHADER_WRITE,
        };
        // This one's results before the CPU reads them.
        let after = vk::MemoryBarrier {
            sType: vk::ST_MEMORY_BARRIER,
            pNext: null(),
            srcAccessMask: vk::ACCESS_SHADER_WRITE,
            dstAccessMask: vk::ACCESS_HOST_READ,
        };
        // Full-power dispatches write only their own results: they may overlap, so
        // the card never runs dry between them. The first after anything else waits.
        let wait = !full_power || self.written;
        self.written = !full_power;
        let words = push.words();
        let r = (|| -> Result<(), GpuError> {
            // SAFETY: a command buffer of this device, not in use (its fence was
            // waited for); every struct lives until its call returns.
            unsafe {
                check((d.reset_command_buffer)(cb, 0), "resetting a command buffer")?;
                check((d.begin_command_buffer)(cb, &begin), "recording")?;
                if wait {
                    (d.cmd_pipeline_barrier)(cb, vk::PIPELINE_STAGE_COMPUTE, vk::PIPELINE_STAGE_COMPUTE, 0, 1, &before, 0, null(), 0, null());
                }
                (d.cmd_bind_pipeline)(cb, vk::BIND_POINT_COMPUTE, pipeline);
                (d.cmd_bind_descriptor_sets)(cb, vk::BIND_POINT_COMPUTE, self.layout, 0, 1, &set, 0, null());
                (d.cmd_push_constants)(cb, self.layout, vk::STAGE_COMPUTE, 0, Push::SIZE, words.as_ptr().cast());
                (d.cmd_dispatch)(cb, groups, 1, 1);
                (d.cmd_pipeline_barrier)(cb, vk::PIPELINE_STAGE_COMPUTE, vk::PIPELINE_STAGE_HOST, 0, 1, &after, 0, null(), 0, null());
                check((d.end_command_buffer)(cb), "recording")?;
                check((d.reset_fences)(self.device, 1, &fence), "resetting a fence")?;
                let submit = vk::SubmitInfo {
                    sType: vk::ST_SUBMIT_INFO,
                    pNext: null(),
                    waitSemaphoreCount: 0,
                    pWaitSemaphores: null(),
                    pWaitDstStageMask: null(),
                    commandBufferCount: 1,
                    pCommandBuffers: &cb,
                    signalSemaphoreCount: 0,
                    pSignalSemaphores: null(),
                };
                check((d.queue_submit)(self.queue, 1, &submit, fence), "submitting")
            }
        })();
        if let Err(GpuError::Lost(_)) = &r {
            self.lost = true;
        }
        r?;
        self.slots[i].pending = Some((push, Instant::now()));
        Ok(())
    }

    /// Waits at most `timeout` for slot `i`'s dispatch; its time since submission
    /// when done. On [`GpuError::Timeout`] it stays pending.
    pub fn wait(&mut self, i: usize, timeout: Duration) -> Result<(Push, Duration), GpuError> {
        let Some((push, at)) = self.slots[i].pending else {
            return Err(GpuError::Other("nothing to wait for".into()));
        };
        let fence = self.slots[i].fence;
        // SAFETY: a fence of this device; the wait is bounded.
        let r = unsafe { (self.d.wait_for_fences)(self.device, 1, &fence, 1, timeout.as_nanos().min(u128::from(u64::MAX)) as u64) };
        match r {
            vk::SUCCESS => {
                self.slots[i].pending = None;
                Ok((push, at.elapsed()))
            }
            vk::TIMEOUT => Err(GpuError::Timeout),
            vk::ERROR_DEVICE_LOST => {
                self.lost = true;
                Err(GpuError::Lost("waiting for a dispatch".into()))
            }
            e => Err(GpuError::Other(format!("waiting failed (result {e})"))),
        }
    }

    /// The slot that was submitted first among those running.
    pub fn oldest(&self) -> Option<usize> {
        (0..self.slots.len()).filter(|&i| self.slots[i].pending.is_some()).min_by_key(|&i| self.slots[i].pending.map(|p| p.1))
    }

    /// A slot with nothing running.
    pub fn free_slot(&self) -> Option<usize> {
        (0..self.slots.len()).find(|&i| self.slots[i].pending.is_none())
    }

    pub fn is_lost(&self) -> bool {
        self.lost
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        let d = self.d;
        // SAFETY: this device's objects, destroyed once, children before the
        // device (description 7.4: even after a loss).
        unsafe {
            if !self.lost {
                let _ = (d.device_wait_idle)(self.device);
            }
            if let Some(f) = self.frames.take() {
                f.destroy(self);
            }
            for s in std::mem::take(&mut self.slots) {
                (d.destroy_fence)(self.device, s.fence, null());
                self.free(&s.buf);
            }
            let mem = std::mem::replace(&mut self.mem, Buf { buffer: vk::NULL, memory: vk::NULL, size: 0, ptr: null_mut() });
            self.free(&mem);
            if self.command_pool != vk::NULL {
                (d.destroy_command_pool)(self.device, self.command_pool, null());
            }
            if self.descriptor_pool != vk::NULL {
                (d.destroy_descriptor_pool)(self.device, self.descriptor_pool, null());
            }
            for (shader, pipeline) in std::mem::take(&mut self.power) {
                (d.destroy_pipeline)(self.device, pipeline, null());
                (d.destroy_shader_module)(self.device, shader, null());
            }
            if self.pipeline != vk::NULL {
                (d.destroy_pipeline)(self.device, self.pipeline, null());
            }
            if self.layout != vk::NULL {
                (d.destroy_pipeline_layout)(self.device, self.layout, null());
            }
            if self.set_layout != vk::NULL {
                (d.destroy_descriptor_set_layout)(self.device, self.set_layout, null());
            }
            if self.shader != vk::NULL {
                (d.destroy_shader_module)(self.device, self.shader, null());
            }
            (d.destroy_device)(self.device, null());
        }
    }
}
