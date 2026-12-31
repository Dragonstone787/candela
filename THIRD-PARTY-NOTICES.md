# Third-party notices

Candela includes material from the projects below, under their licences. The LCD
crate's own list is in `crates/candela-lcd/NOTICE`: lian-li-linux and the
LianLi_HydroShift_LCD_RGB SignalRGB plugin (both MIT) in the Lian Li LCD and AIO
drivers, linux-thermalright-lcd-control (Apache-2.0), trcc-linux and pa120-lite
(both MIT) in the Thermalright drivers, and the Barlow font (SIL Open Font
License 1.1), which the on-screen display draws with too.

The Rust crates the programs are built from, Rust's standard library, the MinGW-w64
runtime in the Windows programs, and the files shipped next to them (the PawnIO
modules, WebView2Loader.dll) have their licences in `THIRD-PARTY-LICENSES.txt`,
which `scripts/third-party-licenses.py` writes into every package from the crates'
and the toolchain's own licence files, `scripts/licences/`, this file and the NOTICE
files.

Projects that Candela only read for facts (protocol bytes, timings, how a device
behaves), without taking code or comments from them, are listed at the end.

## lian-li-linux

<https://github.com/sgtaziz/lian-li-linux>, commit 09b7ffecc8.

Ported in `crates/candela-drivers/src/lianli_wireless/` (the Lian Li L-Wireless
SYNC controller and the wireless devices bound to it: UNI FAN SL-INF, SL V3, TL
and CL Wireless fans, the HydroShift II LCD-C and LCD-S Wireless, the Strimer Plus
Wireless, the Lancool 217 and V150 Wireless and the Universal Screen 8.8″
Wireless's lighting), every file from that one commit:

- `protocol.rs`: the USB and RF packet layouts, the device records, the speed,
  clock and lighting frames (from `crates/lianli-devices/src/wireless/mod.rs`,
  `discovery.rs`, `controller.rs`, `fan_speed.rs`, `fan_type.rs` and `rgb.rs`),
  each fan type's floor and a water block's pump slot (from `fan_speed.rs`), and
  a water block's parameter frame with its default screen settings (from
  `wireless/aio.rs` and `crates/lianli-daemon/src/controllers/aio.rs`);
- `kinds.rs`: what each bound device is, by its device type and its fans' type
  codes, and what that decides: the fans' floors and LED counts, the CL fans'
  PWM filter, and a water block's pump speed range and rpm-to-timer tables (from
  `wireless/fan_type.rs`, `discovery.rs`, `fan_speed.rs`, `aio.rs` and
  `crates/lianli-daemon/src/controllers/aio.rs`);
- `layouts.rs`: the LED counts and order of a water block's pump head and fans,
  the Strimer Plus Wireless's lines, the Lancool 217 and V150's front and rear
  LEDs and the Universal Screen's ring (from `wireless/fan_type.rs`,
  `crates/lianli-media/src/rgb/strimer/engine.rs`, `rgb/case_fans/mod.rs`,
  `rgb/lancool217/engine.rs`, `rgb/lancool_v150/engine.rs` and
  `rgb/preview.rs`);
- `radio.rs`: the timing and safety rules: the pacing between frames, the clock
  broadcast every second, the one-second speed keepalive, the live upload limits
  and the device-list polling (from `wireless/transport.rs`, `controller.rs`,
  `convergence.rs`, `discovery.rs`, `fan_speed.rs` and
  `crates/lianli-daemon/src/controllers/rgb/live_wireless.rs`), and a water
  block's parameter frame every second (from
  `crates/lianli-daemon/src/controllers/aio.rs`);
- `mod.rs`: which bound devices become which devices, with their fan and pump
  channels and the coolant temperature (from `wireless/discovery.rs`,
  `wireless/adapters/mod.rs` and `fan_type.rs`);
- `live_loop.rs`: the loop method for repeating lighting, which uploads one period
  of the frames as an animation the fans play on their own: the recorder, the
  period search and the phase alignment (from
  `crates/lianli-daemon/src/controllers/rgb/live_loop.rs`), and holding, breaking
  and fitting a loop (from `live_wireless.rs`), adapted to frames of raw wire bytes;
- `usb.rs`: claiming the dongles without SET_INTERFACE (from
  `crates/lianli-transport/src/usb.rs`).

Ported in the wired Lian Li drivers in `crates/candela-drivers/src/` (each file
says which part it took; the tests next to them check the packets these send):

- `lianli_uni_hub/` (UNI HUB for UNI FAN SL, AL, SL V2 and AL V2): the models' fan
  counts, LED rings and command variants, the fan-quantity, colour and static-effect
  reports, fan speed, motherboard PWM sync and the speed read (from
  `crates/lianli-devices/src/ene6k77/mod.rs`, `model.rs` and `controller.rs`);
- `lianli_tl_fan/` (UNI FAN TL controller): the packet header, the handshake and its
  reply, product information, fan speed, motherboard sync and the per-fan static
  light its direct colours send (from `crates/lianli-devices/src/tl_fan/mod.rs`,
  `controller.rs` and `port_rgb.rs`, with the static mode byte from
  `crates/lianli-shared/src/rgb.rs`);
- `lianli_galahad2_trinity/` (Galahad II Trinity): the packet header, the handshake
  and the speeds in its reply, the firmware request, pump and fan speed, and the
  pump and fan light commands as its direct colours send them (from
  `crates/lianli-devices/src/galahad2_trinity.rs`), the pump's 30 % floor (from
  `crates/lianli-shared/src/aio.rs`) and the effect defaults and pump-light scopes
  (from `crates/lianli-shared/src/rgb.rs`);
- `lianli_strimer_plus/` (Strimer Plus, wired): the firmware and second-channel
  requests and their replies, the effect, colour and port-enable reports, the pause
  after each report and the bytes its direct colours send (from
  `crates/lianli-devices/src/strimer_plus.rs`);
- `lianli_edge_hub.rs` (Edge Hub Advanced): the three read requests, their replies,
  the temperature scaling and the sensor names (from
  `crates/lianli-devices/src/edge_hub.rs`).

Taken from the same commit elsewhere:

- `crates/candela-lcd/src/drivers/lianli_aio_fans.rs`: the Galahad II LCD and
  Vision's pump and fan speed commands (`8A`, `8B`) and the pump's 50 % floor
  (from `crates/lianli-devices/src/hydroshift_lcd/`). The rest of the LCD crate's
  Lian Li drivers are listed in its NOTICE file.
- `crates/candela-lcd/src/drivers/`: the Lian Li screens on raw USB, which are the
  HydroShift II LCD and OLED Curve, Lancool 207 Digital, Universal Screen 8.8″,
  Vision 9.2″, TL Flex LCD, SL Infinity Flex LCD and the SL V3 and TL V2 LCD fans
  (`lianli_usb_lcd.rs`, `lianli_usb_link.rs` and `lianli_crypto.rs`, from
  `crates/lianli-devices/src/winusb/lcd/`, `slv3_lcd.rs` and `crypto.rs`); the
  HydroShift II LCD's pump and fans (`lianli_h2_aio.rs`, from `winusb/h2_aio.rs`);
  the Universal Screen's LED ring (`lianli_screen_lighting.rs`, from
  `winusb/led.rs`); and the UNI FAN TL LCD's screen (`lianli_tl_lcd.rs`, from
  `tl_lcd.rs`), with sizes and names from `crates/lianli-shared/src/screen.rs` and
  `device_id.rs`. Commit 09b7ffecc8 is still the project's latest for these files
  (checked on 2026-12-12).
- `crates/candela-drivers/src/lianli_uni_hub_slinf.rs` and
  `lianli_uni_hub_slinf/protocol.rs`: the UNI HUB SL-INF's mode, speed, brightness
  and direction bytes and its fan commands.
- `crates/candela-daemon/src/fans/presets.rs`: the SL-INF fans' speed table.
- `crates/candela-core/src/products/lianli.rs`: LED counts and orders of the
  Lian Li fans.

Candela's layouts of Lian Li's wireless fans
(`crates/candela-core/src/products/lianli_wireless/lianli.*.json`) take their fan type codes, LED counts and LED order from the same commit
(`crates/lianli-devices/src/wireless/fan_type.rs`, `rgb/preview.rs` and
`rgb/sync_layout/mod.rs`); their positions are Candela's guesses.

```text
MIT License

Copyright (c) 2026 sgtaziz

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Hyperion.ng

<https://github.com/hyperion-project/hyperion.ng>, commit 6155c37e5c.

Ported in `crates/candela-net/src/hue/` (Philips Hue bridges, experimental):

- `mod.rs`: pairing, the areas and lights to choose from and how an area's channels
  are named, starting and stopping an area's stream, noting the lights' states and
  putting them back, and the colours of lights outside the area and their pace
  (from `libsrc/leddevice/dev_net/LedDevicePhilipsHue.cpp` and `.h`, and
  `assets/webconfig/js/wizards/LedDevice_philipshue.js`);
- `clip.rs`: the requests to the bridge and how its answers and errors are read
  (from `LedDevicePhilipsHue.cpp` and the wizard);
- `stream.rs`: the HueStream v2 frame, and the DTLS handshake's tries and timeouts
  and its close (from `LedDevicePhilipsHue.cpp` and
  `libsrc/leddevice/dev_net/ProviderUdpSSL.cpp`);
- `tls.rs`: which certificate a bridge may show (from
  `libsrc/leddevice/dev_net/ProviderRestApi.cpp` and `LedDevicePhilipsHue.cpp`);
- `color.rs`: RGB to CIE xy inside a light's gamut (from `LedDevicePhilipsHue.cpp`);
- `hue_ca.pem`: Signify's two root certificates for the bridges, as
  `resources/ssl/philips_hue_ca.pem` has them.

```text
MIT License

Copyright (c) 2014-2026 Hyperion Project

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## uni-sync

<https://github.com/EightB1ts/uni-sync>, commit 05f39462178b60f590bfd9daa3b4863038c0f6ad.

Used in `crates/candela-drivers/src/lianli_uni_hub/` (`mod.rs` and `protocol.rs`):
the UNI HUB SL, AL, SL V2 and AL V2's fan speed and motherboard PWM-sync bytes,
checked against lian-li-linux's, and the lowest duty of each hub, from its speed
formulas (42 % on the SL and AL hubs, 12 % on the V2 hubs; from
`src/devices/mod.rs`).

```text
MIT License

Copyright (c) 2023 Cameron Halter

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## tinyuz

<https://github.com/sisong/tinyuz>, version 1.1 (commit 1d74ffa4d4).

Ported in `crates/candela-drivers/src/lianli_wireless/tinyuz.rs`: the compressed
stream format and its code writer (from `compress/tuz_enc_private/tuz_enc_code.cpp`)
and, for the tests, the decoder (from `decompress/tuz_dec.c`).

```text
MIT License

Copyright (c) 2012-2022 housisong

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## linux-thermalright-lcd-control

<https://github.com/rejeb/linux-thermalright-lcd-control>, commit e249ed9f33,
Copyright © 2025 Rejeb Ben Rejeb, under the Apache License, Version 2.0
(<https://www.apache.org/licenses/LICENSE-2.0>; its full text is also in
`THIRD-PARTY-LICENSES.txt`, which comes with every package). The project has no
NOTICE file.

Ported in `crates/candela-lcd/src/drivers/`, rewritten in Rust: every file below is
changed from the original, and its header says so.

- `thermalright_hid_lcd.rs`: the Thermalright HID LCD on `0418:5304`: its size, frame
  header, pixel order and timing, and the 512-byte chunks of the `0416:5302` too
  (from `src/thermalright_lcd_control/device_controller/display/hid_devices.py`,
  `display_device.py`, `image_encoder.py` and `frame_manager.py`, and
  `doc/HOWTO.md`);
- `thermalright_digital/protocol.rs`: the digital display's header, chunking and
  colour scale, where the handshake answer keeps the model, and that the display
  may answer only once after it gets power (from `device_controller/led/protocol.py`,
  `handshake.py` and `detect.py`).

Only files the author wrote were used. The project's LED layouts and styles and its
screen probe tables, which it took from thermalright-trcc-linux (GPL), are not.

## trcc-linux

<https://github.com/farhanlhsn/trcc-linux>, commit 453d00e792.

Ported in the LCD crate:

- `crates/candela-lcd/src/drivers/thermalright_digital/protocol.rs`: the digital
  display's commands, handshake answer, model names, report chunking, brightness
  and colour scale (from `trcc_linux/protocol.py`, `device.py` and `layout.py`);
- `crates/candela-lcd/src/drivers/thermalright_digital/layouts.rs`: the 30-LED map
  of the AX120 Digital, Frozen Horizon Pro and Frozen Magic Pro (from
  `trcc_linux/layout.py`);
