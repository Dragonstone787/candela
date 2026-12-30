//! The Vulkan calls the load makes, and nothing else: the loader is opened at
//! run time (`libvulkan.so.1`, `vulkan-1.dll` from System32), and every function
//! is looked up by name through it, only if its name is in [`ALLOWED`]. Candela
//! has no link-time Vulkan dependency, so it starts and works without a Vulkan
//! driver.
//!
//! Every call here reads the device or runs Candela's own work on it
//! (description section 6: compute; and, the owner's addition to 9.3, an
//! offscreen rendered scene and ray queries through acceleration structures,
//! with no window, swapchain or display); none changes a clock, a voltage, a
//! power limit, a fan or any other state of the card, and none of them can:
//! Vulkan has no such call. The device fault extension (fault details after a
//! loss) isn't used yet.
//!
//! The structures are the Vulkan API's, written out with only the members used
//! here; a structure the driver fills (the physical device properties) gets more
//! room than it needs, and only its first members are read.

#![allow(non_snake_case, clippy::upper_case_acronyms)]

use std::ffi::{CStr, c_char, c_void};

/// Every Vulkan function the load may call.
pub const ALLOWED: &[&str] = &[
    // The loader and instance.
    "vkGetInstanceProcAddr",
    "vkCreateInstance",
    "vkDestroyInstance",
    // Reading the devices (description 4.3, 6).
    "vkEnumeratePhysicalDevices",
    "vkGetPhysicalDeviceProperties",
    "vkGetPhysicalDeviceProperties2",
    "vkGetPhysicalDeviceQueueFamilyProperties",
    "vkGetPhysicalDeviceMemoryProperties",
    "vkGetPhysicalDeviceMemoryProperties2",
    "vkEnumerateDeviceExtensionProperties",
    // The logical device and its queue.
    "vkCreateDevice",
    "vkGetDeviceProcAddr",
    "vkDestroyDevice",
    "vkGetDeviceQueue",
    "vkDeviceWaitIdle",
    // Buffers and their memory.
    "vkCreateBuffer",
    "vkDestroyBuffer",
    "vkGetBufferMemoryRequirements",
    "vkAllocateMemory",
    "vkFreeMemory",
    "vkBindBufferMemory",
    "vkMapMemory",
    "vkUnmapMemory",
    // The compute pipeline.
    "vkCreateShaderModule",
    "vkDestroyShaderModule",
    "vkCreateDescriptorSetLayout",
    "vkDestroyDescriptorSetLayout",
    "vkCreatePipelineLayout",
    "vkDestroyPipelineLayout",
    "vkCreateComputePipelines",
    "vkDestroyPipeline",
    "vkCreateDescriptorPool",
    "vkDestroyDescriptorPool",
    "vkAllocateDescriptorSets",
    "vkUpdateDescriptorSets",
    // Recording and running the dispatches, with bounded waits.
    "vkCreateCommandPool",
    "vkDestroyCommandPool",
    "vkAllocateCommandBuffers",
    "vkBeginCommandBuffer",
    "vkEndCommandBuffer",
    "vkResetCommandBuffer",
    "vkCmdBindPipeline",
    "vkCmdBindDescriptorSets",
    "vkCmdPushConstants",
    "vkCmdDispatch",
    "vkCmdPipelineBarrier",
    "vkCreateFence",
    "vkDestroyFence",
    "vkResetFences",
    "vkWaitForFences",
    "vkQueueSubmit",
    // The rendered load (offscreen: images, a render pass, graphics pipelines).
    "vkGetPhysicalDeviceFeatures2",
    "vkCreateImage",
    "vkDestroyImage",
    "vkGetImageMemoryRequirements",
    "vkBindImageMemory",
    "vkCreateImageView",
    "vkDestroyImageView",
    "vkCreateSampler",
    "vkDestroySampler",
    "vkCreateRenderPass",
    "vkDestroyRenderPass",
    "vkCreateFramebuffer",
    "vkDestroyFramebuffer",
    "vkCreateGraphicsPipelines",
    "vkCmdBeginRenderPass",
    "vkCmdEndRenderPass",
    "vkCmdBindVertexBuffers",
    "vkCmdDraw",
    "vkCmdCopyBuffer",
    "vkCmdCopyBufferToImage",
    "vkCmdCopyImageToBuffer",
    // The ray-traced load (where the card has ray queries).
    "vkGetBufferDeviceAddress",
    "vkCreateAccelerationStructureKHR",
    "vkDestroyAccelerationStructureKHR",
    "vkGetAccelerationStructureBuildSizesKHR",
    "vkGetAccelerationStructureDeviceAddressKHR",
    "vkCmdBuildAccelerationStructuresKHR",
];

pub type Result = i32;
pub const SUCCESS: Result = 0;
pub const TIMEOUT: Result = 2;
pub const ERROR_DEVICE_LOST: Result = -4;

/// A dispatchable handle (instance, physical device, device, queue, command buffer).
pub type Dispatchable = *mut c_void;
/// A non-dispatchable handle.
pub type Handle = u64;
pub const NULL: Handle = 0;

pub const API_1_1: u32 = (1 << 22) | (1 << 12);
/// The instance asks for 1.2: ray queries need its buffer device addresses
/// (used only on devices of 1.2 or newer; 1.1 devices run as before).
pub const API_1_2: u32 = (1 << 22) | (2 << 12);

// Structure types.
pub const ST_APPLICATION_INFO: u32 = 0;
pub const ST_INSTANCE_CREATE_INFO: u32 = 1;
pub const ST_DEVICE_QUEUE_CREATE_INFO: u32 = 2;
pub const ST_DEVICE_CREATE_INFO: u32 = 3;
pub const ST_SUBMIT_INFO: u32 = 4;
pub const ST_MEMORY_ALLOCATE_INFO: u32 = 5;
pub const ST_FENCE_CREATE_INFO: u32 = 8;
pub const ST_BUFFER_CREATE_INFO: u32 = 12;
pub const ST_SHADER_MODULE_CREATE_INFO: u32 = 16;
pub const ST_PIPELINE_SHADER_STAGE_CREATE_INFO: u32 = 18;
pub const ST_COMPUTE_PIPELINE_CREATE_INFO: u32 = 29;
pub const ST_PIPELINE_LAYOUT_CREATE_INFO: u32 = 30;
pub const ST_DESCRIPTOR_SET_LAYOUT_CREATE_INFO: u32 = 32;
pub const ST_DESCRIPTOR_POOL_CREATE_INFO: u32 = 33;
pub const ST_DESCRIPTOR_SET_ALLOCATE_INFO: u32 = 34;
pub const ST_WRITE_DESCRIPTOR_SET: u32 = 35;
pub const ST_COMMAND_POOL_CREATE_INFO: u32 = 39;
pub const ST_COMMAND_BUFFER_ALLOCATE_INFO: u32 = 40;
pub const ST_COMMAND_BUFFER_BEGIN_INFO: u32 = 42;
pub const ST_MEMORY_BARRIER: u32 = 46;
pub const ST_IMAGE_CREATE_INFO: u32 = 14;
pub const ST_IMAGE_VIEW_CREATE_INFO: u32 = 15;
pub const ST_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO: u32 = 19;
pub const ST_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO: u32 = 20;
pub const ST_PIPELINE_VIEWPORT_STATE_CREATE_INFO: u32 = 22;
pub const ST_PIPELINE_RASTERIZATION_STATE_CREATE_INFO: u32 = 23;
pub const ST_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO: u32 = 24;
pub const ST_PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO: u32 = 25;
pub const ST_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO: u32 = 26;
pub const ST_GRAPHICS_PIPELINE_CREATE_INFO: u32 = 28;
pub const ST_SAMPLER_CREATE_INFO: u32 = 31;
pub const ST_FRAMEBUFFER_CREATE_INFO: u32 = 37;
pub const ST_RENDER_PASS_CREATE_INFO: u32 = 38;
pub const ST_RENDER_PASS_BEGIN_INFO: u32 = 43;
pub const ST_IMAGE_MEMORY_BARRIER: u32 = 45;
pub const ST_PHYSICAL_DEVICE_FEATURES_2: u32 = 1_000_059_000;
pub const ST_MEMORY_ALLOCATE_FLAGS_INFO: u32 = 1_000_060_000;
pub const ST_BUFFER_DEVICE_ADDRESS_INFO: u32 = 1_000_244_001;
pub const ST_PHYSICAL_DEVICE_BUFFER_DEVICE_ADDRESS_FEATURES: u32 = 1_000_257_000;
pub const ST_AS_BUILD_GEOMETRY_INFO: u32 = 1_000_150_000;
pub const ST_AS_DEVICE_ADDRESS_INFO: u32 = 1_000_150_002;
pub const ST_AS_GEOMETRY_INSTANCES_DATA: u32 = 1_000_150_004;
pub const ST_AS_GEOMETRY_TRIANGLES_DATA: u32 = 1_000_150_005;
pub const ST_AS_GEOMETRY: u32 = 1_000_150_006;
pub const ST_WRITE_DESCRIPTOR_SET_AS: u32 = 1_000_150_007;
pub const ST_PHYSICAL_DEVICE_AS_FEATURES: u32 = 1_000_150_013;
pub const ST_AS_CREATE_INFO: u32 = 1_000_150_017;
pub const ST_AS_BUILD_SIZES_INFO: u32 = 1_000_150_020;
pub const ST_PHYSICAL_DEVICE_RAY_QUERY_FEATURES: u32 = 1_000_348_013;
pub const ST_PHYSICAL_DEVICE_PROPERTIES_2: u32 = 1_000_059_001;
pub const ST_PHYSICAL_DEVICE_MEMORY_PROPERTIES_2: u32 = 1_000_059_006;
pub const ST_PHYSICAL_DEVICE_ID_PROPERTIES: u32 = 1_000_071_004;
pub const ST_PHYSICAL_DEVICE_DRIVER_PROPERTIES: u32 = 1_000_196_000;
pub const ST_PHYSICAL_DEVICE_PCI_BUS_INFO_PROPERTIES: u32 = 1_000_212_000;
pub const ST_PHYSICAL_DEVICE_MEMORY_BUDGET_PROPERTIES: u32 = 1_000_237_000;

