# Troubleshooting

These four things solve most problems:

1. Close other lighting programs, including the makers' own. The **Devices** page names the ones that are running and
   has a **Stop** button.
2. Search for your device in **Modules** and turn its module on. If it says **Not tested**, turn on **Experimental
   drivers** too.
3. Click **Rescan** in **Devices**.
4. Click the device and read what the page says at the top.

## A device isn't found

Unplug its USB cable and plug it in again. Candela sees the device within a few seconds. RAM needs PawnIO and
[administrator rights](#run-candela-with-administrator-rights) on Windows, and on Linux your account needs [access to
the devices](../linux-permissions.md).

[`candela probe`](command-line.md) lists everything Candela sees and which driver would take it. If your device
isn't listed anywhere, you can [ask for it](../../CONTRIBUTING.md#asking-for-a-device).

## A device says "Reconnecting" or "Stopped"

**Reconnecting** means that Candela lost the device and keeps trying to get it back. Often a plug is loose, or a USB hub
has no power of its own.

**Stopped** means that the device failed several times in a row. Fix the cause, then click **Try again**. Until then,
its fans do what you set under **When Candela stops**.

If a device runs but looks wrong, after sleep or when a USB hub had a hiccup, use **Reconnect** in its menu. Candela
closes it and opens it afresh. For a fan controller it asks first, as its fans follow the device's own control for that
moment.

## The lights flicker or show the wrong colours

Most of the time two programs are fighting over the device, so close the other one. If the colours are shifted, the
number of LEDs set on the device's page is wrong.

Some devices have a setting that helps:

- ASUS motherboards, ARGB headers: turn on **Switch the ARGB headers to Gen 1** in the board's settings. The board may
  remember this, and then only Armoury Crate undoes it.
- Lian Li UNI HUB SL-INF: raise **Packet pause**.
- Corsair LS100: lower **Update rate** or raise **Command pause**.
- If only dim colours flicker, try another **Output curve** or turn on **Smooth dim colours**. A device that takes
  only still colours has no such switch: it never flickers that way.

## Animations aren't smooth

Some devices can't take more colours per second, and the device's page shows how many it gets. Lian Li's wireless fans,
for example, change at most 5 times a second when they follow sound or a game. A UNI HUB SL-INF with fans on all four
ports manages about 7, but [some effects are smooth on it](device-notes.md#lian-li-uni-hub-sl-inf). The [notes on single
devices](device-notes.md) have more such cases.

If the lights of the RAM and the graphics card stand still in games, **Settings › This PC › Hold lighting in games** is
on.

## A temperature is missing

On Windows, the CPU temperature needs PawnIO and [administrator rights](#run-candela-with-administrator-rights).
**Settings › This PC › Components** shows whether PawnIO is there and can install it. You only get a coolant temperature
if your cooler measures it.

If a temperature goes missing only during a game, a [profile rule](profiles.md#give-a-device-to-another-program) is
pausing the motherboard or the RAM.

## The fans do something odd

Candela doesn't change a fan until you choose a mode for it, except on [hubs and coolers that can only be driven as a
whole](device-notes.md#fan-hubs-and-controllers). If a fan runs at full speed, something is too hot or the fan's sensor
is gone. [Cooling](cooling.md#what-candela-does-when-something-goes-wrong) explains what happens then.

## Run Candela with administrator rights

On Windows, Candela needs administrator rights for RAM lighting, motherboard fans, the CPU temperature, graphics card
tuning, and the frame rate without RivaTuner. Everything else works without them.

Open **Settings › General › Start-up** and set **Start with Windows** to **With administrator rights**. This only works
if Candela is [installed for all users](install-windows.md).

## Candela doesn't open in the browser

If the page says **This browser isn't signed in**, open Candela from its icon or the Start menu, or run `candela open`.
A bookmark isn't enough the first time.

If it says **Service not answering**, Candela isn't running, so start it from the Start menu. If the page looks broken
after you chose a theme, press **Ctrl+Shift+Alt+R**.

## The PC became unstable after tuning the graphics card

Restart the PC. After a crash, Candela leaves your values off at the next start. Set lower ones, or turn off **Apply at
start**.

If the PC crashes before you can change anything, put an empty file named `no-gpu-apply` into the [folder with the
settings](#find-the-settings-and-the-logs). As long as the file is there, Candela sets nothing on the card when it
starts.

## Report a problem

1. Open **Settings › Expert** and click **Problem report**.
2. Read the report and untick what you don't want to send.
3. Click **Save** or **Copy**, and attach it to a [new issue on
   GitHub](https://github.com/Dragonstone787/candela/issues).

The report has versions, devices, errors and the end of the log. Passwords, addresses, serial numbers and names are left
out, and Candela doesn't send the report anywhere by itself. If somebody asks for more, turn on **Debug log**, make the
problem happen again and save a new report.

If you only have a question, you can also ask on [Discord](https://discord.gg/CGmvFxNQ6q). Please [report security holes
privately](../../SECURITY.md) instead.

## Find the settings and the logs

| | Settings | Logs |
|---|---|---|
| Windows | `%APPDATA%\candela` | `%LOCALAPPDATA%\candela` |
| Linux | `~/.config/candela` | `~/.local/share/candela` |
| macOS | `~/Library/Application Support/candela` | `~/Library/Logs/candela` |

`config.json` is your setup and `candela.log` is the log. `game-events.log` has what the game integrations saw,
including other players' names from War Thunder's messages. If an installation failed on Windows, look at `setup.log`. A
settings file that couldn't be read is kept as `config.broken-…json`.
