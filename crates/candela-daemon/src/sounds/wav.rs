//! A sound as Candela keeps and plays it, and its file: WAV, 16-bit PCM, one or two
//! channels at up to 48 kHz, with the name the user knows it by inside
//! (`LIST`/`INFO`, `INAM`). Only such files are read, every length in them checked
//! first, and only files made here are kept, never the bytes that came in.

use super::MAX_SECONDS;
use std::ops::RangeInclusive;

/// The samples a second a file may have.
const RATES: RangeInclusive<u32> = 8_000..=48_000;
/// How much of a file its [`Head`] is in at most, for one made here.
pub const HEAD: usize = 1024;
/// How loud every sound is made, so a volume means the same for each: its loudest
/// [`WINDOW_S`] seconds at this level (RMS), no peak above [`PEAK_DB`]; in dB below
/// full scale.
const LOUD_DB: f64 = -17.0;
const PEAK_DB: f64 = -1.0;
const WINDOW_S: f64 = 0.4;
/// One whose peaks stay below this has nothing to hear in it.
const SILENT_DB: f64 = -40.0;
/// Within this of the level it already is as loud as the others.
const CLOSE_DB: f64 = 0.2;

fn factor(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// Sound to play or keep.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    /// Samples a second, of each channel.
    pub rate: u32,
    /// 1 or 2.
    pub channels: u16,
    /// The channels' samples by turns.
    pub samples: Vec<i16>,
}

/// What a file says before its samples.
#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    pub rate: u32,
    pub channels: u16,
    /// Samples of each channel.
    pub frames: usize,
    pub name: String,
    /// Where the samples begin in the file.
    data: usize,
}

impl Head {
    pub fn seconds(&self) -> f32 {
        self.frames as f32 / self.rate as f32
    }

    /// Reads it from `bytes`, the beginning (or all) of a file of `len` bytes.
    pub fn read(bytes: &[u8], len: u64) -> Result<Head, String> {
        const CUT: &str = "the file is cut short";
        let word = |at: usize| bytes.get(at..at + 4);
        let u16_at = |at: usize| bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
        let u32_at = |at: usize| word(at).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        if word(0) != Some(b"RIFF") || word(8) != Some(b"WAVE") {
            return Err("this isn't a WAV file".into());
        }
        let mut format = None;
        let mut name = String::new();
        let mut at = 12;
        loop {
            let (Some(id), Some(size)) = (word(at), u32_at(at + 4)) else {
                return Err(CUT.into());
            };
            let (body, size) = (at + 8, size as usize);
            if body as u64 + size as u64 > len {
                return Err(CUT.into());
            }
            match id {
                b"fmt " => {
                    let (tag, channels, rate) = (u16_at(body), u16_at(body + 2), u32_at(body + 4));
                    let bits = u16_at(body + 14);
                    match (tag, channels, rate, bits) {
                        (Some(1), Some(n @ 1..=2), Some(rate), Some(16)) if RATES.contains(&rate) => {
                            format = Some((n, rate));
                        }
                        _ => return Err("only 16-bit PCM with one or two channels at 8 to 48 kHz can be read".into()),
                    }
                }
                b"LIST" => name = info_name(bytes.get(body..bytes.len().min(body + size)).unwrap_or_default()),
                b"data" => {
                    let (channels, rate) = format.ok_or("the file doesn't say what its sound is like")?;
                    let frames = size / (2 * usize::from(channels));
                    if frames == 0 {
                        return Err("the file holds no sound".into());
                    }
                    if frames > rate as usize * MAX_SECONDS as usize {
                        return Err(format!("it is longer than {MAX_SECONDS} seconds"));
                    }
                    return Ok(Head { rate, channels, frames, name, data: body });
                }
                _ => {}
            }
            at = body + size + size % 2;
        }
    }
}

/// The name (`INAM`) in a `LIST` chunk's `body`; empty without one.
fn info_name(body: &[u8]) -> String {
    let Some(mut rest) = body.strip_prefix(b"INFO") else {
        return String::new();
    };
    while let Some((head, after)) = rest.split_at_checked(8) {
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let text = &after[..size.min(after.len())];
        if head.starts_with(b"INAM") {
            let end = text.iter().position(|b| *b == 0).unwrap_or(text.len());
            return String::from_utf8_lossy(&text[..end]).into_owned();
        }
        rest = after.get(size + size % 2..).unwrap_or_default();
    }
    String::new()
}

impl Clip {
    pub fn seconds(&self) -> f32 {
        (self.samples.len() / usize::from(self.channels)) as f32 / self.rate as f32
    }

    /// Reads a whole file: the sound and its name.
    pub fn read(bytes: &[u8]) -> Result<(Clip, String), String> {
        let head = Head::read(bytes, bytes.len() as u64)?;
        let len = head.frames * usize::from(head.channels) * 2;
        let samples = bytes[head.data..head.data + len]
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        Ok((Clip { rate: head.rate, channels: head.channels, samples }, head.name))
    }

