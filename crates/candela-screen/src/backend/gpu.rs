//! The Direct3D 11 half both Windows backends share: a device on the monitor's
//! adapter, and the downscale of each captured picture.
//!
//! Per picture the GPU does the heavy lifting: the picture is copied into a
//! texture with a short mip chain, `GenerateMips` averages it down, and only the
//! smallest mip that still has at least [`GRID_LONG_SIDE`] pixels on its long
//! side (about 120 x 67) is copied to a staging texture and read by the CPU.

use super::CaptureError;
use super::dxgi::wide;
use super::formats::{self, Layout};
use crate::GRID_LONG_SIDE;
use crate::pipeline::{RawFrame, Rotation, mip_level};
use std::sync::Mutex;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_FORMAT_SUPPORT_MIP_AUTOGEN,
    D3D11_FORMAT_SUPPORT_RENDER_TARGET, D3D11_FORMAT_SUPPORT_TEXTURE2D, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_RESOURCE_MISC_GENERATE_MIPS, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11CreateDevice,
    ID3D11Device, ID3D11DeviceContext, ID3D11ShaderResourceView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
    DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_FORMAT_R10G10B10A2_UNORM,
    DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIAdapter1};

fn lost(message: impl Into<String>) -> CaptureError {
    CaptureError::lost(message)
}

fn failed(what: &str, e: &windows::core::Error) -> CaptureError {
    CaptureError::Lost {
        message: format!("{what}: {e}"),
        code: Some(e.code().0),
    }
}

pub(super) fn create_device(
    adapter: &IDXGIAdapter1,
) -> Result<(ID3D11Device, ID3D11DeviceContext), CaptureError> {
    let levels = [
        D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_10_1,
        D3D_FEATURE_LEVEL_10_0,
    ];
    let (mut device, mut context) = (None, None);
    // SAFETY: out-pointers to locals; with an explicit adapter the driver type must
    // be UNKNOWN.
    unsafe {
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
    }
    .map_err(|e| failed("creating a Direct3D 11 device", &e))?;
    match (device, context) {
        (Some(device), Some(context)) => Ok((device, context)),
        _ => Err(lost("Direct3D 11 returned no device")),
    }
}

/// The adapter for the log: `NVIDIA GeForce RTX 3070 (10de:2484)`.
pub(super) fn adapter_name(adapter: &IDXGIAdapter1) -> String {
    // SAFETY: plain query on a valid adapter.
    match unsafe { adapter.GetDesc1() } {
        Ok(d) => {
            let software = d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0;
            format!(
                "{} ({:04x}:{:04x}{})",
                wide(&d.Description),
                d.VendorId,
                d.DeviceId,
                if software { ", software" } else { "" }
            )
        }
        Err(e) => format!("an unknown adapter ({e})"),
    }
}

/// Why a captured picture couldn't be read.
pub(super) enum ReadError {
    /// Its format: one this code can't decode, or one the graphics card can't
    /// average.
    Format(String),
    /// Anything else (the device was lost, out of memory): the session is lost.
    Failed(CaptureError),
}

impl From<CaptureError> for ReadError {
    fn from(e: CaptureError) -> Self {
        Self::Failed(e)
    }
}

/// The picture sizes and formats logged last (see [`super::log_changed`]).
static LAST_PICTURE: Mutex<String> = Mutex::new(String::new());

/// Averages captured pictures down on the GPU and reads them back small.
pub(super) struct Downscaler {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    textures: Option<Textures>,
}

impl Downscaler {
    pub(super) fn new(device: ID3D11Device, context: ID3D11DeviceContext) -> Self {
        Self {
            device,
            context,
            textures: None,
        }
    }

    pub(super) fn device(&self) -> &ID3D11Device {
        &self.device
    }

    /// Averages `picture` down and reads back the small mip: all of it, or only
    /// its top-left `area` (width, height).
    pub(super) fn read_small(
        &mut self,
        picture: &ID3D11Texture2D,
        area: Option<(u32, u32)>,
        rotation: Rotation,
        sdr_white: f32,
    ) -> Result<RawFrame, ReadError> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: valid texture, out-pointer to a local.
        unsafe { picture.GetDesc(&mut desc) };
        let (width, height) = area.map_or((desc.Width, desc.Height), |(w, h)| {
            (w.min(desc.Width), h.min(desc.Height))
        });
        let (width, height) = (width.max(1), height.max(1));
        let textures = match self.textures.take() {
            Some(t) if t.fits(width, height, desc.Format) => t,
            _ => Textures::new(&self.device, width, height, desc.Format)?,
        };
        let t = self.textures.insert(textures);
        let source = D3D11_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: width,
            bottom: height,
            back: 1,
        };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: all resources belong to this device and live through the calls;
        // the box lies within the picture.
        unsafe {
            self.context
                .CopySubresourceRegion(&t.mips, 0, 0, 0, 0, picture, 0, Some(&source));
            self.context.GenerateMips(&t.view);
            self.context
                .CopySubresourceRegion(&t.staging, 0, 0, 0, 0, &t.mips, t.level, None);
            self.context
                .Map(&t.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(|e| failed("reading the picture back", &e))?;
        }
        let (w, h) = t.small;
        let row = w as usize * t.layout.bytes_per_pixel();
        let pitch = mapped.RowPitch as usize;
        let mut bytes = Vec::with_capacity(row * h as usize);
        if !mapped.pData.is_null() && pitch >= row {
            // SAFETY: Map succeeded, so pData points at `h` rows of `RowPitch` bytes
            // (the last row at least `row` bytes long) until Unmap.
            let data = unsafe {
                std::slice::from_raw_parts(
                    mapped.pData as *const u8,
                    pitch * (h as usize - 1) + row,
                )
            };
            for y in 0..h as usize {
                bytes.extend_from_slice(&data[y * pitch..y * pitch + row]);
            }
        }
        // SAFETY: the staging texture was mapped above.
        unsafe { self.context.Unmap(&t.staging, 0) };
        Ok(RawFrame {
            width: w,
            height: h,
            pixels: t.layout.pixels(bytes),
            rotation,
            sdr_white,
        })
    }
}

