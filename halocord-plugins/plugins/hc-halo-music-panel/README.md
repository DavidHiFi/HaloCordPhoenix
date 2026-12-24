# Music Controls (hc-halo-music-panel)

HaloCord PanelLayout's music and ping monitor modules, as two panels above the account row:

- **Music Controls**: the song playing in a desktop music player, with its cover, artist and
  player, a progress bar that counts up every second, and Previous, Play/Pause and Next. The
  helper picks the player: a playing one before a paused one, and Spotify, TIDAL (`tidal-hifi`)
  and Strawberry before any other; "Other players too" (off) also lets it pick any other media
  player (a browser) while it plays. Hidden while nothing is playing or paused. The song and
  artist share one line and the player's name sits under the bar's end.
- **Ping and memory line**: one line, like "Ping 23 ms · 620 MB · up 9h 30m": the voice server's
  ping during a call, Discord's response time otherwise (`GET /gateway`, every 15 s), Discord's
  memory and how long it has run. Each part has its own switch, as in HaloCord; Refresh picks 1, 2
  or 5 seconds (HaloCord's choices, Normal).

Both panels keep their text to one line: HaloCord sizes a panel for its title and subtitle at the
default text size, so a second line is cut off when Discord's text is larger.

## Stock HaloCord and the desktop helper

- **On stock HaloCord alone** the plugin loads and the monitor row shows the ping (the voice
  server's through the fork's `voice` interface, Discord's response time otherwise). It uses the
  `http`, `discord_read` and `voice` grants and two user panels.
- **The music, Discord's memory and its uptime need HaloBridge's desktop helper** (the same helper
  `hc-halo-bridge` talks to) on `127.0.0.1` at the "Helper port" (47836, the same as
  HaloBridge's). HaloCord can't read the desktop's media players, so the helper does: on Linux it
  reads them over MPRIS and reads Discord's memory and uptime from the system. Without it the music
  panel stays hidden and the row shows only the ping. The helper is part of a Linux desktop setup
  and is not in this repo; "The helper's side" below is what one has to answer.

## The helper's side

The plugin speaks HTTP to `127.0.0.1:<Helper port>` and nothing else, with the headers
`X-HaloCord-Sunbird: 1` and `X-HaloCord-Sunbird-Plugin: hc-halo-music-panel`:

| Route | What the plugin wants back |
|---|---|
| `GET /sunbird/media` (`?others=1` with "Other players too") | `playing`: the player to show (`player`, its bus name; `name`; `title`; `artist`; `artUrl`; `length` and `position` in ms; `status`, `Playing` or `Paused`), or nothing. `discord`: `memoryMb` and `uptime` in seconds. |
| `POST /sunbird/media/previous`, `/play-pause`, `/next` | Presses that button on the player named in the body (`{"player": "<bus name>"}`). Any 200 will do. |

Pairing, as HaloBridge does it: at start the plugin leaves a fresh challenge in its own HaloCord
storage file (`storage/hc-halo-music-panel.json` in HaloCord's home, readable only by you). The
`GET` answer has to carry that challenge as `proof` and the port asked as `port`, or the plugin
shows nothing from it, so another program on the port can't put a song up. The helper should
answer only your own Phoenix process and turn away web pages, as in HaloBridge's README.

Covers that are local files (Strawberry's) can't be drawn by a panel, so those songs show without
one; `https` covers (Spotify's, TIDAL's) show. HaloCord's synced lyrics are not here.

## Next to David's plugins

`hc-spotify-controls` (Spotify only, through the Spotify account linked to Discord) and `hc-top-bar`
(clock, date, ping) cover parts of this on stock HaloCord. This one covers any local media player,
and adds Discord's memory and uptime; don't run it beside them.

## What was seen working

The plugin loads on HaloCord with Discord Phoenix 2.0.100825 on Linux. The music panel, its buttons
and the monitor row have not yet been seen working live.

## Checks

`rustc --edition 2024 --test plugins/hc-halo-music-panel/src/logic.rs --crate-name hc_halo_music_panel --out-dir target/logic`
then `target/logic/hc_halo_music_panel`: times, progress that moves on while a song plays and stops
at its end, the monitor's line, the port and refresh settings.
