# Phones and other computers

You can open Candela on your phone, a laptop or another PC, at home or on the road. Each of them needs the pairing code
once.

## At home

1. On the PC with Candela, go to **Settings › Connections**. Set **Website address** to `0.0.0.0:7733` and restart
   Candela when the page asks for it. If Candela can't use that address when it starts, it runs on this PC only and
   says so. It tries again every 15 seconds and takes the address as soon as it is there, after Wi-Fi came up, say. If you
   change the address meanwhile, it stops trying the old one, and the new one counts once Candela starts again.
2. If Windows asks about the network, allow private networks.
3. For a phone, click **Pair a phone** on the PC and scan the code with the phone's camera. On another computer, open
   the PC's address in the browser, for example `http://192.168.1.20:7733`, and type the **Pairing code** from the same
   page of the settings.

The pairing lasts for a year. You can type the code in small letters and without the dashes.

At home the connection isn't encrypted, so only do this in a network you trust, and please don't open the port on your
router. If you want to get in from outside, use Tailscale.

## From anywhere, with Tailscale

[Tailscale](https://tailscale.com) puts your own devices into one private, encrypted network, wherever they are.

1. Install it on the PC and on the other device and sign in with the same account.
2. In Candela, turn on **Tailscale** under **Settings › Connections**. You don't need a restart, and the website address
   can stay as it was.
3. Click **Pair a phone** and scan the code, or open the address shown there and type the code.

Use the address with the numbers, because Candela doesn't answer to the PC's Tailscale name. Open it by name and it
shows you the address to use instead. If you share the PC with
somebody in Tailscale, they can reach Candela too, but they still need the code. Candela can use Tailscale on Windows
and Linux, but not on a Mac.

If Candela should run on a machine without a screen, see [Candela on a server](server.md).

## Put it on the phone's home screen

On an iPhone, open Candela in Safari and choose **Share › Add to Home Screen**. On Android, open it in Chrome and choose
**⋮ › Add to home screen**. The new icon may ask for the pairing code once more.

## What another device may do

A paired device sees nearly everything. It isn't told whether a program uses your microphone, which song or video
plays, whether the PC is locked, or the folders that carry your account's name. Lights that follow your screen look
black there. It can change lights, effects and the
layout, and run profiles. Fans, graphics cards,
sound, screens, settings, updates and modules can only be changed on the PC itself, and a profile that sets any of those
can only be run there. If somebody gets hold of your phone, they can turn your PC pink, but they can't stop the pump.

To lock everybody out, click **New code** next to the pairing code. Candela open on another device stops at once, and
every device has to pair again.

## It doesn't open

At home, check that both devices are in the same network. A guest Wi-Fi usually keeps devices apart. Then check that the
firewall lets `candela.exe` through, and that you restarted Candela after changing the address.

With Tailscale, turn on **Allow incoming connections** in Tailscale's menu on the PC.

If the page says **This browser isn't paired with Candela**, the pairing is gone or you're using a different address.
The address at home and the one from Tailscale are paired separately.