/// Whether `GenerateMips` works on `format` (a 2D texture that is also a render
/// target).
fn mips_supported(device: &ID3D11Device, format: DXGI_FORMAT) -> bool {
    let need = (D3D11_FORMAT_SUPPORT_TEXTURE2D.0
        | D3D11_FORMAT_SUPPORT_RENDER_TARGET.0
        | D3D11_FORMAT_SUPPORT_MIP_AUTOGEN.0) as u32;
    // SAFETY: plain query on a valid device.
    unsafe { device.CheckFormatSupport(format) }.is_ok_and(|support| support & need == need)
}

/// The format to average a `layout` picture in: its sRGB variant where the GPU
/// can (same bits and typeless family, so the copy is allowed, and
/// `GenerateMips` then averages in linear light), else the plain one.
/// R10G10B10A2 has no sRGB variant and is averaged as stored, gamma-encoded,
/// which is a little off only where light and dark meet. `None`: this GPU can't
/// average it.
fn mips_format(device: &ID3D11Device, layout: Layout) -> Option<DXGI_FORMAT> {
    // Averaging through an sRGB view needs feature level 10.1.
    // SAFETY: plain query on a valid device.
    let srgb = unsafe { device.GetFeatureLevel() }.0 >= D3D_FEATURE_LEVEL_10_1.0;
    let candidates: &[(DXGI_FORMAT, bool)] = match layout {
        Layout::Bgra8 => &[
            (DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, true),
            (DXGI_FORMAT_B8G8R8A8_UNORM, false),
        ],
        Layout::Rgba8 => &[
            (DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, true),
            (DXGI_FORMAT_R8G8B8A8_UNORM, false),
        ],
        Layout::Rgb10a2 => &[(DXGI_FORMAT_R10G10B10A2_UNORM, false)],
        Layout::Rgba16f => &[(DXGI_FORMAT_R16G16B16A16_FLOAT, false)],
    };
    candidates
        .iter()
        .filter(|&&(_, is_srgb)| srgb || !is_srgb)
        .map(|&(format, _)| format)
        .find(|&format| mips_supported(device, format))
        .or(match layout {
            // What was always used for these, before formats were checked:
            // creating the texture tells.
            Layout::Bgra8 => Some(DXGI_FORMAT_B8G8R8A8_UNORM),
            Layout::Rgba16f => Some(DXGI_FORMAT_R16G16B16A16_FLOAT),
            Layout::Rgba8 | Layout::Rgb10a2 => None,
        })
}

/// GPU resources for one picture size and format.
struct Textures {
    width: u32,
    height: u32,
    /// The captured picture's format.
    format: DXGI_FORMAT,
    layout: Layout,
    /// Full-size texture with a mip chain down to `level`.
    mips: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    /// CPU-readable copy of mip `level`.
    staging: ID3D11Texture2D,
    level: u32,
    small: (u32, u32),
}

impl Textures {
    fn new(
        device: &ID3D11Device,
        width: u32,
        height: u32,
        format: DXGI_FORMAT,
    ) -> Result<Self, ReadError> {
        let name = formats::name(format.0);
        let layout = Layout::of(format.0).ok_or_else(|| {
            ReadError::Format(format!("the picture arrives as {name}, which Candela can't decode"))
        })?;
        let average = mips_format(device, layout).ok_or_else(|| {
            ReadError::Format(format!("this graphics card can't average {name} pictures"))
        })?;
        let level = mip_level(width, height, u32::from(GRID_LONG_SIDE));
        let small = ((width >> level).max(1), (height >> level).max(1));
        let sample = DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        };
        let mips_desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: level + 1,
            ArraySize: 1,
            Format: average,
            SampleDesc: sample,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
        };
        let staging_desc = D3D11_TEXTURE2D_DESC {
            Width: small.0,
            Height: small.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: average,
            SampleDesc: sample,
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let creating =
            |what: &str, e: windows::core::Error| failed(&format!("creating the {what}"), &e);
        let (mut mips, mut view, mut staging) = (None, None, None);
        // SAFETY: descriptors and out-pointers are locals that outlive the calls.
        let (mips, view, staging) = unsafe {
            device
                .CreateTexture2D(&mips_desc, None, Some(&mut mips))
                .map_err(|e| creating("mip-map texture", e))?;
            let mips = mips.ok_or_else(|| lost("no mip-map texture"))?;
            device
                .CreateShaderResourceView(&mips, None, Some(&mut view))
                .map_err(|e| creating("mip-map view", e))?;
            device
                .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                .map_err(|e| creating("staging texture", e))?;
            (
                mips,
                view.ok_or_else(|| lost("no mip-map view"))?,
                staging.ok_or_else(|| lost("no staging texture"))?,
            )
        };
        super::log_changed(
            &LAST_PICTURE,
            format!(
                "screen pictures: {width}x{height} {name}, averaged on the GPU as {} down to {}x{} (mip {level})",
                formats::name(average.0),
                small.0,
                small.1
            ),
        );
        Ok(Self {
            width,
            height,
            format,
            layout,
            mips,
            view,
            staging,
            level,
            small,
        })
    }

    fn fits(&self, width: u32, height: u32, format: DXGI_FORMAT) -> bool {
        (self.width, self.height, self.format) == (width, height, format)
    }
}
