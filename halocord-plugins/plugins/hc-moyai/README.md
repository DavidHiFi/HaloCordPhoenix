# Moyai

Boom. Plays the moyai sound when a moyai emoji is sent, reacted with, or
used as a voice effect. Ported from Equicord's Moyai by Megu and Nuckyz.

Notes on the port:

- HaloCord plays WAV sounds, so the boom loads the WAV file from Equibored
  (the original's Normal quality loads an MP3, which no plugin can decode
  here, so there is no quality setting). Rapid booms from one message
  space out by 300 ms and each new boom cuts the last one off, where the
  original overlaps them.
- There is no window-focus read for plugins, so there is no "Even when
  unfocused" setting; the boom plays either way, which is also the
  original's default.
- For reactions, the reacting person's bot check reads their profile once
  and keeps it.

Ships switched off.
