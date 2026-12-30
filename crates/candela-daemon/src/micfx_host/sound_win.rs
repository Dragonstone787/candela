//! A test recording's sound on Windows (`micfx_test.rs`): five seconds from a
//! microphone as every app gets them, so through Candela's audio plugin and its
//! effects (on a microphone without the plugin: plain, without them), and sound
//! played on an output: a take, or an alert's sound (`sounds.rs`). Both are
//! shared-mode streams of 32-bit floats, one channel at the device's own rate for a
//! recording, that Windows converts to and from the device's format (auto-convert,
//! with its sample-rate converter for playback at another rate). Nothing is kept on
//! disk.

use super::win::{Com, device, enumerator};
use crate::micfx_test::Take;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::ERROR_NOT_FOUND;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_DEVICE_IN_USE, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_SERVICE_NOT_RUNNING,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient,
    IAudioClient, IAudioRenderClient, IMMDevice, WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoTaskMemFree};

/// `WAVE_FORMAT_IEEE_FLOAT`.
const FLOAT: u16 = 3;
/// The streams' buffer: 200 ms.
const BUFFER_HNS: i64 = 2_000_000;
/// How long past the take a recording may take before it gives up.
const SLACK: Duration = Duration::from_secs(3);
/// How often the streams are served.
const TICK: Duration = Duration::from_millis(10);

/// What went wrong. Windows has no words for the audio engine's own errors.
fn words(e: windows::core::Error) -> String {
    match e.code() {
        AUDCLNT_E_DEVICE_INVALIDATED => "The sound device was unplugged or turned off".into(),
        AUDCLNT_E_DEVICE_IN_USE => "Another program has the sound device for itself".into(),
        AUDCLNT_E_SERVICE_NOT_RUNNING => "Windows' audio service isn't running".into(),
        code => match e.message() {
            m if m.is_empty() => format!("Windows' audio reported error {:#010x}", code.0),
            m => m,
        },
    }
}

/// Sound to play.
pub struct Pcm<'a> {
    /// Samples a second, of each channel.
    pub rate: u32,
    pub channels: u16,
    /// The channels' samples by turns.
    pub samples: &'a [f32],
}

/// Floats at `rate`, the `channels` by turns.
fn floats(rate: u32, channels: u16) -> WAVEFORMATEX {
    let block = 4 * channels;
    WAVEFORMATEX {
        wFormatTag: FLOAT,
        nChannels: channels,
        nSamplesPerSec: rate,
        nAvgBytesPerSec: rate * u32::from(block),
        nBlockAlign: block,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

/// A client on `device` set up for `channels` at `rate` (`None`: the device's own
/// rate), and that rate.
fn open(device: &IMMDevice, rate: Option<u32>, channels: u16) -> Result<(IAudioClient, u32), String> {
    // SAFETY: COM calls on valid interfaces; the mix format is freed after use
    // and the format passed lives through the call.
    unsafe {
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(words)?;
        let mix = client.GetMixFormat().map_err(words)?;
        let own = (*mix).nSamplesPerSec;
        CoTaskMemFree(Some(mix.cast_const().cast()));
        let rate = rate.unwrap_or(own).clamp(8000, 384_000);
        let format = floats(rate, channels);
        let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER_HNS, 0, &format, None).map_err(words)?;
        Ok((client, rate))
    }
}

/// `seconds` from microphone `id` (an endpoint id), as apps get them; stops
/// early, with an error, when `cancel` is set.
pub fn record(id: &str, seconds: f32, cancel: &AtomicBool) -> Result<Take, String> {
    let _com = Com::init();
    let (client, rate) = open(&device(id)?, None, 1)?;
    let want = (rate as f32 * seconds) as usize;
    let mut samples = Vec::with_capacity(want + rate as usize / 10);
    // SAFETY: COM calls on valid interfaces; the buffer GetBuffer hands out
    // holds `frames` floats (one channel) until ReleaseBuffer.
    let read = unsafe {
        let capture: IAudioCaptureClient = client.GetService().map_err(words)?;
        client.Start().map_err(words)?;
        let deadline = Instant::now() + Duration::from_secs_f32(seconds) + SLACK;
        let mut read = Ok(());
        'take: while samples.len() < want {
            if cancel.load(Ordering::Acquire) {
                read = Err("The recording was stopped".to_string());
                break;
            }
            if Instant::now() > deadline {
                read = Err("The microphone sent no sound (another app may hold it for itself)".to_string());
                break;
            }
            std::thread::sleep(TICK);
            loop {
                let next = match capture.GetNextPacketSize() {
                    Ok(n) => n,
                    Err(e) => {
                        read = Err(words(e));
                        break 'take;
                    }
                };
                if next == 0 {
                    break;
                }
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                if let Err(e) = capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None) {
                    read = Err(words(e));
                    break 'take;
                }
                let n = frames as usize;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    samples.resize(samples.len() + n, 0.0);
                } else {
                    samples.extend_from_slice(std::slice::from_raw_parts(data.cast::<f32>(), n));
                }
                if let Err(e) = capture.ReleaseBuffer(frames) {
                    read = Err(words(e));
                    break 'take;
                }
            }
        }
        let _ = client.Stop();
        read
    };
    read?;
    samples.truncate(want);
    Ok(Take::new(rate, samples))
}