pub const QUEUE_GRAPHICS: u32 = 0x1;
pub const QUEUE_COMPUTE: u32 = 0x2;
pub const MEMORY_DEVICE_LOCAL: u32 = 0x1;
pub const MEMORY_HOST_VISIBLE: u32 = 0x2;
pub const MEMORY_HOST_COHERENT: u32 = 0x4;
pub const MEMORY_HOST_CACHED: u32 = 0x8;
pub const BUFFER_USAGE_STORAGE: u32 = 0x20;
pub const DESCRIPTOR_STORAGE_BUFFER: u32 = 7;
pub const STAGE_COMPUTE: u32 = 0x20;
pub const BIND_POINT_COMPUTE: u32 = 1;
pub const COMMAND_POOL_RESET_BUFFER: u32 = 0x2;
pub const COMMAND_BUFFER_ONE_TIME: u32 = 0x1;
pub const ACCESS_SHADER_READ: u32 = 0x20;
pub const ACCESS_SHADER_WRITE: u32 = 0x40;
pub const ACCESS_HOST_READ: u32 = 0x2000;
pub const ACCESS_HOST_WRITE: u32 = 0x4000;
pub const PIPELINE_STAGE_COMPUTE: u32 = 0x800;
pub const PIPELINE_STAGE_HOST: u32 = 0x4000;
pub const WHOLE_SIZE: u64 = !0;
// The rendered and ray-traced loads.
pub const BUFFER_USAGE_TRANSFER_SRC: u32 = 0x1;
pub const BUFFER_USAGE_TRANSFER_DST: u32 = 0x2;
pub const BUFFER_USAGE_VERTEX: u32 = 0x80;
pub const BUFFER_USAGE_DEVICE_ADDRESS: u32 = 0x2_0000;
pub const BUFFER_USAGE_AS_BUILD_INPUT: u32 = 0x8_0000;
pub const BUFFER_USAGE_AS_STORAGE: u32 = 0x10_0000;
pub const MEMORY_ALLOCATE_DEVICE_ADDRESS: u32 = 0x2;
pub const IMAGE_USAGE_TRANSFER_SRC: u32 = 0x1;
pub const IMAGE_USAGE_TRANSFER_DST: u32 = 0x2;
pub const IMAGE_USAGE_SAMPLED: u32 = 0x4;
pub const IMAGE_USAGE_COLOR_ATTACHMENT: u32 = 0x10;
pub const IMAGE_USAGE_DEPTH_ATTACHMENT: u32 = 0x20;
pub const FORMAT_RGBA8_UNORM: u32 = 37;
pub const FORMAT_R32_UINT: u32 = 98;
pub const FORMAT_RGB32_SFLOAT: u32 = 106;
pub const FORMAT_RGBA32_SFLOAT: u32 = 109;
pub const FORMAT_D16_UNORM: u32 = 124;
pub const IMAGE_TYPE_2D: u32 = 1;
pub const IMAGE_VIEW_TYPE_2D: u32 = 1;
pub const ASPECT_COLOR: u32 = 0x1;
pub const ASPECT_DEPTH: u32 = 0x2;
pub const LAYOUT_UNDEFINED: u32 = 0;
pub const LAYOUT_COLOR_ATTACHMENT: u32 = 2;
pub const LAYOUT_DEPTH_ATTACHMENT: u32 = 3;
pub const LAYOUT_SHADER_READ: u32 = 5;
pub const LAYOUT_TRANSFER_SRC: u32 = 6;
pub const LAYOUT_TRANSFER_DST: u32 = 7;
pub const DESCRIPTOR_COMBINED_IMAGE_SAMPLER: u32 = 1;
pub const DESCRIPTOR_ACCELERATION_STRUCTURE: u32 = 1_000_150_000;
pub const STAGE_VERTEX: u32 = 0x1;
pub const STAGE_FRAGMENT: u32 = 0x10;
pub const BIND_POINT_GRAPHICS: u32 = 0;
pub const PIPELINE_STAGE_TOP: u32 = 0x1;
pub const PIPELINE_STAGE_EARLY_FRAGMENT_TESTS: u32 = 0x100;
pub const PIPELINE_STAGE_LATE_FRAGMENT_TESTS: u32 = 0x200;
pub const PIPELINE_STAGE_COLOR_OUTPUT: u32 = 0x400;
pub const PIPELINE_STAGE_TRANSFER: u32 = 0x1000;
pub const PIPELINE_STAGE_ALL_COMMANDS: u32 = 0x1_0000;
pub const PIPELINE_STAGE_AS_BUILD: u32 = 0x0200_0000;
pub const ACCESS_COLOR_WRITE: u32 = 0x100;
pub const ACCESS_DEPTH_READ: u32 = 0x200;
pub const ACCESS_DEPTH_WRITE: u32 = 0x400;
pub const ACCESS_TRANSFER_READ: u32 = 0x800;
pub const ACCESS_TRANSFER_WRITE: u32 = 0x1000;
pub const ACCESS_MEMORY_READ: u32 = 0x8000;
pub const ACCESS_MEMORY_WRITE: u32 = 0x1_0000;
pub const ACCESS_AS_READ: u32 = 0x20_0000;
pub const ACCESS_AS_WRITE: u32 = 0x40_0000;
pub const SUBPASS_EXTERNAL: u32 = !0;
pub const LOAD_OP_CLEAR: u32 = 1;
pub const LOAD_OP_DONT_CARE: u32 = 2;
pub const STORE_OP_STORE: u32 = 0;
pub const STORE_OP_DONT_CARE: u32 = 1;
pub const SAMPLES_1: u32 = 0x1;
pub const FILTER_LINEAR: u32 = 1;
pub const MIPMAP_LINEAR: u32 = 1;
pub const ADDRESS_REPEAT: u32 = 0;
pub const TOPOLOGY_TRIANGLE_LIST: u32 = 3;
pub const COMPARE_LESS: u32 = 1;
pub const BLEND_SRC_ALPHA: u32 = 6;
pub const BLEND_ONE_MINUS_SRC_ALPHA: u32 = 7;
pub const BLEND_ONE: u32 = 1;
pub const COLOR_RGBA: u32 = 0xF;
pub const AS_TYPE_TOP: u32 = 0;
pub const AS_TYPE_BOTTOM: u32 = 1;
pub const GEOMETRY_TRIANGLES: u32 = 0;
pub const GEOMETRY_INSTANCES: u32 = 2;
pub const GEOMETRY_OPAQUE: u32 = 0x1;
pub const BUILD_PREFER_FAST_TRACE: u32 = 0x2;
pub const BUILD_TYPE_DEVICE: u32 = 1;
pub const INDEX_TYPE_NONE: u32 = 1_000_165_000;
pub const INSTANCE_CULL_DISABLE: u32 = 0x1;
pub const INSTANCE_FORCE_OPAQUE: u32 = 0x4;
/// Every acceleration structure scratch offset alignment a device may ask for
/// (the Vulkan limit's largest allowed value).
pub const AS_SCRATCH_ALIGN: u64 = 256;

