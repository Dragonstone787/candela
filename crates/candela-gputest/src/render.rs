//! The rendered and the ray-traced loads on the card (`scene.rs` has what
//! they draw and how a picture is checked, `scene_shader.rs` their shaders).
//!
//! **Rendered**: offscreen, no window, swapchain or display. One render pass
//! with a colour target (RGBA8), a hash target (one 32-bit word per pixel) and
//! a depth buffer; two pipelines on the same layout (opaque: depth test and
//! writes; see-through: depth test, alpha blending on the colour, the hash
//! left alone, which is why the device needs blending set per target); two
//! textures with every mip level, sampled with linear filtering between texels
//! and levels; the scene's vertices in video memory.
//!
//! **Ray traced** (where the device was created with ray queries): one
//! bottom-level acceleration structure over a mesh and one top-level over its
//! placements, built once at the start and never changed (a picture's
//! reference is only valid for the same structure); a compute pipeline whose
//! shader traces the rays with ray queries.
//!
//! **A frame**, in one submission: everything before it finished (a full
//! barrier); the picture rendered or traced; the colour and hash targets copied
//! into the slot's frame buffer; the picture check (a compute dispatch against
//! the reference) into the slot's counters, which the CPU reads. A rendered
//! frame is sized to take a few milliseconds (the caller calibrates), far below
//! the watchdogs (description 8.1), and the waits are bounded as the compute
//! load's are.
//!
//! **References**: [`Gpu::frame_take`] renders a frame into the staging buffer
//! the CPU reads instead of checking it; the caller takes each picture twice,
//! compares, and stores it with [`Gpu::frame_set_reference`].

use crate::check::Errors;
use crate::engine::{Buf, Gpu, GpuError, check};
use crate::kernel;
use crate::pattern::Work;
use crate::scene::{self, ComparePush, Draw, RayPush, ScenePush};
use crate::scene_shader;
use crate::vk::{self, DeviceFns, Dispatchable, Handle};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

/// The picture check's grid: invocations at most.
const CHECK_THREADS: u32 = 16_384 * kernel::GROUP;
/// How long a setup submission (an upload, the acceleration structures' build)
/// may take before it counts as a hang.
const SETUP_WAIT: Duration = Duration::from_secs(10);
/// Xored into a frame's tag word to make the marker its check leaves.
const MARK: u32 = 0x4D41_524B;

/// What to set up.
#[derive(Clone, Copy, Debug)]
pub struct FramesPlan {
    pub slots: usize,
    pub seed: u64,
    pub raster: Option<RasterPlan>,
    pub rays: Option<RaysPlan>,
}

#[derive(Clone, Copy, Debug)]
pub struct RasterPlan {
    pub width: u32,
    pub height: u32,
    /// Triangles to start with, and the most the scene may get.
    pub tris: u32,
    pub max_tris: u32,
    /// Pictures (scenes), each with its own reference.
    pub variants: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct RaysPlan {
    pub width: u32,
    pub height: u32,
    pub bounces: u32,
    pub mesh_tris: u32,
    pub instances: u32,
    /// Views, each with its own reference.
    pub variants: u32,
}

/// One frame: which load, which picture, its tag; `flip` (test only) a pixel
/// + 1 whose hash word gets one bit flipped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameJob {
    pub work: Work,
    pub variant: u32,
    pub tag: u32,
    pub flip: u32,
}

impl FrameJob {
    /// The marker the frame's check leaves.
    pub fn marker(&self) -> u32 {
        kernel::tag_word(self.tag) ^ MARK
    }
}

/// An image, its memory and its view.
struct Img {
    image: Handle,
    memory: Handle,
    view: Handle,
}

const NO_IMG: Img = Img { image: vk::NULL, memory: vk::NULL, view: vk::NULL };

struct Slot {
    counters: Buf,
    frame: Buf,
    compare_set: Handle,
    ray_set: Handle,
    cb: Dispatchable,
    fence: Handle,
    pending: Option<(FrameJob, Instant)>,
}

/// The rendered load's objects.
pub struct Raster {
    pub width: u32,
    pub height: u32,
    pub tris: u32,
    pub variants: u32,
    max_tris: u32,
    seed: u64,
    color: Img,
    hash: Img,
    depth: Img,
    textures: Vec<Img>,
    sampler: Handle,
    render_pass: Handle,
    framebuffer: Handle,
    vs: Handle,
    fs: Handle,
    set_layout: Handle,
    layout: Handle,
    opaque: Handle,
    glass: Handle,
    set: Handle,
    vertices: Buf,
    /// Each picture's draws, their vertices counted from the buffer's start.
    scenes: Vec<Vec<Draw>>,
    ref_base: u32,
}

impl Raster {
    /// Words in a frame: the colour, then the hash words.
    pub fn words(&self) -> u32 {
        2 * self.width * self.height
    }
}

/// The ray-traced load's objects.
pub struct Rays {
    pub width: u32,
    pub height: u32,
    pub bounces: u32,
    pub variants: u32,
    module: Handle,
    set_layout: Handle,
    layout: Handle,
    pipeline: Handle,
    accels: Vec<Handle>,
    bufs: Vec<Buf>,
    ref_base: u32,
}

impl Rays {
    pub fn words(&self) -> u32 {
        self.width * self.height
    }
}

/// The frame loads, set up.
pub struct Frames {
    pool: Handle,
    compare_module: Handle,
    compare_set_layout: Handle,
    compare_layout: Handle,
    compare_pipeline: Handle,
    refs: Buf,
    staging: Buf,
    slots: Vec<Slot>,
    setup_cb: Dispatchable,
    setup_fence: Handle,
    pub raster: Option<Raster>,
    pub rays: Option<Rays>,
}

/// What [`Gpu::open_frames`] set up, and why a load didn't come up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FramesReport {
    pub raster: Option<String>,
    pub rays: Option<String>,
}

fn barrier(d: &DeviceFns, cb: Dispatchable, src_stage: u32, dst_stage: u32, src: u32, dst: u32) {
    let b = vk::MemoryBarrier { sType: vk::ST_MEMORY_BARRIER, pNext: null(), srcAccessMask: src, dstAccessMask: dst };
    // SAFETY: a command buffer being recorded; the barrier lives until the call returns.
    unsafe { (d.cmd_pipeline_barrier)(cb, src_stage, dst_stage, 0, 1, &b, 0, null(), 0, null()) };
}

fn image_barrier(d: &DeviceFns, cb: Dispatchable, image: Handle, mips: u32, from: (u32, u32, u32), to: (u32, u32, u32)) {
    let b = vk::ImageMemoryBarrier {
        sType: vk::ST_IMAGE_MEMORY_BARRIER,
        pNext: null(),
        srcAccessMask: from.1,
        dstAccessMask: to.1,
        oldLayout: from.2,
        newLayout: to.2,
        srcQueueFamilyIndex: !0,
        dstQueueFamilyIndex: !0,
        image,
        subresourceRange: vk::SubresourceRange { aspectMask: vk::ASPECT_COLOR, baseMipLevel: 0, levelCount: mips, baseArrayLayer: 0, layerCount: 1 },
    };
    // SAFETY: as `barrier`.
    unsafe { (d.cmd_pipeline_barrier)(cb, from.0, to.0, 0, 0, null(), 0, null(), 1, (&raw const b).cast()) };
}

fn copy_image(d: &DeviceFns, cb: Dispatchable, image: Handle, to: Handle, offset: u64, w: u32, h: u32) {
    let region = vk::BufferImageCopy {
        bufferOffset: offset,
        bufferRowLength: 0,
        bufferImageHeight: 0,
        imageSubresource: [vk::ASPECT_COLOR, 0, 0, 1],
        imageOffset: [0; 3],
        imageExtent: [w, h, 1],
    };
    // SAFETY: as `barrier`; the image is in the transfer-source layout.
    unsafe { (d.cmd_copy_image_to_buffer)(cb, image, vk::LAYOUT_TRANSFER_SRC, to, 1, &region) };
}

fn copy_buffer(d: &DeviceFns, cb: Dispatchable, from: Handle, to: Handle, src: u64, dst: u64, bytes: u64) {
    let region = vk::BufferCopy { srcOffset: src, dstOffset: dst, size: bytes };
    // SAFETY: as `barrier`; both regions are inside their buffers.
    unsafe { (d.cmd_copy_buffer)(cb, from, to, 1, &region) };
}

impl Gpu {
    fn lost_on<T>(&mut self, r: Result<T, GpuError>) -> Result<T, GpuError> {
        if let Err(GpuError::Lost(_)) = &r {
            self.mark_lost();
        }
        r
    }

    fn host_buffer(&self, bytes: u64, usage: u32) -> Result<Buf, GpuError> {
        self.buffer_for(&self.mem_props, bytes.max(4), usage, true, false)
    }

    fn device_buffer(&self, bytes: u64, usage: u32, address: bool) -> Result<Buf, GpuError> {
        self.buffer_for(&self.mem_props, bytes.max(4), usage, false, address)
    }

