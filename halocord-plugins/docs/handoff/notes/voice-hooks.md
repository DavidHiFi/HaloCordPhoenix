# Voice hooks and voice plugins (2026-12-11)

Progress file for the voice helper. Fork branch `hooks-voice` (worktree `D:\Agent Work\sunbird-swarm\hooks-voice`),
plugin branch `feat/voice-plugins` (worktree `D:\Agent Work\sunbird-swarm\voice-plugins`).

## What the live client gives us (probed read-only on Discord 2.0.100825, debug shell)

- `voice_state {}`: call_state, channel_id, connected, guild_id, muted, self_mute, self_deaf, self_video, streaming, ping_ms, noise_suppression.
- `voice_participants {channel_id}`: list of `{user_id, speaking, muted, deafened, video, streaming}`. Speaking flips live (50 ms sampling).
- `local_volume / local_mute / local_video_disabled {user_id}`: 100 / false / false. Setters take `user_id` as a snowflake.
- `voice_input_level {}`: null until `set_voice_level_monitor {enabled:true}`, then `{db, speaking, transmitting}` fresh every 50 ms (2 ms worst call). Own mic level.
- `voice_media_stats {}`: about 107 KB of JSON, 11 to 17 ms per call. `audio_recv` group `ar:<ssrc>` per person (title = name, subtitle has the user id), metric `.level` in dB (-100 = silent). The stream connection (`guild:<g>:<c>:<user>`) has its own `audio_recv`, so stream audio levels exist too. These update about once a second only.
- Levels are mono. Discord exposes no left and right level anywhere we can read.
- `voice_output_volume`, `voice_input_volume` (100), `stream_attenuation {enabled, strength, supported}`, `voice_attenuation {percent, when_others_speak, when_self_speaks}`.
- `call_state` is null for a server voice channel.
- Known working from the stream deck: toggle_self_mute, toggle_self_deaf, start_camera, stop_camera, leave_voice, set_ptt_active.
- `join_voice` failed earlier on code 101368 (hooks-b). Retried through the hook path; see below.

## Design

- New grant `voice` (permission "Voice"), WIT interface `voice` plus export `voice-handler`.
- Calls: state, participants, local volume / mute / video get and set, solo (local mute everyone else and remember who to restore), join, leave, move, self mute, self deafen, camera off.
- Levels: `watch-levels(tag, fps)` returns a handle. One runtime background thread samples while any handle lives: own mic from `voice_input_level` (monitor switched on while watched, put back after), others from the participants speaking flags plus `voice_media_stats` dB (refreshed by Discord about once a second), stream audio from the stream connection. It calls `voice-handler.on-levels(tag, levels)`. Never on the UI thread, never inside a gateway hook.
- Level record: user, db, right-db (always none today: mono only), speaking, stream, self.

## Status

- [ ] fork hooks written
- [ ] fork tests and clippy (gated)
- [ ] fork PR
- [ ] plugins ported
- [ ] plugin checks (gated)
- [ ] plugin PR