/// Plays `sound` on output `id` (an endpoint id; `None`: the default output)
/// until it has played out, or `cancel` is set.
pub fn play(id: Option<&str>, sound: &Pcm, cancel: &AtomicBool) -> Result<(), String> {
    let _com = Com::init();
    let device = match id {
        Some(id) => device(id)?,
        // SAFETY: a COM call on a valid interface.
        None => unsafe { enumerator()?.GetDefaultAudioEndpoint(eRender, eConsole) }.map_err(|e| {
            if e.code() == ERROR_NOT_FOUND.to_hresult() { "This PC has no sound output".into() } else { words(e) }
        })?,
    };
    let (client, _) = open(&device, Some(sound.rate), sound.channels)?;
    let (samples, channels) = (sound.samples, usize::from(sound.channels));
    let frames = samples.len() / channels;
    // SAFETY: COM calls on valid interfaces; the buffer GetBuffer hands out holds
    // `n` frames of `channels` floats until ReleaseBuffer.
    unsafe {
        let render: IAudioRenderClient = client.GetService().map_err(words)?;
        let size = client.GetBufferSize().map_err(words)?;
        let mut at = 0;
        let mut started = false;
        let deadline = Instant::now() + Duration::from_secs_f32(frames as f32 / sound.rate as f32) + SLACK;
        let played = loop {
            if cancel.load(Ordering::Acquire) {
                break Err("The playback was stopped".to_string());
            }
            if Instant::now() > deadline {
                break Err("The output didn't play the sound".to_string());
            }
            let padding = match client.GetCurrentPadding() {
                Ok(p) => p,
                Err(e) => break Err(words(e)),
            };
            if at >= frames {
                if padding == 0 {
                    break Ok(());
                }
            } else {
                let n = (size.saturating_sub(padding) as usize).min(frames - at);
                if n > 0 {
                    let data = match render.GetBuffer(n as u32) {
                        Ok(d) => d,
                        Err(e) => break Err(words(e)),
                    };
                    let part = &samples[at * channels..(at + n) * channels];
                    std::slice::from_raw_parts_mut(data.cast::<f32>(), part.len()).copy_from_slice(part);
                    if let Err(e) = render.ReleaseBuffer(n as u32, 0) {
                        break Err(words(e));
                    }
                    at += n;
                }
                if !started {
                    if let Err(e) = client.Start() {
                        break Err(words(e));
                    }
                    started = true;
                }
            }
            std::thread::sleep(TICK);
        };
        let _ = client.Stop();
        played
    }
}
