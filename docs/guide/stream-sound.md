# Sound for your stream

When you stream, your viewers can hear something else than you do. You can play music only for them, for example, or
keep a voice chat to yourself. This is experimental and works on Windows only.

1. Open **Audio** and click **Add to stream** on each program your viewers should hear.
2. Set its two levels, **Me** for you and **Stream** for them.
3. Choose your microphone next to **Goes out of** under **Stream**. The microphone needs [**Use on this
   device**](audio.md#make-your-voice-sound-better) first.
4. Leave OBS or Discord on that microphone. Candela adds the stream's sound to your voice.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/guide/audio-dark.webp">
  <img alt="The Audio page: the devices you hear and speak on, the programs with their levels, and the stream mix" src="../images/guide/audio-light.webp">
</picture>

If you don't want the stream's sound in your microphone, choose VB-CABLE under **Through**, and **CABLE Output** in OBS.
VB-CABLE is a free virtual cable that you get from its maker's website.

## If a channel says "Held back"

A program in that channel is recording the microphone that the stream goes out of, for example
for a call. Candela then keeps the channel out of the stream, because the people in the call would hear themselves.

## With Elgato Wave Link

Effects in Wave Link sometimes stop after sleep or a sign-in. To have Candela restart them, turn on the **Wave Link**
module, then **Re-arm effects after sign-in and wake**.
An effect you turn off in Wave Link stays off, unless you switch it in the first two minutes after a wake or sign-in.
