# Summary

[Candela's documentation](README.md)

# Start

- [Install on Windows](guide/install-windows.md)
- [Install on Linux](guide/install-linux.md)
- [Install on a Mac](guide/install-macos.md)
- [First steps](guide/first-steps.md)
- [Supported devices](guide/devices.md)
  - [Every supported device](guide/devices-list.md)
  - [Notes on single devices](guide/device-notes.md)

# Light

- [Lighting](guide/lighting.md)
- [Effects and reactions](guide/effects-and-reactions.md)
- [Lights on the network](guide/network-lights.md)
- [Game lighting: Razer, Corsair, Logitech and others](guide/game-lighting.md)

# Cooling and the graphics card

- [Cooling](guide/cooling.md)
- [Graphics card](guide/graphics-card.md)
- [Stability test](guide/stability-test.md)
- [Benchmark](guide/benchmark.md)
- [Monitor](guide/monitor.md)
- [Alerts](guide/alerts.md)

# Screens and sound

- [LCD screens](guide/screens.md)
- [On-screen display](guide/on-screen-display.md)
- [Audio](guide/audio.md)

# Games and everyday use

- [Games](guide/games.md)
  - [Make your own game effects](guide/game-effects.md)
- [Profiles](guide/profiles.md)
- [Hotkeys and quick control](guide/hotkeys.md)
- [Phones and other computers](guide/other-computers.md)
- [Home Assistant](guide/home-assistant.md)

# Candela itself

- [Modules](guide/modules.md)
- [Appearance](guide/appearance.md)
- [Settings and backup](guide/settings-and-backup.md)
- [Updates](guide/updates.md)
- [Troubleshooting](guide/troubleshooting.md)
- [Privacy and safety](guide/privacy-and-safety.md)
- [Disclaimer](guide/disclaimer.md)
- [Privacy on this website](guide/website-privacy.md)
- [Questions and answers](guide/faq.md)

# Advanced

- [Fan curves in detail](guide/fan-curves.md)
- [Tune the graphics card by hand](guide/graphics-card-by-hand.md)
- [Design your own screen](guide/design-a-screen.md)
- [Sound for your stream](guide/stream-sound.md)
- [Change what your keys do](guide/change-keys.md)
- [See a game's keys](guide/game-keys.md)
- [Lights for coding agents](guide/coding-agents.md)
- [Candela on a server](guide/server.md)
- [Command line](guide/command-line.md)
- [WinUSB on Windows](guide/winusb.md)
- [Device access on Linux](linux-permissions.md)

# Developing Candela

- [Where to start](develop/README.md)
- [Building](develop/building.md)
- [Architecture](develop/architecture.md)
- [Testing](develop/testing.md)
- [Fake devices](develop/fake-devices.md)
  - [Fake USB devices](develop/fake-usb-devices.md)
- [The service while it runs](develop/service.md)
  - [The emergency service](develop/emergency-service.md)
  - [The card bus process](develop/card-bus.md)
- [The web interface](develop/website.md)
  - [Kit, layout and themes](develop/website-kit.md)
  - [Pages, frame and Settings](develop/website-frame.md)
- [Modules](develop/modules.md)
- [Themes](develop/themes.md)
- [Translations](develop/translations.md)
- [Releasing](develop/releasing.md)

# Adding a device

- [Do you need a driver?](develop/devices/overview.md)
- [Write a driver](develop/devices/a-new-driver.md)
- [Safety rules](develop/devices/safety-rules.md)
- [Protocols and the clean room](develop/devices/protocols-and-clean-room.md)
- [Record what the maker's app sends](develop/devices/capturing.md)
- [Fans, strips and renamed devices](develop/devices/device-rules-and-components.md)
- [LED layouts and drawings](develop/devices/led-layouts-and-drawings.md)
- [Drivers for LCD screens](develop/devices/lcd-screens.md)

# For manufacturers

- [Your devices in Candela](makers/README.md)
  - [maker.json](makers/package.md)
  - [The module](makers/module.md)
  - [New firmware](makers/firmware.md)

# Connecting a game

- [Connect a game](develop/games/overview.md)
- [Adapter tutorial](develop/games/adapter-tutorial.md)
- [Adapter reference](develop/games/adapter-reference.md)
- [Script adapters](develop/games/script-adapters.md)
- [Share an adapter](develop/games/sharing-an-adapter.md)
- [Lighting from games](develop/games/lighting-from-games.md)

# Reference and background

- [The HTTP API](develop/api/README.md)
  - [Status, diagnostics and problem reports](develop/api/status.md)
  - [Settings and the whole setup](develop/api/settings.md)
  - [System, sleep and updates](develop/api/system.md)
  - [Modules and coding agents](develop/api/modules.md)
  - [Manufacturers](develop/api/makers.md)
  - [Themes and appearance](develop/api/themes.md)
  - [Home's dashboards](develop/api/home-dashboards.md)
  - [Devices](develop/api/devices.md)
  - [Reconnecting, handing back, sleep and reset](develop/api/device-connection.md)
  - [Setup and stored settings of a device](develop/api/device-setup.md)
  - [Where devices are on the layout](develop/api/device-placement.md)
  - [Zones and options of particular products](develop/api/device-products.md)
  - [Device capture](develop/api/device-capture.md)
  - [Lights on the network](develop/api/network-lights.md)
  - [Components, shared files and device rules](develop/api/components.md)
  - [Scene](develop/api/scene.md)
  - [Effects, saved looks and quick lighting](develop/api/effects.md)
  - [Animations and game effects](develop/api/animations.md)
  - [Profiles](develop/api/profiles.md)
  - [Screens (screen ambience)](develop/api/screen-ambience.md)
  - [Games that light the devices (Razer, Corsair, Logitech, SteelSeries, ASUS, LightFX)](develop/api/game-lighting.md)
  - [Fan control](develop/api/fans.md)
  - [The fan test run, and fan curves from other programs](develop/api/fan-test.md)
  - [GPU tuning](develop/api/gpu.md)
  - [GPU presets](develop/api/gpu-presets.md)
  - [GPU benchmark](develop/api/gpu-benchmark.md)
  - [GPU stability test](develop/api/gpu-stability-test.md)
  - [Automatic tuning](develop/api/gpu-automatic-tuning.md)
  - [Hardware monitor](develop/api/sensors.md)
  - [Signals and thresholds](develop/api/signals.md)
  - [Alerts](develop/api/alerts.md)
  - [Sensor history](develop/api/sensor-history.md)
  - [Game sessions](develop/api/game-sessions.md)
  - [LCD screens](develop/api/lcd-screens.md)
  - [Dashboard layouts and pictures](develop/api/lcd-layouts.md)
  - [Packs](develop/api/packs.md)
  - [On-screen display](develop/api/on-screen-display.md)
  - [Sound and the song playing](develop/api/sound.md)
  - [Audio effects](develop/api/audio-effects.md)
  - [Test recordings, who hears the microphone, measuring](develop/api/microphone-tests.md)
  - [Audio mixes](develop/api/audio-mixes.md)
  - [Programs, ChatMix and game profiles](develop/api/audio-programs.md)
  - [Elgato Wave Link](develop/api/wave-link.md)
  - [Games and events](develop/api/games.md)
  - [Adapters (custom game integrations)](develop/api/adapters.md)
  - [Quick control, hotkeys and the tray](develop/api/quick-control.md)
  - [Keyboards and keyboard layouts](develop/api/keyboards.md)
  - [Home Assistant (MQTT)](develop/api/home-assistant.md)
