# Audio

On the **Audio** page you set the volume of every program, and clean up your microphone.
All of it works on Windows only.

## Make your voice sound better

1. Open **Audio**. If effects are off, click **Turn on**.
2. Choose your microphone under **Your voice** and open its **Settings**.
3. Click **Use on this device**. Windows asks for permission, and all sound stops for a moment.
4. Turn on **Effects on this device** and choose **Clean voice** or **Broadcast**.
5. Click **Record 5 s** under **Test recording**, say something, and listen.

The effects then work in every program that uses the microphone, including Discord and games. **Clean voice** removes
noise and evens out the volume, and **Broadcast** sounds fuller.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/guide/microphone-dark.webp">
  <img alt="A microphone's settings: the switch for its effects, the presets, volume and noise removal" src="../images/guide/microphone-light.webp">
</picture>

**Measure** fits the effects to your room. Stay quiet for 4 seconds, talk normally for 6, look at the suggestion and
click **Apply**. If you know what you're doing, you can change the whole chain under **Advanced**.

Headphones and speakers work the same way under **You hear on**, but that is still experimental.

To get rid of the effects, turn **Effects on this device** off. **Remove from this device** gives the device back to
Windows completely, and so does uninstalling Candela.

## Volume for each program

**Programs** lists everything that plays sound. **Plays on** in a program's **⋯** menu sends its sound to another
device.

**ChatMix** gives you one slider between game and chat, once you've tagged the programs as **Game**, **Chat** or
**Music** in the same menu. With **Quieter music** on, music fades down while somebody talks in the chat.

If you stream, your viewers can hear something else than you do. [Sound for your stream](stream-sound.md) explains how.

## Another sound for each game

Click **Game profiles** at the top, then **Add a program**, and choose its headphones, microphone, ChatMix and output.
Then turn on **Switch audio profiles with the game in front**.

## Lights and other programs

Under **Lighting and screens** at the top you choose what the lights listen to. The effects themselves are on the
[Lighting](effects-and-reactions.md#light-up-with-music) page.

**Import** under **Other devices** turns settings from Equalizer APO, Peace, SteelSeries Sonar, Logitech G HUB, Solaar
and EasyEffects into presets. Nothing changes until you choose one.

## Good to know

Effects add a delay of a few hundredths of a second, which you only notice when you listen to your own microphone. Noise
removal needs the microphone at 48 kHz, which you set in Windows' sound settings. A Bluetooth headset can't run at 48
kHz, so its microphone gets the other effects without noise removal. If Discord or NVIDIA Broadcast removes noise as
well, turn one of them off, because two are worse than one.

After an update of Candela, Setup puts the new effects on your devices when Candela is installed for all users.
Otherwise a notification says the effects are from an older version: click it, then **Renew**. When Windows drops the
effects, after another USB port, a big Windows update, or with **Audio enhancements** switched off, a notification says
so too. Click it to open the microphone, then **Use on this device**.

Programs in exclusive mode, ASIO, and Dolby or DTS sent straight to a receiver bypass the effects.

If Windows refuses Candela's audio plugin because it isn't signed, the page offers **Allow unsigned audio plugins**.
That changes a Windows setting, which the page explains before it asks you.

## If it doesn't work

If nobody hears you, check three things. Is the microphone muted in Windows? The Audio page then says **Muted in
Windows**, and **Unmute** turns it on. Is it muted in the program, such as Discord or the game? Does the program record
another input? **Who hears this** in the microphone's settings lists the programs that record it.

If you hear no difference, check that **Effects on this device** is on and that **Audio enhancements** are on in the
device's properties in Windows. Then restart the program that uses the microphone.

If the sound is bad or gone, turn **Effects on this device** off. If that doesn't help, turn off **Audio enhancements**
for the device in Windows and click **Remove from this device**.
