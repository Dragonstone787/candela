# Profiles

A profile holds the lighting of all your devices and, if you want, also settings for fans, graphics card, monitors and
mouse. You can have several and switch between them by hand, with a hotkey, or when a game starts.

1. Open **Profiles** and click the tile of the one you use now.
2. Click **Duplicate** and give the copy a name.
3. Click **Run** on the copy.
4. Open **Lighting** and change it. Your changes there always go into the profile that is running.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/guide/profiles-dark.webp">
  <img alt="The Profiles page: a tile for each profile, and below them the rules that choose one automatically" src="../images/guide/profiles-light.webp">
</picture>

To switch, click **Run** on a tile, or use the row at the bottom of the sidebar, the menu of the taskbar icon,
[a hotkey](hotkeys.md) or [your phone](other-computers.md).

## Switch when a game starts

1. Click **Add rule** under **Automatic**.
2. Choose the game next to **Program**, or type its file name, such as `cs2.exe`.
3. Choose the profile and click **Done**.

About 10 seconds after you quit the game, the old profile comes back. A rule can also wait for any full-screen game, a
call, a device you plug in, or a time of day.

**Game** beside the program is ticked when Candela knows the program as a game. While a game runs, its sessions are
recorded and automatic updates wait. With **Settings › This PC › Hold lighting in games** on, the lights of the RAM and
the graphics card also stand still. Untick it for a program that is no game, such as a photo editor. A rule that is off,
or only pauses devices, never counts as a game.

If several rules fit, the first one in the list wins. If you switch by hand while a rule applies, your choice stays
until that rule ends.

## Give a device to another program

If a game or another program should light a device itself, add a rule for that program. Set **Profile** to **None: only
pauses** and choose the devices under **Pause**. Candela then sends these devices nothing while the program runs, which
also helps with strict anti-cheat, see [Privacy and safety](privacy-and-safety.md#games-and-anti-cheat).

## Fans, graphics card, monitor and mouse

For fans and the graphics card, run the profile first. Then set its fan speeds on the [Cooling](cooling.md) page, in
the fan's settings under **While profile “…” runs**, and its graphics card preset on the **Presets** tab of
[Performance](graphics-card.md). When the profile ends, the old values come back.

Monitors and the mouse are on the profile's own page. On Windows, you can turn on HDR and set the refresh rate or
brightness under **Monitors**. The picture may go black for a moment, as it does when you change them in Windows. When a
rule for the game's program starts the profile, the monitor is set at once, otherwise two seconds later. Some games look
for HDR only when they start: if one still offers no HDR, run its profile by hand before you start it, or add a rule for
its launcher.

Under **Mouse** you can set the DPI stages, polling rate and motion sync of an ASUS ROG Harpe II. If you leave a field
empty, the mouse keeps its own value. Candela saves none of this on the mouse, so the mouse's own values are back when
the profile ends.

## Share a profile

Open the profile and choose **Export**. **Import › A profile file…** adds one. The file has the
lighting, reactions, fan speeds and graphics card presets, but not where your devices stand. To move everything to
another PC, see [Settings and backup](settings-and-backup.md#move-to-another-pc).

**Import › From other programs…** reads lighting from OpenRGB, G HUB, iCUE, Armoury Crate and Synapse. You see what can
be taken over before you save it.

## Good to know

You can't delete the profile that is running. Alerts that switch to a deleted profile no longer switch profiles, and
the question before you delete it names them. A profile that changes fans, the graphics card, monitors or a mouse can
only be run on the PC itself, not from your phone.

A rule that waits for a call ignores Wave Link, Voicemeeter and NVIDIA Broadcast, because they keep the microphone open
all day.

## If a rule doesn't start

The name in the rule must match the program that really runs, and launchers often start another one. Start the game and
pick it from the list. If the wrong profile runs, a rule further up fits too, so drag yours above that one.