pub const EXT_PCI_BUS_INFO: &str = "VK_EXT_pci_bus_info";
pub const EXT_MEMORY_BUDGET: &str = "VK_EXT_memory_budget";
pub const EXT_DEVICE_FAULT: &str = "VK_EXT_device_fault";
pub const EXT_DRIVER_PROPERTIES: &str = "VK_KHR_driver_properties";
pub const EXT_ACCELERATION_STRUCTURE: &str = "VK_KHR_acceleration_structure";
pub const EXT_RAY_QUERY: &str = "VK_KHR_ray_query";
pub const EXT_DEFERRED_HOST_OPERATIONS: &str = "VK_KHR_deferred_host_operations";

#[repr(C)]
pub struct ApplicationInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub pApplicationName: *const c_char,
    pub applicationVersion: u32,
    pub pEngineName: *const c_char,
    pub engineVersion: u32,
    pub apiVersion: u32,
}

#[repr(C)]
pub struct InstanceCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub pApplicationInfo: *const ApplicationInfo,
    pub enabledLayerCount: u32,
    pub ppEnabledLayerNames: *const *const c_char,
    pub enabledExtensionCount: u32,
    pub ppEnabledExtensionNames: *const *const c_char,
}

/// The physical device's properties: the members read, then room for the rest
/// (the limits and sparse properties, 528 bytes in Vulkan 1.1; 1 KiB given).
#[repr(C)]
pub struct PhysicalDeviceProperties {
    pub apiVersion: u32,
    pub driverVersion: u32,
    pub vendorID: u32,
    pub deviceID: u32,
    pub deviceType: u32,
    pub deviceName: [c_char; 256],
    pub pipelineCacheUUID: [u8; 16],
    /// The limits start here (aligned to 8): see [`limit`].
    pub rest: [u64; 128],
}

impl PhysicalDeviceProperties {
    /// The 32-bit limit at `offset` bytes into the limits structure.
    pub fn limit(&self, offset: usize) -> u32 {
        // `rest` starts at byte 296, where the limits do.
        // SAFETY: plain bytes of an owned array, read within its length.
        let bytes: &[u8] = unsafe { std::slice::from_raw_parts(self.rest.as_ptr().cast::<u8>(), self.rest.len() * 8) };
        u32::from_ne_bytes([bytes[offset], bytes[offset + 1], bytes[offset + 2], bytes[offset + 3]])
    }
}

/// Offsets into the limits.
pub const LIMIT_MAX_STORAGE_BUFFER_RANGE: usize = 28;
pub const LIMIT_MAX_PUSH_CONSTANTS_SIZE: usize = 32;

#[repr(C)]
pub struct PhysicalDeviceProperties2 {
    pub sType: u32,
    pub pNext: *mut c_void,
    pub properties: PhysicalDeviceProperties,
}

#[repr(C)]
pub struct PhysicalDeviceIDProperties {
    pub sType: u32,
    pub pNext: *mut c_void,
    pub deviceUUID: [u8; 16],
    pub driverUUID: [u8; 16],
    pub deviceLUID: [u8; 8],
    pub deviceNodeMask: u32,
    pub deviceLUIDValid: u32,
}

#[repr(C)]
pub struct PhysicalDeviceDriverProperties {
    pub sType: u32,
    pub pNext: *mut c_void,
    pub driverID: u32,
    pub driverName: [c_char; 256],
    pub driverInfo: [c_char; 256],
    pub conformanceVersion: [u8; 4],
}

#[repr(C)]
pub struct PhysicalDevicePciBusInfoProperties {
    pub sType: u32,
    pub pNext: *mut c_void,
    pub pciDomain: u32,
    pub pciBus: u32,
    pub pciDevice: u32,
    pub pciFunction: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct QueueFamilyProperties {
    pub queueFlags: u32,
    pub queueCount: u32,
    pub timestampValidBits: u32,
    pub minImageTransferGranularity: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MemoryType {
    pub propertyFlags: u32,
    pub heapIndex: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MemoryHeap {
    pub size: u64,
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PhysicalDeviceMemoryProperties {
    pub memoryTypeCount: u32,
    pub memoryTypes: [MemoryType; 32],
    pub memoryHeapCount: u32,
    pub memoryHeaps: [MemoryHeap; 16],
}

#[repr(C)]
pub struct PhysicalDeviceMemoryProperties2 {
    pub sType: u32,
    pub pNext: *mut c_void,
    pub memoryProperties: PhysicalDeviceMemoryProperties,
}

#[repr(C)]
pub struct PhysicalDeviceMemoryBudgetProperties {
    pub sType: u32,
    pub pNext: *mut c_void,
    pub heapBudget: [u64; 16],
    pub heapUsage: [u64; 16],
}

#[repr(C)]
pub struct ExtensionProperties {
    pub extensionName: [c_char; 256],
    pub specVersion: u32,
}

#[repr(C)]
pub struct DeviceQueueCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub queueFamilyIndex: u32,
    pub queueCount: u32,
    pub pQueuePriorities: *const f32,
}

#[repr(C)]
pub struct DeviceCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub queueCreateInfoCount: u32,
    pub pQueueCreateInfos: *const DeviceQueueCreateInfo,
    pub enabledLayerCount: u32,
    pub ppEnabledLayerNames: *const *const c_char,
    pub enabledExtensionCount: u32,
    pub ppEnabledExtensionNames: *const *const c_char,
    pub pEnabledFeatures: *const c_void,
}

#[repr(C)]
pub struct BufferCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub size: u64,
    pub usage: u32,
    pub sharingMode: u32,
    pub queueFamilyIndexCount: u32,
    pub pQueueFamilyIndices: *const u32,
}

#[repr(C)]
#[derive(Default)]
pub struct MemoryRequirements {
    pub size: u64,
    pub alignment: u64,
    pub memoryTypeBits: u32,
}

#[repr(C)]
pub struct MemoryAllocateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub allocationSize: u64,
    pub memoryTypeIndex: u32,
}

#[repr(C)]
pub struct ShaderModuleCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub codeSize: usize,
    pub pCode: *const u32,
}

#[repr(C)]
pub struct DescriptorSetLayoutBinding {
    pub binding: u32,
    pub descriptorType: u32,
    pub descriptorCount: u32,
    pub stageFlags: u32,
    pub pImmutableSamplers: *const c_void,
}

#[repr(C)]
pub struct DescriptorSetLayoutCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub bindingCount: u32,
    pub pBindings: *const DescriptorSetLayoutBinding,
}

#[repr(C)]
pub struct PushConstantRange {
    pub stageFlags: u32,
    pub offset: u32,
    pub size: u32,
}

#[repr(C)]
pub struct PipelineLayoutCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub setLayoutCount: u32,
    pub pSetLayouts: *const Handle,
    pub pushConstantRangeCount: u32,
    pub pPushConstantRanges: *const PushConstantRange,
}

#[repr(C)]
pub struct PipelineShaderStageCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub stage: u32,
    pub module: Handle,
    pub pName: *const c_char,
    pub pSpecializationInfo: *const c_void,
}

#[repr(C)]
pub struct ComputePipelineCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub stage: PipelineShaderStageCreateInfo,
    pub layout: Handle,
    pub basePipelineHandle: Handle,
    pub basePipelineIndex: i32,
}

#[repr(C)]
pub struct DescriptorPoolSize {
    pub kind: u32,
    pub descriptorCount: u32,
}

#[repr(C)]
pub struct DescriptorPoolCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub maxSets: u32,
    pub poolSizeCount: u32,
    pub pPoolSizes: *const DescriptorPoolSize,
}

#[repr(C)]
pub struct DescriptorSetAllocateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub descriptorPool: Handle,
    pub descriptorSetCount: u32,
    pub pSetLayouts: *const Handle,
}

#[repr(C)]
pub struct DescriptorBufferInfo {
    pub buffer: Handle,
    pub offset: u64,
    pub range: u64,
}

