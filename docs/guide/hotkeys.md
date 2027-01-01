# Hotkeys and quick control

With a hotkey, a mouse button, the icon in the taskbar or a Stream Deck you can change lights, fans or sound without
opening Candela.

The **Keybinds** page can also [change what your keys do](change-keys.md) and [show the keys of some
games](game-keys.md).

## Make a hotkey

1. Open **Keybinds** and click **New hotkey** on the **Hotkeys** tab.
2. Choose what the hotkey should do.
3. Press the keys you want, or click them in the drawing.

A hotkey can do nearly anything, such as turn the lights off, run a profile, change the volume, mute your microphone or
dim your monitors. **Hold to talk** opens the microphone only while you hold the keys. Hotkeys work on Windows. For
Linux there is [another way](command-line.md#shortcuts-on-linux).

If another program already uses a combination, the page tells you. Avoid **Ctrl+Alt** with a letter, because on many
keyboards that is the same as **AltGr**.

While Candela lights a Corsair keyboard, its G and M keys and its dial can be hotkeys too. That is experimental.

### With a mouse button

On Windows, the wheel's click and the two side buttons of any mouse can be hotkeys, alone or with Ctrl, Alt, Shift or
Win. Click the button on the drawn mouse on the **Hotkeys** tab, choose what it should do and click **Save**. You can
also press it while you record a hotkey. **Hold to talk** works with it as well.

The program in front still gets the click, so a side button also goes back in your browser. The left and right buttons
can't be hotkeys.

## Use a joystick, a gamepad or a Stream Deck

On Windows, the buttons of sticks, throttles, pedals, button boxes and gamepads can be hotkeys, whoever made them. The
keys and knobs of a Stream Deck can be hotkeys too while Candela shows a dashboard on it.

1. On the **Hotkeys** tab, choose the device above the drawing.
2. Press the button on the device, and it lights up on the page.
3. Click it there, choose what it should do and click **Save**.

Games still see the button. The axes of a stick and the triggers of a gamepad can't be hotkeys. If your device isn't
listed, it either has no buttons that Candela can read, or you have to plug it in and wait a few seconds.

Many switches on throttles and button boxes stay on, so on a stick or a button box one press of **Volume up** or
**Brighter** goes ten steps at most. A switch that is already on when Candela starts doesn't count as a press.

If the device with your **Hold to talk** button is unplugged while the microphone is muted, the microphone stays muted
and Candela says so once. The **Hotkeys** tab then has a button that turns it on.

## Have a button press a key

On Windows, a hotkey can press another key for you. Choose **Press a key** as what the hotkey does, then press the key
it should send, for example **F5** or **Shift+M**. The key stays down as long as you hold the button, so this also works
for push-to-talk. On a keyboard, the hotkey itself has to be a key without Ctrl, Alt, Shift or Win, such as F13, because
otherwise the keyboard types its own key too while you hold it.

Candela can't press Ctrl+Alt+Delete or Win+L, and a program that runs as administrator may not get the key.

Small keypads such as the Razer Tartarus send ordinary letters, which Candela can't tell from those of your keyboard. In
the maker's program, give the keypad's keys F13 to F24, and each of them can be a hotkey of its own.

## Change the brightness of your monitors

On Windows, click the row with your profile at the bottom of the sidebar and move the slider under **Monitor
brightness**. This is the same brightness that you'd otherwise set with the monitor's buttons. There are hotkeys for it
as well, **Monitors brighter** and **Monitors darker**.

If the slider changes nothing, the monitor is in HDR or uses dynamic contrast. If it says **No answer**, turn on
**DDC/CI** in the monitor's menu. Some docks, adapters and televisions don't support that, and the screen of a laptop
can't be set at all.

## The icon in the taskbar

Right-click the icon to get to the lighting, your profiles, dashboard windows and **GPU to stock**.

**Quit** only closes the icon and the window, while your lights and fans go on. **Quit Candela (hand devices back)**
stops everything, and your devices then do what their own firmware tells them.

The icon is grey when the lights are off or Candela isn't running, and it has an amber dot during an
[alert](alerts.md). Under **Settings › General › Tray** you can make the icon show a temperature all the
time.

## Use a Stream Deck

Candela has a plugin for Elgato's Stream Deck app (6.5 or later), with keys for lighting, profiles, cooling and any
reading. You set these keys in the Stream Deck app, and the **Hotkeys** tab takes you to the plugin's page in Candela.
The plugin isn't part of the download yet, so you have to [build it](../../integrations/streamdeck/README.md).

If Candela shows a dashboard on the Stream Deck, you don't need the plugin, because its keys are
[hotkeys](#use-a-joystick-a-gamepad-or-a-stream-deck) then.

## Shortcuts in Candela

Press **?** on any page to see the list. **Ctrl+K** searches all pages and settings.

On **Devices**, the two keys to the right of P open the device before and after. They are **[** and **]** on a US
keyboard and **Ü** and **+** on a German one. Hold the mouse over a device in the list to see their names on yours.

## Test your keys

On the PC Candela runs on, you can see whether every key of a keyboard arrives.

1. Open **Devices**, click your keyboard and open its **Key test** tab.
2. Click **Start** and press the keys. A key lights up while you hold it down.

With **Remember** on, a key you pressed keeps a tick, so the ones that never lit up stand out. **Start over** clears the
ticks. The page also counts the keys you pressed, names the last one and shows how many were down at once.

Keys that can never arrive, such as **Fn**, are drawn faint and aren't counted. **Win+L** and the keys a keyboard uses
for its own light and profiles never reach the page either. A key that isn't in the drawing, such as F13 or a media key,
is listed below it.

Candela's hotkeys do nothing while the test runs. To end it, hold **Esc** for a second, click somewhere else or click
**Stop**. The Windows key opens the Start menu, and that ends the test too.

## If it doesn't work

If a hotkey does nothing, another program is using it. Turn on **Say what a hotkey did** to see whether Candela gets it.
You won't see that message over a game in exclusive fullscreen, but the hotkey still works there.

While a program that runs as administrator is in front, Windows can hide the mouse buttons from Candela. Use a key for
that program.

If a button of a stick or gamepad does nothing, look at the device on the **Hotkeys** tab. When the button doesn't light
up there as you press it, Candela doesn't get it, so unplug the device and plug it in again.
