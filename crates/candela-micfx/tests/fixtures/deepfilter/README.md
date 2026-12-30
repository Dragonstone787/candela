# DeepFilterNet reference output

`libdf-a18.f32` is what DeepFilterNet's own program made of the test signal
`fixture_input()` in `src/noise/deepfilter/mod.rs` (0.4 s of a synthetic voice in
white noise, 48 kHz), for the test `it_matches_libdf` there.

- Program: `deep-filter` from libDF (<https://github.com/Rikorose/DeepFilterNet>,
  commit 7b14b895fe7fc42cab72b4a4c1e49c982bd6404b, MIT OR Apache-2.0), built with
  `cargo build --release -p deep_filter --no-default-features --features
  bin,tract,wav-utils,transforms,default-model` (tract 0.21.4, its built-in
  DeepFilterNet 3 model, the same as `models/deepfilternet3`). One change: its
  `write_wav_arr2` (`libDF/src/wav_utils.rs`) writes 32-bit float samples in
  place of 16-bit ones, so nothing is lost to rounding.
- Command: `deep-filter -a 18 -o out fixture_in.wav`, with the input written as
  a mono 32-bit float WAV file: an attenuation limit of 18 dB and the program's
  default thresholds (-15, 35, 35 dB), which are the ones Candela runs. No `-D`:
  the output lags the input by 1440 samples, as Candela's does.
- Format: 19200 little-endian 32-bit floats, no header.

The signal is Candela's own and the file is the output of MIT-licensed software,
so it carries no third-party audio.

Measured when it was made (Candela's port with tract 0.23.11): at most 8.2e-8
apart, the difference 125 dB below the signal. On 10.6 s of real noisy speech
(DeepFilterNet's `assets/noisy_snr0.wav`, not kept here) the two were at most
2.2e-7 apart with an attenuation limit of 24 dB and 5.5e-6 with 100 dB.