    /// Its file, called `name`.
    pub fn file(&self, name: &str) -> Vec<u8> {
        // Texts in it end in a 0, and every chunk has an even length.
        let mut text = name.as_bytes().to_vec();
        text.push(0);
        let text_len = text.len() as u32;
        if !text.len().is_multiple_of(2) {
            text.push(0);
        }
        let list = 4 + 8 + text.len() as u32;
        let data = (self.samples.len() * 2) as u32;
        let block = self.channels * 2;
        let mut out = Vec::with_capacity(HEAD + data as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(4 + 24 + 8 + list + 8 + data).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&self.channels.to_le_bytes());
        out.extend_from_slice(&self.rate.to_le_bytes());
        out.extend_from_slice(&(self.rate * u32::from(block)).to_le_bytes());
        out.extend_from_slice(&block.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"LIST");
        out.extend_from_slice(&list.to_le_bytes());
        out.extend_from_slice(b"INFOINAM");
        out.extend_from_slice(&text_len.to_le_bytes());
        out.extend_from_slice(&text);
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data.to_le_bytes());
        for s in &self.samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    /// As loud as every other sound ([`LOUD_DB`]), and one channel where both are
    /// the same. One that is stays as it is. `None`: nothing to hear in it.
    pub fn evened(mut self) -> Option<Clip> {
        if self.channels == 2 && self.samples.chunks_exact(2).all(|f| f[0] == f[1]) {
            self.samples = self.samples.chunks_exact(2).map(|f| f[0]).collect();
            self.channels = 1;
        }
        let full = |s: i16| f64::from(s) / 32768.0;
        let peak = self.samples.iter().map(|s| full(*s).abs()).fold(0.0, f64::max);
        if peak < factor(SILENT_DB) {
            return None;
        }
        let channels = usize::from(self.channels);
        let powers: Vec<f64> = self
            .samples
            .chunks_exact(channels)
            .map(|f| f.iter().map(|s| full(*s).powi(2)).sum::<f64>() / channels as f64)
            .collect();
        // A sound shorter than the window counts with the silence around it.
        let window = (f64::from(self.rate) * WINDOW_S) as usize;
        let (mut sum, mut most) = (0.0, 0.0f64);
        for (i, p) in powers.iter().enumerate() {
            sum += p;
            if i >= window {
                sum -= powers[i - window];
            }
            most = most.max(sum);
        }
        let loud = (most / window as f64).sqrt();
        let gain = (factor(LOUD_DB) / loud).min(factor(PEAK_DB) / peak);
        if !(factor(-CLOSE_DB)..=factor(CLOSE_DB)).contains(&gain) {
            for s in &mut self.samples {
                *s = (f64::from(*s) * gain).round().clamp(-32768.0, 32767.0) as i16;
            }
        }
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tone of `hz`, `seconds` long, at `level` (1: full scale), on `channels`.
    pub fn tone(rate: u32, channels: u16, hz: f64, seconds: f64, level: f64) -> Clip {
        let frames = (f64::from(rate) * seconds) as usize;
        let samples = (0..frames)
            .flat_map(|i| {
                let at = (std::f64::consts::TAU * hz * i as f64 / f64::from(rate)).sin();
                std::iter::repeat_n((at * level * 32767.0).round() as i16, usize::from(channels))
            })
            .collect();
        Clip { rate, channels, samples }
    }

    /// The loudest [`WINDOW_S`] of `clip` and its peak, in dB below full scale.
    fn levels(clip: &Clip) -> (f64, f64) {
        let db = |v: f64| 20.0 * v.log10();
        let n = usize::from(clip.channels);
        let window = (f64::from(clip.rate) * WINDOW_S) as usize * n;
        let loud = clip
            .samples
            .chunks(n)
            .step_by(100)
            .enumerate()
            .map(|(i, _)| {
                let part = clip.samples.iter().skip(i * 100 * n).take(window);
                (part.map(|s| (f64::from(*s) / 32768.0).powi(2)).sum::<f64>() / window as f64).sqrt()
            })
            .fold(0.0, f64::max);
        let peak = clip.samples.iter().map(|s| f64::from(s.unsigned_abs()) / 32768.0).fold(0.0, f64::max);
        (db(loud), db(peak))
    }

    #[test]
    fn a_file_keeps_the_sound_and_its_name() {
        for (channels, name) in [(1, "Doorbell"), (2, "Türglocke 🔔"), (1, "")] {
            let clip = tone(44_100, channels, 440.0, 0.25, 0.5);
            let file = clip.file(name);
            assert_eq!(file.len() % 2, 0);
            assert_eq!(u32::from_le_bytes(file[4..8].try_into().unwrap()) as usize, file.len() - 8);
            assert_eq!(Clip::read(&file).unwrap(), (clip, name.to_string()));
            // Its beginning is enough for what the list shows.
            let head = Head::read(&file[..file.len().min(HEAD)], file.len() as u64).unwrap();
            assert_eq!((head.rate, head.channels, head.frames, head.name.as_str()), (44_100, channels, 11_025, name));
            assert_eq!(head.seconds(), 0.25);
        }
    }

    #[test]
    fn other_programs_files_are_read_with_the_chunks_they_have() {
        let clip = tone(8_000, 1, 440.0, 0.1, 0.5);
        let mut file = clip.file("x");
        // Before the format and after the sound: chunks Candela doesn't know, one odd.
        file.splice(12..12, *b"bext\x03\0\0\0abc\0");
        file.extend_from_slice(b"id3 \x02\0\0\0zz");
        assert_eq!(Clip::read(&file).unwrap(), (clip, "x".into()));
    }

    #[test]
    fn damaged_and_other_files_are_refused_and_never_read_past_their_end() {
        let file = tone(48_000, 2, 440.0, 0.05, 0.5).file("Ding");
        for cut in 0..file.len() {
            assert!(Clip::read(&file[..cut]).is_err(), "cut at {cut}");
        }
        // Any byte before the samples changed: read or refused, never a panic.
        for at in 0..100 {
            for v in [0, 1, 0x7f, 0x80, 0xff] {
                let mut odd = file.clone();
                odd[at] = v;
                let _ = Clip::read(&odd);
            }
        }
        let refused = |change: &dyn Fn(&mut Vec<u8>)| {
            let mut f = file.clone();
            change(&mut f);
            Clip::read(&f).unwrap_err()
        };
        let format = "only 16-bit PCM with one or two channels at 8 to 48 kHz can be read";
        assert_eq!(refused(&|f| f[20] = 3), format, "floats");
        assert_eq!(refused(&|f| f[22] = 6), format, "six channels");
        assert_eq!(refused(&|f| f[24..28].copy_from_slice(&96_000u32.to_le_bytes())), format, "96 kHz");
        assert_eq!(refused(&|f| f[34] = 24), format, "24 bits");
        assert_eq!(refused(&|f| f[12] = b'x'), "the file doesn't say what its sound is like");
        assert_eq!(Clip::read(b"ID3\x04 an MP3 file, say").unwrap_err(), "this isn't a WAV file");
        let empty = Clip { rate: 48_000, channels: 1, samples: vec![] };
        assert_eq!(Clip::read(&empty.file("")).unwrap_err(), "the file holds no sound");
        let long = |frames: usize| Clip { rate: 8_000, channels: 1, samples: vec![0; frames] }.file("");
        assert!(Clip::read(&long(8_000 * MAX_SECONDS as usize)).is_ok());
        assert_eq!(Clip::read(&long(8_000 * MAX_SECONDS as usize + 1)).unwrap_err(), "it is longer than 15 seconds");
    }

    #[test]
    fn every_sound_is_made_equally_loud() {
        // Quiet, loud and at full scale: the same level.
        for level in [0.012, 0.1, 0.5, 1.0] {
            let clip = tone(48_000, 1, 440.0, 1.0, level).evened().unwrap();
            let (loud, peak) = levels(&clip);
            assert!((loud - LOUD_DB).abs() < 0.3, "{level}: {loud}");
            assert!(peak <= PEAK_DB + 0.01, "{level}: {peak}");
            // Again: as it is (a backup put back is the same file).
            assert_eq!(clip.clone().evened().unwrap(), clip);
        }
        // A short one would clip before it is that loud: as loud as its peak allows.
        let short = tone(48_000, 1, 2000.0, 0.01, 0.3).evened().unwrap();
        let (loud, peak) = levels(&short);
        assert!((peak - PEAK_DB).abs() < 0.05 && loud < LOUD_DB, "{loud} {peak}");
        assert_eq!(short.clone().evened().unwrap(), short);
        // A loud moment in a quiet one counts, not the average.
        let mut quiet = tone(48_000, 1, 440.0, 3.0, 0.02);
        let shout = tone(48_000, 1, 440.0, 0.5, 0.9);
        quiet.samples[48_000..48_000 + shout.samples.len()].copy_from_slice(&shout.samples);
        assert!((levels(&quiet.evened().unwrap()).0 - LOUD_DB).abs() < 0.3);
    }

    #[test]
    fn one_channel_is_kept_where_both_are_the_same_and_silence_isnt_a_sound() {
        let same = tone(48_000, 2, 440.0, 0.5, 0.5).evened().unwrap();
        assert_eq!((same.channels, same.samples.len()), (1, 24_000));
        let mut apart = tone(48_000, 2, 440.0, 0.5, 0.5);
        apart.samples[1] = 5;
        assert_eq!(apart.evened().unwrap().channels, 2);
        assert_eq!(tone(48_000, 1, 440.0, 0.5, 0.0).evened(), None);
        assert_eq!(tone(48_000, 1, 440.0, 0.5, 0.005).evened(), None);
    }
}
