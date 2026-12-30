//! Windows: the stream mix played into a virtual cable's playback end ("CABLE
//! Input"), for programs to record from its other end. A shared-mode render
//! stream of two channels of 32-bit floats at the cable's own rate (Windows
//! converts to the cable's format), with a 50 ms buffer. It isn't event driven:
//! the mix thread's 2 ms tick tops it up to [`LEAD_MS`] ahead each time, so the
//! cable's clock paces the mixer, and each capture's drift control holds its
//! FIFO to that pace (`mixer.rs`).

use super::windows::said;
use windows::Win32::Media::Audio::{
    AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient, IAudioRenderClient, IMMDevice, WAVEFORMATEX,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoTaskMemFree};

/// How far ahead of the cable the mix is kept: two of Windows' 10 ms periods,
/// so a late tick of the mix thread is no gap (and no more delay than that).
pub const LEAD_MS: u32 = 20;
/// The stream's buffer: 50 ms.
const BUFFER_HNS: i64 = 500_000;
/// `WAVE_FORMAT_IEEE_FLOAT`.
const FLOAT: u16 = 3;

/// Why playing into the cable stopped or couldn't start.
pub enum Failure {
    /// The cable went (uninstalled, disabled): wait for it.
    Gone(String),
    /// Windows refused (`why`).
    Refused(String),
}

impl Failure {
    fn of(what: &str, e: &windows::core::Error) -> Failure {
        let text = format!("{what}: {}", said(e));
        if e.code() == AUDCLNT_E_DEVICE_INVALIDATED { Failure::Gone(text) } else { Failure::Refused(text) }
    }
}

/// The render stream into the cable.
pub struct CableOut {
    client: IAudioClient,
    render: IAudioRenderClient,
    /// The cable's rate, which the mix runs at.
    pub rate: u32,
    /// The buffer's size in frames.
    size: u32,
    started: bool,
}

impl CableOut {
    /// Opens the cable's playback endpoint `device` (not started yet).
    pub fn open(device: &IMMDevice) -> Result<CableOut, Failure> {
        // SAFETY: COM calls on valid interfaces; the mix format is freed after use
        // and the format passed lives through the call.
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(|e| Failure::of("opening the cable", &e))?;
            let mix = client.GetMixFormat().map_err(|e| Failure::of("reading the cable's format", &e))?;
            let rate = (*mix).nSamplesPerSec.clamp(8000, 384_000);
            CoTaskMemFree(Some(mix.cast_const().cast()));
            let format = WAVEFORMATEX {
                wFormatTag: FLOAT,
                nChannels: 2,
                nSamplesPerSec: rate,
                nAvgBytesPerSec: rate * 8,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client
                .Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER_HNS, 0, &format, None)
                .map_err(|e| Failure::of("playing into the cable", &e))?;
            let render: IAudioRenderClient = client.GetService().map_err(|e| Failure::of("playing into the cable", &e))?;
            let size = client.GetBufferSize().map_err(|e| Failure::of("playing into the cable", &e))?;
            Ok(CableOut { client, render, rate, size, started: false })
        }
    }

    /// Frames written and not played yet.
    pub fn padding(&self) -> Result<u32, Failure> {
        // SAFETY: a COM call on an initialised client.
        unsafe { self.client.GetCurrentPadding() }.map_err(|e| Failure::of("playing into the cable", &e))
    }

    /// Frames there is room for.
    pub fn room(&self, padding: u32) -> u32 {
        self.size.saturating_sub(padding)
    }

    /// Whether it plays (it starts after its first write).
    pub fn started(&self) -> bool {
        self.started
    }

    /// Writes interleaved stereo `samples` (at most [`CableOut::room`] frames)
    /// and starts the stream after the first write.
    pub fn write(&mut self, samples: &[f32]) -> Result<(), Failure> {
        let frames = (samples.len() / 2) as u32;
        if frames == 0 {
            return Ok(());
        }
        // SAFETY: COM calls on valid interfaces; the buffer GetBuffer hands out
        // holds `frames` frames of two floats until ReleaseBuffer.
        unsafe {
            let data = self.render.GetBuffer(frames).map_err(|e| Failure::of("playing into the cable", &e))?;
            std::slice::from_raw_parts_mut(data.cast::<f32>(), frames as usize * 2).copy_from_slice(&samples[..frames as usize * 2]);
            self.render.ReleaseBuffer(frames, 0).map_err(|e| Failure::of("playing into the cable", &e))?;
            if !self.started {
                self.client.Start().map_err(|e| Failure::of("starting to play into the cable", &e))?;
                self.started = true;
            }
        }
        Ok(())
    }
}

impl Drop for CableOut {
    fn drop(&mut self) {
        // SAFETY: stops the stream this struct started (harmless when it didn't).
        let _ = unsafe { self.client.Stop() };
    }
}
