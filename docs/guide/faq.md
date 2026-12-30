# Questions and answers

## Does it replace the programs that came with my devices?

Yes, for the lights, fans and screens of [supported devices](devices.md). Some things only the maker's program can do,
such as updating a device's firmware. You can keep the program for that, but close it afterwards.

## Can the other program keep running?

Not for the same device, because both would send it colours and it would flicker. If you want to leave one device to the
other program, use **While another program runs** on the device's **Settings** tab.

## Do I have to keep the window open?

No, Candela works in the background. You only need the window when you want to change something.

## Does it slow down my games?

Hardly. On a gaming PC with real devices, the service uses about 68 MB of memory and 0.8 to 1.5 % of the processor. On
your PC it can be more or less.

If a game stutters while the lights of the RAM and the graphics card move, turn on **Settings › This PC › Hold lighting
in games**.

## Can I be banned for using it?

Candela doesn't touch the game. A few of its parts use a kernel driver or a library, though, and nobody can speak for
every anti-cheat. [Games and anti-cheat](privacy-and-safety.md#games-and-anti-cheat) says which parts those are and how
to turn them off for one game.

## Does it wear out my devices?

No. Moving effects are never written into a device's permanent memory, and the few devices that store every colour get
[only a few](privacy-and-safety.md#your-devices).

## What happens to my fans when Candela crashes?

A second small process gives them back or runs them at full speed. On Windows, Candela then starts itself again. The
details are under [Cooling](cooling.md#what-candela-does-when-something-goes-wrong).

## Why does it want administrator rights?

It needs them for RAM lighting, the CPU temperature and [a few other
things](troubleshooting.md#run-candela-with-administrator-rights). You can say no and do without those.

## Why does Windows warn me when I install it?

Candela isn't signed with a paid certificate yet. Click **More info**, then **Run anyway**.

## Why do my lights stay on when the PC is off?

The motherboard still gives them power. You can choose what they show during that time with **While the PC sleeps or is
off** on the device's **Settings** tab, or turn off the power for USB and lights in the BIOS.

## How do I stop it completely?

Right-click the icon in the taskbar and choose **Quit Candela (hand devices back)**. Don't end Candela in the Task
Manager, because then it can't hand your devices back.

## My device isn't supported. What can I do?

You can [ask for it](../../CONTRIBUTING.md#asking-for-a-device). It helps most if you also [record what the maker's
program sends](../develop/devices/capturing.md). Until there is a driver, the device may work through
[OpenRGB](devices.md#use-openrgb-for-other-devices).

## Does it work on Linux and on a Mac?

Most of it works on Linux: lights, fans and screens. Graphics cards are shown and lit, but their clocks and fans stay
as they are, because only root may change them. Sound, hotkeys and the on-screen display are only
for Windows. A Mac can do [less](install-macos.md#what-works-on-a-mac).

## Can I use it from my phone?

Yes, at home and [from anywhere](other-computers.md).

## Is it free? Is it open source?

Yes, both. Candela is open source under the Apache License 2.0, so you can use, change and share it.

## Can I try it without any hardware?

Yes. Turn on **Settings › This PC › Demo devices**, and you get made-up devices to play with.
