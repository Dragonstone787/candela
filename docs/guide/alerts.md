# Alerts

Candela warns you from the start when a fan or pump stops, when something gets critically hot, or when it can't reach a
fan any more. Critically hot means the processor, the graphics card or the coolant reaches its level under **Cooling ›
Safety**, whether Candela runs a fan or not. It also warns about hot or failing drives, a mouse or headset with an empty
battery, the pins of the power plug on graphics cards that measure them, and a device that warns of danger itself,
such as a power supply with too much current in a pin or a cooler that reports a pump fault. The whole list is under **Monitor ›
Alerts**. Only the warning for a full drive is off at first.

On Windows a warning is a normal notification, and for a stopped fan, a hot part or a power pin it says what to do now.
It comes from Candela's icon in the taskbar, which starts for it even when you turned the icon off. Windows asks once
whether Candela's important ones may always show. Choose **Allow**, or you won't see them in games, where Windows turns
on Do Not Disturb.

On Linux a warning is a notification of your desktop, sent with `notify-send`. Most desktops have it, and elsewhere it is
in the package `libnotify-bin` or `libnotify`. On a PC without a desktop, such as a server, warnings only show on
Candela's pages, and **Settings › General** says so. Candela plays no sounds on Linux.

<picture><source media="(prefers-color-scheme: dark)" srcset="../images/guide/monitor-alerts-dark.webp"><img alt="The alerts dialog on the Monitor page, with the alerts Candela comes with" src="../images/guide/monitor-alerts-light.webp"></picture>

## Set an alert of your own

1. Open **Monitor › Alerts** and click **New alert**.
2. Choose what to watch under **When**, such as **A sensor goes above a limit**, and set the limit. Candela suggests
   one first: the sensor's own limit where it has one, else a bit above its highest of the last day. A temperature
   limit can be at most 150 °C.
3. Choose what the alert does. It can show a notice, play a sound, switch to another [profile](profiles.md), or shut the
   PC down.
4. Click **Create**.

**For at least** keeps a short spike from setting off the alert.

## Shut the PC down when it overheats

Make an alert with **A fan or pump stops**, or with **A part gets critically hot** for the coolant or the graphics card,
and set **Power** to **Shut down**. The processor never shuts the PC down this way, because it protects itself by
slowing down. Its alert still warns you.

When the alert goes off, you have 60 seconds to save your work or cancel the shutdown, on any page or in the menu of the
taskbar icon. On Linux the countdown is also a notification that stays until you close it. After that, open programs
close without saving, since a program that asks would keep the PC on. One wrong reading isn't enough to set it off,
because the problem has to last at least 5 seconds. In the first 2 minutes after Candela starts, nothing shuts down.
Unless you set this up, Candela never shuts the PC down.

On a Windows PC that can't sleep, many laptops with Modern Standby among them, **Sleep** hibernates the PC, or shuts it
down when hibernation is off. The alert's **Power** says so when you choose it.

While a screen's memory is being written, the shutdown waits until that is done, up to 5 minutes. If the PC is still on
2 minutes after the shutdown, **What happened** on the Alerts page says so. After the PC starts again, that list
still shows the alert that shut it down.

### On Linux

Linux lets only the person signed in at the PC itself shut it down or put it to sleep without a password. On a PC
nobody sits at, over SSH, or while another account is at the screen, it asks for an administrator's password, which
nobody types for an alert, so the PC stays on. The alert's **Power** says so as soon as you choose it. This polkit rule
lets your account do both without a password:

```sh
sudo tee /etc/polkit-1/rules.d/50-candela-power.rules <<EOF
polkit.addRule(function (action, subject) {
    if (subject.user == "$USER" && /^org\.freedesktop\.login1\.(power-off|suspend)(-multiple-sessions)?$/.test(action.id)) {
        return polkit.Result.YES;
    }
});
EOF
```

Ubuntu 22.04 and Mint 21 have an older polkit that doesn't read these rules. There, save this as
`/etc/polkit-1/localauthority/50-local.d/candela-power.pkla`, with your user name after `unix-user:`:

```ini
[Candela power]
Identity=unix-user:you
Action=org.freedesktop.login1.power-off;org.freedesktop.login1.power-off-multiple-sessions;org.freedesktop.login1.suspend;org.freedesktop.login1.suspend-multiple-sessions
ResultAny=yes
ResultInactive=yes
ResultActive=yes
```

## You don't see alerts in a game

Allow Candela's notifications in Windows, or give the alert a sound. A stopped fan, a critical temperature, a power pin
and a countdown also show over the game with the [on-screen display](on-screen-display.md) off, unless the game runs in
exclusive fullscreen. On Linux, turn off Do Not Disturb in your desktop.