- `crates/candela-lcd/src/drivers/thermalright_digital/tests.rs`: test vectors and
  a handshake answer from a real AX120 Digital (from `tests/test_protocol.py` and
  `tests/test_layout.py`);
- `crates/candela-lcd/src/segment.rs`: segment patterns, whole numbers with dark
  leading zeros and the colour levels (from `trcc_linux/layout.py` and
  `effects.py`).

```text
MIT License

Copyright (c) 2026 Muhammad Farhan Al Hasan

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## pa120-lite

<https://github.com/jinting1996/pa120-lite>, commit 73c0674a4b. Its
`third_party/IntelMSR.bin` (LGPL) was not used.

Ported in the LCD crate:

- `crates/candela-lcd/src/drivers/thermalright_digital/layouts.rs`: the 84-LED map
  of the Peerless Assassin 120 Digital, its wire order and how values light it
  (from `src/main.rs`);
- `crates/candela-lcd/src/segment.rs`: the segment bits and the colour levels (from
  `src/main.rs`).

```text
MIT License

Copyright (c) 2026 pa120-lite contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## SDL (Simple DirectMedia Layer)

<https://github.com/libsdl-org/SDL>, commit b08d543fe2fc7995e51dceb481cbc71fc7ad609c.

Ported in `crates/candela-drivers/src/sony_playstation/` (Sony's DualShock 4 and
its USB wireless adapter, the DualSense and the DualSense Edge) from SDL's
PlayStation drivers, which Valve contributed under SDL's zlib licence. This is an
altered version, not the original SDL software: translated from C into Rust and cut
down to the light bar, the DualSense's player and mute lights, and the battery, with
an allow-list, options and a device model of Candela's own.

- `protocol.rs`: the report ids and lengths, the effects layouts
  (`DS4EffectsState_t`, `DS5EffectsState_t`) with their mask and enable bits, the
  Bluetooth headers, the player-light patterns, the battery bytes and levels, the
  sensor clock and when the DualSense's connection animation is over, the wireless
  adapter's connection bit, and how input reports are checked (from
  `src/joystick/hidapi/SDL_hidapi_ps4.c` and `SDL_hidapi_ps5.c`), and the CRC-32
  of Bluetooth reports (from `src/stdlib/SDL_crc32.c`, which SDL adapted from a
  public-domain implementation);
- `mod.rs`: the pads' USB ids (from `src/joystick/usb_ids.h` and
  `src/joystick/controller_list.h`) and the Bluetooth handling: reading the first
  report to see the pad's mode, the switch to the full reports and the wait after
  it, and the reset of the DualSense's light state once its connection animation is
  over (from `SDL_hidapi_ps4.c` and `SDL_hidapi_ps5.c`, and the enhanced-reports
  hint's documentation in `include/SDL3/SDL_hints.h`);
- `gate.rs` and `tests.rs`: the same report layouts, which the allow-list checks
  and the tests build.

```text
Simple DirectMedia Layer
Copyright (C) 1997-2026 Sam Lantinga <slouken@libsdl.org>

This software is provided 'as-is', without any express or implied
warranty.  In no event will the authors be held liable for any damages
arising from the use of this software.

Permission is granted to anyone to use this software for any purpose,
including commercial applications, and to alter it and redistribute it
freely, subject to the following restrictions:

1. The origin of this software must not be misrepresented; you must not
   claim that you wrote the original software. If you use this software
   in a product, an acknowledgment in the product documentation would be
   appreciated but is not required.
2. Altered source versions must be plainly marked as such, and must not be
   misrepresented as being the original software.
3. This notice may not be removed or altered from any source distribution.
```

`src/joystick/controller_list.h`:

```text
Copyright (C) Valve Corporation

This software is provided 'as-is', without any express or implied
warranty.  In no event will the authors be held liable for any damages
arising from the use of this software.

Permission is granted to anyone to use this software for any purpose,
including commercial applications, and to alter it and redistribute it
freely, subject to the following restrictions:

1. The origin of this software must not be misrepresented; you must not
   claim that you wrote the original software. If you use this software
   in a product, an acknowledgment in the product documentation would be
   appreciated but is not required.
2. Altered source versions must be plainly marked as such, and must not be
   misrepresented as being the original software.
3. This notice may not be removed or altered from any source distribution.
```

## Logitech LED Illumination SDK and Alienware LightFX interfaces

Candela's stand-ins for the library behind Logitech's LED Illumination SDK
(`crates/candela-logiled`) and for Alienware's `LightFX.dll` (`crates/candela-lightfx`)
implement the same interfaces: the function names and signatures, the key numbers and
the layouts of the values games pass. They are written from this project's own
descriptions of those interfaces (docs/protocols/game-sdk-logitech-led.md and
docs/protocols/game-sdk-others.md, which name their sources). No code of Logitech's or
Alienware's is included, and neither library is distributed with Candela.

## SteelSeries GameSense and ASUS Aura Ready Game SDK interfaces

Candela's stand-ins for the local servers of SteelSeries' GameSense
(`crates/candela-games/src/gamesense/`) and of ASUS' Aura Ready Game SDK
(`crates/candela-games/src/aura/`) answer the same requests. They are written from the
makers' public documentation: <https://github.com/SteelSeries/gamesense-sdk> and
<https://www.asus.com/microsite/aurareadygamesdk/game_sdk_restful.html>. No code and no
lighting effects of SteelSeries' or ASUS' are included.

## Razer Chroma SDK interface (CChromaEditor)

<https://github.com/razerofficial/CChromaEditor>, the headers `RzChromaSDKTypes.h`,
`RzChromaSDKDefines.h`, `RzErrors.h` and `RzChromaSDK.h` as of August 2025.

Candela's stand-in for Razer's Chroma library (`crates/candela-chroma`) and the
REST endpoint (`crates/candela-games/src/chroma/`) implement the same interface,
so they take its facts from these headers: the function names and signatures, the
effect type values, the layouts of the effect structures, the result codes, the
key and LED positions on the grids, and the device ids. No Razer code is included.

```text
MIT License

Copyright (c) 2019-2024 Razer, Inc.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## FanControl.LianLi

<https://github.com/lewisgibson/FanControl.LianLi>, a Lian Li plugin for
FanControl. Candela took protocol facts from its code and its documentation of the
L-Wireless SYNC controller (`docs/wireless.md`), and checked them against its
own sources:

- `crates/candela-drivers/src/lianli_wireless/`: the controller's commands and
  records, and the other wireless devices' types, fan floors, pump timer tables
  and parameter block (`docs/wireless.md` at commit 796ff528c), cross-checked
  with lian-li-linux;
- `crates/candela-drivers/src/lianli_uni_hub_slinf/protocol.rs` and
  `lianli_uni_hub_slinf.rs`: the UNI HUB SL-INF's fan speed commands as feature
  reports, and that every UNI hub reports the same serial number;
- `crates/candela-lcd/src/drivers/lianli_aio_fans.rs`: the Galahad II's pump and fan
  commands (its `Galahad2Protocol`), the floors, and that the AIO keeps commanded
  speeds across a power cut;
- `crates/candela-drivers/src/lianli_galahad2_trinity/` and `lianli_kept.rs`: that
  the Galahad II Trinity, too, keeps commanded speeds across a power cut, has no
  thermal failsafe and ignores the motherboard-sync byte of its fan command, and
  that L-Connect's lowest fan duty is 10 %;
- `crates/candela-core/src/products/lianli.rs`: LED counts of the fans.

```text
MIT License

Copyright (c) 2026 Lewis Gibson

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## libratbag

<https://github.com/libratbag/libratbag>, its ASUS driver, its HID++ files and
Logitech device data, and its SteelSeries driver and device files at commit
f77322f9c8fa3d6ef27685628a5bed8080954ac9.

`crates/candela-drivers/src/asus_rog_mouse.rs` (ASUS ROG mice) takes the protocol's
framing, the command ids and the receiver's report id from it.
`crates/candela-drivers/src/logitech_hidpp/` (Logitech G devices) is built from
`docs/protocols/logitech-hidpp.md`, whose facts about HID++ (framing, feature and
function numbers, receiver registers, device ids) come partly from libratbag; no
code of it was read by the driver's author or copied.
`crates/candela-drivers/src/steelseries/` (SteelSeries devices) is built from
`docs/protocols/steelseries.md`, whose facts about the SteelSeries mice (firmware
and settings reads, LED messages, which hidraw node to open) come partly from
libratbag; no code of it was read by the driver's author or copied.

```text
Copyright © 2015-2017 Red Hat, Inc.
Copyright © 2015 David Herrmann <dh.herrmann@gmail.com>

Permission is hereby granted, free of charge, to any person obtaining a
copy of this software and associated documentation files (the "Software"),
to deal in the Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, sublicense,
and/or sell copies of the Software, and to permit persons to whom the
Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice (including the next
paragraph) shall be included in all copies or substantial portions of the
Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.  IN NO EVENT SHALL
THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
```

## HyperHeadset

<https://github.com/LennardKittner/HyperHeadset>, commit
45757661fdd7bfcd53601f4ca347c5cf7b505a9d.

Ported in `crates/candela-drivers/src/hyperx_headset/` (HyperX Cloud wireless
headsets):

- `protocol.rs`: each headset line's packet layouts, command ids and value ranges,
  its reply parsers and the Cloud Flight Wireless' battery voltage table (from
  `src/devices/cloud_ii_wireless.rs`, `cloud_ii_wireless_dts.rs`,
  `cloud_ii_core_wireless.rs`, `cloud_iii_wireless.rs`, `cloud_iii_s_wireless.rs`,
  `cloud_alpha_wireless.rs` and `cloud_flight_wireless.rs`, and the ranges of
  `old_cloud_2_doc/`);
- `models.rs`: the dongles' USB ids (the model files' `VENDOR_IDS` and
  `PRODUCT_IDS`, as `99-HyperHeadset.rules` pairs them) and which settings work on
  which headset (its issues 13, 26 and 27, `old_cloud_2_doc/` and the captures its
  Cloud III S Wireless commits describe);
- `mod.rs`: the status round, its order and waits, late replies, the reports a
  headset sends on its own, the input report asked for before each write to the
  Cloud II Wireless' dongle and the Windows fallback to feature reports (from
  `src/devices/mod.rs` and `cloud_ii_wireless.rs`).

`docs/linux-permissions.md` takes the Cloud III S Wireless dongle's USB quirk
from its issue 36.

```text
MIT License

Copyright (c) 2023 Lennard Kittner

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## eh-fifty

<https://github.com/tdryer/eh-fifty>, commit
57066cc9f6ae2d2d7277a65d5f946d8044c4bf58.

Ported in `crates/candela-drivers/src/astro/` (the ASTRO A50 wireless headset,
generation 4, through its base station):

- `protocol.rs`: the requests and replies, the request types, the reply
  statuses, the error that means the headset is away, the noise gate modes, the
  sliders, the presets' and bands' limits, the gains' dB offset and the firmware
  image header (from `eh_fifty.py`: `Device._request`, the getters and setters
  Candela uses, `_CommandType`, `_ResponseStatus`, `NoiseGateMode`, `SliderType`
  and `_parse_image_header`, and the protocol section of `README.md`);
- `mod.rs`: the USB ids and interface, the reads and settings and when the headset
  answers them (only while docked for its information), and the firmware
  versions as `major.minor` (from `eh_fifty.py`);
- `protocol.rs` and `tests.rs`, in their tests: a headset's image header and an
  error reply's first bytes, eh-fifty's own test vectors (from `test_eh_fifty.py`).

```text
MIT License

Copyright (c) 2022 Tom Dryer

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## msi-perkeyrgb

<https://github.com/Askannz/msi-perkeyrgb>, commit e185a29e86.

Ported in `crates/candela-drivers/src/msi_laptop_keyboard/` (the SteelSeries
per-key keyboards of MSI laptops, `1038:1122`):

- `messages.rs`: the colours report (its report id, length, region ids, key
  entries and closing bytes), the refresh report and which keys belong to which
  region (from `msi_perkeyrgb/msiprotocol.py` and
  `msi_perkeyrgb/protocol_data/keycodes.py`), and the order keys go out in (from
  `msi_perkeyrgb/msi_keyboard.py`); the fields of a key entry are named after
  `documentation/0b_packet_information/msi-kb-effectdoc`;
- `keymaps.rs`: the laptop models and each one's keys, and the default model (from
  `msi_perkeyrgb/protocol_data/msi_keymaps.py` and `msi_perkeyrgb/main.py`);
- `mod.rs`: the 10 ms pause after every report (from
  `msi_perkeyrgb/hidapi_wrapping.py`).

