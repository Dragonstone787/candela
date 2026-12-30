# Install on a Mac

On a Mac, Candela lights USB devices and lamps on your network, but it can't do much more than that. You need macOS 11
or later.

There is no finished download yet, so you have to [build it yourself](../develop/building.md#macos). You get a single
program, `candela`. Put it into a folder of its own, for example `/Applications/candela`, and start it in Terminal:

```sh
/Applications/candela/candela open
```

Candela's page opens in your browser. Go on with the [first steps](first-steps.md).

## What works on a Mac

| Works | Doesn't work |
|---|---|
| Lighting and coolers on USB | RAM and graphics card lighting |
| [Lights on the network](network-lights.md) and OpenRGB servers | Graphics card readings and tuning |
| Effects, profiles and rules for profiles | The Mac's own temperatures and fans |
| Processor load and memory as readings | On-screen display, screen and music effects, the song playing |
| Home Assistant | Global hotkeys, device capture, an icon in the menu bar |

A fan curve needs a temperature, and on a Mac there are only those your USB devices report, such as a cooler's coolant
temperature.

## Start Candela when you log in

Save this as `~/Library/LaunchAgents/candela.plist`. If your folder is somewhere else, change the path in it.

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>candela</string>
  <key>ProgramArguments</key>
  <array><string>/Applications/candela/candela</string><string>--background</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
</dict>
</plist>
```

Then turn it on:

```sh
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/candela.plist
```

`launchctl bootout gui/$(id -u)/candela` stops it again.

## Uninstall

1. If Candela starts when you log in, run `launchctl bootout gui/$(id -u)/candela` and delete
   `~/Library/LaunchAgents/candela.plist`. Otherwise quit it with **Ctrl+C** in Terminal.
2. Delete the folder with the program, for example `/Applications/candela`.
3. If you want your settings gone too, delete `~/Library/Application Support/candela`. The logs are in
   `~/Library/Logs/candela`.

## If it doesn't work

If macOS says that candela can't be opened or is damaged, the program was copied from another computer and still carries
the mark that macOS puts on downloads. `xattr -dr com.apple.quarantine /Applications/candela` takes the mark off.

Before Candela can light a keyboard or mouse, you have to allow it under **System Settings › Privacy & Security › Input
Monitoring**. Then click **Rescan** on the **Devices** page.

If the page doesn't open, run `/Applications/candela/candela` in Terminal and read what it says. The log is
`~/Library/Logs/candela/candela.log`.
