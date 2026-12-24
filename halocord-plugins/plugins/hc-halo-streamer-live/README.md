# Streamer Mode on Go Live (hc-halo-streamer-live)

Vencord's StreamerModeOnStream idea: Discord's Streamer Mode turns on when you go live and off when
you stop. Phoenix's own "enable if OBS is running" only covers OBS.

## How it works

- Your Go Live: your own `VOICE_STATE_UPDATE` (`self_stream`, and leaving voice ends it). Switched
  on mid-stream, it reads Phoenix's `voice_state` (`streaming`) once.
- It holds HaloCord's `streamer-mode` switch (`tweaks.take`) while you're live and lets go when you
  stop, so Streamer Mode goes back to your own setting.
- Stock HaloCord has no such switch yet: it answers `not-found-in-this-build`, and the plugin says
  once that it needs a newer HaloCord build (a note and a console line) and asks again at your next
  Go Live, never failing or crashing. It works without changes once a HaloCord build adds a
  `streamer-mode` tweak; if Streamer Mode is exposed another way, `apply` in `src/lib.rs` is the
  one place to change.

## Settings

| Setting | Default | What it does |
|---|---|---|
| Streamer Mode while you're live | on | The plugin itself ships off. |
| Say when it changes | on | A short note when it turns on and off. |

## Tests

`rustc --edition 2024 --test plugins/hc-halo-streamer-live/src/logic.rs --crate-name hc_halo_streamer_live --out-dir target/logic && target/logic/hc_halo_streamer_live`

## What is proven

Loads on Sunbird 0.8.1 with Discord Phoenix 2.0.100825 on Linux with no plugin errors; ships off.
No HaloCord build here has the `streamer-mode` tweak yet, so Streamer Mode has not been seen to
switch; only the "needs a newer HaloCord" path has run.
