# Privacy and safety

Candela runs on your PC and has no account, no telemetry and no ads. By itself it goes online for updates only. A few
seconds after it starts, and then every six hours, it asks GitHub for a newer version. If there is one, Candela downloads
and installs it. Once a day it also asks for the list of manufacturers and for newer versions of the packages you added
from them. GitHub sees your IP address and which version of Candela is asking. You can turn all of this off under
**Settings › Updates** with **Check for updates**, or only the installing with **Install automatically**.

On Windows, Candela's window uses Microsoft's WebView2, which can send diagnostic data to Microsoft. Windows has a setting
for that under **Privacy & security › Diagnostics & feedback**. If you open Candela in your browser instead, WebView2
doesn't run.

Everything else waits until you ask for it. When you click **Install** for PawnIO, WebView2 and the like, they come from
their maker or from Microsoft's winget. When you search for themes, Candela asks Open VSX. Firmware for an ASUS board's
screen comes from ASUS or GitHub. Home Assistant, lamps and other things you connect yourself get only what they need.

## Who can open it

Only programs of your own account on this PC can open Candela. Another account can't, and neither can a website you
visit. A browser stays signed in until it has left Candela unused for 30 days, and any other web server on this PC that
the browser opens gets that sign-in as well.

You can turn on access for your phone or another computer, and each one needs a code. They can change the lights, but
not the fans, the graphics card or the settings. [Phones, computers and
servers](other-computers.md#what-another-device-may-do) has the whole list.

## Microphone, screen and keys

Candela reads sound and the screen only while something you turned on or opened uses them, and never saves them. Microphones for lighting are
off until you turn them on.

For hotkeys, Candela tells Windows which ones it wants and takes no notice of any others. It doesn't read what you type. The
buttons of your sticks and gamepads are only read while one of them is a hotkey or the Keybinds page shows it, and
nothing of that is saved.

## Your devices

Candela never writes moving effects into a device's permanent memory. It writes there for settings the device should
keep, such as a mouse's DPI. A few devices store every colour they are sent, or may do so, among them the Sound BlasterX
G6, some graphics cards and Lian Li's Galahad II coolers. They get still colours, or at most one new colour a second.

No fan changes until you choose a mode for it, except on [hubs and coolers that can only be driven as a
whole](device-notes.md#fan-hubs-and-controllers), and pumps never go below a safe minimum.
[Cooling](cooling.md#what-candela-does-when-something-goes-wrong) says what happens when something gets too hot. The
graphics card only changes when you ask for it, with **Apply**, a tuning run or a preset you set up to apply by itself,
and only within its own limits. Drivers that nobody has tried on
the real device are off until you turn on **Experimental drivers**.

Still, no program can promise that nothing ever goes wrong with your hardware, and Candela comes without a warranty.
Please read the [Disclaimer](disclaimer.md).

## Games and anti-cheat

Candela only reads what a game publishes itself and, for the Keybinds page, the file in which some games keep your key
bindings. It never changes that file, doesn't open the game to read its memory and doesn't put anything into it, and the
on-screen display is a window of its own. Some racing games and Guild Wars 2 put their values into memory that they share
with other programs on purpose; Candela reads that.

War Thunder has one exception that is off until you turn it on: with **Read my name from the game's log files**, Candela
looks up your name in the logs the game keeps on your PC. It takes nothing else from them.

Three things can still bother an anti-cheat:

- PawnIO, a kernel driver that RAM lighting, the motherboard's fans and some temperatures need. If a game complains,
  make a [profile rule](profiles.md#give-a-device-to-another-program) for it that pauses the RAM and the motherboard.
  Candela then closes everything it has open in the driver while the game runs.
- The libraries for [game lighting](game-lighting.md#before-you-install-a-library), because the game loads them itself.
- Mods for Minecraft and Voices of the Void, because they run inside the game. Use them only where mods are allowed.

Nobody can promise how an anti-cheat decides. If you want no risk, leave these three off.

## PawnIO

RAM lighting, the CPU temperature, the motherboard's fans and the hot spot and memory temperature of newer NVIDIA cards
need a driver that reaches the hardware. Many programs use WinRing0 for this, which Candela never does. WinRing0 lets
any program read and write the whole memory, so Windows Defender now removes it.

Candela uses PawnIO, which is signed and only runs small modules signed by its author, each for one job. You install it
yourself under **Settings › This PC › Components**. Without it, only the things above are missing.

Once loaded, PawnIO stays loaded until Windows restarts, even when Candela isn't running. Candela's uninstaller leaves
it on the PC, because other programs may use it. You can remove it under **Installed apps**. If an anti-cheat complains
about PawnIO, update it to 2.2.0 or newer, or uninstall it and restart Windows.

## "Unknown publisher"

Windows says this because Candela isn't signed with a paid certificate yet. Download Candela only from the project's
GitHub page. Updates are checked before they are installed.

## Administrator rights

Candela works without administrator rights, except for [a few
things](troubleshooting.md#run-candela-with-administrator-rights). It only starts with them from `Program Files`, where
no other program can swap its files.

If you find a security hole, please don't open a public issue. [SECURITY.md](../../SECURITY.md) says how to report it.
