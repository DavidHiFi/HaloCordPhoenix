# Animalese

Yaps an Animal Crossing sound under each new message in the channel open on
screen, in the channel you are looking at only. Ported from Equicord's
Animalese by ryanamay and Mocha, whose letter sounds (from Equibored) this
loads at start.

Notes on the port:

- HaloCord's `play-sound` takes a WAV file, so the letter sounds are decoded
  and mixed into one WAV per message, with the original's per-letter slot,
  random pitch wobble and rising pitch on questions.
- The original's Lowest quality option sends the value `low`, so it loads
  the Low set. That quirk is kept.
- Ships switched off, because it yaps constantly.
