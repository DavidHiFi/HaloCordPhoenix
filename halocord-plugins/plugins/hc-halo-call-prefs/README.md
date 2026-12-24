# Call preferences

Calls behave the way they did in HaloCord Yapfast. Ships switched off.

## What it does

- **Watch streams in your call** (on, as Yapfast's auto-watch): when someone in the call this
  client is in goes live, and for streams already live as you join, their stream opens, up to 4 a
  call (Yapfast's `MOST_WATCHED`). Each time someone goes live counts once, so a stream you close
  stays closed until they go live again. Before opening (or pointing out) a stream it reads
  `voice_state` again, so nothing opens just after you left; a failed open gives its slot back.
  Turned on mid-call, streams already live there are left alone (if the voice store can't say who
  is live, a stream first seen later counts as already live unless that person was seen first).
- **Always watch these people**: user ids, spaces or commas between them. Their streams open even
  with the switch above off. Empty by default.
- **Opening streams**: Discord's `watch_stream` goes through HaloCord's one-poll command runner,
  which can close Discord until loader patch #12 (commands inside Discord's runtime). "Only on Halo's own HaloCord build"
  (the default) sends it only on a build that grants the `commands-in-runtime` capability tweak (its command runner runs commands inside Discord's runtime; HaloCord's version ending in `-halo` counts too). Otherwise, and with "Never",
  a toast says "Watch NAME's stream: it's live in your call". There is no "always": a crash in
  the middle of a call is never acceptable. A stream waiting for one of the 4 slots gets one if an open
  fails.
- **Join calls with your mic on** (on) and **Join calls deafened** (off), as HaloCord Yapfast had them. Only
  this client's own joins count: after one of the account's voice events the plugin reads
  `voice_state` (this client's) and acts only when its channel changed. It reads the state again
  right before each toggle and uses only `toggle_self_mute` and `toggle_self_deaf` (known safe
  from plugins on Linux). Turning the plugin on mid-call does nothing to that call. It toggles
  only when this session's own join event was seen (READY names the session, so after turning
  the plugin on it works from Discord's next start) and your mute and deafen are still as that
  event showed; a press since, or between its toggles, stops it: your press wins.
- **Bring them into Discord**: a switch that copies "Saved in HaloCord Yapfast" (paste the per-person part of Yapfast's
  `layout.json` there) into Phoenix's per-person settings, after asking. See below.

## Where Phoenix keeps these, and what the carry-over writes

Per-person volumes, mutes, soundboard mutes and stream volumes live in Discord's **synced** user
settings (`PreloadedUserSettings.audio_context_settings`, cached in Phoenix's
`user_settings_proto` table): changing them changes them on your other devices too. The
carry-over writes only through Phoenix's own commands (`set_local_volume`, `set_local_mute`,
`set_local_video_disabled`), never the settings API, and its question says they sync. Cameras off
are device-local (`libdiscord.local_video_disabled`). There is no command for soundboard mutes:
the final box names the people to set by hand.

Phoenix's command list has names but no argument names, so the carry-over proves each step on
your own data before trusting it:

1. It reads the saved settings from the cache and asks `local_volume` about 3 people whose level
   is known (neither 0 nor 100), trying a few argument shapes. A shape counts when every answer
   matches the saved level in one unit (gain percent, gain, or slider position).
2. Each `set_local_volume` is read back, whether the command answered or not. A write that moved
   nothing lets the next shape be tried; one that moved something the wrong way is put back
   (only what moved is written) and stops the rest of that kind; both levels are read again, and
   if they aren't back the box names the person. A silent target must read exactly 0.
3. Stream levels use a read shape proved to answer with people's stream level and not their voice
   level; after each stream write the voice level is read too, and put back if it moved.
4. Mutes and cameras off only ever turn something on, each read back.
5. Every command checks before and after that the account that said yes is in front (HaloCord
   runs commands as the account in front; binding one to an account is patch #7). A switch stops
   it, and the box says the last change may have gone to the other account. Anyone whose level
   was being written when it stopped is named to check.

Levels are Yapfast's gain times 100, Discord's saved unit (100 as they come, 199.5 at the slider's
200%). Above 199.5 a level is capped here and left to the engine's call-voice boost.

Without patch #12 these commands may close Discord, and nothing on the standard build can stop a
call starting under one, so the carry-over runs only on a build that grants the `commands-in-runtime` capability tweak (its command runner runs commands inside Discord's runtime; HaloCord's version ending in `-halo` counts too); on other builds
it says so and does nothing.

## Not established

`local_volume`'s and the setters' argument names and units (proved at run time, above),
`watch_stream` from a plugin on Linux, and whether `voice_participants` lists streams already
live when you join. None has been tried by a person yet.

## HaloCord builds and what is proven

- Loads on Sunbird 0.8.1 with Discord Phoenix 2.0.100825 on Linux, with no plugin errors; ships off.
- Mic on and deafen on join use `toggle_self_mute` and `toggle_self_deaf`, which answer safely from
  plugins on stock HaloCord on Linux.
- Opening streams (`watch_stream`) and the carry-over (`set_local_volume`, `set_local_mute`,
  `set_local_video_disabled`) run only on a build that grants the `commands-in-runtime` capability tweak (its command runner runs commands inside Discord's runtime; HaloCord's version ending in `-halo` counts too). Elsewhere a toast points at the stream instead.
