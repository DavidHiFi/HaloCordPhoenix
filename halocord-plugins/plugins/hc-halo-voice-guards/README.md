# Voice guards (hc-halo-voice-guards)

Three call guards from HaloCord Yapfast in one plugin. Ships switched off, and each part has its own
switch.

- **Voice state fix**: when the voice server keeps listing you muted or deafened (or not) for 2.5 s
  while you aren't, it sends your real state again with `set_self_mute_deaf`, at most every 15 s.
- **Auto camera off**: your camera goes off (`stop_camera`) when the server's owner, an admin or a
  moderator joins the voice channel you are filming in. People already there when the camera came on
  don't count, and you can leave people out by user id.
- **Fake detector**: a banner names someone in your call who is heard while their mute or deafen is
  on, which no honest client does. Phoenix draws no plugin marks in voice lists, so it is a banner,
  once per person per call.

Who is where comes from voice state events and the client's own voice store (`voice_state`,
`voice_participants`).

## HaloCord builds and what is proven

- Loads on Sunbird 0.8.1 with Discord Phoenix 2.0.100825 on Linux, with no plugin errors; ships off.
- The fixes use `set_self_mute_deaf` and `stop_camera`. On stock HaloCord's one-poll command runner
  neither has been seen to answer from a plugin on Linux, and a command that starts a Discord task
  there can panic Phoenix, so the plugin sends them only on
  a build that grants the `commands-in-runtime` capability tweak (its command runner runs commands inside Discord's runtime; HaloCord's version ending in `-halo` counts too);
  elsewhere it logs why and does nothing. The Fake detector only reads, and works everywhere.
- Not yet switched on in a real call.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-voice-guards/src/logic.rs --crate-name hc_halo_voice_guards --out-dir target/logic && target/logic/hc_halo_voice_guards`