    fn image(&self, w: u32, h: u32, mips: u32, format: u32, usage: u32, aspect: u32) -> Result<Img, GpuError> {
        let (d, device) = (self.fns(), self.device());
        let info = vk::ImageCreateInfo {
            sType: vk::ST_IMAGE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            imageType: vk::IMAGE_TYPE_2D,
            format,
            extent: [w, h, 1],
            mipLevels: mips,
            arrayLayers: 1,
            samples: vk::SAMPLES_1,
            tiling: 0,
            usage,
            sharingMode: 0,
            queueFamilyIndexCount: 0,
            pQueueFamilyIndices: null(),
            initialLayout: vk::LAYOUT_UNDEFINED,
        };
        let mut img = Img { image: vk::NULL, memory: vk::NULL, view: vk::NULL };
        // SAFETY: valid create info on a live device.
        check(unsafe { (d.create_image)(device, &info, null(), &mut img.image) }, "creating an image")?;
        let mut req = vk::MemoryRequirements::default();
        // SAFETY: the image was just created.
        unsafe { (d.get_image_memory_requirements)(device, img.image, &mut req) };
        let r = (|| {
            let kind = Gpu::find_type(&self.mem_props, req.memoryTypeBits, &[vk::MEMORY_DEVICE_LOCAL, 0])
                .ok_or_else(|| GpuError::Other("no memory type for an image".into()))?;
            let alloc = vk::MemoryAllocateInfo { sType: vk::ST_MEMORY_ALLOCATE_INFO, pNext: null(), allocationSize: req.size, memoryTypeIndex: kind };
            // SAFETY: valid allocate info.
            check(unsafe { (d.allocate_memory)(device, &alloc, null(), &mut img.memory) }, "allocating an image's memory")?;
            // SAFETY: fresh image and memory of the right size and type.
            check(unsafe { (d.bind_image_memory)(device, img.image, img.memory, 0) }, "binding an image's memory")?;
            let view = vk::ImageViewCreateInfo {
                sType: vk::ST_IMAGE_VIEW_CREATE_INFO,
                pNext: null(),
                flags: 0,
                image: img.image,
                viewType: vk::IMAGE_VIEW_TYPE_2D,
                format,
                components: [0; 4],
                subresourceRange: vk::SubresourceRange { aspectMask: aspect, baseMipLevel: 0, levelCount: mips, baseArrayLayer: 0, layerCount: 1 },
            };
            // SAFETY: a view of the bound image.
            check(unsafe { (d.create_image_view)(device, &view, null(), &mut img.view) }, "creating an image view")
        })();
        match r {
            Ok(()) => Ok(img),
            Err(e) => {
                self.free_image(&img);
                Err(e)
            }
        }
    }

    fn free_image(&self, img: &Img) {
        let (d, device) = (self.fns(), self.device());
        // SAFETY: this device's objects, no longer in use.
        unsafe {
            if img.view != vk::NULL {
                (d.destroy_image_view)(device, img.view, null());
            }
            if img.image != vk::NULL {
                (d.destroy_image)(device, img.image, null());
            }
            if img.memory != vk::NULL {
                (d.free_memory)(device, img.memory, null());
            }
        }
    }

    fn shader_module(&self, code: &[u32]) -> Result<Handle, GpuError> {
        let info = vk::ShaderModuleCreateInfo { sType: vk::ST_SHADER_MODULE_CREATE_INFO, pNext: null(), flags: 0, codeSize: code.len() * 4, pCode: code.as_ptr() };
        let mut m = vk::NULL;
        // SAFETY: SPIR-V words the crate assembled (checked by `spirv::check_module` in the tests).
        check(unsafe { (self.fns().create_shader_module)(self.device(), &info, null(), &mut m) }, "creating a shader")?;
        Ok(m)
    }

    /// A set layout of `bindings` (descriptor type, stages), bound 0, 1, ….
    fn descriptor_layout(&self, bindings: &[(u32, u32)]) -> Result<Handle, GpuError> {
        let list: Vec<vk::DescriptorSetLayoutBinding> = bindings
            .iter()
            .enumerate()
            .map(|(i, (kind, stages))| vk::DescriptorSetLayoutBinding {
                binding: i as u32,
                descriptorType: *kind,
                descriptorCount: 1,
                stageFlags: *stages,
                pImmutableSamplers: null(),
            })
            .collect();
        let info = vk::DescriptorSetLayoutCreateInfo {
            sType: vk::ST_DESCRIPTOR_SET_LAYOUT_CREATE_INFO,
            pNext: null(),
            flags: 0,
            bindingCount: list.len() as u32,
            pBindings: list.as_ptr(),
        };
        let mut h = vk::NULL;
        // SAFETY: valid create info.
        check(unsafe { (self.fns().create_descriptor_set_layout)(self.device(), &info, null(), &mut h) }, "creating a set layout")?;
        Ok(h)
    }

    fn pipeline_layout(&self, set_layout: Handle, push: u32, stages: u32) -> Result<Handle, GpuError> {
        let range = vk::PushConstantRange { stageFlags: stages, offset: 0, size: push };
        let info = vk::PipelineLayoutCreateInfo {
            sType: vk::ST_PIPELINE_LAYOUT_CREATE_INFO,
            pNext: null(),
            flags: 0,
            setLayoutCount: 1,
            pSetLayouts: &set_layout,
            pushConstantRangeCount: 1,
            pPushConstantRanges: &range,
        };
        let mut h = vk::NULL;
        // SAFETY: valid create info.
        check(unsafe { (self.fns().create_pipeline_layout)(self.device(), &info, null(), &mut h) }, "creating a pipeline layout")?;
        Ok(h)
    }

    fn compute_pipeline(&self, module: Handle, layout: Handle) -> Result<Handle, GpuError> {
        let entry = std::ffi::CString::new(scene_shader::ENTRY).unwrap_or_default();
        let info = vk::ComputePipelineCreateInfo {
            sType: vk::ST_COMPUTE_PIPELINE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            stage: vk::PipelineShaderStageCreateInfo {
                sType: vk::ST_PIPELINE_SHADER_STAGE_CREATE_INFO,
                pNext: null(),
                flags: 0,
                stage: vk::STAGE_COMPUTE,
                module,
                pName: entry.as_ptr(),
                pSpecializationInfo: null(),
            },
            layout,
            basePipelineHandle: vk::NULL,
            basePipelineIndex: -1,
        };
        let mut h = vk::NULL;
        // SAFETY: valid create info.
        check(unsafe { (self.fns().create_compute_pipelines)(self.device(), vk::NULL, 1, &info, null(), &mut h) }, "building a compute pipeline")?;
        Ok(h)
    }

    fn alloc_set(&self, pool: Handle, layout: Handle) -> Result<Handle, GpuError> {
        let info = vk::DescriptorSetAllocateInfo {
            sType: vk::ST_DESCRIPTOR_SET_ALLOCATE_INFO,
            pNext: null(),
            descriptorPool: pool,
            descriptorSetCount: 1,
            pSetLayouts: &layout,
        };
        let mut set = vk::NULL;
        // SAFETY: the pool was sized for every set allocated from it.
        check(unsafe { (self.fns().allocate_descriptor_sets)(self.device(), &info, &mut set) }, "allocating a descriptor set")?;
        Ok(set)
    }

    /// Storage buffers into bindings 0, 1, … of `set` (from `first`).
    fn write_buffers(&self, set: Handle, first: u32, bufs: &[&Buf]) {
        let infos: Vec<vk::DescriptorBufferInfo> = bufs.iter().map(|b| vk::DescriptorBufferInfo { buffer: b.buffer, offset: 0, range: b.size }).collect();
        let writes: Vec<vk::WriteDescriptorSet> = infos
            .iter()
            .enumerate()
            .map(|(i, info)| vk::WriteDescriptorSet {
                sType: vk::ST_WRITE_DESCRIPTOR_SET,
                pNext: null(),
                dstSet: set,
                dstBinding: first + i as u32,
                dstArrayElement: 0,
                descriptorCount: 1,
                descriptorType: vk::DESCRIPTOR_STORAGE_BUFFER,
                pImageInfo: null(),
                pBufferInfo: info,
                pTexelBufferView: null(),
            })
            .collect();
        // SAFETY: valid writes into a set of this device.
        unsafe { (self.fns().update_descriptor_sets)(self.device(), writes.len() as u32, writes.as_ptr(), 0, null()) };
    }

    fn command_buffer(&self) -> Result<(Dispatchable, Handle), GpuError> {
        let info = vk::CommandBufferAllocateInfo {
            sType: vk::ST_COMMAND_BUFFER_ALLOCATE_INFO,
            pNext: null(),
            commandPool: self.command_pool,
            level: 0,
            commandBufferCount: 1,
        };
        let mut cb: Dispatchable = null_mut();
        // SAFETY: valid allocate info.
        check(unsafe { (self.fns().allocate_command_buffers)(self.device(), &info, &mut cb) }, "allocating a command buffer")?;
        let fi = vk::FenceCreateInfo { sType: vk::ST_FENCE_CREATE_INFO, pNext: null(), flags: 0 };
        let mut fence = vk::NULL;
        // SAFETY: valid create info.
        check(unsafe { (self.fns().create_fence)(self.device(), &fi, null(), &mut fence) }, "creating a fence")?;
        Ok((cb, fence))
    }

    /// Records with `record` into `cb`, submits with `fence` and waits.
    fn submit_wait(&self, cb: Dispatchable, fence: Handle, wait: Duration, record: impl FnOnce(&DeviceFns, Dispatchable)) -> Result<(), GpuError> {
        self.submit_cb(cb, fence, record)?;
        self.wait_fence(fence, wait)
    }