The replay traces `crates/candela-drivers/tests/traces/msi_laptop_keyboard-*.jsonl`
are the reports msi-perkeyrgb's own code makes, at the same commit, for two
settings.

```text
MIT License

Copyright (c) 2018 Askannz

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## NVIDIA NVAPI headers

<https://github.com/NVIDIA/nvapi>, commit 51e5aae4bc for the lighting zones (the
interface ids taken before are the same there): `nvapi.h`, `nvapi_interface.h` and
`nvapi_lite_common.h`.

- `crates/candela-smbus/src/nvapi.rs` (NVAPI on Windows and Linux, a graphics
  card's I²C port on Windows) takes from them the interface ids of
  `NvAPI_Initialize`, `NvAPI_Unload`, `NvAPI_EnumPhysicalGPUs`,
  `NvAPI_GPU_GetPCIIdentifiers`, `NvAPI_GPU_GetBusId`, `NvAPI_GPU_GetBusSlotId` and
  `NvAPI_GPU_GetFullName`, the `NV_I2C_INFO_V3` layout, the `NVAPI_I2C_SPEED_*`
  values, `NVAPI_SHORT_STRING_MAX` and the status codes.
- `crates/candela-smbus/src/nvidia_illumination/abi.rs` (NVIDIA cards' lighting
  zones) ports from them the `NV_GPU_CLIENT_ILLUM_*` structures (zone and device
  information, zone control, and their parameter blocks), their values (zone
  types, control modes, zone locations, `bDefault`), `MAKE_NVAPI_VERSION`, the
  interface ids of `NvAPI_GPU_ClientIllumZonesGetInfo`,
  `NvAPI_GPU_ClientIllumZonesGetControl`, `NvAPI_GPU_ClientIllumZonesSetControl`
  and `NvAPI_GPU_ClientIllumDevicesGetInfo`, and the names of the status codes.

NVAPI itself (`nvapi64.dll` on Windows, `libnvidia-api.so.1` on Linux) comes with
the NVIDIA driver and is loaded from there; Candela doesn't ship it.

```text
SPDX-FileCopyrightText: Copyright (c) 2019-2026 NVIDIA CORPORATION & AFFILIATES. All rights reserved.
SPDX-License-Identifier: MIT

Permission is hereby granted, free of charge, to any person obtaining a
copy of this software and associated documentation files (the "Software"),
to deal in the Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, sublicense,
and/or sell copies of the Software, and to permit persons to whom the
Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.  IN NO EVENT SHALL
THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
```

## nvidia_FE_lighting

<https://github.com/intel00000/nvidia_FE_lighting>, commit fdb3e03692.

Ported in `crates/candela-smbus/src/nvidia_illumination/` (NVIDIA cards' lighting
zones through NVAPI):

- `mod.rs`: reading a card's zones, their active values and its lighting devices,
  in that order, with the zone count and each zone's control modes (`read_zones` in
  `linux/src/device.c`); writing the whole table with the zones put in manual mode
  and their data cleared (`set_zone`); the 30 ms between calls (`nv_pace` in
  `linux/src/nvapi_loader.c`); what `--default` reads and writes
  (`linux/README.md`, `linux/src/main.c`); and from the Windows app
  (`NvApiWrapper/NvApiDll.cpp`, `nvidia_FE_lighting/MainWindow.xaml.cs`) the cards'
  names, the active values only and the 100 ms between writes;
- `abi.rs`: a zone's manual values by type and the zone type and location names
  (`zone_read_control` and the names in `linux/src/model.c`), and the structure
  sizes `linux/src/nvapi_loader.c` checks;
- `tests.rs`: the test cards of `linux/tests/rigs/fe5090.rig` and `mock3.rig`,
  and what the mock library `linux/tests/mock/nvapi.c` checks.

Taken from the same commit elsewhere:

- `crates/candela-smbus/src/nvapi.rs`: loading `libnvidia-api.so.1` on Linux, the
  two names tried and the `dlopen` flags, and `NvAPI_Unload` before the library
  is closed (`nv_open` and `nv_close` in `linux/src/nvapi_loader.c`).
- `crates/candela-daemon/src/vendors.rs`: the names its programs run under (the
  Windows project's, the Linux tool's and its launcher's).

Its licence file's copyright line is the MIT template's, left unfilled (the
project is intel00000's on GitHub):

```text
MIT License

Copyright (c) [year] [fullname]

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## AMD Display Library (ADL) SDK

<https://github.com/GPUOpen-LibrariesAndSDKs/display-library>: `adl_structures.h`
and `adl_defines.h`.

`crates/candela-smbus/src/adl.rs` (a Radeon card's OEM I²C line on Windows) takes
from them the `ADLI2C` and `AdapterInfo` layouts, the `ADL_DL_I2C_LINE_OEM`,
`ADL_DL_I2C_ACTIONREAD/WRITE` and size limits, the status codes and the signatures
of the ADL2 functions it calls. ADL itself (`atiadlxx.dll`) comes with the AMD
driver and is loaded from there; Candela doesn't ship it.

```text
Copyright (c) 2016 - 2022 Advanced Micro Devices, Inc. All rights reserved.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## AMD Device Library eXtra (ADLX) SDK

<https://github.com/GPUOpen-LibrariesAndSDKs/ADLX>, commit 58f816d5e2 (ADLX
2.0.0.125).

`crates/candela-gpu/src/adlx/ffi.rs` (GPU tuning of AMD graphics cards) declares,
from the SDK's C headers, the result codes, `ADLX_IntRange`, the exported
functions' signatures and the method-table layouts of the interfaces Candela calls:
`SDK/Include/ADLX.h`, `ADLXDefines.h`, `ADLXStructures.h`, `ADLXVersion.h`,
`ISystem.h`, `ISystem1.h`, `ISystem2.h`, `ICollections.h`, `IGPUTuning.h`,
`IGPUManualPowerTuning.h`, `IGPUManualGFXTuning.h`, `IGPUManualVRAMTuning.h` and
`IPerformanceMonitoring.h`. The order of initialisation follows
`SDK/ADLXHelper/Windows/C/ADLXHelper.c`. ADLX itself (`amdadlx64.dll`) comes with
AMD's driver and is loaded from there; Candela doesn't ship it.

```text
MIT License

Copyright Advanced Micro Devices, Inc. All rights reserved.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## ThunderTac

<https://github.com/diVineProportion/ThunderTac>, under the Apache License,
Version 2.0 (<https://www.apache.org/licenses/LICENSE-2.0>; its full text is also in
`THIRD-PARTY-LICENSES.txt`, which comes with every package). ThunderTac has no
NOTICE file.

`crates/candela-games/src/wt/nick.rs` reads the player's name from War Thunder's
own log files, which the game obscures with a fixed 128-byte key. Candela uses the
key as ThunderTac (among other tools) publishes it.

## Howard Hinnant's date algorithms

<https://howardhinnant.github.io/date_algorithms.html>, in the public domain.

`crates/candela-capture/src/time.rs` turns days since 1970 into a calendar date
the way his `civil_from_days` does, for the dates and ids of device captures.

## ArduinoHidForWindows and TinyUSB (test data)

<https://github.com/microsoft/ArduinoHidForWindows> and
<https://github.com/hathach/tinyusb>, both under the MIT License.

The HID LampArray driver's tests (`crates/candela-drivers/src/hid_lamparray/tests.rs`)
check the report descriptor reader against two published LampArray descriptors:
the 292 bytes of the Arduino library's `src/LampArrayReportDescriptor.h`, and the
327 bytes TinyUSB's `TUD_HID_REPORT_DESC_LIGHTING(1)` makes (the same bytes as the
example in the USB-IF's HUTRR84). Only these bytes are used, in the tests; nothing
of either project ships with Candela.

```text
MIT License

Copyright (c) Microsoft Corporation.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE
```

```text
The MIT License (MIT)

Copyright (c) 2012-2026, Ha Thach (tinyusb.org)

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
```

## wavelink-ts

<https://github.com/Raphiiko/wavelink-ts>, commit 5fef568416, a TypeScript client
for Elgato Wave Link 3's local API. The main source of Candela's Wave Link client, ported
in `crates/candela-audio/src/wavelink/` (the client's licence is in its `mod.rs`
too):

- `protocol.rs`: the JSON-RPC 2.0 frames, the methods Candela uses, the effect
  switches' parameters and the error codes (from `PROTOCOL.md` and
  `src/client.ts`: `call`, `handleMessage`, `handleResponse`,
  `setChannelEffectEnabled`, `setInputEffectEnabled`);
- `discovery.rs`: where Wave Link writes its port, and the ports to fall back to
  (from `PROTOCOL.md`, "Connection Details" and "Connection Errors", and
  `src/client.ts`: `getDefaultWsInfoPath`, `getInitialPort`);
- `client.rs`: the connection and its origin, requests, answers, notifications and
  disconnects (from `src/client.ts`: `tryConnect`, `call`, `handleMessage`,
  `handleResponse`, `handleDisconnect`, and `PROTOCOL.md`, "Connection Details"
  and "Initial Connection");
- `model.rs`: the application info and its check, the input devices, inputs,
  channels, mixes and effects, and the notifications (from `PROTOCOL.md` and
  `src/types.ts`);
- `rearm.rs`: the effect switch (from `src/client.ts`: `setChannelEffectEnabled`,
  `setInputEffectEnabled`);
- `tests.rs`: the fake Wave Link's answers, in the shapes of `PROTOCOL.md` (its
  application info is that file's example).

```text
MIT License

Copyright (c) 2026 Raphiiko

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## WaveLinkAdapter

<https://github.com/Nekit678/WaveLinkAdapter>, commit 13856f7556, a Python client
for Wave Link 3 (tested with 3.2.5). Taken from `src/wavelink_adapter/client.py`
in `crates/candela-audio/src/wavelink/`:

- `discovery.rs`: other `Elgato.WaveLink*` package folders too, a port that must
  be a whole number from 1 to 65535, each port tried once (`discover_ports`,
  `_candidate_ws_info_paths`);
- `client.rs`: the keep-alive ping after 20 s of silence, 20 s more before the
  connection counts as lost, and the check of `appID` and the interface revision
  before a connection is accepted (`_connect`);
- `model.rs`: how partial notifications are merged into what Candela keeps
  (`_update_cached_event`, `_merge_model`, `_merge_identified_list`,
  `_merge_input_device`).

```text
MIT License

Copyright (c) 2026 Nekit678

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## WaveLink-Bridge

<https://github.com/kickfireice/WaveLink-Bridge>, commit 2194043131, a bridge
between Wave Link 3 and other programs. Taken from
`src/WaveLinkBridgeUnofficial/WaveLink/WaveLinkClient.cs` in
`crates/candela-audio/src/wavelink/`:

- `discovery.rs`: the port file's port is a hint that has to answer, read again
  for every connection (`DiscoverPortAsync`);
- `service.rs`: the search's back-off, 1 s doubling up to 30 s and back to 1 s once
  connected (`LoopAsync`).

```text
MIT License

Copyright (c) 2026 kickfireice

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## WaveLink.Client

<https://github.com/Agash/WaveLink.Client>, commit b58bc8d5ff, a C# client for
Wave Link 3. Used to check wavelink-ts's description, and taken from in
`crates/candela-audio/src/wavelink/`:

- `protocol.rs`: `setChannel`'s `effects` (`PROTOCOL.md`, section 5.3);
- `model.rs`: an effect's `isSupported`, `effects` as software effects and
  `dspEffects` as the hardware's (which Candela never reads), the `appID` and
  `interfaceRevision` check of Elgato's own plugin, and how `inputDeviceChanged`
  is merged (`PROTOCOL.md`, `src/WaveLink.Client/Models.cs` and
  `src/WaveLink.Client/WaveLinkClient.cs`).

```text
MIT License

Copyright (c) 2026 Agash

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Lit

<https://lit.dev>, <https://github.com/lit/lit>, version 3.3.3, under the BSD
3-Clause License.

The website's pages and components are built with it. `web/vendor/lit-all.min.js`
is Lit's official single-file build, `all/lit-all.min.js` of
<https://github.com/lit/dist> at tag `v3.3.3`, unchanged (SHA-256
`e14e8c5cece98af1f21c737187763f51fa4efba87be1641916d9bf475472bcb9`); it holds
lit-html, lit-element and @lit/reactive-element with their own licence headers.

```text
BSD 3-Clause License

Copyright (c) 2017 Google LLC. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its
   contributors may be used to endorse or promote products derived from
   this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

## Preact Signals

<https://github.com/preactjs/signals>, the package `@preact/signals-core`, version
1.15.0, under the MIT License.

The website's shared live state is kept in its signals.
`web/vendor/signals-core.js` is the package's `dist/signals-core.mjs`, unchanged
(SHA-256 `3aa112f61e73e4374105f40333b7f6206c7d40d1040d4df1b6e5b71ae1469475`).

```text
The MIT License (MIT)

