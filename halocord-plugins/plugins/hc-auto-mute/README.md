# Auto Mute

Mutes you in voice after the silence timeout you set, and when someone who
is not your friend or a bot joins your voice channel. Ported from
TestCord's AutoMute by x2b, keeping its settings and its trust rule
(people already there when you join, or while you are unmuted, are
trusted).

Notes on the port:

- There is no speaking event for plugins, so your speaking state is read
  from Discord's voice participants every 2 seconds. The timeout still
  counts from when you last spoke.
- The original's quick controls sit in the audio device menu, which
  plugins cannot add rows to; use this plugin's settings page instead.
- A banner says why you were muted (the original shows a toast).

Ships switched off, because it mutes your mic for you.