#[repr(C)]
pub struct WriteDescriptorSet {
    pub sType: u32,
    pub pNext: *const c_void,
    pub dstSet: Handle,
    pub dstBinding: u32,
    pub dstArrayElement: u32,
    pub descriptorCount: u32,
    pub descriptorType: u32,
    pub pImageInfo: *const c_void,
    pub pBufferInfo: *const DescriptorBufferInfo,
    pub pTexelBufferView: *const Handle,
}

#[repr(C)]
pub struct CommandPoolCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub queueFamilyIndex: u32,
}

#[repr(C)]
pub struct CommandBufferAllocateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub commandPool: Handle,
    pub level: u32,
    pub commandBufferCount: u32,
}

#[repr(C)]
pub struct CommandBufferBeginInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub pInheritanceInfo: *const c_void,
}

#[repr(C)]
pub struct MemoryBarrier {
    pub sType: u32,
    pub pNext: *const c_void,
    pub srcAccessMask: u32,
    pub dstAccessMask: u32,
}

#[repr(C)]
pub struct FenceCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
}

#[repr(C)]
pub struct SubmitInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub waitSemaphoreCount: u32,
    pub pWaitSemaphores: *const Handle,
    pub pWaitDstStageMask: *const u32,
    pub commandBufferCount: u32,
    pub pCommandBuffers: *const Dispatchable,
    pub signalSemaphoreCount: u32,
    pub pSignalSemaphores: *const Handle,
}

/// The core features (the first members: the rest are read as plain words).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PhysicalDeviceFeatures {
    pub words: [u32; 55],
}

impl PhysicalDeviceFeatures {
    /// `independentBlend`: blending set per render target.
    pub const INDEPENDENT_BLEND: usize = 3;
}

#[repr(C)]
pub struct PhysicalDeviceFeatures2 {
    pub sType: u32,
    pub pNext: *mut c_void,
    pub features: PhysicalDeviceFeatures,
}

/// A feature structure of one or a few booleans (buffer device address,
/// acceleration structure, ray query): its type, the chain, then the words.
#[repr(C)]
pub struct FeatureWords {
    pub sType: u32,
    pub pNext: *mut c_void,
    pub words: [u32; 5],
}

#[repr(C)]
pub struct MemoryAllocateFlagsInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub deviceMask: u32,
}

#[repr(C)]
pub struct ImageCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub imageType: u32,
    pub format: u32,
    pub extent: [u32; 3],
    pub mipLevels: u32,
    pub arrayLayers: u32,
    pub samples: u32,
    pub tiling: u32,
    pub usage: u32,
    pub sharingMode: u32,
    pub queueFamilyIndexCount: u32,
    pub pQueueFamilyIndices: *const u32,
    pub initialLayout: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SubresourceRange {
    pub aspectMask: u32,
    pub baseMipLevel: u32,
    pub levelCount: u32,
    pub baseArrayLayer: u32,
    pub layerCount: u32,
}

#[repr(C)]
pub struct ImageViewCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub image: Handle,
    pub viewType: u32,
    pub format: u32,
    pub components: [u32; 4],
    pub subresourceRange: SubresourceRange,
}

#[repr(C)]
pub struct SamplerCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub magFilter: u32,
    pub minFilter: u32,
    pub mipmapMode: u32,
    pub addressModeU: u32,
    pub addressModeV: u32,
    pub addressModeW: u32,
    pub mipLodBias: f32,
    pub anisotropyEnable: u32,
    pub maxAnisotropy: f32,
    pub compareEnable: u32,
    pub compareOp: u32,
    pub minLod: f32,
    pub maxLod: f32,
    pub borderColor: u32,
    pub unnormalizedCoordinates: u32,
}

#[repr(C)]
pub struct DescriptorImageInfo {
    pub sampler: Handle,
    pub imageView: Handle,
    pub imageLayout: u32,
}

#[repr(C)]
pub struct AttachmentDescription {
    pub flags: u32,
    pub format: u32,
    pub samples: u32,
    pub loadOp: u32,
    pub storeOp: u32,
    pub stencilLoadOp: u32,
    pub stencilStoreOp: u32,
    pub initialLayout: u32,
    pub finalLayout: u32,
}

#[repr(C)]
pub struct AttachmentReference {
    pub attachment: u32,
    pub layout: u32,
}

#[repr(C)]
pub struct SubpassDescription {
    pub flags: u32,
    pub pipelineBindPoint: u32,
    pub inputAttachmentCount: u32,
    pub pInputAttachments: *const AttachmentReference,
    pub colorAttachmentCount: u32,
    pub pColorAttachments: *const AttachmentReference,
    pub pResolveAttachments: *const AttachmentReference,
    pub pDepthStencilAttachment: *const AttachmentReference,
    pub preserveAttachmentCount: u32,
    pub pPreserveAttachments: *const u32,
}

#[repr(C)]
pub struct SubpassDependency {
    pub srcSubpass: u32,
    pub dstSubpass: u32,
    pub srcStageMask: u32,
    pub dstStageMask: u32,
    pub srcAccessMask: u32,
    pub dstAccessMask: u32,
    pub dependencyFlags: u32,
}

#[repr(C)]
pub struct RenderPassCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub attachmentCount: u32,
    pub pAttachments: *const AttachmentDescription,
    pub subpassCount: u32,
    pub pSubpasses: *const SubpassDescription,
    pub dependencyCount: u32,
    pub pDependencies: *const SubpassDependency,
}

#[repr(C)]
pub struct FramebufferCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub renderPass: Handle,
    pub attachmentCount: u32,
    pub pAttachments: *const Handle,
    pub width: u32,
    pub height: u32,
    pub layers: u32,
}

#[repr(C)]
pub struct VertexInputBindingDescription {
    pub binding: u32,
    pub stride: u32,
    pub inputRate: u32,
}

#[repr(C)]
pub struct VertexInputAttributeDescription {
    pub location: u32,
    pub binding: u32,
    pub format: u32,
    pub offset: u32,
}

#[repr(C)]
pub struct PipelineVertexInputStateCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub vertexBindingDescriptionCount: u32,
    pub pVertexBindingDescriptions: *const VertexInputBindingDescription,
    pub vertexAttributeDescriptionCount: u32,
    pub pVertexAttributeDescriptions: *const VertexInputAttributeDescription,
}

#[repr(C)]
pub struct PipelineInputAssemblyStateCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub topology: u32,
    pub primitiveRestartEnable: u32,
}

#[repr(C)]
pub struct Viewport {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub minDepth: f32,
    pub maxDepth: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rect2D {
    pub offset: [i32; 2],
    pub extent: [u32; 2],
}

#[repr(C)]
pub struct PipelineViewportStateCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub viewportCount: u32,
    pub pViewports: *const Viewport,
    pub scissorCount: u32,
    pub pScissors: *const Rect2D,
}

#[repr(C)]
pub struct PipelineRasterizationStateCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub depthClampEnable: u32,
    pub rasterizerDiscardEnable: u32,
    pub polygonMode: u32,
    pub cullMode: u32,
    pub frontFace: u32,
    pub depthBiasEnable: u32,
    pub depthBiasConstantFactor: f32,
    pub depthBiasClamp: f32,
    pub depthBiasSlopeFactor: f32,
    pub lineWidth: f32,
}

#[repr(C)]
pub struct PipelineMultisampleStateCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub rasterizationSamples: u32,
    pub sampleShadingEnable: u32,
    pub minSampleShading: f32,
    pub pSampleMask: *const u32,
    pub alphaToCoverageEnable: u32,
    pub alphaToOneEnable: u32,
}

#[repr(C)]
pub struct PipelineDepthStencilStateCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub depthTestEnable: u32,
    pub depthWriteEnable: u32,
    pub depthCompareOp: u32,
    pub depthBoundsTestEnable: u32,
    pub stencilTestEnable: u32,
    /// The front and back stencil states (seven words each), unused.
    pub stencil: [u32; 14],
    pub minDepthBounds: f32,
    pub maxDepthBounds: f32,
}

#[repr(C)]
pub struct PipelineColorBlendAttachmentState {
    pub blendEnable: u32,
    pub srcColorBlendFactor: u32,
    pub dstColorBlendFactor: u32,
    pub colorBlendOp: u32,
    pub srcAlphaBlendFactor: u32,
    pub dstAlphaBlendFactor: u32,
    pub alphaBlendOp: u32,
    pub colorWriteMask: u32,
}