Copyright (c) 2022-present Preact Team

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## T3 Code

<https://github.com/pingdotgg/t3code>, under the MIT License.

Its colour themes ship with Candela: T3 Code, T3 Chat, Grove, Ocean, Ember and
Iris, each light and dark. Their colours were read from T3 Code's palette file,
`packages/shared/src/themePalettes.ts` at commit `7f400a70`, by
`scripts/bundle-t3-themes.sh`, into `crates/candela-daemon/src/themes/t3/`; each
file names the commit and the palette file's SHA-256. The colours T3 Code writes
in OKLCH were converted to sRGB, and T3 Code's colour roles were given to
Candela's (`crates/candela-daemon/src/themes/t3.rs`).

The service's theme import is ported from it, at commit `8d1497d4`: reading VS Code colour themes and
their colours, opening extension packages with limits, following a theme's
includes, naming and pairing the themes of a package, the Open VSX search and
install, and reading saved theme files with care
(`crates/candela-daemon/src/themes/`, from T3 Code's
`apps/web/src/openVsxThemes.ts`, `apps/web/src/vscodeThemeImport.ts` and
`apps/server/src/environmentTheme.ts`). So is the check of a theme's custom CSS:
on the page, which applies the CSS and removes everything in it that could load
a file (`web/js/theme/css.js`, from `apps/web/src/themeCss.ts` and
`packages/shared/src/themeCss.ts`), and the service's text check
(`crates/candela-daemon/src/themes/css.rs`, from `packages/shared/src/themeCss.ts`).
Each ported file says what it took.

```text
MIT License

Copyright (c) 2026 T3 Tools Inc.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Bundled colour themes

Fourteen VS Code colour themes ship with Candela, each under the MIT License. Their
colours were read from the extensions' own packages on Open VSX by
`scripts/bundle-themes.sh`, into `crates/candela-daemon/src/themes/bundled/`;
each file names its package, version and SHA-256.

- Dracula, from `dracula-theme.theme-dracula` 2.25.1: Copyright (c) 2016 Dracula
  Theme.
- Catppuccin Mocha and Catppuccin Latte, from `Catppuccin.catppuccin-vsc` 3.19.0:
  Copyright (c) 2021 Catppuccin.
- GitHub Light and GitHub Dark, from `GitHub.github-vscode-theme` 6.6.1:
  Copyright (c) 2020 Primer.
- One Dark Pro, from `zhuangtongfa.material-theme` 3.20.7: Copyright (c)
  2013-2022 Binaryify.
- Nord, from `arcticicestudio.nord-visual-studio-code` 0.19.0: Copyright (C)
  2017-present Arctic Ice Studio and Copyright (C) 2017-present Sven Greb.
- Tokyo Night, from `enkia.tokyo-night` 1.1.2: Copyright (c) 2018-present Enkia.
- Solarized Dark and Solarized Light, VS Code's own themes, from
  `vscode.theme-solarized-dark` and `vscode.theme-solarized-light` 1.95.3:
  Copyright (c) 2015 - present Microsoft Corporation.
- Rosé Pine and Rosé Pine Dawn, from `mvllow.rose-pine` 2.15.2: Copyright (c)
  2021 Rosé Pine.
- Gruvbox Dark and Gruvbox Light, from `jdinhlife.gruvbox` 1.29.2: Copyright ©
  2017 JD.

Each package's licence file is the MIT License below, with its own copyright
lines:

```text
MIT License

