# Record what the maker's app sends

If you want your device in Candela but don't write drivers, you can help with a recording. You change the settings in
the maker's app one by one, and Candela records the USB messages between the app and the device. You don't have to
understand the bytes. For whoever writes the driver, nothing is worth more than this.

Candela has a module for it, **Device capture**.

## What you need

- The device and the maker's app.
- On Windows, Candela with administrator rights while you record. The capture page has a button for that, and you don't
  have to install anything else.
- On Linux, `sudo modprobe usbmon`, and read access to `/dev/usbmon*` for Candela's user:
  `sudo setfacl -m u:$(id -u):r /dev/usbmon*` gives it until the PC restarts (the capture page shows this command with
  Candela's own user and a copy button). Running Candela as root while you record works too. Since the makers' apps are
  for Windows, this mostly helps with a virtual machine.
- About fifteen minutes in which nothing else uses the device.

## Record it

1. Turn on **Device capture** on the **Modules** page and open it.
2. Pick your device. If the app controls several together, pick all of them.
3. Leave **Hand it back first, so only the maker's app drives it** ticked. Candela then lets go of the device until
   you're done. If both talk to the device at the same time, the recording is useless.
4. Write the name and the version of the app in the note.
5. Click **Start capture** and open the maker's app. If it's already open, close it and open it again, because the first
   messages are the most interesting ones.
6. Type what you're going to change, for example "all LEDs → red", and click **Add step**. Then make just that change in
   the app and wait two seconds. Do the same for every other change.
7. Click **Stop and save**.

The recording stops by itself after an hour. It holds at most 250,000 packets or 32 MB. After that nothing more is kept,
and the page tells you to stop.

## Good steps to record

Change one thing at a time, and use values that are easy to find again.

| Step | What it tells us |
|---|---|
| All LEDs red, then green, then blue | The order of the colour bytes |
| An odd colour like `#123456` | Where the colour is, because these bytes are easy to spot |
| Only the first LED, then only the last | How the LEDs are numbered |
| Brightness 25, 50, 75 and 100 % | Which byte is the brightness |
| Fan 1 to 40, 60 and 80 %, but not lower | Which byte is the speed |
| Close the app | How it gives the device back |
| Ten seconds of nothing | What the app sends all the time |

Don't click "Save to device" and don't update the firmware while you record, unless somebody asked you to. If the app
saves by itself, write that in the note.

## Look at it and send it

When you stop, the page shows which bytes changed in each step. "Nothing changed" usually means that the app didn't send
anything.

If the page says that the transfers came without their data, open a command prompt with **Run as administrator**, run
the line below and move your mouse while it's running. Send us what it prints together with the capture.

```sh
candela probe capture
```

**Send to the developers** downloads the file `<id>.candela-capture.json` and opens a new issue on GitHub with your
steps filled in. Drag the file into the issue.

Only the devices you picked are recorded. Keystrokes, mouse movement, sound, video and storage are left out, and so is
what card readers, bar code scanners and security keys read. The
USB serial number is taken out too, but a maker's app may read the serial number another way, in a feature report or a
message of its own, and that stays in the file. Some keyboards also send keys on their maker's own channel, where the
settings travel too. On a keyboard Candela keeps only the length of what comes in there, unless you tick **Keep the
keyboard's answers**. Leave it off unless a developer asks for it, and don't type while it records. Look through the
file before you send it, since such a number or a name you typed into the app could be in there, and the issue is
public.

**Export** can also make a `.pcapng` for Wireshark. With **Import…** you can open captures from Wireshark, made with
USBPcap on Windows or usbmon on Linux.

## If you write the driver

Compare the capture with the [description](protocols-and-clean-room.md) byte by byte, and trust the capture where they
differ. Look at the start and the end first, to see what the app asks before it writes and what it sends when it closes.
A message that comes right after "Apply" or "Save" and never again probably stores something, so put it on the forbidden
list.

### Replay traces

You can turn a capture into a test. Export it as **Replay trace** and you get one line of JSON for each report:

```jsonl
{"dir":"out","data":"0001"}
{"dir":"in","data":"01000c"}
```

In the test, `ReplayIo` plays the device and checks that your driver sends exactly these reports. Keep a trace short,
with one scenario in each, and remove anything personal. The format of the traces is explained in
[crates/candela-drivers/tests/README.md](../../../crates/candela-drivers/tests/README.md), and the file format of
captures in the [API](../api/device-capture.md).
