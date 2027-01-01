# Settings and backup

Candela saves a backup before every update, import and restore, and keeps the newest 10 and the one you restore from. To
make one yourself, open **Settings › General › Backup** and click **Back up now**.

## Get an older setup back

1. Open **Backups** in the same place and click **Restore…** next to the backup you want.
2. The parts that differ from your current setup are ticked. Untick what should stay as it is.
3. Click **Apply**. Candela first saves the setup you had until now. What that backup can't hold, such as a very large
   picture, stays as it is.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/guide/backup-dark.webp">
  <img alt="Restoring a backup: its parts, with a tick for the one that is different now" src="../images/guide/backup-light.webp">
</picture>

## Move to another PC

1. On the old PC, click **Export**. You get one `.candela-setup` file. If something couldn't go in, Candela says what.
2. On the new PC, install Candela and click **Import…**.
3. Choose the file and the parts, and click **Apply**.

The new PC may be cooled differently, so Candela waits for your OK on two things, even if it is the same PC with Windows
installed again. Fans and pumps run at least as fast as **Balanced** until you look through them on **Cooling** and
press **Keep**. The graphics card's values wait as a preset named "Imported" on **Performance › Presets**, where you
apply them and press **Keep**. If a fan may stop completely, you have to allow that again on its device.

A file from another PC, or from somebody else, doesn't switch on anything this PC decides for itself. The Home
Assistant link and what it may control, memory lighting, whether Candela listens to sound at all, and microphones stay
as they are here. Alerts that turn the PC off or put it to sleep come in switched off. Untested drivers come on only if
you tick them too. The list of parts says what stays and names every address the file would connect to. A backup of
this PC comes back whole.

The exported file has no passwords in it, but it does have this PC's name, your devices' ids and the names and addresses
in your settings, such as those of your lamps and your Home Assistant server. If you want the passwords in there too,
turn on **Export with passwords** and keep the file to yourself. The backups on your own PC always contain them, so
don't send one to anybody.

An export also leaves out the Tailscale switch, the programs that start with games, the programs of script adapters and
pictures over 16 MB. Neither a backup nor an export holds manufacturers' packages or your own War Thunder files
(`war-thunder-limits.json` and `war-thunder-phrases.json`): add the packages again on the new PC and copy those files
yourself.

To share only a look, [export a profile](profiles.md#share-a-profile).

## How Candela starts

Under **Settings › General › Start-up**, **Start with Windows** lets Candela start with or without administrator rights.
If you turn **Window at sign-in** off, only the icon in the taskbar comes up. If a device is found only sometimes after
a cold start, set a **Start-up delay**.

**Quit** on the same page stops Candela properly and hands your devices back.

## Lights when you're away

Under **Settings › This PC** you can have the lights dimmed or turned off when the screen goes off or the PC is locked.
**LCD screens too** does the same to the screens of coolers, cases and motherboards.
What a device does while the PC sleeps or is off is set on the device's own **Settings** tab. Both only work on Windows.
When Windows wakes the PC by itself at night, for an update say, lights that only light keep that look until somebody
turns the screen on or unlocks the PC. Fans and pumps start at once.

Lights that stay on while the PC is off get their power from the motherboard. Some boards have a setting for that in the
BIOS.

## Stop another lighting program

Open **Settings › This PC › Other lighting programs**, click **Stop** and turn off the program's **Start with Windows**.
If it keeps coming back, turn on **Keep it stopped**.

You can also leave one device to the other program, with **While another program runs** on that device's **Settings**
tab.

## While you stream

Network addresses, pairing codes, tokens, serial numbers and user names are blurred on every page. Click one to see it.

## If something is wrong

If the settings file is damaged or missing, Candela starts with the last good copy and tells you where it put the broken
one. While another program holds the file, Candela waits for up to 25 seconds. If the file is still held after that,
Candela runs with the last good copy, saves no changes, and loads the file as soon as it can be read. The tray icon and
the page say so.
[Troubleshooting](troubleshooting.md#find-the-settings-and-the-logs) says which folder the files are in.

**Can't be imported** means that the file isn't a `.candela-setup` file. If it is a single profile, import it under
**Profiles › Import**. **Pair again** shows up for Hue lamps and some others, because they are paired with one PC only.

If there are no buttons, you have opened Candela from another computer. Backups only work on the PC itself.