    fn submit_cb(&self, cb: Dispatchable, fence: Handle, record: impl FnOnce(&DeviceFns, Dispatchable)) -> Result<(), GpuError> {
        let d = *self.fns();
        let begin = vk::CommandBufferBeginInfo { sType: vk::ST_COMMAND_BUFFER_BEGIN_INFO, pNext: null(), flags: vk::COMMAND_BUFFER_ONE_TIME, pInheritanceInfo: null() };
        // SAFETY: a command buffer of this device that nothing runs (its fence
        // was waited for); every struct lives until its call returns.
        unsafe {
            check((d.reset_command_buffer)(cb, 0), "resetting a command buffer")?;
            check((d.begin_command_buffer)(cb, &begin), "recording")?;
            record(&d, cb);
            check((d.end_command_buffer)(cb), "recording")?;
            check((d.reset_fences)(self.device(), 1, &fence), "resetting a fence")?;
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
            check((d.queue_submit)(self.queue(), 1, &submit, fence), "submitting")
        }
    }

    fn wait_fence(&self, fence: Handle, wait: Duration) -> Result<(), GpuError> {
        // SAFETY: a fence of this device; the wait is bounded.
        let r = unsafe { (self.fns().wait_for_fences)(self.device(), 1, &fence, 1, wait.as_nanos().min(u128::from(u64::MAX)) as u64) };
        match r {
            vk::SUCCESS => Ok(()),
            vk::TIMEOUT => Err(GpuError::Timeout),
            vk::ERROR_DEVICE_LOST => Err(GpuError::Lost("waiting for a frame".into())),
            e => Err(GpuError::Other(format!("waiting failed (result {e})"))),
        }
    }

