# Speech for the noise measurement

Two 5.5 s clips of read speech, 48 kHz, mono, 16-bit, peaks at -1 dBFS, for
`examples/measure.rs` (what the microphone chain leaves of noise, and what it
does to a voice).

- `voice-a.wav`: a man's voice, from "A Futile Experiment" by Thomas L. Masson,
  read for LibriVox's Short Story Collection Vol. 092
  (<https://archive.org/details/ss092_2008_librivox>, file
  `ss092_08_various.mp3`, 100.5 s to 106.0 s).
- `voice-b.wav`: a woman's voice, from "The Soul of a Dog" by Colette, the same
  collection (`ss092_15_various.mp3`, 113.0 s to 118.5 s).

LibriVox recordings are in the public domain (<https://librivox.org/pages/public-domain/>).
Changed: decoded from MP3, resampled from 44.1 to 48 kHz, cut, faded in and out
over 10 ms and normalised.
