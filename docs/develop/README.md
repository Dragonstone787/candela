# Developing Candela

These pages are for you if you want to change Candela, get your own hardware working or connect a game. If you just want
to use it, read the [user guide](../README.md).

| I want to | Read this | What you need |
|---|---|---|
| Make my lights react to a game | [Adapter tutorial](games/adapter-tutorial.md) | No code, half an hour |
| Add a fan, a strip or a controller with another name | [Fans, strips and renamed devices](devices/device-rules-and-components.md) | No code |
| Help to get my device supported | [Record what the maker's app sends](devices/capturing.md) | The device |
| Write a driver | [Do you need a driver?](devices/overview.md) | Rust |
| Change the web interface | [The web interface](website.md) | JavaScript, no build step |
| Make a theme | [Themes](themes.md) | JSON |
| Correct or add a translation | [Translations](translations.md) | A second language |
| Control Candela from a script | [The HTTP API](api/README.md) | HTTP |

If you're new to the code, [build it](building.md) and start the demo, which doesn't need any hardware. Then read the
[architecture](architecture.md), which takes about ten minutes. After that, change a word in the [web
interface](website.md) and reload the page to see it. When you have a change for us,
[CONTRIBUTING.md](../../CONTRIBUTING.md) says how to send it.

## All pages

The project:

- [Building](building.md)
- [Architecture](architecture.md)
- [Testing](testing.md)
- [Fake devices](fake-devices.md) and [fake USB devices](fake-usb-devices.md)
- [The service while it runs](service.md), [the emergency service](emergency-service.md) and [the card bus
  process](card-bus.md)
- [The web interface](website.md), with the details in [Kit, layout and themes](website-kit.md) and [Pages, frame and
  Settings](website-frame.md)
- [Modules](modules.md), [themes](themes.md) and [translations](translations.md)
- [Releasing](releasing.md)
- [The HTTP API](api/README.md)

Devices:

- [Do you need a driver?](devices/overview.md)
- [Write a driver](devices/a-new-driver.md)
- [Safety rules](devices/safety-rules.md)
- [Protocols and the clean room](devices/protocols-and-clean-room.md)
- [Record what the maker's app sends](devices/capturing.md)
- [Fans, strips and renamed devices](devices/device-rules-and-components.md)
- [LED layouts and drawings](devices/led-layouts-and-drawings.md)
- [Drivers for LCD screens](devices/lcd-screens.md)
- [Your devices in Candela](../makers/README.md), for manufacturers

Games:

- [Connect a game](games/overview.md)
- [Adapter tutorial](games/adapter-tutorial.md)
- [Adapter reference](games/adapter-reference.md)
- [Script adapters](games/script-adapters.md)
- [Share an adapter](games/sharing-an-adapter.md)
- [Lighting from games](games/lighting-from-games.md)

Comments in the code sometimes name a file in `docs/protocols/`, `docs/research/` or `docs/design/`. Those are our
working notes, and they aren't published.

## What we care about

- A driver never writes to a device's flash by itself and only sends what's on its allow-list ([safety
  rules](devices/safety-rules.md)).
- Candela stays small, with no extra programs and no services from other companies, and nothing runs while its feature
  is off.
- We leave games alone. Candela reads what a game publishes and never opens its process or its memory.
- We don't use code from GPL projects ([protocols and the clean room](devices/protocols-and-clean-room.md)).
- We write plain English, in the program and in the code.
- The interface has no glow and no gradients.