    /// Copies `bytes` into the staging buffer and from there into `to` at `dst`.
    fn upload(&self, f: &Frames, to: Handle, dst: u64, bytes: &[u8]) -> Result<(), GpuError> {
        if bytes.len() as u64 > f.staging.size {
            return Err(GpuError::Other("an upload larger than the staging buffer".into()));
        }
        // SAFETY: mapped, coherent, large enough; the GPU isn't using it (every
        // setup submission is waited for).
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), f.staging.ptr.cast::<u8>(), bytes.len()) };
        self.submit_wait(f.setup_cb, f.setup_fence, SETUP_WAIT, |d, cb| {
            copy_buffer(d, cb, f.staging.buffer, to, 0, dst, bytes.len() as u64);
        })
    }

    /// Sets up the frame loads `plan` asks for. A load that can't come up
    /// (the card can't, or a call is refused) is left out with the reason in
    /// the report; a lost device ends it all.
    pub fn open_frames(&mut self, plan: FramesPlan) -> Result<FramesReport, GpuError> {
        let mut report = FramesReport::default();
        let raster_plan = match (&self.caps.raster, plan.raster) {
            (Ok(()), Some(p)) => Some(p),
            (Err(why), Some(_)) => {
                report.raster = Some(why.clone());
                None
            }
            _ => None,
        };
        let rays_plan = match (&self.caps.rays, plan.rays) {
            (Ok(()), Some(p)) => Some(p),
            (Err(why), Some(_)) => {
                report.rays = Some(why.clone());
                None
            }
            _ => None,
        };
        if raster_plan.is_none() && rays_plan.is_none() {
            return Ok(report);
        }
        let raster_words = raster_plan.map_or(0, |p| 2 * p.width * p.height);
        let rays_words = rays_plan.map_or(0, |p| p.width * p.height);
        let frame_bytes = u64::from(raster_words.max(rays_words)) * 4;
        let ref_bytes = (u64::from(raster_plan.map_or(0, |p| p.variants * raster_words)) + u64::from(rays_plan.map_or(0, |p| p.variants * rays_words))) * 4;
        let texture_bytes = scene::texture(0, scene::TEXTURE_LOG2).iter().map(|l| l.len() as u64 * 4).sum::<u64>();
        let vertex_bytes = u64::from(raster_plan.map_or(0, |p| p.max_tris)) * 3 * u64::from(scene::VERTEX_BYTES);
        let staging_bytes = frame_bytes.max(texture_bytes).max(vertex_bytes);
        let mut f = Frames {
            pool: vk::NULL,
            compare_module: vk::NULL,
            compare_set_layout: vk::NULL,
            compare_layout: vk::NULL,
            compare_pipeline: vk::NULL,
            refs: Buf::NONE,
            staging: Buf::NONE,
            slots: Vec::new(),
            setup_cb: null_mut(),
            setup_fence: vk::NULL,
            raster: None,
            rays: None,
        };
        let base = self.frames_base(&mut f, plan.slots, frame_bytes, ref_bytes, staging_bytes, rays_plan.is_some());
        if let Err(e) = base {
            f.destroy(self);
            return self.lost_on(Err(e));
        }
        if let Some(p) = raster_plan {
            match self.build_raster(&f, p, plan.seed) {
                Ok(r) => f.raster = Some(r),
                Err(GpuError::Lost(w)) => {
                    f.destroy(self);
                    self.mark_lost();
                    return Err(GpuError::Lost(w));
                }
                Err(e) => report.raster = Some(format!("the rendered load couldn't be set up: {e}")),
            }
        }
        if let Some(p) = rays_plan {
            match self.build_rays(&f, p, plan.seed, raster_plan.map_or(0, |r| r.variants * raster_words)) {
                Ok(r) => f.rays = Some(r),
                Err(GpuError::Lost(w)) => {
                    f.destroy(self);
                    self.mark_lost();
                    return Err(GpuError::Lost(w));
                }
                Err(e) => report.rays = Some(format!("the ray-traced load couldn't be set up: {e}")),
            }
        }
        // Each slot's ray set points at the structure built.
        if let Some(r) = &f.rays {
            for s in &f.slots {
                self.write_ray_set(s.ray_set, r, &s.frame);
            }
        }
        self.frames = Some(f);
        Ok(report)
    }

    /// The parts every frame load uses: the picture check's pipeline, the
    /// references, the staging buffer, the slots and the setup command buffer.
    fn frames_base(&self, f: &mut Frames, slots: usize, frame_bytes: u64, ref_bytes: u64, staging_bytes: u64, rays: bool) -> Result<(), GpuError> {
        let n = slots as u32;
        let mut sizes = vec![
            vk::DescriptorPoolSize { kind: vk::DESCRIPTOR_STORAGE_BUFFER, descriptorCount: 4 * n },
            vk::DescriptorPoolSize { kind: vk::DESCRIPTOR_COMBINED_IMAGE_SAMPLER, descriptorCount: 2 },
        ];
        if rays {
            sizes.push(vk::DescriptorPoolSize { kind: vk::DESCRIPTOR_ACCELERATION_STRUCTURE, descriptorCount: n });
        }
        let info = vk::DescriptorPoolCreateInfo {
            sType: vk::ST_DESCRIPTOR_POOL_CREATE_INFO,
            pNext: null(),
            flags: 0,
            maxSets: 2 * n + 1,
            poolSizeCount: sizes.len() as u32,
            pPoolSizes: sizes.as_ptr(),
        };
        // SAFETY: valid create info.
        check(unsafe { (self.fns().create_descriptor_pool)(self.device(), &info, null(), &mut f.pool) }, "creating a descriptor pool")?;
        f.compare_module = self.shader_module(&scene_shader::compare())?;
        let sb = (vk::DESCRIPTOR_STORAGE_BUFFER, vk::STAGE_COMPUTE);
        f.compare_set_layout = self.descriptor_layout(&[sb, sb, sb])?;
        f.compare_layout = self.pipeline_layout(f.compare_set_layout, ComparePush::SIZE, vk::STAGE_COMPUTE)?;
        f.compare_pipeline = self.compute_pipeline(f.compare_module, f.compare_layout)?;
        f.refs = self.device_buffer(ref_bytes, vk::BUFFER_USAGE_STORAGE | vk::BUFFER_USAGE_TRANSFER_DST, false)?;
        f.staging = self.host_buffer(staging_bytes, vk::BUFFER_USAGE_TRANSFER_SRC | vk::BUFFER_USAGE_TRANSFER_DST)?;
        (f.setup_cb, f.setup_fence) = self.command_buffer()?;
        let ray_layout = if rays { Some(self.ray_set_layout()?) } else { None };
        let r = (|| {
            for _ in 0..slots {
                let counters = self.host_buffer((scene::COUNTER_WORDS * 4) as u64, vk::BUFFER_USAGE_STORAGE)?;
                let frame = match self.device_buffer(frame_bytes, vk::BUFFER_USAGE_STORAGE | vk::BUFFER_USAGE_TRANSFER_DST | vk::BUFFER_USAGE_TRANSFER_SRC, false) {
                    Ok(b) => b,
                    Err(e) => {
                        self.free(&counters);
                        return Err(e);
                    }
                };
                let (cb, fence) = self.command_buffer()?;
                let mut s = Slot { counters, frame, compare_set: vk::NULL, ray_set: vk::NULL, cb, fence, pending: None };
                let sets = (|| {
                    s.compare_set = self.alloc_set(f.pool, f.compare_set_layout)?;
                    self.write_buffers(s.compare_set, 0, &[&s.counters, &s.frame, &f.refs]);
                    if let Some(l) = ray_layout {
                        s.ray_set = self.alloc_set(f.pool, l)?;
                    }
                    Ok(())
                })();
                f.slots.push(s);
                sets?;
            }
            Ok(())
        })();
        if let Some(l) = ray_layout {
            // The sets keep what they need; the layout isn't needed after allocation.
            // SAFETY: no pipeline is created from it any more (`build_rays` makes its own).
            unsafe { (self.fns().destroy_descriptor_set_layout)(self.device(), l, null()) };
        }
        r
    }

    fn ray_set_layout(&self) -> Result<Handle, GpuError> {
        self.descriptor_layout(&[(vk::DESCRIPTOR_ACCELERATION_STRUCTURE, vk::STAGE_COMPUTE), (vk::DESCRIPTOR_STORAGE_BUFFER, vk::STAGE_COMPUTE)])
    }

    fn build_raster(&self, f: &Frames, p: RasterPlan, seed: u64) -> Result<Raster, GpuError> {
        let mut r = Raster {
            width: p.width,
            height: p.height,
            tris: 0,
            variants: p.variants,
            max_tris: p.max_tris,
            seed,
            color: NO_IMG,
            hash: NO_IMG,
            depth: NO_IMG,
            textures: Vec::new(),
            sampler: vk::NULL,
            render_pass: vk::NULL,
            framebuffer: vk::NULL,
            vs: vk::NULL,
            fs: vk::NULL,
            set_layout: vk::NULL,
            layout: vk::NULL,
            opaque: vk::NULL,
            glass: vk::NULL,
            set: vk::NULL,
            vertices: Buf::NONE,
            scenes: Vec::new(),
            ref_base: 0,
        };
        match self.raster_objects(f, &mut r, p) {
            Ok(()) => Ok(r),
            Err(e) => {
                r.destroy(self);
                Err(e)
            }
        }
    }

    fn raster_objects(&self, f: &Frames, r: &mut Raster, p: RasterPlan) -> Result<(), GpuError> {
        let (d, device) = (*self.fns(), self.device());
        let target = vk::IMAGE_USAGE_COLOR_ATTACHMENT | vk::IMAGE_USAGE_TRANSFER_SRC;
        r.color = self.image(p.width, p.height, 1, vk::FORMAT_RGBA8_UNORM, target, vk::ASPECT_COLOR)?;
        r.hash = self.image(p.width, p.height, 1, vk::FORMAT_R32_UINT, target, vk::ASPECT_COLOR)?;
        r.depth = self.image(p.width, p.height, 1, vk::FORMAT_D16_UNORM, vk::IMAGE_USAGE_DEPTH_ATTACHMENT, vk::ASPECT_DEPTH)?;
        // The textures, every mip level uploaded.
        let mips = scene::TEXTURE_LOG2 + 1;
        let side = 1u32 << scene::TEXTURE_LOG2;
        for t in 0..2u32 {
            let img = self.image(side, side, mips, vk::FORMAT_RGBA8_UNORM, vk::IMAGE_USAGE_SAMPLED | vk::IMAGE_USAGE_TRANSFER_DST, vk::ASPECT_COLOR)?;
            let image = img.image;
            r.textures.push(img);
            let levels = scene::texture((r.seed as u32) ^ t.wrapping_mul(kernel::GOLD), scene::TEXTURE_LOG2);
            let bytes: Vec<u8> = levels.iter().flatten().flat_map(|w| w.to_le_bytes()).collect();
            // SAFETY: mapped, large enough (sized for the textures), not in use.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), f.staging.ptr.cast::<u8>(), bytes.len()) };
            let mut regions = Vec::new();
            let mut at = 0u64;
            for (l, level) in levels.iter().enumerate() {
                let s = side >> l;
                regions.push(vk::BufferImageCopy {
                    bufferOffset: at,
                    bufferRowLength: 0,
                    bufferImageHeight: 0,
                    imageSubresource: [vk::ASPECT_COLOR, l as u32, 0, 1],
                    imageOffset: [0; 3],
                    imageExtent: [s, s, 1],
                });
                at += level.len() as u64 * 4;
            }
            self.submit_wait(f.setup_cb, f.setup_fence, SETUP_WAIT, |d, cb| {
                image_barrier(d, cb, image, mips, (vk::PIPELINE_STAGE_TOP, 0, vk::LAYOUT_UNDEFINED), (vk::PIPELINE_STAGE_TRANSFER, vk::ACCESS_TRANSFER_WRITE, vk::LAYOUT_TRANSFER_DST));
                // SAFETY: the image is in the transfer-destination layout; the regions fit.
                unsafe { (d.cmd_copy_buffer_to_image)(cb, f.staging.buffer, image, vk::LAYOUT_TRANSFER_DST, regions.len() as u32, regions.as_ptr()) };
                image_barrier(
                    d,
                    cb,
                    image,
                    mips,
                    (vk::PIPELINE_STAGE_TRANSFER, vk::ACCESS_TRANSFER_WRITE, vk::LAYOUT_TRANSFER_DST),
                    (0x80, vk::ACCESS_SHADER_READ, vk::LAYOUT_SHADER_READ),
                );
            })?;
        }
        let si = vk::SamplerCreateInfo {
            sType: vk::ST_SAMPLER_CREATE_INFO,
            pNext: null(),
            flags: 0,
            magFilter: vk::FILTER_LINEAR,
            minFilter: vk::FILTER_LINEAR,
            mipmapMode: vk::MIPMAP_LINEAR,
            addressModeU: vk::ADDRESS_REPEAT,
            addressModeV: vk::ADDRESS_REPEAT,
            addressModeW: vk::ADDRESS_REPEAT,
            mipLodBias: 0.0,
            anisotropyEnable: 0,
            maxAnisotropy: 1.0,
            compareEnable: 0,
            compareOp: 0,
            minLod: 0.0,
            maxLod: mips as f32,
            borderColor: 0,
            unnormalizedCoordinates: 0,
        };
        // SAFETY: valid create info.
        check(unsafe { (d.create_sampler)(device, &si, null(), &mut r.sampler) }, "creating a sampler")?;
        // The render pass: colour and hash cleared, kept and left for the copy;
        // depth cleared and dropped.
        let color_att = |format: u32| vk::AttachmentDescription {
            flags: 0,
            format,
            samples: vk::SAMPLES_1,
            loadOp: vk::LOAD_OP_CLEAR,
            storeOp: vk::STORE_OP_STORE,
            stencilLoadOp: vk::LOAD_OP_DONT_CARE,
            stencilStoreOp: vk::STORE_OP_DONT_CARE,
            initialLayout: vk::LAYOUT_UNDEFINED,
            finalLayout: vk::LAYOUT_TRANSFER_SRC,
        };
        let atts = [
            color_att(vk::FORMAT_RGBA8_UNORM),
            color_att(vk::FORMAT_R32_UINT),
            vk::AttachmentDescription {
                flags: 0,
                format: vk::FORMAT_D16_UNORM,
                samples: vk::SAMPLES_1,
                loadOp: vk::LOAD_OP_CLEAR,
                storeOp: vk::STORE_OP_DONT_CARE,
                stencilLoadOp: vk::LOAD_OP_DONT_CARE,
                stencilStoreOp: vk::STORE_OP_DONT_CARE,
                initialLayout: vk::LAYOUT_UNDEFINED,
                finalLayout: vk::LAYOUT_DEPTH_ATTACHMENT,
            },
        ];
        let colors = [
            vk::AttachmentReference { attachment: 0, layout: vk::LAYOUT_COLOR_ATTACHMENT },
            vk::AttachmentReference { attachment: 1, layout: vk::LAYOUT_COLOR_ATTACHMENT },
        ];
        let depth = vk::AttachmentReference { attachment: 2, layout: vk::LAYOUT_DEPTH_ATTACHMENT };
        let subpass = vk::SubpassDescription {
            flags: 0,
            pipelineBindPoint: vk::BIND_POINT_GRAPHICS,
            inputAttachmentCount: 0,
            pInputAttachments: null(),
            colorAttachmentCount: 2,
            pColorAttachments: colors.as_ptr(),
            pResolveAttachments: null(),
            pDepthStencilAttachment: &depth,
            preserveAttachmentCount: 0,
            pPreserveAttachments: null(),
        };
        let fragment_tests = vk::PIPELINE_STAGE_EARLY_FRAGMENT_TESTS | vk::PIPELINE_STAGE_LATE_FRAGMENT_TESTS;
        let deps = [
            // Everything before (the last frame's copies) before this one's writes.
            vk::SubpassDependency {
                srcSubpass: vk::SUBPASS_EXTERNAL,
                dstSubpass: 0,
                srcStageMask: vk::PIPELINE_STAGE_ALL_COMMANDS,
                dstStageMask: vk::PIPELINE_STAGE_COLOR_OUTPUT | fragment_tests,
                srcAccessMask: vk::ACCESS_MEMORY_WRITE,
                dstAccessMask: vk::ACCESS_COLOR_WRITE | vk::ACCESS_DEPTH_READ | vk::ACCESS_DEPTH_WRITE,
                dependencyFlags: 0,
            },
            // This frame's targets before the copy.
            vk::SubpassDependency {
                srcSubpass: 0,
                dstSubpass: vk::SUBPASS_EXTERNAL,
                srcStageMask: vk::PIPELINE_STAGE_COLOR_OUTPUT,
                dstStageMask: vk::PIPELINE_STAGE_TRANSFER,
                srcAccessMask: vk::ACCESS_COLOR_WRITE,
                dstAccessMask: vk::ACCESS_TRANSFER_READ,
                dependencyFlags: 0,
            },
        ];
        let rp = vk::RenderPassCreateInfo {
            sType: vk::ST_RENDER_PASS_CREATE_INFO,
            pNext: null(),
            flags: 0,
            attachmentCount: 3,
            pAttachments: atts.as_ptr(),
            subpassCount: 1,
            pSubpasses: &subpass,
            dependencyCount: 2,
            pDependencies: deps.as_ptr(),
        };
        // SAFETY: valid create info.
        check(unsafe { (d.create_render_pass)(device, &rp, null(), &mut r.render_pass) }, "creating the render pass")?;
        let views = [r.color.view, r.hash.view, r.depth.view];
        let fb = vk::FramebufferCreateInfo {
            sType: vk::ST_FRAMEBUFFER_CREATE_INFO,
            pNext: null(),
            flags: 0,
            renderPass: r.render_pass,
            attachmentCount: 3,
            pAttachments: views.as_ptr(),
            width: p.width,
            height: p.height,
            layers: 1,
        };
        // SAFETY: valid create info.
        check(unsafe { (d.create_framebuffer)(device, &fb, null(), &mut r.framebuffer) }, "creating the framebuffer")?;
        // The textures in the set.
        let tex = (vk::DESCRIPTOR_COMBINED_IMAGE_SAMPLER, vk::STAGE_FRAGMENT);
        r.set_layout = self.descriptor_layout(&[tex, tex])?;
        r.layout = self.pipeline_layout(r.set_layout, ScenePush::SIZE, vk::STAGE_FRAGMENT)?;
        r.set = self.alloc_set(f.pool, r.set_layout)?;
        let infos: Vec<vk::DescriptorImageInfo> =
            r.textures.iter().map(|t| vk::DescriptorImageInfo { sampler: r.sampler, imageView: t.view, imageLayout: vk::LAYOUT_SHADER_READ }).collect();
        let writes: Vec<vk::WriteDescriptorSet> = infos
            .iter()
            .enumerate()
            .map(|(i, info)| vk::WriteDescriptorSet {
                sType: vk::ST_WRITE_DESCRIPTOR_SET,
                pNext: null(),
                dstSet: r.set,
                dstBinding: i as u32,
                dstArrayElement: 0,
                descriptorCount: 1,
                descriptorType: vk::DESCRIPTOR_COMBINED_IMAGE_SAMPLER,
                pImageInfo: (info as *const vk::DescriptorImageInfo).cast(),
                pBufferInfo: null(),
                pTexelBufferView: null(),
            })
            .collect();
        // SAFETY: valid writes into a fresh set.
        unsafe { (d.update_descriptor_sets)(device, writes.len() as u32, writes.as_ptr(), 0, null()) };
        r.vs = self.shader_module(&scene_shader::scene_vertex())?;
        r.fs = self.shader_module(&self.shaders.fragment)?;
        r.opaque = self.graphics_pipeline(r, false)?;
        r.glass = self.graphics_pipeline(r, true)?;
        r.vertices = self.device_buffer(
            u64::from(p.max_tris) * 3 * u64::from(scene::VERTEX_BYTES) * u64::from(p.variants),
            vk::BUFFER_USAGE_VERTEX | vk::BUFFER_USAGE_TRANSFER_DST,
            false,
        )?;
        self.fill_scenes(f, r, p.tris)
    }

    /// The scenes with `tris` triangles each, uploaded.
    fn fill_scenes(&self, f: &Frames, r: &mut Raster, tris: u32) -> Result<(), GpuError> {
        let tris = tris.clamp(1, r.max_tris);
        let per = u64::from(r.max_tris) * 3 * u64::from(scene::VERTEX_BYTES);
        let mut scenes = Vec::new();
        for v in 0..r.variants {
            let s = scene::scene(r.seed.wrapping_add(u64::from(v) * 0x9E37), tris);
            self.upload(f, r.vertices.buffer, per * u64::from(v), &s.bytes())?;
            let base = (per / u64::from(scene::VERTEX_BYTES)) as u32 * v;
            scenes.push(s.draws.iter().map(|d| Draw { first: d.first + base, ..*d }).collect());
        }
        r.scenes = scenes;
        r.tris = tris;
        Ok(())
    }

    fn graphics_pipeline(&self, r: &Raster, glass: bool) -> Result<Handle, GpuError> {
        let entry = std::ffi::CString::new(scene_shader::ENTRY).unwrap_or_default();
        let stage = |stage: u32, module: Handle| vk::PipelineShaderStageCreateInfo {
            sType: vk::ST_PIPELINE_SHADER_STAGE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            stage,
            module,
            pName: entry.as_ptr(),
            pSpecializationInfo: null(),
        };
        let stages = [stage(vk::STAGE_VERTEX, r.vs), stage(vk::STAGE_FRAGMENT, r.fs)];
        let binding = vk::VertexInputBindingDescription { binding: 0, stride: scene::VERTEX_BYTES, inputRate: 0 };
        let attrs = [
            vk::VertexInputAttributeDescription { location: 0, binding: 0, format: vk::FORMAT_RGBA32_SFLOAT, offset: 0 },
            vk::VertexInputAttributeDescription { location: 1, binding: 0, format: vk::FORMAT_RGBA32_SFLOAT, offset: 16 },
        ];
        let vi = vk::PipelineVertexInputStateCreateInfo {
            sType: vk::ST_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            vertexBindingDescriptionCount: 1,
            pVertexBindingDescriptions: &binding,
            vertexAttributeDescriptionCount: 2,
            pVertexAttributeDescriptions: attrs.as_ptr(),
        };
        let ia = vk::PipelineInputAssemblyStateCreateInfo {
            sType: vk::ST_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            topology: vk::TOPOLOGY_TRIANGLE_LIST,
            primitiveRestartEnable: 0,
        };
        let viewport = vk::Viewport { x: 0.0, y: 0.0, width: r.width as f32, height: r.height as f32, minDepth: 0.0, maxDepth: 1.0 };
        let scissor = vk::Rect2D { offset: [0, 0], extent: [r.width, r.height] };
        let vp = vk::PipelineViewportStateCreateInfo {
            sType: vk::ST_PIPELINE_VIEWPORT_STATE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            viewportCount: 1,
            pViewports: &viewport,
            scissorCount: 1,
            pScissors: &scissor,
        };
        let rs = vk::PipelineRasterizationStateCreateInfo {
            sType: vk::ST_PIPELINE_RASTERIZATION_STATE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            depthClampEnable: 0,
            rasterizerDiscardEnable: 0,
            polygonMode: 0,
            cullMode: 0,
            frontFace: 0,
            depthBiasEnable: 0,
            depthBiasConstantFactor: 0.0,
            depthBiasClamp: 0.0,
            depthBiasSlopeFactor: 0.0,
            lineWidth: 1.0,
        };
        let ms = vk::PipelineMultisampleStateCreateInfo {
            sType: vk::ST_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            rasterizationSamples: vk::SAMPLES_1,
            sampleShadingEnable: 0,
            minSampleShading: 0.0,
            pSampleMask: null(),
            alphaToCoverageEnable: 0,
            alphaToOneEnable: 0,
        };
        let ds = vk::PipelineDepthStencilStateCreateInfo {
            sType: vk::ST_PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            depthTestEnable: 1,
            depthWriteEnable: u32::from(!glass),
            depthCompareOp: vk::COMPARE_LESS,
            depthBoundsTestEnable: 0,
            stencilTestEnable: 0,
            stencil: [0; 14],
            minDepthBounds: 0.0,
            maxDepthBounds: 1.0,
        };
        let plain = |mask: u32| vk::PipelineColorBlendAttachmentState {
            blendEnable: 0,
            srcColorBlendFactor: vk::BLEND_ONE,
            dstColorBlendFactor: 0,
            colorBlendOp: 0,
            srcAlphaBlendFactor: vk::BLEND_ONE,
            dstAlphaBlendFactor: 0,
            alphaBlendOp: 0,
            colorWriteMask: mask,
        };
        let blends = if glass {
            [
                vk::PipelineColorBlendAttachmentState {
                    blendEnable: 1,
                    srcColorBlendFactor: vk::BLEND_SRC_ALPHA,
                    dstColorBlendFactor: vk::BLEND_ONE_MINUS_SRC_ALPHA,
                    colorBlendOp: 0,
                    srcAlphaBlendFactor: vk::BLEND_ONE,
                    dstAlphaBlendFactor: vk::BLEND_ONE_MINUS_SRC_ALPHA,
                    alphaBlendOp: 0,
                    colorWriteMask: vk::COLOR_RGBA,
                },
                // See-through surfaces leave the hash of the surface behind them.
                plain(0),
            ]
        } else {
            [plain(vk::COLOR_RGBA), plain(vk::COLOR_RGBA)]
        };
        let cb = vk::PipelineColorBlendStateCreateInfo {
            sType: vk::ST_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            logicOpEnable: 0,
            logicOp: 0,
            attachmentCount: 2,
            pAttachments: blends.as_ptr(),
            blendConstants: [0.0; 4],
        };
        let info = vk::GraphicsPipelineCreateInfo {
            sType: vk::ST_GRAPHICS_PIPELINE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            stageCount: 2,
            pStages: stages.as_ptr(),
            pVertexInputState: &vi,
            pInputAssemblyState: &ia,
            pTessellationState: null(),
            pViewportState: &vp,
            pRasterizationState: &rs,
            pMultisampleState: &ms,
            pDepthStencilState: &ds,
            pColorBlendState: &cb,
            pDynamicState: null(),
            layout: r.layout,
            renderPass: r.render_pass,
            subpass: 0,
            basePipelineHandle: vk::NULL,
            basePipelineIndex: -1,
        };
        let mut h = vk::NULL;
        // SAFETY: valid create info; every structure lives until the call returns.
        check(unsafe { (self.fns().create_graphics_pipelines)(self.device(), vk::NULL, 1, &info, null(), &mut h) }, "building a graphics pipeline")?;
        Ok(h)
    }

    fn build_rays(&self, f: &Frames, p: RaysPlan, seed: u64, ref_base: u32) -> Result<Rays, GpuError> {
        let mut r = Rays {
            width: p.width,
            height: p.height,
            bounces: p.bounces.max(1),
            variants: p.variants,
            module: vk::NULL,
            set_layout: vk::NULL,
            layout: vk::NULL,
            pipeline: vk::NULL,
            accels: Vec::new(),
            bufs: Vec::new(),
            ref_base,
        };
        match self.ray_objects(f, &mut r, p, seed) {
            Ok(()) => Ok(r),
            Err(e) => {
                r.destroy(self);
                Err(e)
            }
        }
    }

    fn address(&self, b: &Buf) -> u64 {
        let Some(rf) = self.ray_fns else { return 0 };
        let info = vk::BufferDeviceAddressInfo { sType: vk::ST_BUFFER_DEVICE_ADDRESS_INFO, pNext: null(), buffer: b.buffer };
        // SAFETY: a buffer created with the device address usage, its memory
        // allocated with the device address flag.
        unsafe { (rf.get_buffer_device_address)(self.device(), &info) }
    }

    /// An acceleration structure for `geometry` of `count` primitives, built
    /// into `cb` (recorded by the caller): its handle, and the buffers it keeps.
    fn accel(&self, r: &mut Rays, kind: u32, geometry: &vk::AsGeometry, count: u32) -> Result<(Handle, u64, u64), GpuError> {
        let rf = self.ray_fns.ok_or_else(|| GpuError::Other("no ray query functions".into()))?;
        let info = vk::AsBuildGeometryInfo {
            sType: vk::ST_AS_BUILD_GEOMETRY_INFO,
            pNext: null(),
            kind,
            flags: vk::BUILD_PREFER_FAST_TRACE,
            mode: 0,
            srcAccelerationStructure: vk::NULL,
            dstAccelerationStructure: vk::NULL,
            geometryCount: 1,
            pGeometries: geometry,
            ppGeometries: null(),
            scratchData: 0,
        };
        let mut sizes = vk::AsBuildSizesInfo { sType: vk::ST_AS_BUILD_SIZES_INFO, pNext: null(), accelerationStructureSize: 0, updateScratchSize: 0, buildScratchSize: 0 };
        // SAFETY: valid build info; the sizes are written.
        unsafe { (rf.get_as_build_sizes)(self.device(), vk::BUILD_TYPE_DEVICE, &info, &count, &mut sizes) };
        if sizes.accelerationStructureSize == 0 {
            return Err(GpuError::Other("the driver gave no size for an acceleration structure".into()));
        }
        let store = self.device_buffer(sizes.accelerationStructureSize, vk::BUFFER_USAGE_AS_STORAGE | vk::BUFFER_USAGE_DEVICE_ADDRESS, true)?;
        let buffer = store.buffer;
        r.bufs.push(store);
        let ci = vk::AsCreateInfo {
            sType: vk::ST_AS_CREATE_INFO,
            pNext: null(),
            createFlags: 0,
            buffer,
            offset: 0,
            size: sizes.accelerationStructureSize,
            kind,
            deviceAddress: 0,
        };
        let mut h = vk::NULL;
        // SAFETY: valid create info on a buffer made for it.
        check(unsafe { (rf.create_as)(self.device(), &ci, null(), &mut h) }, "creating an acceleration structure")?;
        r.accels.push(h);
        let scratch = self.device_buffer(sizes.buildScratchSize + vk::AS_SCRATCH_ALIGN, vk::BUFFER_USAGE_STORAGE | vk::BUFFER_USAGE_DEVICE_ADDRESS, true)?;
        let at = self.address(&scratch).div_ceil(vk::AS_SCRATCH_ALIGN) * vk::AS_SCRATCH_ALIGN;
        r.bufs.push(scratch);
        let ai = vk::AsDeviceAddressInfo { sType: vk::ST_AS_DEVICE_ADDRESS_INFO, pNext: null(), accelerationStructure: h };
        // SAFETY: the structure was just created.
        let addr = unsafe { (rf.get_as_device_address)(self.device(), &ai) };
        Ok((h, at, addr))
    }

    fn ray_objects(&self, f: &Frames, r: &mut Rays, p: RaysPlan, seed: u64) -> Result<(), GpuError> {
        let rf = self.ray_fns.ok_or_else(|| GpuError::Other("no ray query functions".into()))?;
        let input = vk::BUFFER_USAGE_AS_BUILD_INPUT | vk::BUFFER_USAGE_DEVICE_ADDRESS;
        // The mesh's corners, where the build reads them.
        let mesh = scene::ray_mesh(seed, p.mesh_tris);
        let verts = self.buffer_for(&self.mem_props, (mesh.len() * 4) as u64, input, true, true)?;
        // SAFETY: mapped, sized for the mesh.
        unsafe { std::ptr::copy_nonoverlapping(mesh.as_ptr(), verts.ptr.cast::<f32>(), mesh.len()) };
        let verts_at = self.address(&verts);
        r.bufs.push(verts);
        let triangles = vk::AsGeometry {
            sType: vk::ST_AS_GEOMETRY,
            pNext: null(),
            geometryType: vk::GEOMETRY_TRIANGLES,
            geometry: vk::AsGeometryData {
                triangles: vk::AsTrianglesData {
                    sType: vk::ST_AS_GEOMETRY_TRIANGLES_DATA,
                    pNext: null(),
                    vertexFormat: vk::FORMAT_RGB32_SFLOAT,
                    vertexData: verts_at,
                    vertexStride: 12,
                    maxVertex: p.mesh_tris * 3 - 1,
                    indexType: vk::INDEX_TYPE_NONE,
                    indexData: 0,
                    transformData: 0,
                },
            },
            flags: vk::GEOMETRY_OPAQUE,
        };
        let (bottom, bottom_scratch, bottom_addr) = self.accel(r, vk::AS_TYPE_BOTTOM, &triangles, p.mesh_tris)?;
        // The placements.
        let placed: Vec<vk::AsInstance> = scene::ray_instances(seed, p.instances)
            .iter()
            .map(|i| vk::AsInstance {
                transform: i.transform,
                custom_and_mask: (i.custom & 0x00FF_FFFF) | 0xFF << 24,
                offset_and_flags: (vk::INSTANCE_CULL_DISABLE | vk::INSTANCE_FORCE_OPAQUE) << 24,
                reference: bottom_addr,
            })
            .collect();
        let inst = self.buffer_for(&self.mem_props, (placed.len() * std::mem::size_of::<vk::AsInstance>()) as u64, input, true, true)?;
        // SAFETY: mapped, sized for the placements.
        unsafe { std::ptr::copy_nonoverlapping(placed.as_ptr(), inst.ptr.cast::<vk::AsInstance>(), placed.len()) };
        let inst_at = self.address(&inst);
        r.bufs.push(inst);
        let instances = vk::AsGeometry {
            sType: vk::ST_AS_GEOMETRY,
            pNext: null(),
            geometryType: vk::GEOMETRY_INSTANCES,
            geometry: vk::AsGeometryData {
                instances: vk::AsInstancesData { sType: vk::ST_AS_GEOMETRY_INSTANCES_DATA, pNext: null(), arrayOfPointers: 0, data: inst_at, _pad: [0; 4] },
            },
            flags: vk::GEOMETRY_OPAQUE,
        };
        let (top, top_scratch, _) = self.accel(r, vk::AS_TYPE_TOP, &instances, p.instances)?;
        let build = |kind: u32, geometry: &vk::AsGeometry, dst: Handle, scratch: u64| vk::AsBuildGeometryInfo {
            sType: vk::ST_AS_BUILD_GEOMETRY_INFO,
            pNext: null(),
            kind,
            flags: vk::BUILD_PREFER_FAST_TRACE,
            mode: 0,
            srcAccelerationStructure: vk::NULL,
            dstAccelerationStructure: dst,
            geometryCount: 1,
            pGeometries: geometry,
            ppGeometries: null(),
            scratchData: scratch,
        };
        let b_info = build(vk::AS_TYPE_BOTTOM, &triangles, bottom, bottom_scratch);
        let t_info = build(vk::AS_TYPE_TOP, &instances, top, top_scratch);
        let b_range = vk::AsBuildRangeInfo { primitiveCount: p.mesh_tris, primitiveOffset: 0, firstVertex: 0, transformOffset: 0 };
        let t_range = vk::AsBuildRangeInfo { primitiveCount: p.instances, primitiveOffset: 0, firstVertex: 0, transformOffset: 0 };
        let b_ranges = [&raw const b_range];
        let t_ranges = [&raw const t_range];
        self.submit_wait(f.setup_cb, f.setup_fence, SETUP_WAIT, |d, cb| {
            // SAFETY: valid build infos whose structures, inputs and scratch live
            // until the wait below returns.
            unsafe { (rf.cmd_build_as)(cb, 1, &b_info, b_ranges.as_ptr()) };
            barrier(d, cb, vk::PIPELINE_STAGE_AS_BUILD, vk::PIPELINE_STAGE_AS_BUILD, vk::ACCESS_AS_WRITE, vk::ACCESS_AS_READ);
            // SAFETY: as above.
            unsafe { (rf.cmd_build_as)(cb, 1, &t_info, t_ranges.as_ptr()) };
            barrier(d, cb, vk::PIPELINE_STAGE_AS_BUILD, vk::PIPELINE_STAGE_COMPUTE, vk::ACCESS_AS_WRITE, vk::ACCESS_AS_READ);
        })?;
        r.module = self.shader_module(&scene_shader::rays())?;
        r.set_layout = self.ray_set_layout()?;
        r.layout = self.pipeline_layout(r.set_layout, RayPush::SIZE, vk::STAGE_COMPUTE)?;
        r.pipeline = self.compute_pipeline(r.module, r.layout)?;
        Ok(())
    }

    fn write_ray_set(&self, set: Handle, r: &Rays, frame: &Buf) {
        let Some(&top) = r.accels.last() else { return };
        let accel = vk::WriteDescriptorSetAs { sType: vk::ST_WRITE_DESCRIPTOR_SET_AS, pNext: null(), count: 1, pAccelerationStructures: &top };
        let w = vk::WriteDescriptorSet {
            sType: vk::ST_WRITE_DESCRIPTOR_SET,
            pNext: (&raw const accel).cast(),
            dstSet: set,
            dstBinding: 0,
            dstArrayElement: 0,
            descriptorCount: 1,
            descriptorType: vk::DESCRIPTOR_ACCELERATION_STRUCTURE,
            pImageInfo: null(),
            pBufferInfo: null(),
            pTexelBufferView: null(),
        };
        // SAFETY: a valid write into a set of this device.
        unsafe { (self.fns().update_descriptor_sets)(self.device(), 1, &w, 0, null()) };
        self.write_buffers(set, 1, &[frame]);
    }

    /// Words in a frame of `work`; 0 when it isn't set up.
    pub fn frame_words(&self, work: Work) -> u32 {
        let Some(f) = &self.frames else { return 0 };
        match work {
            Work::Scene => f.raster.as_ref().map_or(0, Raster::words),
            Work::Rays => f.rays.as_ref().map_or(0, Rays::words),
            Work::Compute => 0,
        }
    }

    /// Whether `work` is set up and can run.
    pub fn frames_ready(&self, work: Work) -> bool {
        self.frame_words(work) > 0
    }

    /// Records frame `job` into `cb`: the picture into slot `slot`'s frame
    /// buffer, then the check (or, `to_staging`, a copy for the CPU).
    fn record_frame(&self, f: &Frames, d: &DeviceFns, cb: Dispatchable, slot: usize, job: FrameJob, to_staging: bool) {
        let s = &f.slots[slot];
        let all = vk::PIPELINE_STAGE_ALL_COMMANDS;
        barrier(d, cb, all, all, vk::ACCESS_MEMORY_WRITE, vk::ACCESS_MEMORY_READ | vk::ACCESS_MEMORY_WRITE);
        let tag_word = kernel::tag_word(job.tag);
        let (words, lo, hi, ref_base) = match (job.work, &f.raster, &f.rays) {
            (Work::Scene, Some(r), _) => {
                let clears = [
                    vk::ClearValue { words: [0.1f32.to_bits(), 0.15f32.to_bits(), 0.2f32.to_bits(), 1.0f32.to_bits()] },
                    vk::ClearValue { words: [0; 4] },
                    vk::ClearValue { words: [1.0f32.to_bits(), 0, 0, 0] },
                ];
                let begin = vk::RenderPassBeginInfo {
                    sType: vk::ST_RENDER_PASS_BEGIN_INFO,
                    pNext: null(),
                    renderPass: r.render_pass,
                    framebuffer: r.framebuffer,
                    renderArea: vk::Rect2D { offset: [0, 0], extent: [r.width, r.height] },
                    clearValueCount: 3,
                    pClearValues: clears.as_ptr(),
                };
                let push = ScenePush { tag_word, flip: job.flip, width: r.width }.words();
                let zero = 0u64;
                // SAFETY: a command buffer being recorded; every object is this
                // device's and every struct lives until its call returns.
                unsafe {
                    (d.cmd_begin_render_pass)(cb, &begin, 0);
                    (d.cmd_bind_pipeline)(cb, vk::BIND_POINT_GRAPHICS, r.opaque);
                    (d.cmd_bind_descriptor_sets)(cb, vk::BIND_POINT_GRAPHICS, r.layout, 0, 1, &r.set, 0, null());
                    (d.cmd_push_constants)(cb, r.layout, vk::STAGE_FRAGMENT, 0, ScenePush::SIZE, push.as_ptr().cast());
                    (d.cmd_bind_vertex_buffers)(cb, 0, 1, &r.vertices.buffer, &zero);
                    let mut glass = false;
                    for draw in &r.scenes[(job.variant % r.variants) as usize] {
                        if draw.glass && !glass {
                            (d.cmd_bind_pipeline)(cb, vk::BIND_POINT_GRAPHICS, r.glass);
                            glass = true;
                        }
                        (d.cmd_draw)(cb, draw.count, 1, draw.first, 0);
                    }
                    (d.cmd_end_render_pass)(cb);
                }
                let px = r.width * r.height;
                copy_image(d, cb, r.color.image, s.frame.buffer, 0, r.width, r.height);
                copy_image(d, cb, r.hash.image, s.frame.buffer, u64::from(px) * 4, r.width, r.height);
                (r.words(), px, 2 * px, r.ref_base + (job.variant % r.variants) * r.words())
            }
            (Work::Rays, _, Some(r)) => {
                let push = RayPush { width: r.width, height: r.height, bounces: r.bounces, tag_word, flip: job.flip, view: job.variant % r.variants }.words();
                // SAFETY: as above.
                unsafe {
                    (d.cmd_bind_pipeline)(cb, vk::BIND_POINT_COMPUTE, r.pipeline);
                    (d.cmd_bind_descriptor_sets)(cb, vk::BIND_POINT_COMPUTE, r.layout, 0, 1, &s.ray_set, 0, null());
                    (d.cmd_push_constants)(cb, r.layout, vk::STAGE_COMPUTE, 0, RayPush::SIZE, push.as_ptr().cast());
                    (d.cmd_dispatch)(cb, r.words().div_ceil(kernel::GROUP), 1, 1);
                }
                (r.words(), 0, r.words(), r.ref_base + (job.variant % r.variants) * r.words())
            }
            // Not set up: the caller checks first; nothing is recorded.
            _ => return,
        };
        let src = vk::PIPELINE_STAGE_TRANSFER | vk::PIPELINE_STAGE_COMPUTE;
        barrier(d, cb, src, src, vk::ACCESS_TRANSFER_WRITE | vk::ACCESS_SHADER_WRITE, vk::ACCESS_SHADER_READ | vk::ACCESS_TRANSFER_READ);
        if to_staging {
            copy_buffer(d, cb, s.frame.buffer, f.staging.buffer, 0, 0, u64::from(words) * 4);
            barrier(d, cb, vk::PIPELINE_STAGE_TRANSFER, vk::PIPELINE_STAGE_HOST, vk::ACCESS_TRANSFER_WRITE, vk::ACCESS_HOST_READ);
            return;
        }
        let threads = (words.div_ceil(kernel::GROUP) * kernel::GROUP).min(CHECK_THREADS);
        let push = ComparePush { words, threads, tag_word, xor_lo: lo, xor_hi: hi, marker: job.marker(), ref_base }.words();
        // SAFETY: as above.
        unsafe {
            (d.cmd_bind_pipeline)(cb, vk::BIND_POINT_COMPUTE, f.compare_pipeline);
            (d.cmd_bind_descriptor_sets)(cb, vk::BIND_POINT_COMPUTE, f.compare_layout, 0, 1, &s.compare_set, 0, null());
            (d.cmd_push_constants)(cb, f.compare_layout, vk::STAGE_COMPUTE, 0, ComparePush::SIZE, push.as_ptr().cast());
            (d.cmd_dispatch)(cb, threads / kernel::GROUP, 1, 1);
        }
        barrier(d, cb, vk::PIPELINE_STAGE_COMPUTE, vk::PIPELINE_STAGE_HOST, vk::ACCESS_SHADER_WRITE, vk::ACCESS_HOST_READ);
    }

    fn frames_ref(&self) -> Result<&Frames, GpuError> {
        self.frames.as_ref().ok_or_else(|| GpuError::Other("the frame loads aren't set up".into()))
    }

    /// Submits frame `job` in frame slot `i` (which must be free).
    pub fn frame_submit(&mut self, i: usize, job: FrameJob) -> Result<(), GpuError> {
        if self.is_lost() {
            return Err(GpuError::Lost("earlier".into()));
        }
        if !self.frames_ready(job.work) {
            return Err(GpuError::Other(format!("the {} load isn't set up", job.work.id())));
        }
        let f = self.frames_ref()?;
        let s = &f.slots[i];
        // SAFETY: mapped, coherent, COUNTER_WORDS long; nothing on the GPU uses this slot now.
        scene::clear_counters(unsafe { std::slice::from_raw_parts_mut(s.counters.ptr, scene::COUNTER_WORDS) });
        let (cb, fence) = (s.cb, s.fence);
        let r = self.submit_cb(cb, fence, |d, cb| self.record_frame(f, d, cb, i, job, false));
        self.lost_on(r)?;
        if let Some(f) = self.frames.as_mut() {
            f.slots[i].pending = Some((job, Instant::now()));
        }
        Ok(())
    }

    /// Waits at most `timeout` for frame slot `i`; its job and time since
    /// submission when done. On [`GpuError::Timeout`] it stays pending.
    pub fn frame_wait(&mut self, i: usize, timeout: Duration) -> Result<(FrameJob, Duration), GpuError> {
        let f = self.frames_ref()?;
        let Some((job, at)) = f.slots[i].pending else {
            return Err(GpuError::Other("no frame to wait for".into()));
        };
        let fence = f.slots[i].fence;
        let r = self.wait_fence(fence, timeout);
        self.lost_on(r)?;
        if let Some(f) = self.frames.as_mut() {
            f.slots[i].pending = None;
        }
        Ok((job, at.elapsed()))
    }

    /// What frame slot `i`'s check found (its frame waited for).
    pub fn frame_errors(&self, i: usize, job: &FrameJob) -> Errors {
        let Ok(f) = self.frames_ref() else { return Errors::default() };
        // SAFETY: mapped, coherent; the GPU finished with it (waited for).
        let counters = unsafe { std::slice::from_raw_parts(f.slots[i].counters.ptr, scene::COUNTER_WORDS) };
        let what = match job.work {
            Work::Rays => "traced picture",
            _ => "rendered picture",
        };
        scene::frame_errors(counters, job.marker(), what)
    }

    pub fn frame_free_slot(&self) -> Option<usize> {
        let f = self.frames.as_ref()?;
        (0..f.slots.len()).find(|&i| f.slots[i].pending.is_none())
    }

    pub fn frame_oldest(&self) -> Option<usize> {
        let f = self.frames.as_ref()?;
        (0..f.slots.len()).filter(|&i| f.slots[i].pending.is_some()).min_by_key(|&i| f.slots[i].pending.map(|p| p.1))
    }

    /// Renders or traces `job` and reads the whole picture back (for a
    /// reference): the frame's words as the card wrote them, tags and all.
    /// Every frame slot must be free.
    pub fn frame_take(&mut self, job: FrameJob) -> Result<Vec<u32>, GpuError> {
        let words = self.frame_words(job.work) as usize;
        if words == 0 {
            return Err(GpuError::Other(format!("the {} load isn't set up", job.work.id())));
        }
        let f = self.frames_ref()?;
        let r = self.submit_wait(f.setup_cb, f.setup_fence, SETUP_WAIT, |d, cb| self.record_frame(f, d, cb, 0, job, true));
        self.lost_on(r)?;
        let f = self.frames_ref()?;
        // SAFETY: mapped, coherent, at least `words` long (sized for a frame); waited for.
        Ok(unsafe { std::slice::from_raw_parts(f.staging.ptr, words) }.to_vec())
    }

    /// Stores picture `variant` of `work`'s reference (untagged words).
    pub fn frame_set_reference(&mut self, work: Work, variant: u32, words: &[u32]) -> Result<(), GpuError> {
        let f = self.frames_ref()?;
        let (base, n) = match work {
            Work::Scene => f.raster.as_ref().map(|r| (r.ref_base, r.words())),
            Work::Rays => f.rays.as_ref().map(|r| (r.ref_base, r.words())),
            Work::Compute => None,
        }
        .ok_or_else(|| GpuError::Other(format!("the {} load isn't set up", work.id())))?;
        if words.len() != n as usize {
            return Err(GpuError::Other("a reference of the wrong size".into()));
        }
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let r = self.upload(f, f.refs.buffer, u64::from(base + variant * n) * 4, &bytes);
        self.lost_on(r)
    }

    /// The rendered scenes again with `tris` triangles each (calibration; the
    /// references are taken after it).
    pub fn scene_triangles(&mut self, tris: u32) -> Result<u32, GpuError> {
        let Some(mut f) = self.frames.take() else {
            return Err(GpuError::Other("the frame loads aren't set up".into()));
        };
        let r = match f.raster.as_mut() {
            Some(raster) => {
                let mut raster = std::mem::replace(raster, Raster::placeholder());
                let r = self.fill_scenes(&f, &mut raster, tris).map(|()| raster.tris);
                if let Some(slot) = f.raster.as_mut() {
                    *slot = raster;
                }
                r
            }
            None => Err(GpuError::Other("the rendered load isn't set up".into())),
        };
        self.frames = Some(f);
        self.lost_on(r)
    }

    /// The ray tracer's rays per pixel from now on (calibration).
    pub fn ray_bounces(&mut self, bounces: u32) {
        if let Some(r) = self.frames.as_mut().and_then(|f| f.rays.as_mut()) {
            r.bounces = bounces.max(1);
        }
    }

    /// The scene's triangles and the rays per pixel now.
    pub fn frame_detail(&self, work: Work) -> u32 {
        let Some(f) = &self.frames else { return 0 };
        match work {
            Work::Scene => f.raster.as_ref().map_or(0, |r| r.tris),
            Work::Rays => f.rays.as_ref().map_or(0, |r| r.bounces),
            Work::Compute => 0,
        }
    }

    /// The picture's size.
    pub fn frame_size(&self, work: Work) -> (u32, u32) {
        let Some(f) = &self.frames else { return (0, 0) };
        match work {
            Work::Scene => f.raster.as_ref().map_or((0, 0), |r| (r.width, r.height)),
            Work::Rays => f.rays.as_ref().map_or((0, 0), |r| (r.width, r.height)),
            Work::Compute => (0, 0),
        }
    }

    /// Drops a load that can't be used (its pictures don't repeat).
    pub fn frames_drop(&mut self, work: Work) {
        let Some(mut f) = self.frames.take() else { return };
        if !self.is_lost() {
            // SAFETY: a live device; nothing of ours may run while objects go.
            let _ = unsafe { (self.fns().device_wait_idle)(self.device()) };
        }
        match work {
            Work::Scene => {
                if let Some(r) = f.raster.take() {
                    r.destroy(self);
                }
            }
            Work::Rays => {
                if let Some(r) = f.rays.take() {
                    r.destroy(self);
                }
            }
            Work::Compute => {}
        }
        self.frames = Some(f);
    }
}