#[repr(C)]
pub struct PipelineColorBlendStateCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub logicOpEnable: u32,
    pub logicOp: u32,
    pub attachmentCount: u32,
    pub pAttachments: *const PipelineColorBlendAttachmentState,
    pub blendConstants: [f32; 4],
}

#[repr(C)]
pub struct GraphicsPipelineCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub stageCount: u32,
    pub pStages: *const PipelineShaderStageCreateInfo,
    pub pVertexInputState: *const PipelineVertexInputStateCreateInfo,
    pub pInputAssemblyState: *const PipelineInputAssemblyStateCreateInfo,
    pub pTessellationState: *const c_void,
    pub pViewportState: *const PipelineViewportStateCreateInfo,
    pub pRasterizationState: *const PipelineRasterizationStateCreateInfo,
    pub pMultisampleState: *const PipelineMultisampleStateCreateInfo,
    pub pDepthStencilState: *const PipelineDepthStencilStateCreateInfo,
    pub pColorBlendState: *const PipelineColorBlendStateCreateInfo,
    pub pDynamicState: *const c_void,
    pub layout: Handle,
    pub renderPass: Handle,
    pub subpass: u32,
    pub basePipelineHandle: Handle,
    pub basePipelineIndex: i32,
}

/// A clear value: four words (a colour as floats or integers, or depth and stencil).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ClearValue {
    pub words: [u32; 4],
}

#[repr(C)]
pub struct RenderPassBeginInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub renderPass: Handle,
    pub framebuffer: Handle,
    pub renderArea: Rect2D,
    pub clearValueCount: u32,
    pub pClearValues: *const ClearValue,
}

#[repr(C)]
pub struct BufferCopy {
    pub srcOffset: u64,
    pub dstOffset: u64,
    pub size: u64,
}

#[repr(C)]
pub struct BufferImageCopy {
    pub bufferOffset: u64,
    pub bufferRowLength: u32,
    pub bufferImageHeight: u32,
    /// Aspect mask, mip level, first array layer, layer count.
    pub imageSubresource: [u32; 4],
    pub imageOffset: [i32; 3],
    pub imageExtent: [u32; 3],
}

#[repr(C)]
pub struct ImageMemoryBarrier {
    pub sType: u32,
    pub pNext: *const c_void,
    pub srcAccessMask: u32,
    pub dstAccessMask: u32,
    pub oldLayout: u32,
    pub newLayout: u32,
    pub srcQueueFamilyIndex: u32,
    pub dstQueueFamilyIndex: u32,
    pub image: Handle,
    pub subresourceRange: SubresourceRange,
}

#[repr(C)]
pub struct BufferDeviceAddressInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub buffer: Handle,
}

/// Triangle geometry for a bottom-level acceleration structure.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AsTrianglesData {
    pub sType: u32,
    pub pNext: *const c_void,
    pub vertexFormat: u32,
    pub vertexData: u64,
    pub vertexStride: u64,
    pub maxVertex: u32,
    pub indexType: u32,
    pub indexData: u64,
    pub transformData: u64,
}

/// Instance geometry for a top-level acceleration structure (padded to the
/// geometry union's size, the triangles' 64 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AsInstancesData {
    pub sType: u32,
    pub pNext: *const c_void,
    pub arrayOfPointers: u32,
    pub data: u64,
    pub _pad: [u64; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union AsGeometryData {
    pub triangles: AsTrianglesData,
    pub instances: AsInstancesData,
}

#[repr(C)]
pub struct AsGeometry {
    pub sType: u32,
    pub pNext: *const c_void,
    pub geometryType: u32,
    pub geometry: AsGeometryData,
    pub flags: u32,
}

#[repr(C)]
pub struct AsBuildGeometryInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub kind: u32,
    pub flags: u32,
    pub mode: u32,
    pub srcAccelerationStructure: Handle,
    pub dstAccelerationStructure: Handle,
    pub geometryCount: u32,
    pub pGeometries: *const AsGeometry,
    pub ppGeometries: *const *const AsGeometry,
    pub scratchData: u64,
}

#[repr(C)]
pub struct AsBuildRangeInfo {
    pub primitiveCount: u32,
    pub primitiveOffset: u32,
    pub firstVertex: u32,
    pub transformOffset: u32,
}

#[repr(C)]
pub struct AsBuildSizesInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub accelerationStructureSize: u64,
    pub updateScratchSize: u64,
    pub buildScratchSize: u64,
}

#[repr(C)]
pub struct AsCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub createFlags: u32,
    pub buffer: Handle,
    pub offset: u64,
    pub size: u64,
    pub kind: u32,
    pub deviceAddress: u64,
}

#[repr(C)]
pub struct AsDeviceAddressInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub accelerationStructure: Handle,
}

/// One instance in a top-level acceleration structure: a 3 × 4 matrix, the
/// custom index (24 bits) and mask (8), the binding table offset (24) and
/// flags (8), and the bottom level's device address.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AsInstance {
    pub transform: [f32; 12],
    pub custom_and_mask: u32,
    pub offset_and_flags: u32,
    pub reference: u64,
}

#[repr(C)]
pub struct WriteDescriptorSetAs {
    pub sType: u32,
    pub pNext: *const c_void,
    pub count: u32,
    pub pAccelerationStructures: *const Handle,
}

type VoidFn = unsafe extern "system" fn();
type GetProcFn = unsafe extern "system" fn(Dispatchable, *const c_char) -> Option<VoidFn>;
const ALLOC: *const c_void = std::ptr::null();

/// The functions, as looked up.
#[derive(Clone, Copy)]
pub struct Fns {
    pub create_instance: unsafe extern "system" fn(*const InstanceCreateInfo, *const c_void, *mut Dispatchable) -> Result,
    pub destroy_instance: unsafe extern "system" fn(Dispatchable, *const c_void),
    pub enumerate_physical_devices: unsafe extern "system" fn(Dispatchable, *mut u32, *mut Dispatchable) -> Result,
    pub get_properties: unsafe extern "system" fn(Dispatchable, *mut PhysicalDeviceProperties),
    pub get_properties2: unsafe extern "system" fn(Dispatchable, *mut PhysicalDeviceProperties2),
    pub get_queue_families: unsafe extern "system" fn(Dispatchable, *mut u32, *mut QueueFamilyProperties),
    pub get_memory_properties: unsafe extern "system" fn(Dispatchable, *mut PhysicalDeviceMemoryProperties),
    pub get_memory_properties2: unsafe extern "system" fn(Dispatchable, *mut PhysicalDeviceMemoryProperties2),
    pub enumerate_device_extensions: unsafe extern "system" fn(Dispatchable, *const c_char, *mut u32, *mut ExtensionProperties) -> Result,
    pub create_device: unsafe extern "system" fn(Dispatchable, *const DeviceCreateInfo, *const c_void, *mut Dispatchable) -> Result,
    pub get_device_proc: GetProcFn,
    pub get_features2: unsafe extern "system" fn(Dispatchable, *mut PhysicalDeviceFeatures2),
}