Copyright (c) 2016 Dracula Theme
Copyright (c) 2021 Catppuccin
Copyright (c) 2020 Primer
Copyright (c) 2013-2022 Binaryify
Copyright (C) 2017-present Arctic Ice Studio <development@arcticicestudio.com> (https://www.arcticicestudio.com)
Copyright (C) 2017-present Sven Greb <development@svengreb.de> (https://www.svengreb.de)
Copyright (c) 2018-present Enkia
Copyright (c) 2015 - present Microsoft Corporation
Copyright (c) 2021 Rosé Pine
Copyright © 2017 JD

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## python-elgato

<https://github.com/frenck/python-elgato>, commit bc4627d950.

Ported in `crates/candela-net/src/elgato.rs` (Elgato's Key Light, Key Light Air,
Key Light Mini, Ring Light and Light Strip, experimental):

- the paths and bodies of the lights' API: reading a light's information and
  state, and the change of what it shows, with the ranges python-elgato checks
  before it sends one and its rule that a colour temperature never goes with hue
  and saturation (from `src/elgato/elgato.py`), which the allow-list in front of
  the driver's only request enforces;
- what a light's information and state hold (from `src/elgato/models.py`);
- the boards' names by `hardwareBoardType` (from `src/elgato/firmware.py`);
- the search: the mDNS service, the model in the `md` TXT entry and the port
  (from `src/elgato/cli/__init__.py`);
- the lights' answers the tests use (from `tests/fixtures/info-key-light.json`,
  `info-key-light-air.json`, `info-key-light-mini.json`, `info-light-strip.json`,
  `state-temperature.json` and `state-color.json`).

```text
MIT License

Copyright (c) 2019-2026 Franck Nijhof

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## DeepFilterNet

<https://github.com/Rikorose/DeepFilterNet>, commit 7b14b895fe, by Hendrik
Schröter: a network that removes noise from speech at 48 kHz, and libDF, its Rust
library. Candela's strong noise removal (the Audio page's Inputs, a microphone's Effects window) is
DeepFilterNet 3, in `crates/candela-micfx` (built only with its `deepfilter`
feature):

- the model, unchanged: `enc.onnx`, `erb_dec.onnx`, `df_dec.onnx` and
  `config.ini` from `models/DeepFilterNet3_onnx.tar.gz`, in
  `models/deepfilternet3/` (sizes and SHA-256 in its `README.md`);
- `src/noise/deepfilter/mod.rs`: running the model frame by frame, ported from
  `libDF/src/tract.rs` (`DfTract::new`, `init`, `process`, `process_raw`,
  `apply_stages`, `df`, `init_encoder_impl`, `init_erb_decoder_impl`,
  `init_df_decoder_impl` and `calc_norm_alpha`);
- `src/noise/deepfilter/state.rs`: the STFT, the ERB bands and the features the
  model reads, ported from `libDF/src/lib.rs` (`freq2erb`, `erb2freq`, `erb_fb`,
  `DFState`, `band_mean_norm_erb`, `band_unit_norm`, `compute_band_corr`,
  `apply_interp_band_gain`, `frame_analysis` and `frame_synthesis`).

Its code and model weights are licensed under the MIT License or the Apache
License 2.0, at the user's option; Candela uses them under the MIT License:

```text
The MIT License (MIT)
Copyright (c) 2021 Hendrik Schröter

Permission is hereby granted, free of charge, to any person obtaining a copy of
this software and associated documentation files (the "Software"), to deal in
the Software without restriction, including without limitation the rights to
use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software is furnished to do so,
subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS
FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER
IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
```

## Android, Firefox OS and Material Design (notification sounds)

Candela's own sounds for alerts and messages, in
`crates/candela-daemon/src/sounds/files/`, come from these three. Every one is changed
from the original: cut to the sound, without what is below 60 Hz, made as loud as the
others and written as a WAV file, which says so inside. `scripts/make-sounds.mjs` does
it and names each one's file. They stay under their own licences, given here.

**Android:** <https://github.com/aosp-mirror/platform_frameworks_base>, commit
1cdfff555f, Copyright The Android Open Source Project, under the Apache License, Version
2.0 (<https://www.apache.org/licenses/LICENSE-2.0>; its full text is also in
`THIRD-PARTY-LICENSES.txt`, which comes with every package). From `data/sounds/`:
`notifications/material/ogg/` `Ariel_48k.ogg`, `Carme_48k.ogg`, `Elara_48k.ogg`,
`Europa_48k.ogg`, `Iapetus_48k.ogg`, `Io_48k.ogg`, `Rhea_48k.ogg`, `Salacia_48k.ogg`
and `Tethys_48k.ogg`, and `alarms/material/ogg/Timer_48k.ogg` (Candela's `urgent.wav`).
What its NOTICE file says of Android's own files:

```text
Android Code
Copyright 2005-2008 The Android Open Source Project

This product includes software developed as part of
The Android Open Source Project (http://source.android.com).
```

**Firefox OS:** <https://github.com/mozilla-b2g/gaia>, commit 975a35c0f5, Copyright
2015, Mozilla Foundation, under the Apache License, Version 2.0 as well. From
`shared/resources/media/notifications/`: `notifier_chime.opus` (`chime.wav`) and
`notifier_trickleup.opus` (`cascade.wav`). The project has no NOTICE file.

**Material Design:** Google's "product sounds" for use in any product, by Google, under
the Creative Commons Attribution 4.0 International licence (CC BY 4.0,
<https://creativecommons.org/licenses/by/4.0/legalcode>), which offers them as they are,
without any warranty. Google published them at
<https://material.io/design/sound/sound-resources.html> and no longer offers the file;
the Internet Archive has the page
(<https://web.archive.org/web/20190717142129/https://material.io/design/sound/sound-resources.html>)
and `material_product_sounds.zip`. From its `wav/02 Alerts and Notifications/`:
`notification_ambient.wav` (`ambient.wav`), `notification_simple-01.wav` and `-02.wav`
(`simple-1.wav`, `simple-2.wav`), `notification_decorative-01.wav` and `-02.wav`
(`decorative-1.wav`, `decorative-2.wav`), `notification_high-intensity.wav`
(`strong.wav`), `alert_simple.wav` (`alert.wav`) and `alert_high-intensity.wav`
(`strong-alert.wav`). Google has nothing to do with Candela and doesn't endorse it.

## EarTrumpet

<https://github.com/File-New-Project/EarTrumpet>, commit
0fea4147d6988ada8bccc60a1953ae6b3af6fe9f.

Ported in `crates/candela-audio/src/apps/windows.rs` and `apps/mod.rs` (each
program's output and the default output on Windows): the layout of Windows'
undocumented `IAudioPolicyConfigFactory` (its two interface ids and the build,
21390, that picks between them; `Interop/MMDeviceAPI/IAudioPolicyConfigFactoryVariantFor21H2.cs`,
`IAudioPolicyConfigFactoryVariantForDownlevel.cs`, `Interop/Helpers/AudioPolicyConfigFactory.cs`),
its activation class name, the device interface path it takes and gives
(`DataModel/WindowsAudio/Internal/AudioPolicyConfigService.cs`: the
`\\?\SWD#MMDEVAPI#` prefix and the render and capture interface suffixes),
setting it for the multimedia and console roles, and the layout of
`IPolicyConfig` up to `SetDefaultEndpoint` (`Interop/MMDeviceAPI/IPolicyConfig.cs`).

Its licence is the MIT licence with a preamble that excludes three entities from
it:

```text
The following legal persons or entities (collectively, the "Excluded Entities") are
expressly excluded from the licensing terms set forth below and, as such, do not
have the right to reproduce, distribute, or create derivative works from the
software or associated documentation files:

    Yellow Elephant Productions
    Tidal Media Inc.
    Articent Group LLC

The Excluded Entities may not exercise any of the rights granted to other users
under these licensing terms.

---

The MIT License (MIT)

Copyright (c) 2015

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## X870E-LCD-Tool's patcher (shipped as a separate program)

<https://github.com/FireRat666/X870E-LCD-Tool>, by FireRat666, licensed under the
GNU General Public License version 3 or later; commit
7215fa5e53845906d90a4d67b7c7506d21d38cea (pinned in `scripts/x870e-patcher.sh`).

The Windows package (`candela-windows-x64.zip`, and so Candela-Setup.exe and the
updates) carries `x870e-lcd-patcher.exe`: the project's crate
`x870e-lcd-patcher`, built unchanged from that commit with the project's own
`Cargo.lock` (`scripts/build-windows.sh`). It is a separate program, beside
`candela.exe`, that the service starts to make the X870E Extreme LCD's streaming
firmware from ASUS's firmware 0109
(`crates/candela-daemon/src/lcd/firmware_patch.rs`); none of the project's code is
in Candela's own programs, and Candela's licence doesn't apply to it. Next to it
in the package: `x870e-lcd-patcher-COPYING.txt` (the project's licence text) and
`x870e-lcd-patcher-NOTICE.txt` (the commit, how it was built, the licences of the
crates it is built from).

Source: `x870e-lcd-patcher-source.tar.gz`, in the package beside the program, is the
complete source of that commit, its `Cargo.lock` included. It is also at <https://github.com/FireRat666/X870E-LCD-Tool/tree/7215fa5e53845906d90a4d67b7c7506d21d38cea>.

## Read for facts only

These projects' code, documentation or published captures were read for facts (command bytes,
timings, LED counts and orders, how a device behaves), and no code or comments were
copied from them. The list isn't complete.

- OpenRGB: the ENE SMBus and Corsair DRAM controllers, the NVAPI, PawnIO and Linux
  I²C backends, the Lian Li, Corsair, ASUS Aura and ROG devices.
- The PCI ID Repository (<https://pci-ids.ucw.cz>): what the GPUs of the graphics
  cards Candela lights are called.
- liquidctl and OpenLinkHub: the Corsair Lighting Node / Commander protocol;
  OpenLinkHub also the Corsair memory driver and the iCUE LINK hub.
- FanControl.CorsairLink: the iCUE LINK hub.
- Open Link Hub (GPL-3.0): the HX1000i SHIFT CRYSTAL
  power supply and the COMMANDER DUO on an iCUE LINK hub, through a written description
  of the protocol (`docs/protocols/corsair-icue-link.md`); that part of the driver was
  built from that description alone, without reading these projects' code.
- OpenRGB, ckb-next (with its wiki and its corsair-protocol notes and captures),
  OpenLinkHub, and Linux's hid-corsair and hid-corsair-void drivers: the Corsair
  keyboards, mice, mousemats, headset stand and headsets, through a written
  description of their protocol (`docs/protocols/corsair-peripherals.md`). The
  driver was built from that description alone, without reading these projects'
  code.
- ckb-next (GPL-2.0) with its wiki (no licence of its own) and its corsair-protocol
  notes and captures (CC BY-SA 4.0), Open Link Hub (GPL-3.0), OpenRGB
  (GPL-2.0-or-later), the issues of these projects with the USB recordings owners
  attached there, SignalRGB's published plugins and forum (no licence stated), and
  Corsair's quick start guides: the extra keys of
  Corsair's keyboards and the key routing their lighting needs, through a written
  description of the protocol (`docs/protocols/corsair-keyboard-keys.md`); the
  driver was built from that description alone, without reading these projects'
  code.
- OpenLinkHub (GPL-3.0) and its issues, HeadsetControl (GPL-3.0) with its issues
  and pull requests, the Linux kernel's hid-corsair-void driver with its
  documentation and its USB audio mixer maps and quirks (GPL-2.0), Corsair's pages
  on headset sidetone and the HS80 v2 MAX, its help articles (seen only through
  search summaries) and the quick start guides of the Virtuoso RGB Wireless and
  the HS80 RGB Wireless: the Corsair headsets' settings and status, through a
  written description of the protocol (`docs/protocols/corsair-headsets.md`); the
  driver was built from that description alone, without reading these projects'
  code.
- HeadsetControl (GPL-3.0) with its issues and pull requests, HyperHeadset (MIT)
  with its issues and its work-in-progress branches, HyperX Cloud Alpha 2
  Controller, HyperX Alpha 2 LightsOut, the Omarchy HyperX Alpha 2 dock widget,
  HyperX Cloud III sidetone control, hid-hyperx-stinger (GPL-2.0), nogenuity
  (GPL-3.0), Ungenuity, hyperx-control (GPL-2.0), Open Headset Control Panel
  (GPL-3.0), Headset Auto Switch and Hyper Ouie Cloud III Bazzite: the HyperX
  Cloud Alpha 2 Wireless, Cloud Alpha S, wired Cloud III, Cloud Core Wireless and
  Cloud Stinger Core Wireless, through a written description of their protocols
  (`docs/protocols/hyperx-headsets.md`); the driver was built from that
  description alone, without reading these projects' code.
- SignalRGB's device plugins: cross-checks for several devices.
- G-Helper: the ROG mice's settings.
- Keychron's QMK fork and VIA: the Keychron keyboards.
- OpenRazer (GPL-2.0-or-later) and its wiki, OpenRGB's Razer controller
  (GPL-2.0-or-later), Polychromatic's device maps and drawings (GPL-3.0),
  and the Chroma SDK headers above: the Razer peripherals, through a written description of the protocol (`docs/protocols/razer.md`); the driver was built from that
  description alone, without reading these projects' code.
- OpenRazer (GPL-2.0-or-later), OpenRGB's Razer, Kraken, Kraken V3, Kraken V4 and
  Hanbo controllers and its keyboard layout manager (GPL-2.0-or-later),
  Polychromatic's device list and laptop drawings (GPL-3.0), and razer-laptop-control-no-dkms (GPL-2.0): the Razer laptops' keyboards, Kraken
  headsets, speakers and Chroma accessories, through a written description of the
  protocol (`docs/protocols/razer-2.md`); the driver was built from that
  description alone, without reading these projects' code.
- Solaar (GPL-2.0), OpenRGB's Logitech controllers (GPL-2.0-or-later), libratbag
  (above), Logitech's cpg-docs and public HID++ documents, Logitech's support
  pages, Microsoft Learn's Dynamic Lighting page, and for the Bolt receiver fwupd
  (LGPL-2.1) and the Linux kernel's mailing list: the Logitech G devices,
  through a written description of the protocol
  (`docs/protocols/logitech-hidpp.md`); the driver was built from that
  description alone, without reading these projects' code.
- HeadsetControl (GPL-3.0) and its issues, Solaar (GPL-2.0) and its issues, with
  the device logs and the USB captures of Logitech G HUB attached to them, the
  Solaar-NG fork's README, the Linux kernel's Logitech HID++ driver and USB audio
  quirks (GPL-2.0), Logitech's cpg-docs and public HID++ documents, and Logitech's
  support and product pages: the Logitech G headsets' settings and the newer
  headsets (PRO X 2 LIGHTSPEED, G522, G325, PRO X 3, ASTRO A20 X), through two
  written descriptions of their protocols (`docs/protocols/logitech-headsets.md`
  and `docs/protocols/logitech-centurion.md`); the drivers were built from those
  descriptions alone, without reading these projects' code.
- HeadsetControl (GPL-3.0), its issues and a fork of it, the HeadsetControl A50
  GUI's README, g-lite (MIT), LibreHub's documents and captures, AstroBar (MIT),
  Volume Locker (MIT), mousedock (MIT), HaloBattery (GPL-3.0), Wireless Device
  Battery Monitor and a fork of it (GPL-3.0) with their issues, a50-gen5-pipewire
  (MIT), a50x-balance-lock (MIT), DockCue (MIT), astro-a50x-media-pause (MIT),
  FoxDen (GPL-2.0) and lightspeed-bridge (MIT): the ASTRO A50 (5th generation) and
  A50 X base stations, through a written description of their protocol
  (`docs/protocols/astro-a50-gen5.md`); the driver was built from that description
  alone, without reading these projects' code.
- OpenRGB's SteelSeries controllers (GPL-2.0-or-later), rivalcfg (WTFPL),
  HeadsetControl (GPL-3.0), libratbag
  (above), the Linux kernel's SteelSeries and Arctis drivers (GPL-2.0-or-later), an
  OpenRGB issue, and Microsoft Learn's Dynamic Lighting page: the SteelSeries mice,
  keyboards and Arctis headsets, through a written description of the protocol
  (`docs/protocols/steelseries.md`); the driver was built from that description
  alone, without reading these projects' code.
- OpenRGB's HyperX controllers (GPL-2.0-or-later), QuadcastRGB (GPL-2.0), the
  Linux kernel's HyperX HID driver (GPL-2.0-or-later) and a kernel patch that adds
  the QuadCast 2 S to it (GPL-2.0), SignalRGB's HyperX plugins (no licence
  stated), quadcast2Srgb (MIT), castlight (GPL-2.0-only) with its write-up on
  NGENUITY Legacy's handle leak, QuadCast2-brightness (MIT), hyper_ctl (MIT),
  HyperX Open Lighting (MIT), the Pulsefire Dart reverse-engineering notes (CC0
  1.0), and Microsoft Learn's Dynamic Lighting page: the HyperX keyboards, mice,
  mousepads and microphones, through a written description of the protocol
  (`docs/protocols/hyperx.md`); the driver was built from that description alone,
  without reading these projects' code.
- HeadsetControl (GPL-3.0), Linux Arctis Manager (GPL-3.0), Arctis Sound Manager
  (GPL-3.0), nova-chatmix-linux (0BSD), the Linux kernel's SteelSeries and Arctis
  drivers (GPL-2.0-or-later), and issue pages of HeadsetControl and Linux Arctis
  Manager with the captures published in them: the Arctis headsets' settings,
  ChatMix dial and microphone mute, through a written description of the
  protocol (`docs/protocols/steelseries-headsets.md`); the driver was built from
  that description alone, without reading these projects' code.
- ggoled (GPL-3.0), Linux Arctis Manager (GPL-3.0), Arctis Sound Manager (GPL-3.0),
  HeadsetControl (GPL-3.0), SteelSeries' GameSense developer documentation, and issue
  pages of ggoled and Arctis Sound Manager: the screens of the Arctis Nova Pro base
  stations, through a written description of the protocol
  (`docs/protocols/steelseries-base-screen.md`); the driver was built from that
  description alone, without reading these projects' code.
- Wooting's RGB SDK and Analog SDK (MPL-2.0), OpenRGB's Wooting keyboard
  controllers (GPL-2.0-or-later), libwootility (GPL-3.0) with the report
  descriptors it captured, the AnalogSense JavaScript SDK (MIT), the gists "Wooting
  USB config protocol" (PastaJ36) and "Wooting USB Feature Codes" and a gist by
  Sainan, Wooting's help centre and Wootility's release notes, and usb.ids: the
  Wooting keyboards, through a written description of the protocol
  (`docs/protocols/wooting.md`); the driver was built from that description alone,
  without reading these projects' code. The Wooting SDKs were treated like the GPL
  sources, facts only, so that the driver keeps Candela's licence.
- alien-tools (formerly alienfx-tools, MIT) with its wiki and issues, OpenRGB's
  Alienware controllers (GPL-2.0-or-later) and its issues, trackmastersteve's
  alienfx (GPL-3.0) and its issue 41, Gurjot95's AlienFX-SDK (no licence),
  Louisreed's alienware-m15-rgb (GPL-3.0), bhoult's alienware-aurora-lighting
  (GPL-2.0) and tr1xem's AWCC (GPL-3.0): the Alienware and Dell G lighting
  controllers, through a written description of their protocols
  (`docs/protocols/alienfx.md`); the driver was built from that description alone,
  without reading these projects' code.
- L5P-Keyboard-RGB (GPL-3.0) with its issues and pull requests, Lenovo Legion
  Toolkit (GPL-3.0), archived and as its community continues it, OpenRGB's Lenovo
  controllers (GPL-2.0-or-later) and its issues, and Lenovo Legion Linux: the
  Lenovo Legion, LOQ and IdeaPad Gaming keyboards, through a written description of
  their protocols (`docs/protocols/lenovo-legion.md`); the driver was built from
  that description alone, without reading these projects' code.
- OpenRGB's MSI motherboard controllers (GPL-2.0-or-later) and its issue 389,
  Hyperion.ng's MSI device (MIT), mystic-why (ISC) and two published captures of
  MSI's own software (Mystic Light on an X570-A PRO, Dragon Center on a MEG Z390
  ACE): the MSI Mystic Light motherboard controller, through a written description
  of the protocol (`docs/protocols/msi-mystic-light.md`); the driver was built from
  that description alone, without reading these projects' code.
- OpenRGB's MSI motherboard controllers (GPL-2.0-or-later) with its merge requests
  and issues, the Linux kernel's voltage driver for the controller
  (GPL-2.0-or-later), liquidctl (GPL-3.0-or-later), Delcado19's Lighting Studio
  (GPL-2.0), openrgb-headless (GPL-2.0), Hyperion.ng, rgbctl, jargb,
  mystic-light-rs, msi-mystic-light-x870e, msi-mystic-light-b860-x870-linux,
  msi-mystic-light-linux and rigstats (all MIT) and mystic-light by tweldy
  (Apache-2.0 or MIT): MSI's 800-series boards, through a written description of the
  protocol (`docs/protocols/msi-mystic-light-2.md`); the driver was built from that
  description alone, without reading these projects' code.
- OpenRGB's Gigabyte USB motherboard lighting controller (GPL-2.0-or-later; its
  device list GPL-2.0-only) with its merge requests and issues, liquidctl
  (GPL-3.0-or-later) with its RGB Fusion 2.0 driver, guide, tests and issues,
  jackun's IT8297-rgb-controller (no licence) with its captures, argbColors by
  developersu (its specification, CC BY 4.0; the program, GPL-3.0, was not read)
  and the Gigabyte-RGB reference notes (no licence stated): the Gigabyte RGB Fusion
  2.0 motherboard controllers and the GC-USB module, through a written description
  of the protocol (`docs/protocols/gigabyte-rgb-fusion2.md`); the driver was built
  from that description alone, without reading these projects' code.
- OpenRGB's ASRock Polychrome USB controller (GPL-2.0-or-later) with its merge
  requests and issues, asrrgb (GPL-2.0), SignalRGB's ASRock motherboard and
  monitor plugins (no licence stated), Nuvoton ISPTool's ISP programming guide
  (Apache-2.0), the hid-recorder capture published in systemd issue 32773 and pull
  request 32775, ASRock's forum, SignalRGB's ASRock troubleshooting page and
  OpenRGB's wiki page on ASRock boards: the ASRock Polychrome USB motherboard
  controller, through a written description of the protocol
  (`docs/protocols/asrock-polychrome-usb.md`); the driver was built from that
  description alone, without reading these projects' code.
- OpenRGB's ASUS Aura USB controllers (GPL-2.0-or-later) with its merge requests
  and issues, liquidctl (GPL-3.0-or-later) with its Aura LED driver and guide, and
  SignalRGB's ASUS motherboard plugin (no licence stated): the ASUS Aura USB
  motherboard controller, through a written description of the protocol
  (`docs/protocols/asus-aura-usb.md`); the driver was reworked from that
  description alone, without reading these projects' code.
- OpenRGB's ASUS monitor controllers (GPL-2.0-or-later) and SignalRGB's ASUS monitor
  plugins (no licence stated): the lights of ASUS ROG monitors, through a written
  description of the protocol (`docs/protocols/monitor-lighting.md`, parts A and B);
  the driver was built from that description alone, without reading these projects'
  code.
- OpenRGB's ASUS mouse controllers (GPL-2.0-or-later), G-Helper (GPL-3.0) and
  libratbag (above): the ROG and TUF mice before the Harpe II, through a written
  description of the protocol (`docs/protocols/asus-rog-mice.md`); that part of the
  driver was built from that description alone, without reading these projects' code.
- OpenRGB's ASUS keyboard and Omni receiver controllers (GPL-2.0-or-later) and
  G-Helper (GPL-3.0): the ROG and TUF keyboards, through a written description of the
  protocol (`docs/protocols/asus-rog-keyboards.md`); the driver was built from that
  description alone, without reading these projects' code.
- G-Helper (GPL-3.0), the Linux kernel's ASUS HID and WMI drivers (GPL-2.0),
  OpenRGB's ASUS laptop controllers (GPL-2.0-or-later) and asusctl (MPL-2.0): the
  ASUS ROG and TUF laptop keyboards, through a written description of the protocol
  (`docs/protocols/asus-laptop.md`); the driver was built from that description
  alone, without reading these projects' code.
- OpenRGB's Clevo keyboard and light bar controllers (GPL-2.0-or-later),
  tuxedo-drivers (GPL-2.0-or-later) and ite8291r3-ctl (GPL-2.0-only): the ITE per-key
  keyboards and light bar of Clevo and Tuxedo laptops, through a written description
  of their protocols (`docs/protocols/ite-laptop-keyboards.md`); the driver was built
  from that description alone, without reading these projects' code.
- OpenRGB's Gigabyte AORUS laptop controller (GPL-2.0-or-later): the keyboards of
  AORUS laptops, through a written description of the protocol
  (`docs/protocols/aorus-laptops.md`); the driver was built from that description
  alone, without reading this project's code.
- liquidctl (GPL-3.0-or-later) with its guides, tests, issues and pull requests,
  OpenRGB's NZXT HUE 2, HUE 1 and Kraken controllers (GPL-2.0-or-later) and
  liquidtux (GPL-2.0-or-later) with its notes and descriptor dumps: the NZXT Kraken
  coolers and the Smart Device, Grid+, HUE 2 and H1 V2 controllers, through a
  written description of the protocol (`docs/protocols/nzxt.md`); the driver was
  built from that description alone, without reading these projects' code.
- liquidctl (GPL-3.0-or-later) with its protocol notes, tests, issues and pull
  requests, OpenRGB's NZXT HUE 2 controller (GPL-2.0-or-later) and its issue
  5950, CoolerControl (GPL-3.0-or-later), AIOLCDUnchained (MIT),
  kraken-elite-screen-manager (MIT), Kraken Z Playground (GPL-3.0) and the q565
  crate (MIT OR Apache-2.0): the screens of the NZXT Kraken coolers, the
  lighting of the Kraken 2024 Elite and 2024 Plus, the Control Hub, the RGB
  Core fans and the N7 motherboards, through a written description of the protocol
  (`docs/protocols/nzxt-2.md`); the drivers were built from that description
  alone, without reading these projects' code.
- LIFX's published protocol definition, products registry and LAN documentation (no
  open licence), lifx-async (UPL-1.0), OpenRGB (GPL-2.0-or-later) and a mirror of
  LIFX's older documentation: the LIFX lights, through a written description of the
  protocol (`docs/protocols/lifx.md`); the driver was built from that description
  alone, without reading these projects' code.
- ttls (BSD-2-Clause) and the xled project's documentation of Twinkly's protocol:
  the Twinkly lights, through a written description of the protocol
  (`docs/protocols/twinkly.md`); the driver was built from that description alone,
  without reading this project's code.
- python-yeelight (BSD), Hyperion (MIT), OpenRGB (GPL-2.0-or-later),
  python-miio's documentation and Yeelight's own LAN specification (no open licence):
  the Yeelight lamps, through a written description of the protocol
  (`docs/protocols/yeelight.md`); the driver was built from that description alone,
  without reading these projects' code.
- pywizlight (MIT), OpenRGB (GPL-2.0-or-later), Signify's wiz-local-control (MIT) and
  documentation of its Pro interface (no open licence): the WiZ lamps, through a
  written description of the protocol (`docs/protocols/wiz.md`); the driver was built
  from that description alone, without reading these projects' code.
- lian-li-linux (MIT): the UNI FAN FLEX and P28 V2 fans, through a written description of the
  protocol (`docs/protocols/lianli-flex.md`); their support was built from that
  description alone.
- ttrgbplusapi (CC BY 4.0), riing-rs (GPL-3.0), OpenRGB's Thermaltake Riing
  controllers (GPL-2.0-or-later), thermaltake-fancontrol (MIT), tt-display (MIT),
  openaio-panel (MIT), Tower-500-LCD-Controller (GPL-3.0), thermaltake-lcd-linux
  (MIT): the
  Thermaltake Riing controllers, the iRGB Plus power supply and the screens of the
  Tower 500, the RC Pro, the Toughliquid Ultra and the Floe RC Ultra, through a
  written description of the protocol (`docs/protocols/thermaltake.md`); the drivers
  were built from that description alone, without reading these projects' code.
- HeadsetControl (GPL-3.0): the battery of the headsets behind Poly's BT700 and
  Plantronics' BT600 dongles, through a written description of the protocol
  (`docs/protocols/poly.md`); the driver was built from that description alone,
  without reading this project's code.
- HeadsetControl (GPL-3.0): the battery and name of the headsets behind Jabra's Link
  dongles, through a written description of the protocol
  (`docs/protocols/jabra.md`); the driver was built from that description alone,
  without reading this project's code.
- The Linux kernel's driver for Aqua Computer devices with its documentation
  (GPL-2.0-or-later) and liquidctl (GPL-3.0-or-later): the readings of the Aqua
  Computer devices, through a written description of the protocol
  (`docs/protocols/aquacomputer.md`); the driver was built from that description
  alone, without reading these projects' code.
- The MEG Coreliquid S360's protocol study msi-coreliquid-s360-protocol by
  immortalbob (CC BY 4.0; https://github.com/immortalbob/msi-coreliquid-s360-protocol),
  Libre Hardware Monitor (MPL-2.0), liquidctl (GPL-3.0-or-later) with its pull
  requests, and s360d by ksteverding (MIT):
  the MSI Coreliquid coolers and their screens, through a written description of the
  protocol (`docs/protocols/msi-coreliquid.md`); the drivers were built from that
  description alone, without reading these projects' code.
- The Linux kernel's driver for the ROG Ryujin with its documentation
  (GPL-2.0-or-later), liquidctl (GPL-3.0-or-later) with its pull requests and
  issues, ryujin-lcd by Gabriel Maia (MIT) and case-canvas (MIT): the readings, pump
  and fan of the ASUS ROG Ryujin coolers, through written descriptions of the protocol
  (`docs/protocols/asus-ryujin.md` and `docs/protocols/asus-ryujin-lcd.md`); the
  driver was built from those descriptions alone, without reading these projects'
  code.
- The Linux kernel's driver for Gigabyte's WATERFORCE coolers with its documentation
  (GPL-2.0), waterforce-ctl (GPL-3.0), Waterforce-Screen-Control (MIT) and aorus-lcd
  (MIT): the readings of the AORUS WATERFORCE X, through a written description of the
  protocol (`docs/protocols/gigabyte-waterforce.md`); the driver was built from that
  description alone, without reading these projects' code.
- msi-psu by Jack Doan with its pull requests and his patch to the Linux hwmon list
  (GPL-2.0-or-later), msi-psu-monitor by HesiPullupTimbo (MIT), PinGuard (MIT),
  msi-psu-monitor by LexYoung2005 (MIT), msi-psu-getall-fix (MIT) and an issue of
  Libre Hardware Monitor: the readings of MSI's power supplies, through a written
  description of the protocol (`docs/protocols/msi-psu.md`); the driver was built
  from that description alone, without reading these projects' code.
- cpsumon by Andras Kovacs and its fork by Hagbard-Celin (GPL-2.0), Open Link Hub
  (GPL-3.0-or-later), FanControl.CorsairLink (no licence stated), the Linux kernel's
  CP210x serial driver (GPL-2.0), Craig Shelley's USBXpress library for Linux
  (GPL-2.0-or-later) as fMeow's Rust port and another copy carry it (GPL-3.0),
  RadiANT (Apache-2.0), FanCtrl by lich426 (GPL-3.0), audunmg's AX1200i prototype (no
  licence stated), Silicon Labs' AN169, AN571 and AN978, and the reports and
  captures in liquidctl's issue 332 and its collected device data: the readings of
  Corsair's AXi power supplies, through a written description of the protocol
  (`docs/protocols/corsair-axi.md`); the driver was built from that description
  alone, without reading these projects' code. On Windows it loads Silicon Labs'
  library from Corsair's driver as iCUE installed it; Candela doesn't ship it.
- liquidctl (GPL-3.0-or-later) with its issues 46 and 166: the readings of NZXT's
  E-series power supplies, through a written description of the protocol
  (`docs/protocols/nzxt-e-psu.md`); the driver was built from that description
  alone, without reading these projects' code.
- OpenRGB's Cooler Master controllers (GPL-2.0-or-later) with Frans Meulenbroeks'
  note on the MM712, and libcmmk (LGPL-3.0): the Cooler Master ARGB controllers, the
  MM712 mouse, the MasterKeys Pro, MK750, SK630 and SK650 keyboards and the MP750
  mats, through a written description of the protocol
  (`docs/protocols/cooler-master.md`); the driver was built from that description
  alone, without reading these projects' code.
- cm-rgb (MIT) with its wiki and OpenRGB's Wraith Prism controller
  (GPL-2.0-or-later): the AMD Wraith Prism, through a written description of the
  protocol (`docs/protocols/amd-wraith-prism.md`); the driver was built from that
  description alone, without reading these projects' code.
- QMK firmware (GPL-2.0; its VIA files GPL-2.0-or-later) with the history of its
  VIA files, vial-qmk (GPL-2.0), the VIA app, VIA's keyboard definitions and VIA's
  reader (GPL-3.0), the Vial app (vial-gui, GPL-2.0), Vial's documentation (no
  licence stated) and Sharkoon's product pages: the VIA and Vial keyboards,
  Sharkoon's SKILLER SGK50 S2, S3 and S4 among them, through a written description
  of the protocol (`docs/protocols/via.md`); the driver was built from that
  description alone, without reading these projects' code.
- QMK firmware (GPL-2.0) with its history, Keychron's QMK fork with its branches
  (GPL-2.0), Keychron's copy of VIA's keyboard definitions (GPL-3.0), the VIA app,
  VIA's reader and VIA's keyboard definitions (GPL-3.0), vial-qmk and the Vial app
  (GPL-2.0), Vial's documentation (no licence stated), and Keychron's and Lemokey's
  firmware pages, help pages and user manuals: the keys stored in Keychron, Lemokey
  and other QMK keyboards, through a written description of the protocol and a table
  of the boards' shapes (`docs/protocols/via-keymaps.md`, `crates/candela-core/src/keymap/boards.txt`);
  the code was built from these alone, without reading these projects' code.
- Libre Hardware Monitor (MPL-2.0), PawnIO.Modules (LGPL-2.1) with its release
  notes and its wiki (no licence stated), the Linux kernel's nct6775, nct6683, it87
  and f71882fg drivers with their documentation (GPL-2.0), the out-of-tree it87
  (frankcrawford) and nct6687d (Fred78290) drivers (GPL-2.0) and Open Link Hub's
  page on motherboard PWM (GPL-3.0): the motherboard's Super I/O chips (Nuvoton,
  ITE, Fintek), their fan headers and sensors, through a written description of
  the protocol (`docs/protocols/super-io.md`); the driver was built from that
  description alone, without reading these projects' code.
- Open Link Hub (GPL-3.0), liquidctl (GPL-3.0) with its guides, tests and issues,
  liquidctl's collected device data (no licence stated), FanControl.CorsairLink (no
  licence stated), the Linux kernel's corsair-psu driver and its documentation
  (GPL-2.0-or-later) and OpenRGB's Corsair Hydro controllers (GPL-2.0-or-later): the
  Corsair HXi and RMi power supplies, the Corsair Hydro coolers (RGB PLATINUM, RGB
  PRO XT and RGB ELITE), the iCUE COMMANDER DUO, and the screens of Corsair's ELITE
  LCD and ELITE LCD XT coolers, the iCUE LINK LCD pump cover and XD5 ELITE LCD, the
  NAUTILUS LCD CAP and the XC7 ELITE LCD CPU block (with its LEDs and liquid
  temperature), through a written description of the protocol
  (`docs/protocols/corsair-coolers-psu.md`); the drivers were built from that
  description alone, without reading these projects' code.
- liquidctl (GPL-3.0-or-later) with its guides, tests and udev rules,
  FanControl.CorsairLink (no licence stated), OpenRGB's Corsair Hydro and NZXT Kraken
  controllers (GPL-2.0-or-later), Open Link Hub (GPL-3.0) and the Linux kernel's
  file lists and CP210x id table (GPL-2.0): Corsair's older Asetek coolers (Hydro
  H80i GT, H100i GTX, H110i GTX, H80i v2, H100i v2, H115i, and the H80i, H100i, H115i
  and H150i PRO), through a written description of the protocol
  (`docs/protocols/asetek.md`); the driver was built from that description alone,
  without reading these projects' code.
- Open Link Hub (GPL-3.0) and its issues, OpenRGB's Commander Core controller
  (GPL-2.0-or-later), SignalRGB's Corsair plugins (no licence stated), liquidctl
  (GPL-3.0) with its guides and issues, FanControl.CorsairLink (no licence stated)
  with its issues, and Corsair's product pages: the COMMANDER CORE with an ELITE LCD
  pump head (its ring, the cooler's name and fans, and which LCD module goes with
  which controller), through a written description
  (`docs/protocols/corsair-commander-core-lcd.md`); the changes were built from
  that description alone, without reading these projects' code.
- OpenRGB's memory controllers and detectors (ENE SMBus, Kingston FURY, HyperX,
  T-Force Xtreem, Crucial, Patriot Viper, Corsair Vengeance and Gigabyte), its SPD,
  SMBus and suspend code (GPL-2.0-or-later) and its issue tracker, PawnIO.Modules
  (LGPL-2.1), the Linux kernel's ee1004, spd5118, jc42, i2c core, i801 and piix4
  drivers (GPL-2.0-or-later), i2c-tools (GPL-2.0-or-later), Open Link Hub
  (GPL-3.0), dimmkeep (GPL-3.0), frugalRGB (AGPL-3.0), ddr5-spd-recovery's README
  (MIT), CentralRGB's issue 24 and pull request 26 (GPL-3.0), aditya-r-m's gist
  with Trogious' and madmaximux's trident-z5-rgb-off and Skartorion's
  gskill-trindent-z5-rgb (no licence stated), the ABLIC S-34HTS08AB, Richtek
  RTQ5132 and onsemi N34C04 datasheets, the Bus Pirate DDR5 guide, a Renesas blog
  post, the DMTF SMBIOS specification (DSP0134), forum threads on Level1Techs,
  SignalRGB's, Corsair's and HWiNFO's forums, techpowerup.com and Reddit, a Tom's
  Hardware article, and search summaries of Kingston's and G.Skill's pages: the
  RGB memory sticks (ENE chips, T-Force Xtreem, and Kingston FURY and HyperX
  recognition), through a written description of the protocol
  (`docs/protocols/dram-lighting.md`); the driver was built from that description
  alone, without reading these projects' code.
- OpenRGB's graphics-card lighting controllers and detectors (GPL-2.0-or-later),
  liquidctl (GPL-3.0) with its NVIDIA guide, and SignalRGB's plugins for Zotac, MSI and
  PNY cards (no licence stated): the lighting of Gigabyte, EVGA, Galax, Palit, Gainward,
  ASRock, PNY, MSI, Colorful, Zotac, PowerColor, Sapphire and older ASUS graphics cards,
  through a written description of the protocol
  (`docs/protocols/gpu-lighting.md`, whose section 15 lists each source); the
  driver was built from that description alone, without reading these projects'
  code.
- deepcool-digital-linux (GPL-3.0) with its issues, pull requests and discussions
  and the captures published there, deepcool-ak620-digital-linux,
  deepcool-ld-digital-hidapi, deepcool-digital-info, deepcool-digital-windows,
  deepcool-ak620-se-linux, qt-deepcool, deepctl and deepcool-lcd (all MIT),
  opencreative (Apache-2.0), spartacus-control-center (no licence stated),
  a CH510 script published in a gist (no licence), OpenRGB's list of
  controllers (GPL-2.0-or-later), and DeepCool's LD240/LD360 manual and AK620
  DIGITAL product page: the DeepCool digital status displays, through a written
  description of the protocol (`docs/protocols/deepcool-digital.md`); the driver
  was built from that description alone, without reading these projects' code.
- The Linux kernel's hwmon drivers for the ARCTIC fan controller
  (GPL-2.0-or-later or BSD-2-Clause) and for Razer's PWM PC fan controller
  (GPL-2.0-only) with their documentation pages, and OpenRGB's ARCTIC controller
  (GPL-2.0-or-later): the two fan controllers, through written descriptions of the
  protocols (`docs/protocols/arctic.md`, `docs/protocols/razer-pwm-fan-controller.md`);
  the drivers were built from those descriptions alone, without reading these
  projects' code.
- OpenRGB's ROCCAT and Turtle Beach KP7 controllers (GPL-2.0-or-later) with its
  merge requests, its issue 3205 and the captures of a Magma published there,
  Mola19's open AIMO keyboard driver (GPL-2.0), SickRGB (PolyForm Noncommercial
  1.0.0), vulcan-ii-linux (MIT), mskpluk's roccat-vulcan-rgb (GPL-3.0),
  duncanthrax's roccat-vulcan (GPL-3.0), mikki-starkiller's vulcan-rgb (GPL-2.0),
  eruption (GPL-3.0), the Linux kernel's `hid-ids.h` (GPL-2.0-or-later),
  Microsoft's Dynamic Lighting pages, and the owner's capture of Turtle Beach
  Swarm II: the ROCCAT and Turtle Beach keyboards; from OpenRGB, eruption and
  roccat-tools (GPL-2.0) ROCCAT's mice on a cable, through a written description of
  the protocols (`docs/protocols/roccat.md`); the driver was built from that
  description alone, without reading these projects' code. OpenRGB's KP7
  controller also for the Turtle Beach KP7 keypad, in the same way
  (`docs/protocols/turtle-beach-kp7.md`).
- OpenRGB's Ducky, Das Keyboard and AORUS mouse controllers, and the detectors of its
  AORUS cooler and case controllers (GPL-2.0-or-later): the Ducky keyboards, the Das
  Keyboard 4Q, 5Q and 5QS and the AORUS M2 mouse, through written descriptions of the
  protocols (`docs/protocols/ducky.md`, `docs/protocols/das-keyboard.md`,
  `docs/protocols/aorus-peripherals.md`); the drivers were built from those
  descriptions alone, without reading these projects' code.
- openwave (MIT), openxlr (GPL-3.0), tidal-wave (Apache-2.0 or MIT),
  wavexlr-linux (MIT), waver (MIT), the elgato-wave-linux projects of
  philipredstone and awho-coder (MIT), cadiswave (MIT), omarchy-wave-xlr-mk2
  (MIT), elgato-wave-neo-led (MIT), elgato-wave-neo-brightness-tool (MIT),
  LibreWave (MIT), wave3-research (MIT with an added notice), Waveline and
  elgato-wave3-linux (GPL-2.0), WaveController (GPL-3.0), tightwire (GPL-3.0),
  wavexlr-on-linux-cfg (MIT), and wavelink-ts and WaveLink.Client (MIT) for Wave
  Link's local API: the Elgato Wave microphones and audio interfaces, through a
  written description of the protocol (`docs/protocols/elgato-wave.md`); the
  driver was built from that description alone, without reading these projects'
  code.
- goxlr-utility (MIT), OpenLStream4x5Control (Apache-2.0, with an MIT licence
  file), iD-Interface (MIT), openlab-minilab3 (GPL-3.0), audient-id14-linux
  (Apache-2.0), akashic-aurora (Apache-2.0), DonnerLive (AGPL-3.0),
  elgato-wave-neo-brightness-tool (MIT), wave3-research (MIT with an added notice)
  and openxlr (GPL-3.0), Thesycon's release history of its USB audio driver kit,
  Elgato's help centre (the Wave Gain Lock, the Wave:3's gain, Wave Link's release
  notes for Windows) and Microsoft Learn's pages on Windows' USB audio drivers,
  volume controls and WinUSB: Elgato's driver library for the first-generation
  Wave microphones and interfaces on Windows, through a written description of
  the protocol (`docs/protocols/elgato-wave-windows.md`); the driver was built
  from that description alone, without reading these projects' code.
- node-elgato-stream-deck (MIT), python-elgato-streamdeck (a permissive notice),
  rust-elgato-streamdeck (MPL-2.0), rust-streamdeck (MPL-2.0), Stream Deck Sharp
  (MIT), SignalRGB's pre-release Stream Deck plugins (no licence stated), Bitfocus
  Companion's user guide and Elgato's HID documentation: the Elgato Stream Decks,
  through a written description of the protocol (`docs/protocols/elgato-stream-deck.md`);
  the driver was built from that description alone, without reading these projects'
  code.
- Virpil-Communicator, ViLA and its wiki, node-virpil-leds, runeapetersen's
  virpilledcontrols (a SPAD.neXt add-on), amaraklov's virpilinux, CockpitLink,
  vpc_virpil_fsuipc_led, Buzzec's virpil, joystickgremlin-vpcleds and the
  GremlinEx gist it came from, Painter602's edlogreader, LightFeedback, open-vpc,
  skimmed: Luscus, virpil-led-helper, VLEDCONTROL, VirpilGrip,
  VirpilToWinwingBridge and djok's virpil; VIRPIL's VPC Software Suite manual and
  release notes, and Proton issue 6839: the VIRPIL (VPC) joysticks, throttles and
  panels, through a written description of the protocol
  (`docs/protocols/virpil-vpc.md`); the driver was built from that description
  alone, without reading these projects' code.
- HYTE's own protocol notes for its Nexus devices, OpenRGB, nexus-service and
  np50ctl: the HYTE Nexus Portal NP50 and the THICC Q60 and Q80 coolers, through a
  written description of the protocol (`docs/protocols/hyte-nexus.md`); the driver
  was built from that description alone, without reading these projects' code.
- boxflat and its issues, moza-rev, leds4sim, AZOM, the Linux kernel's HID
  drivers, new-lg4ff, Oversteer's issue threads and
  logitech-trueforce-linux-driver: the rev lights of MOZA's and Logitech's racing
  wheels, through a written description of the protocol
  (`docs/protocols/sim-wheels.md`); the drivers were built from that description
  alone, without reading these projects' code.
- The Corsair Lighting Protocol: the LS100's channels.
- X870E-LCD-Tool (GPL-3.0): the ASUS motherboard LCD, through written descriptions of
  the protocol (`docs/protocols/asus-rog-lcd-upload.md` for pictures in the panel's
  memory). Storing and erasing pictures was built from that description alone, without
  reading the project's code. The panel firmware dialog links to the project's releases
  page (https://github.com/FireRat666/X870E-LCD-Tool/releases) and, on the user's
  request, downloads the user's copy of a release from there, unchanged. On Windows its
  patcher ships beside Candela's programs as a separate program, built unchanged
  from the project's source (above, "X870E-LCD-Tool's patcher"). ASUS's LCD
  firmware 0109 is downloaded from ASUS's own server on request, never shipped
  with Candela.
- wireview-linux and wireview-hwmon: the WireView Pro II.
- Linux's k10temp and coretemp drivers, and LibreHardwareMonitor: the CPU
  temperature registers.
- PawnIO and PawnIO.Modules: the names and layouts of their functions (the signed
  modules ship unmodified, under their own licence), and which NVIDIA chips the
  `Nvidia` module reads and what its answers mean
  (`docs/protocols/nvapi-thermal-sensors.md`, section 9).
- PresentMon (MIT, Intel): the Windows event providers, event ids, keywords and
  field names the on-screen display counts frames with, and how its trace
  session is set up and cleaned up.
- RivaTuner Statistics Server's SDK (`RTSSSharedMemory.h`): the layout of its
  shared memory, which the on-screen display only reads.
- USBPcap (its public header `USBPcap.h` and USBPcapCMD, BSD-2-Clause; the driver,
  GPL, was not read) and its capture-format documentation, Linux's usbmon
  documentation, and the pcapng specification: the device capture's structures
  and packet headers, for the capture files it reads and writes. Nothing of
  USBPcap ships with Candela, and Candela no longer uses it to capture.
- Microsoft's USB event tracing documentation, and the event manifests inside
  Windows' own USB drivers (read as data, with libfwevt's description of their
  format): the providers, keywords and event layouts the device capture reads.
- Turn 10's Forza Data Out documentation, cross-checked with geeooff/forza-data-web
  (Apache-2.0): the field layout of the Forza adapter template.
- Frontier's Elite Dangerous journal documentation: the event names of the journal
  adapter template.
- Paul Kellet's pink-noise filter (musicdsp.org): its coefficients, in a test of
  the sound analysis only (not shipped).
- The USB-IF's HID Usage Tables (the Lighting and Illumination page), HUTRR84 and
  HID 1.11 (whose boot keyboard descriptor is test data too), Microsoft's Dynamic
  Lighting documentation, its RP2040 macropad sample (MIT) and hid-rgb-ctl (MIT):
  the HID LampArray driver.
- The DDP specification (3waylabs), WLED's documentation, python-wled and
  wled-json-api-library (MIT) and ANSI E1.31-2016: the WLED lights. Govee's LAN API
  guide, govee2mqtt, govee-toolkit, suffuse, govee-lights-app, tv-backlight,
  GoveeDreamView and LumiSync (MIT) and govee-local-api (Apache-2.0): the Govee
  lights. Nanoleaf's OpenAPI documentation, Hyperion.ng, nanoleafapi, NanoleafAPI
  and ioBroker.nanoleaf-lightpanels (MIT): the Nanoleaf panels. Home Assistant's
  WLED and Nanoleaf integrations (Apache-2.0): the names lights announce
  themselves by. Hyperion's Philips Hue documentation (hyperion.docs, MIT, commit
  0a3783fa49): the bridge's requirements and limits (the Hue driver itself is
  ported from Hyperion.ng, above). keylight (MIT, commit c7284f8147): the brightness and
  colour temperature an Elgato Key Light takes. `docs/research/network-lights.md`
  lists each source.
- GPU Curve Lab (GPL-3.0), Afterglow (MIT), PenguinBurner (GPL-3.0), NV-UV
  (closed source), UVTune (MIT), memtest_vulkan (zlib), gpu-burn (BSD-2-Clause)
  and LACT (MIT), with Microsoft's, NVIDIA's, the Linux kernel's, systemd's and the
  Vulkan specification's documentation: the GPU stability test, through a written
  description (`docs/protocols/gpu-stability-testing.md`, whose section 15 lists
  each source); the test was built from that description alone, without reading
  these projects' code.
- Afterglow (MIT), GPU Curve Lab (GPL-3.0), Green Curve (MIT), PenguinBurner
  (GPL-3.0), amdgpu-clocks (GPL-2.0), UVTune (MIT), nvapi-cmd and
  vf-curve-editor (no licence file), amdgpu-sysfs-rs (LGPL), LACT (MIT), AMD's
  ADLX SDK (MIT), Intel's Graphics Control Library (MIT) and Level Zero (MIT),
  with NVIDIA's NVML reference, the Linux kernel's amdgpu documentation, vfctl's
  reference and AMD's ADLX manual: the GPU tuning's guard, the automatic tuning
  and the AMD overdrive driver on Linux, through a written description
  (`docs/protocols/gpu-undervolt-interfaces.md`, whose section 15 lists each
  source); they were built from that description alone, without reading these
  projects' code.
- OpenRGB (GPL-2.0), OpenRazer (GPL-2.0), CoolerControl (GPL-3.0), OpenLinkHub
  (GPL-3.0), G-Helper (GPL-3.0), Electron (MIT), DLEAPP (MIT), LConnectAutoRun
  (MIT), signalrgb-nzxtcam-patcher (MIT), Gigabyte-Uninstall-Utility (MIT),
  cerrmcneel's TRCC (no licence stated), KingstonFuryRgbCLI (GPL-3.0),
  SynapseKiller, tasksmack (MIT), tmop (GPL-3.0), vibe-seller (AGPL-3.0),
  win-task-blocker and FanControl.LianLi, with Microsoft's documentation: the other
  lighting programs' start with Windows, through a written description
  (`docs/protocols/windows-autostart.md`, whose section 15 lists each source); it
  was built from that description alone, without reading these projects' code.
- FanControl (Rem0o; its README, wiki, release notes, issues and documentation),
  CoolerControl (GPL-3.0), lm-sensors (GPL-2.0), Buffer (MIT), nexus-service
  (AGPL-3.0), Fancontrol-linux (GPL-3.0), Fantec (MIT), vifte (GPL-3.0),
  fancontrol-mcp, mdfan (GPL-3.0), CerealPirate (GPL-2.0), asus-fan-control,
  Winapp2, with configuration files people published and the makers' pages of
  Argus Monitor, NZXT CAM, Lian Li and ASUS: the import of other programs' fan
  curves, through a written description (`docs/protocols/fan-profile-import.md`,
  whose section 15 lists each source); it was built from that description alone,
  without reading these projects' code.
- aiup (MIT), KingAi's MSI Afterburner tools (MIT), gpu-oc-finetune (MIT),
  afterburner-gassist-plugin (MIT), easy-undervolt (BSD-2-Clause) and
  DumpFinder, with profile files people published, and ASUS's and others' pages on
  GPU Tweak III: the import of MSI Afterburner's
  and GPU Tweak III's saved profiles, through a written description
  (`docs/protocols/gpu-profile-import.md`, whose section 15 lists each source); it
  was built from that description alone, without reading these projects' code.
- OpenRGB, the OpenRGB Effects Plugin, openghub, better-logihub,
  ghub-xbox-profile-fixer, g502x-to-lightspeed-profile-converter,
  LGHub-Roblox-Path-Syncer, LibreHub, Xenon, cyberwise, flash-monitors,
  hedglen/workstation, Aurora, gmk104-aura, RGB-Presets, AuraSync-MQTT, almaware,
  asus-setup-tool and OpenSynapse, with profile files people published (G HUB
  settings, an iCUE export, Chroma Studio exports) and the makers' pages of
  SignalRGB and SteelSeries: the import of other programs' lighting profiles,
  through a written description (`docs/protocols/lighting-profile-import.md`,
  whose section 15 lists each source); it was built from that description alone,
  without reading these projects' code.
- gpu-oc-finetune (MIT), the Headroom data set by Zi Chen Raymond Chuang
  (measurements CC BY 4.0, scripts MIT, DOI 10.5281/zenodo.24333433),
  amdgpu-sysfs-rs (LGPL), LACT (MIT), afterburner-gassist-plugin (MIT), Afterglow
  (MIT), Green Curve (MIT), aiup (MIT) and the undervolt results data set of
  techfuelhq.com (Lowell K. Wood IV, CC BY 4.0), with reviews and owners' reports from ComputerBase,
  techpowerup.com, HWCooling, Tom's Hardware and others: the simulated graphics
  cards of the demo (their voltage/frequency curves, power, heat and how far
  their silicon goes), through a written description
  (`docs/protocols/gpu-vf-curves.md`, whose section 15 lists each source); they
  were built from that description alone, without reading these projects' code.
  The two CC BY 4.0 data sets
  (https://creativecommons.org/licenses/by/4.0/) are credited where their numbers
  are used (`crates/candela-gpu/src/sim.rs` and its card presets): fits to the
  measurements and single values, not the data sets themselves.
- thermalright-trcc-linux (GPL-3.0), usausa's
  turing-smart-screen library (MIT) and Libre Panel (GPL-3.0): Thermalright's
  cooler screens and digit displays, through a written description
  (`docs/protocols/thermalright.md`, whose section 15 lists each source); what the
  drivers added from it was built from that description alone, without reading
  these projects' code.
- turing-smart-screen-python (GPL-3.0), turing-smart-screen-cli (MIT), usausa's
  turing-smart-screen library (MIT), Libre Panel (GPL-3.0) and Turzx Open Source
  (MIT): the Turing screens on raw USB, through a written description
  (`docs/protocols/turing-usb.md`); the driver was built from that description
  alone, without reading these projects' code.
- deepcool-lt360-driver (MIT), gnumbix' deepcool-spartacus-protocol (MIT),
  spartacus-control-center (no licence stated), Deepcool-SPARTACUS-linux (MIT) and
  deepcool-lm (MIT): DeepCool's picture screens, through a written description
  (`docs/protocols/deepcool-lcd.md`); the driver was built from that description
  alone, without reading these projects' code.
- zenstrukt's signalrgb-device-plugins (MIT), vigilwire's ryujin-lcd (MIT), agent-lcd
  (MIT), ryujin-linux-panel (MIT), whereareiam's ryujin-screen (MIT),
  ryujin-lcd-studio (GPL-3.0), liquidctl (GPL-3.0), gabrielmaialva33's ryujin-lcd
  (MIT), case-canvas (MIT) and ryujin-iii-lcd-linux (MIT): the ROG Ryujin coolers'
  screens, through a written description (`docs/protocols/asus-ryujin-lcd.md`); the
  driver was built from that description alone, without reading these projects' code.
- CoolerLCD (MIT), coolercontrol-idcooling-fx-lcd (GPL-3.0), lightgarden (MIT) and
  w1n-ror's FX LCD script (no licence stated): ID-COOLING's FX LCD screen, through a
  written description (`docs/protocols/id-cooling-lcd.md`); the driver was built from
  that description alone, without reading these projects' code.
- vk-cool-lite (MIT): the Valkyrie VK B360-LCD's screen, through a written
  description (`docs/protocols/valkyrie-lcd.md`); the driver was built from that
  description alone, without reading this project's code.
- EDRefCard (MIT), EDDiscovery (Apache-2.0), JoystickProfiler2 and GameSaveInfo, the
  Minecraft Wiki and the Factorio Wiki (CC BY-NC-SA 3.0), and Gaijin's and Frontier's
  own pages: where Elite Dangerous, War Thunder, Star Citizen, Minecraft and Factorio
  keep the player's keys, how the files are built and which id stands for which key.
  The names Candela shows for the actions are its own.
- OpenRGB (GPL-2.0-or-later): the light of the X56 stick and throttle, through a written description
  (`docs/protocols/logitech-x56.md`); the driver was built from that description
  alone, without reading these projects' code.
- OpenRGB (GPL-2.0) and soundblaster-x-g6-cli (GPL-2.0): the light of the Sound BlasterX G6, through a written description
  (`docs/protocols/creative-g6.md`); the driver was built from that description
  alone, without reading these projects' code.
- OpenRGB (GPL-2.0-or-later) and kbrgb (MIT): the keyboard light of Acer Nitro and
  Predator laptops (ENE KB5130), through a written description
  (`docs/protocols/acer-nitro.md`); the driver was built from that description
  alone, without reading these projects' code.
- OpenRGB (GPL-2.0-or-later): the HP Omen 30L's lighting, through a written
  description (`docs/protocols/hp-omen.md`); the driver was built from that
  description alone, without reading this project's code. The same description's
  part on the OMEN laptops' keyboards was written from OpenRGB, OmenMon (GPL-3.0),
  hp-omen-linux-module (GPL-2.0-or-later) and Linux's hp-wmi driver (GPL-2.0); the
  driver of those keyboards was built from that description alone, without reading
  these projects' code.
- OpenRGB (GPL-2.0-or-later) and the SignalRGB plugins (no licence stated): the lighting
  of LG's UltraGear 27GN950 and 38GL950G, of MSI's monitors behind `1462:3FA4` and of
  Cooler Master's GM27-FQS and GM34-CWQ, through a written description
  (`docs/protocols/monitor-lighting.md`); the drivers were built from that description
  alone, without reading these projects' code.