impl Raster {
    /// An empty one (every handle null), to swap with while the real one is
    /// worked on.
    fn placeholder() -> Raster {
        Raster {
            width: 0,
            height: 0,
            tris: 0,
            variants: 1,
            max_tris: 0,
            seed: 0,
            color: NO_IMG,
            hash: NO_IMG,
            depth: NO_IMG,
            textures: Vec::new(),
            sampler: vk::NULL,
            render_pass: vk::NULL,
            framebuffer: vk::NULL,
            vs: vk::NULL,
            fs: vk::NULL,
            set_layout: vk::NULL,
            layout: vk::NULL,
            opaque: vk::NULL,
            glass: vk::NULL,
            set: vk::NULL,
            vertices: Buf::NONE,
            scenes: Vec::new(),
            ref_base: 0,
        }
    }

    fn destroy(self, gpu: &Gpu) {
        let (d, device) = (gpu.fns(), gpu.device());
        // SAFETY: this device's objects, destroyed once, nothing running.
        unsafe {
            for p in [self.opaque, self.glass] {
                if p != vk::NULL {
                    (d.destroy_pipeline)(device, p, null());
                }
            }
            for m in [self.vs, self.fs] {
                if m != vk::NULL {
                    (d.destroy_shader_module)(device, m, null());
                }
            }
            if self.layout != vk::NULL {
                (d.destroy_pipeline_layout)(device, self.layout, null());
            }
            if self.set_layout != vk::NULL {
                (d.destroy_descriptor_set_layout)(device, self.set_layout, null());
            }
            if self.framebuffer != vk::NULL {
                (d.destroy_framebuffer)(device, self.framebuffer, null());
            }
            if self.render_pass != vk::NULL {
                (d.destroy_render_pass)(device, self.render_pass, null());
            }
            if self.sampler != vk::NULL {
                (d.destroy_sampler)(device, self.sampler, null());
            }
        }
        for img in self.textures.iter().chain([&self.color, &self.hash, &self.depth]) {
            gpu.free_image(img);
        }
        gpu.free(&self.vertices);
    }
}