/// The device's functions.
#[derive(Clone, Copy)]
pub struct DeviceFns {
    pub destroy_device: unsafe extern "system" fn(Dispatchable, *const c_void),
    pub get_device_queue: unsafe extern "system" fn(Dispatchable, u32, u32, *mut Dispatchable),
    pub device_wait_idle: unsafe extern "system" fn(Dispatchable) -> Result,
    pub create_buffer: unsafe extern "system" fn(Dispatchable, *const BufferCreateInfo, *const c_void, *mut Handle) -> Result,
    pub destroy_buffer: unsafe extern "system" fn(Dispatchable, Handle, *const c_void),
    pub get_buffer_memory_requirements: unsafe extern "system" fn(Dispatchable, Handle, *mut MemoryRequirements),
    pub allocate_memory: unsafe extern "system" fn(Dispatchable, *const MemoryAllocateInfo, *const c_void, *mut Handle) -> Result,
    pub free_memory: unsafe extern "system" fn(Dispatchable, Handle, *const c_void),
    pub bind_buffer_memory: unsafe extern "system" fn(Dispatchable, Handle, Handle, u64) -> Result,
    pub map_memory: unsafe extern "system" fn(Dispatchable, Handle, u64, u64, u32, *mut *mut c_void) -> Result,
    pub unmap_memory: unsafe extern "system" fn(Dispatchable, Handle),
    pub create_shader_module: unsafe extern "system" fn(Dispatchable, *const ShaderModuleCreateInfo, *const c_void, *mut Handle) -> Result,
    pub destroy_shader_module: unsafe extern "system" fn(Dispatchable, Handle, *const c_void),
    pub create_descriptor_set_layout:
        unsafe extern "system" fn(Dispatchable, *const DescriptorSetLayoutCreateInfo, *const c_void, *mut Handle) -> Result,
    pub destroy_descriptor_set_layout: unsafe extern "system" fn(Dispatchable, Handle, *const c_void),
    pub create_pipeline_layout: unsafe extern "system" fn(Dispatchable, *const PipelineLayoutCreateInfo, *const c_void, *mut Handle) -> Result,
    pub destroy_pipeline_layout: unsafe extern "system" fn(Dispatchable, Handle, *const c_void),
    pub create_compute_pipelines:
        unsafe extern "system" fn(Dispatchable, Handle, u32, *const ComputePipelineCreateInfo, *const c_void, *mut Handle) -> Result,
    pub destroy_pipeline: unsafe extern "system" fn(Dispatchable, Handle, *const c_void),
    pub create_descriptor_pool: unsafe extern "system" fn(Dispatchable, *const DescriptorPoolCreateInfo, *const c_void, *mut Handle) -> Result,
    pub destroy_descriptor_pool: unsafe extern "system" fn(Dispatchable, Handle, *const c_void),
    pub allocate_descriptor_sets: unsafe extern "system" fn(Dispatchable, *const DescriptorSetAllocateInfo, *mut Handle) -> Result,
    pub update_descriptor_sets: unsafe extern "system" fn(Dispatchable, u32, *const WriteDescriptorSet, u32, *const c_void),
    pub create_command_pool: unsafe extern "system" fn(Dispatchable, *const CommandPoolCreateInfo, *const c_void, *mut Handle) -> Result,
    pub destroy_command_pool: unsafe extern "system" fn(Dispatchable, Handle, *const c_void),
    pub allocate_command_buffers: unsafe extern "system" fn(Dispatchable, *const CommandBufferAllocateInfo, *mut Dispatchable) -> Result,
    pub begin_command_buffer: unsafe extern "system" fn(Dispatchable, *const CommandBufferBeginInfo) -> Result,
    pub end_command_buffer: unsafe extern "system" fn(Dispatchable) -> Result,
    pub reset_command_buffer: unsafe extern "system" fn(Dispatchable, u32) -> Result,
    pub cmd_bind_pipeline: unsafe extern "system" fn(Dispatchable, u32, Handle),
    pub cmd_bind_descriptor_sets: unsafe extern "system" fn(Dispatchable, u32, Handle, u32, u32, *const Handle, u32, *const u32),
    pub cmd_push_constants: unsafe extern "system" fn(Dispatchable, Handle, u32, u32, u32, *const c_void),
    pub cmd_dispatch: unsafe extern "system" fn(Dispatchable, u32, u32, u32),
    pub cmd_pipeline_barrier:
        unsafe extern "system" fn(Dispatchable, u32, u32, u32, u32, *const MemoryBarrier, u32, *const c_void, u32, *const c_void),
    pub create_fence: unsafe extern "system" fn(Dispatchable, *const FenceCreateInfo, *const c_void, *mut Handle) -> Result,
    pub destroy_fence: unsafe extern "system" fn(Dispatchable, Handle, *const c_void),
    pub reset_fences: unsafe extern "system" fn(Dispatchable, u32, *const Handle) -> Result,
    pub wait_for_fences: unsafe extern "system" fn(Dispatchable, u32, *const Handle, u32, u64) -> Result,
    pub queue_submit: unsafe extern "system" fn(Dispatchable, u32, *const SubmitInfo, Handle) -> Result,
    // The rendered load.
    pub create_image: unsafe extern "system" fn(Dispatchable, *const ImageCreateInfo, *const c_void, *mut Handle) -> Result,
    pub destroy_image: unsafe extern "system" fn(Dispatchable, Handle, *const c_void),
    pub get_image_memory_requirements: unsafe extern "system" fn(Dispatchable, Handle, *mut MemoryRequirements),
    pub bind_image_memory: unsafe extern "system" fn(Dispatchable, Handle, Handle, u64) -> Result,
    pub create_image_view: unsafe extern "system" fn(Dispatchable, *const ImageViewCreateInfo, *const c_void, *mut Handle) -> Result,
    pub destroy_image_view: unsafe extern "system" fn(Dispatchable, Handle, *const c_void),
    pub create_sampler: unsafe extern "system" fn(Dispatchable, *const SamplerCreateInfo, *const c_void, *mut Handle) -> Result,
    pub destroy_sampler: unsafe extern "system" fn(Dispatchable, Handle, *const c_void),
    pub create_render_pass: unsafe extern "system" fn(Dispatchable, *const RenderPassCreateInfo, *const c_void, *mut Handle) -> Result,
    pub destroy_render_pass: unsafe extern "system" fn(Dispatchable, Handle, *const c_void),
    pub create_framebuffer: unsafe extern "system" fn(Dispatchable, *const FramebufferCreateInfo, *const c_void, *mut Handle) -> Result,
    pub destroy_framebuffer: unsafe extern "system" fn(Dispatchable, Handle, *const c_void),
    pub create_graphics_pipelines:
        unsafe extern "system" fn(Dispatchable, Handle, u32, *const GraphicsPipelineCreateInfo, *const c_void, *mut Handle) -> Result,
    pub cmd_begin_render_pass: unsafe extern "system" fn(Dispatchable, *const RenderPassBeginInfo, u32),
    pub cmd_end_render_pass: unsafe extern "system" fn(Dispatchable),
    pub cmd_bind_vertex_buffers: unsafe extern "system" fn(Dispatchable, u32, u32, *const Handle, *const u64),
    pub cmd_draw: unsafe extern "system" fn(Dispatchable, u32, u32, u32, u32),
    pub cmd_copy_buffer: unsafe extern "system" fn(Dispatchable, Handle, Handle, u32, *const BufferCopy),
    pub cmd_copy_buffer_to_image: unsafe extern "system" fn(Dispatchable, Handle, Handle, u32, u32, *const BufferImageCopy),
    pub cmd_copy_image_to_buffer: unsafe extern "system" fn(Dispatchable, Handle, u32, Handle, u32, *const BufferImageCopy),
}

/// The ray-traced load's functions: looked up only on a device created with
/// the ray query extensions.
#[derive(Clone, Copy)]
pub struct RayFns {
    pub get_buffer_device_address: unsafe extern "system" fn(Dispatchable, *const BufferDeviceAddressInfo) -> u64,
    pub create_as: unsafe extern "system" fn(Dispatchable, *const AsCreateInfo, *const c_void, *mut Handle) -> Result,
    pub destroy_as: unsafe extern "system" fn(Dispatchable, Handle, *const c_void),
    pub get_as_build_sizes: unsafe extern "system" fn(Dispatchable, u32, *const AsBuildGeometryInfo, *const u32, *mut AsBuildSizesInfo),
    pub get_as_device_address: unsafe extern "system" fn(Dispatchable, *const AsDeviceAddressInfo) -> u64,
    pub cmd_build_as: unsafe extern "system" fn(Dispatchable, u32, *const AsBuildGeometryInfo, *const *const AsBuildRangeInfo),
}

/// The loader, opened.
pub struct Loader {
    _lib: libloading::Library,
    get_instance_proc: GetProcFn,
}

/// Looks up `name` with `get` for `handle`, refusing names not in [`ALLOWED`].
///
/// # Safety
/// `T` must be the function's type and `handle` a live instance or device (or
/// null for the global functions).
unsafe fn lookup<T: Copy>(get: GetProcFn, handle: Dispatchable, name: &CStr) -> std::result::Result<T, String> {
    let text = name.to_str().unwrap_or_default();
    if !ALLOWED.contains(&text) {
        return Err(format!("{text} isn't on the GPU test's list of Vulkan calls"));
    }
    // SAFETY: the caller's; the name is NUL-terminated.
    let f = unsafe { get(handle, name.as_ptr()) }.ok_or_else(|| format!("the Vulkan driver has no {text}"))?;
    assert_eq!(std::mem::size_of::<T>(), std::mem::size_of::<VoidFn>());
    // SAFETY: a function pointer of the type the caller names.
    Ok(unsafe { std::mem::transmute_copy::<VoidFn, T>(&f) })
}

