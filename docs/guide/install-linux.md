# Install on Linux

On Linux, Candela runs in the background, and you use it on a page in your browser. You need a 64-bit Intel or AMD PC
and glibc 2.35 or newer, which means Ubuntu 22.04, Debian 12, Mint 21, Fedora 36 or anything newer. `ldd --version`
tells you which one you have.

1. Download **candela-linux-x64.zip** from the [releases page](https://github.com/Dragonstone787/candela/releases).
2. Unpack it into a folder of its own that your account can write to, so that updates can replace the files, and put
   links to both programs into `~/.local/bin`:

   ```sh
   unzip candela-linux-x64.zip
   mkdir -p ~/.local/opt ~/.local/bin
   cp -r candela ~/.local/opt/
   ln -sf ~/.local/opt/candela/candela ~/.local/opt/candela/candelaw ~/.local/bin/
   ```

   Updates write into the folder the programs are in, so don't copy them into `~/.local/bin` itself, where other
   programs keep their files too.

3. Give your account access to the devices, as described below.
4. Let Candela [start when you sign in](#start-candela-when-you-sign-in), as described below. That starts it now too.
5. Open its page:

   ```sh
   ~/.local/bin/candela open
   ```

Do step 4 before step 5. Started without it, `candela open` runs a copy of its own that nothing starts again after a
crash, and the service you turn on later stops at once because Candela already runs.

Then go on with the [first steps](first-steps.md).

## Give your account access to the devices

Most USB devices don't open until your account has access to them. Candela doesn't need root for that.

1. Save the rules from [Device access on Linux](../linux-permissions.md) as `/etc/udev/rules.d/60-candela.rules`.
2. Load them:

   ```sh
   sudo udevadm control --reload-rules
   sudo udevadm trigger
   ```

3. Unplug the device and plug it in again. For devices inside the case, restart the PC.
4. Click **Rescan** on the **Devices** page.

RAM, graphics cards and motherboard fans need more than these rules, and the same page says what. On a PC nobody sits
at, such as a server, the devices also need a group: see [On a PC nobody sits
at](../linux-permissions.md#on-a-pc-nobody-sits-at). **Settings › This PC › Components** shows whether your account
can open the devices that are plugged in.

## Start Candela when you sign in

Save this as `~/.config/systemd/user/candela.service`:

```ini
[Unit]
Description=Candela controls the lights, fans and screens in your PC, whichever brands they come from.

[Service]
ExecStart=%h/.local/bin/candela --background
Restart=on-failure

[Install]
WantedBy=default.target
```

Then turn it on, which also starts it:

```sh
systemctl --user daemon-reload
systemctl --user enable --now candela
```

Keep the line `Restart=on-failure`. If an update crashes, systemd starts Candela again, and Candela then goes back to
the version before.

On a server nobody signs in to, also run `sudo loginctl enable-linger $USER`. Otherwise Candela stops when you log out.
[Candela on a server](server.md) explains how to open Candela from your own computer.

## What is different on Linux

Candela has no window of its own on Linux and no icon in the panel. The on-screen display, light that follows the screen
or the music, effects for microphones, and lighting from Razer, Corsair, Logitech and Alienware games only work on
Windows.

Candela isn't told when the PC goes to sleep, locks or turns its screen off, and it can't see which song is playing.
So the lights don't dim or change for the screen or the lock, they stay as they are while the PC sleeps unless the
board cuts their power, and the fans aren't handed back to the board before a sleep. When the PC shuts down, systemd
stops Candela and it hands every device back first.

Only root may change a graphics card's clocks and fans on Linux, and Candela runs as your account. It shows the card and
lights it, but leaves its values alone ([more](graphics-card.md#if-something-is-grey)).

For hotkeys, make a shortcut in the settings of your desktop and give it a command such as `candela do lighting_toggle`.
The commands are listed in [Command line](command-line.md#do-what-a-hotkey-does).

To stop Candela, use **Settings › General › Quit Candela**. Every device then goes back to its own effects.

## Uninstall

1. Stop Candela, which hands your devices back to their own effects, and take it out of the programs that start when you
   sign in:

   ```sh
   systemctl --user disable --now candela
   rm ~/.config/systemd/user/candela.service
   ```

2. Delete the program and the links to it:

   ```sh
   rm -r ~/.local/opt/candela
   rm ~/.local/bin/candela ~/.local/bin/candelaw
   ```

3. Delete the device rules. If you added rules for RAM, fans or power, they are in files of their own, whose names are
   in [Linux permissions](../linux-permissions.md) and [Alerts](alerts.md#on-linux).

   ```sh
   sudo rm /etc/udev/rules.d/60-candela.rules
   sudo udevadm control --reload
   ```

4. If you want your settings and the log gone too, delete `~/.config/candela` and `~/.local/share/candela`.

## If it doesn't work

If Candela finds no devices, the rules are missing or not loaded. The **Devices** page says what couldn't be opened.

If the page doesn't open, run `~/.local/bin/candela` in a terminal and read what it says. Your settings are in
`~/.config/candela/config.json` and the log is `~/.local/share/candela/candela.log`.