impl Rays {
    fn destroy(self, gpu: &Gpu) {
        let (d, device) = (gpu.fns(), gpu.device());
        // SAFETY: this device's objects, destroyed once, nothing running.
        unsafe {
            if self.pipeline != vk::NULL {
                (d.destroy_pipeline)(device, self.pipeline, null());
            }
            if self.module != vk::NULL {
                (d.destroy_shader_module)(device, self.module, null());
            }
            if self.layout != vk::NULL {
                (d.destroy_pipeline_layout)(device, self.layout, null());
            }
            if self.set_layout != vk::NULL {
                (d.destroy_descriptor_set_layout)(device, self.set_layout, null());
            }
            if let Some(rf) = gpu.ray_fns {
                for a in self.accels.iter().rev() {
                    (rf.destroy_as)(device, *a, null());
                }
            }
        }
        for b in &self.bufs {
            gpu.free(b);
        }
    }
}

impl Frames {
    /// Destroys everything (the device idle, or lost).
    pub(crate) fn destroy(self, gpu: &Gpu) {
        if let Some(r) = self.raster {
            r.destroy(gpu);
        }
        if let Some(r) = self.rays {
            r.destroy(gpu);
        }
        let (d, device) = (gpu.fns(), gpu.device());
        for s in &self.slots {
            // SAFETY: this device's fence, nothing waiting on it.
            unsafe { (d.destroy_fence)(device, s.fence, null()) };
            gpu.free(&s.counters);
            gpu.free(&s.frame);
        }
        gpu.free(&self.refs);
        gpu.free(&self.staging);
        // SAFETY: this device's objects, destroyed once (command buffers go with
        // their pool, descriptor sets with theirs).
        unsafe {
            if self.setup_fence != vk::NULL {
                (d.destroy_fence)(device, self.setup_fence, null());
            }
            if self.compare_pipeline != vk::NULL {
                (d.destroy_pipeline)(device, self.compare_pipeline, null());
            }
            if self.compare_layout != vk::NULL {
                (d.destroy_pipeline_layout)(device, self.compare_layout, null());
            }
            if self.compare_set_layout != vk::NULL {
                (d.destroy_descriptor_set_layout)(device, self.compare_set_layout, null());
            }
            if self.compare_module != vk::NULL {
                (d.destroy_shader_module)(device, self.compare_module, null());
            }
            if self.pool != vk::NULL {
                (d.destroy_descriptor_pool)(device, self.pool, null());
            }
        }
    }
}