impl Loader {
    /// Opens the Vulkan loader: Linux `libvulkan.so.1`; Windows `vulkan-1.dll`
    /// from System32 only.
    pub fn open() -> std::result::Result<Self, String> {
        #[cfg(windows)]
        // SAFETY: the system's Vulkan loader, looked up in System32 only.
        let lib = unsafe {
            libloading::os::windows::Library::load_with_flags("vulkan-1.dll", libloading::os::windows::LOAD_LIBRARY_SEARCH_SYSTEM32)
        }
        .map(libloading::Library::from)
        .map_err(|e| format!("no Vulkan loader (vulkan-1.dll): {e}"))?;
        #[cfg(not(windows))]
        // SAFETY: the system's Vulkan loader, found the way the dynamic linker does.
        let lib = unsafe { libloading::Library::new(if cfg!(target_os = "macos") { "libvulkan.1.dylib" } else { "libvulkan.so.1" }) }
            .map_err(|e| format!("no Vulkan loader (libvulkan.so.1): {e}"))?;
        // SAFETY: the loader's entry point has this type.
        let get: GetProcFn = unsafe { *lib.get::<GetProcFn>(b"vkGetInstanceProcAddr\0").map_err(|e| format!("the Vulkan loader has no vkGetInstanceProcAddr: {e}"))? };
        Ok(Self { _lib: lib, get_instance_proc: get })
    }

    /// Creates a Vulkan 1.1 instance without layers or extensions and looks up
    /// its functions.
    pub fn instance(&self) -> std::result::Result<(Dispatchable, Fns), String> {
        let g = self.get_instance_proc;
        // SAFETY: a global function, looked up with a null instance.
        let create: unsafe extern "system" fn(*const InstanceCreateInfo, *const c_void, *mut Dispatchable) -> Result =
            unsafe { lookup(g, std::ptr::null_mut(), c"vkCreateInstance")? };
        let app = ApplicationInfo {
            sType: ST_APPLICATION_INFO,
            pNext: std::ptr::null(),
            pApplicationName: c"Candela GPU stability test".as_ptr(),
            applicationVersion: 1,
            pEngineName: c"Candela".as_ptr(),
            engineVersion: 1,
            apiVersion: API_1_2,
        };
        let info = InstanceCreateInfo {
            sType: ST_INSTANCE_CREATE_INFO,
            pNext: std::ptr::null(),
            flags: 0,
            pApplicationInfo: &app,
            enabledLayerCount: 0,
            ppEnabledLayerNames: std::ptr::null(),
            enabledExtensionCount: 0,
            ppEnabledExtensionNames: std::ptr::null(),
        };
        let mut instance: Dispatchable = std::ptr::null_mut();
        // SAFETY: valid create info; the instance is written on success.
        let r = unsafe { create(&info, ALLOC, &mut instance) };
        if r != SUCCESS || instance.is_null() {
            return Err(format!("Vulkan didn't create an instance (result {r}): is a Vulkan 1.1 driver installed?"));
        }
        // SAFETY: each name with its type, for the live instance.
        let fns = unsafe {
            Fns {
                create_instance: create,
                destroy_instance: lookup(g, instance, c"vkDestroyInstance")?,
                enumerate_physical_devices: lookup(g, instance, c"vkEnumeratePhysicalDevices")?,
                get_properties: lookup(g, instance, c"vkGetPhysicalDeviceProperties")?,
                get_properties2: lookup(g, instance, c"vkGetPhysicalDeviceProperties2")?,
                get_queue_families: lookup(g, instance, c"vkGetPhysicalDeviceQueueFamilyProperties")?,
                get_memory_properties: lookup(g, instance, c"vkGetPhysicalDeviceMemoryProperties")?,
                get_memory_properties2: lookup(g, instance, c"vkGetPhysicalDeviceMemoryProperties2")?,
                enumerate_device_extensions: lookup(g, instance, c"vkEnumerateDeviceExtensionProperties")?,
                create_device: lookup(g, instance, c"vkCreateDevice")?,
                get_device_proc: lookup(g, instance, c"vkGetDeviceProcAddr")?,
                get_features2: lookup(g, instance, c"vkGetPhysicalDeviceFeatures2")?,
            }
        };
        Ok((instance, fns))
    }
}

impl DeviceFns {
    /// The device's functions.
    ///
    /// # Safety
    /// `device` must be a live device of the instance `fns` came from.
    pub unsafe fn load(fns: &Fns, device: Dispatchable) -> std::result::Result<Self, String> {
        let g = fns.get_device_proc;
        // SAFETY: each name with its type, for the live device.
        unsafe {
            Ok(Self {
                destroy_device: lookup(g, device, c"vkDestroyDevice")?,
                get_device_queue: lookup(g, device, c"vkGetDeviceQueue")?,
                device_wait_idle: lookup(g, device, c"vkDeviceWaitIdle")?,
                create_buffer: lookup(g, device, c"vkCreateBuffer")?,
                destroy_buffer: lookup(g, device, c"vkDestroyBuffer")?,
                get_buffer_memory_requirements: lookup(g, device, c"vkGetBufferMemoryRequirements")?,
                allocate_memory: lookup(g, device, c"vkAllocateMemory")?,
                free_memory: lookup(g, device, c"vkFreeMemory")?,
                bind_buffer_memory: lookup(g, device, c"vkBindBufferMemory")?,
                map_memory: lookup(g, device, c"vkMapMemory")?,
                unmap_memory: lookup(g, device, c"vkUnmapMemory")?,
                create_shader_module: lookup(g, device, c"vkCreateShaderModule")?,
                destroy_shader_module: lookup(g, device, c"vkDestroyShaderModule")?,
                create_descriptor_set_layout: lookup(g, device, c"vkCreateDescriptorSetLayout")?,
                destroy_descriptor_set_layout: lookup(g, device, c"vkDestroyDescriptorSetLayout")?,
                create_pipeline_layout: lookup(g, device, c"vkCreatePipelineLayout")?,
                destroy_pipeline_layout: lookup(g, device, c"vkDestroyPipelineLayout")?,
                create_compute_pipelines: lookup(g, device, c"vkCreateComputePipelines")?,
                destroy_pipeline: lookup(g, device, c"vkDestroyPipeline")?,
                create_descriptor_pool: lookup(g, device, c"vkCreateDescriptorPool")?,
                destroy_descriptor_pool: lookup(g, device, c"vkDestroyDescriptorPool")?,
                allocate_descriptor_sets: lookup(g, device, c"vkAllocateDescriptorSets")?,
                update_descriptor_sets: lookup(g, device, c"vkUpdateDescriptorSets")?,
                create_command_pool: lookup(g, device, c"vkCreateCommandPool")?,
                destroy_command_pool: lookup(g, device, c"vkDestroyCommandPool")?,
                allocate_command_buffers: lookup(g, device, c"vkAllocateCommandBuffers")?,
                begin_command_buffer: lookup(g, device, c"vkBeginCommandBuffer")?,
                end_command_buffer: lookup(g, device, c"vkEndCommandBuffer")?,
                reset_command_buffer: lookup(g, device, c"vkResetCommandBuffer")?,
                cmd_bind_pipeline: lookup(g, device, c"vkCmdBindPipeline")?,
                cmd_bind_descriptor_sets: lookup(g, device, c"vkCmdBindDescriptorSets")?,
                cmd_push_constants: lookup(g, device, c"vkCmdPushConstants")?,
                cmd_dispatch: lookup(g, device, c"vkCmdDispatch")?,
                cmd_pipeline_barrier: lookup(g, device, c"vkCmdPipelineBarrier")?,
                create_fence: lookup(g, device, c"vkCreateFence")?,
                destroy_fence: lookup(g, device, c"vkDestroyFence")?,
                reset_fences: lookup(g, device, c"vkResetFences")?,
                wait_for_fences: lookup(g, device, c"vkWaitForFences")?,
                queue_submit: lookup(g, device, c"vkQueueSubmit")?,
                create_image: lookup(g, device, c"vkCreateImage")?,
                destroy_image: lookup(g, device, c"vkDestroyImage")?,
                get_image_memory_requirements: lookup(g, device, c"vkGetImageMemoryRequirements")?,
                bind_image_memory: lookup(g, device, c"vkBindImageMemory")?,
                create_image_view: lookup(g, device, c"vkCreateImageView")?,
                destroy_image_view: lookup(g, device, c"vkDestroyImageView")?,
                create_sampler: lookup(g, device, c"vkCreateSampler")?,
                destroy_sampler: lookup(g, device, c"vkDestroySampler")?,
                create_render_pass: lookup(g, device, c"vkCreateRenderPass")?,
                destroy_render_pass: lookup(g, device, c"vkDestroyRenderPass")?,
                create_framebuffer: lookup(g, device, c"vkCreateFramebuffer")?,
                destroy_framebuffer: lookup(g, device, c"vkDestroyFramebuffer")?,
                create_graphics_pipelines: lookup(g, device, c"vkCreateGraphicsPipelines")?,
                cmd_begin_render_pass: lookup(g, device, c"vkCmdBeginRenderPass")?,
                cmd_end_render_pass: lookup(g, device, c"vkCmdEndRenderPass")?,
                cmd_bind_vertex_buffers: lookup(g, device, c"vkCmdBindVertexBuffers")?,
                cmd_draw: lookup(g, device, c"vkCmdDraw")?,
                cmd_copy_buffer: lookup(g, device, c"vkCmdCopyBuffer")?,
                cmd_copy_buffer_to_image: lookup(g, device, c"vkCmdCopyBufferToImage")?,
                cmd_copy_image_to_buffer: lookup(g, device, c"vkCmdCopyImageToBuffer")?,
            })
        }
    }
}

