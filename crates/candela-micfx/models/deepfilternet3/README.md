# DeepFilterNet 3's model

The model files the `deepfilter` feature builds into the engine
(`src/noise/deepfilter/mod.rs`, with `include_bytes!`): the encoder, the ERB
decoder, the deep-filter decoder and the model's configuration, unchanged from
`models/DeepFilterNet3_onnx.tar.gz` (SHA-256
`c94d91f70911001c946e0fabb4aa9adc37045f45a03b56008cb0c8244cb63616`, its
`tmp/export/` folder) of DeepFilterNet by Hendrik Schröter,
<https://github.com/Rikorose/DeepFilterNet>, commit
7b14b895fe7fc42cab72b4a4c1e49c982bd6404b.

DeepFilterNet's README: "All code and model weights in this repository are
dual-licensed under either: MIT License … Apache License, Version 2.0 … at your
option." Candela uses them under the MIT License; its text is in
`THIRD-PARTY-NOTICES.md` (DeepFilterNet).

| File | Bytes | SHA-256 |
| --- | --- | --- |
| `enc.onnx` | 1954042 | `7c5399d3da8a50ebef1c1a0ae421b33376aa5e45d0e92df16da7e83c9c131916` |
| `erb_dec.onnx` | 3292397 | `ab669a1d10afe20911728b33053a452071042317a90581092b325da7b2f9d895` |
| `df_dec.onnx` | 3340803 | `23114ce3b0f6464b763ee62f7bb8aab6b2a129a21eabd5bcfe59413db05f278a` |
| `config.ini` | 2067 | `415eb925d44990d938fb739f514aa3662c1ec0ea836cff044fa1291b82cb4290` |