impl RayFns {
    /// The ray-traced load's functions.
    ///
    /// # Safety
    /// `device` must be a live device of the instance `fns` came from, created
    /// with the acceleration structure and ray query extensions on Vulkan 1.2.
    pub unsafe fn load(fns: &Fns, device: Dispatchable) -> std::result::Result<Self, String> {
        let g = fns.get_device_proc;
        // SAFETY: each name with its type, for the live device.
        unsafe {
            Ok(Self {
                get_buffer_device_address: lookup(g, device, c"vkGetBufferDeviceAddress")?,
                create_as: lookup(g, device, c"vkCreateAccelerationStructureKHR")?,
                destroy_as: lookup(g, device, c"vkDestroyAccelerationStructureKHR")?,
                get_as_build_sizes: lookup(g, device, c"vkGetAccelerationStructureBuildSizesKHR")?,
                get_as_device_address: lookup(g, device, c"vkGetAccelerationStructureDeviceAddressKHR")?,
                cmd_build_as: lookup(g, device, c"vkCmdBuildAccelerationStructuresKHR")?,
            })
        }
    }
}

/// A fixed-size C string as text.
pub fn text(chars: &[c_char]) -> String {
    let bytes: Vec<u8> = chars.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// `major.minor.patch` of a Vulkan version number.
pub fn version_text(v: u32) -> String {
    format!("{}.{}.{}", (v >> 22) & 0x7F, (v >> 12) & 0x3FF, v & 0xFFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_allow_list_holds_reads_and_the_loads_own_work_only() {
        // Nothing that could change a card: Vulkan has no clock, voltage, power or
        // fan calls; nothing that shows anything (the rendered load is
        // offscreen: no window, swapchain, display or present) and no layers.
        for name in ALLOWED {
            assert!(name.starts_with("vk"));
            for word in ["Clock", "Voltage", "Power", "Fan", "Display", "Swapchain", "Surface", "Present", "Debug", "Layer"] {
                assert!(!name.contains(word), "{name}");
            }
        }
        let unique: std::collections::BTreeSet<&&str> = ALLOWED.iter().collect();
        assert_eq!(unique.len(), ALLOWED.len());
        // Every function the code looks up is on the list (the source names each
        // one once in a `c"vk…"` literal), and every one on the list is used.
        let src = include_str!("vk.rs");
        let src = &src[..src.find("#[cfg(test)]").unwrap()];
        let looked_up: std::collections::BTreeSet<String> = src
            .split("c\"vk")
            .skip(1)
            .filter_map(|s| s.split('"').next())
            .map(|s| format!("vk{s}"))
            .collect();
        let listed: std::collections::BTreeSet<String> = ALLOWED.iter().map(|s| s.to_string()).collect();
        let mut expected = listed.clone();
        // Looked up through `lib.get`, not by `lookup`.
        expected.remove("vkGetInstanceProcAddr");
        assert_eq!(looked_up, expected);
    }

    #[test]
    fn a_name_off_the_list_is_refused_before_the_driver_is_asked() {
        unsafe extern "system" fn never(_: Dispatchable, _: *const c_char) -> Option<VoidFn> {
            panic!("the driver must not be asked")
        }
        // SAFETY: refused before `never` is called.
        let r = unsafe { lookup::<VoidFn>(never, std::ptr::null_mut(), c"vkQueuePresentKHR") };
        assert!(r.is_err());
        // SAFETY: as above.
        let r = unsafe { lookup::<VoidFn>(never, std::ptr::null_mut(), c"vkCmdTraceRaysKHR") };
        assert!(r.is_err());
    }

    #[test]
    fn layouts_match_the_vulkan_api() {
        use std::mem::{offset_of, size_of};
        assert_eq!(offset_of!(PhysicalDeviceProperties, deviceName), 20);
        assert_eq!(offset_of!(PhysicalDeviceProperties, pipelineCacheUUID), 276);
        assert_eq!(offset_of!(PhysicalDeviceProperties, rest), 296);
        assert_eq!(offset_of!(PhysicalDeviceIDProperties, deviceUUID), 16);
        assert_eq!(offset_of!(PhysicalDeviceIDProperties, deviceLUIDValid), 60);
        assert_eq!(size_of::<PhysicalDeviceMemoryProperties>(), 520);
        assert_eq!(size_of::<QueueFamilyProperties>(), 24);
        assert_eq!(size_of::<ExtensionProperties>(), 260);
        assert_eq!(offset_of!(ComputePipelineCreateInfo, stage), 24);
        assert_eq!(offset_of!(ComputePipelineCreateInfo, layout), 72);
        assert_eq!(size_of::<WriteDescriptorSet>(), 64);
        assert_eq!(size_of::<SubmitInfo>(), 72);
        assert_eq!(version_text(API_1_1), "1.1.0");
        assert_eq!(version_text(API_1_2), "1.2.0");
        // The rendered load's.
        assert_eq!(size_of::<PhysicalDeviceFeatures>(), 220);
        assert_eq!(size_of::<ImageCreateInfo>(), 88);
        assert_eq!(offset_of!(ImageCreateInfo, initialLayout), 80);
        assert_eq!(size_of::<ImageViewCreateInfo>(), 80);
        assert_eq!(size_of::<SamplerCreateInfo>(), 80);
        assert_eq!(size_of::<SubpassDescription>(), 72);
        assert_eq!(size_of::<RenderPassCreateInfo>(), 64);
        assert_eq!(size_of::<FramebufferCreateInfo>(), 64);
        assert_eq!(size_of::<PipelineRasterizationStateCreateInfo>(), 64);
        assert_eq!(size_of::<PipelineMultisampleStateCreateInfo>(), 48);
        assert_eq!(size_of::<PipelineDepthStencilStateCreateInfo>(), 104);
        assert_eq!(size_of::<PipelineColorBlendStateCreateInfo>(), 56);
        assert_eq!(size_of::<GraphicsPipelineCreateInfo>(), 144);
        assert_eq!(offset_of!(GraphicsPipelineCreateInfo, layout), 104);
        assert_eq!(size_of::<RenderPassBeginInfo>(), 64);
        assert_eq!(size_of::<BufferImageCopy>(), 56);
        assert_eq!(size_of::<ImageMemoryBarrier>(), 72);
        // The ray-traced load's.
        assert_eq!(size_of::<AsTrianglesData>(), 64);
        assert_eq!(size_of::<AsGeometryData>(), 64);
        assert_eq!(size_of::<AsGeometry>(), 96);
        assert_eq!(offset_of!(AsGeometry, flags), 88);
        assert_eq!(size_of::<AsBuildGeometryInfo>(), 80);
        assert_eq!(offset_of!(AsBuildGeometryInfo, scratchData), 72);
        assert_eq!(size_of::<AsBuildSizesInfo>(), 40);
        assert_eq!(size_of::<AsCreateInfo>(), 64);
        assert_eq!(size_of::<AsInstance>(), 64);
        assert_eq!(size_of::<WriteDescriptorSetAs>(), 32);
    }
}
