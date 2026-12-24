# HaloBridge (hc-halo-bridge)

Lets desktop tools drive Discord Phoenix the way HaloCord's HaloBridge let them drive HaloCord: a
`halocord` command, a status bar's mic, global mute and deafen keys, a voice overlay and a Stream
Deck page. It is the HaloCord half. The desktop half is a small helper on the same computer that
serves HaloBridge's socket to those tools and hands this plugin the actions; it is part of a
Linux desktop setup and is not in this repo yet. "The helper's side" below is what a helper
has to do.

## How it works

1. It follows the call from the gateway (`READY`, `READY_SUPPLEMENTAL`, `GUILD_CREATE`,
   `VOICE_STATE_UPDATE`, `PASSIVE_UPDATE_V2`, `CALL_CREATE`, `CALL_DELETE`) and your presence from
   `SESSIONS_REPLACE`. Your own mute, deafen and call come from Phoenix's `voice_state` command,
   read at start and again after each of your own voice states, since one can come from your
   phone. In a call, `voice_participants` says who is talking and fills in people who joined
   before the plugin started. Channel, server and people's names come from Phoenix's cache.
   Go Live streams come from `STREAM_CREATE`, `STREAM_UPDATE` and `STREAM_DELETE` (0.2.0): your
   own stream's `viewer_ids` are who watches you (the overlay's "LIVE · N watching", the bar's
   LIVE tag, the deck's Viewers key), and a stream of someone else's that this client joined is
   one you watch (the bar's watching tag). A Discord build without those events only loses these
   two lists; the plugin says so once in the HaloCord console.
2. It pairs with the helper on `127.0.0.1` (port 47836): the helper has to echo a challenge the
   plugin left in its own storage file, which only you can read, and sign every answer with the
   token it gave at pairing, so nothing else on that port can hand it actions. It asks the helper
   for actions one long request at a time. It runs each with Phoenix's own commands (`toggle_self_mute`, `toggle_self_deaf`,
   `leave_voice`, `start_stream`, `stop_stream`, `watch_stream`, `join_voice`,
   `set_main_window_visible`, `select_home`, `list_unread_channels`, `ack_guilds`) or, for presence,
   Discord's settings endpoint through the client.
3. It sends the helper the call and your voice state a quarter second after a change, and every
   5 s otherwise, so the desktop knows Discord is still there.

It is Rust: the Rust interface has everything it needs (gateway events, commands, the cache, local
HTTP). Nothing leaves the computer except what Discord itself is asked to do.

## Settings

All on the plugin's page under **User Settings > HaloCord Settings > Plugins**:

| Setting | Default | What it does |
|---|---|---|
| Helper port | 47836 | Where the desktop helper listens on this computer. |
| Wait per request (ms) | 10000 | How long one request waits for a desktop action. Under 14000. |
| Retry after a failed request (ms) | 3000 | Pause while the helper is not running. |
| Heartbeat (ms) | 5000 | How often the state goes out when nothing changed. |
| Show who is speaking | on | In a call, reads who is talking for the voice overlay. |
| Speaking check (ms) | 300 | How often, in a call, who is talking is read again. |
| Log every action | off | Writes each action and its result to the HaloCord console. |

## Not in Phoenix yet

- **Your stream's health and what it shares**: needs a hook on Phoenix's Go Live session (encoder
  stats, the source). Who watches it comes from the gateway since 0.2.0.
- **What you can do with the streams you watch** (unwatch, stream volume, layout, full screen, a
  frame grab, pop out): Phoenix's call stage is not in its command list beyond `watch_stream`.
- **Clips and recording**: Phoenix has none.

## The helper's side

- The plugin speaks HTTP to `127.0.0.1:<Helper port>` and nothing else. It asks for work one long
  request at a time (`GET /sunbird/next`), sends the voice state when it changes and every 5 s
  (`POST /sunbird/state`), and answers each job (`POST /sunbird/result`).
- Pairing, both ways: the plugin leaves a fresh challenge in its own HaloCord storage file
  (`storage/hc-halo-bridge.json` in HaloCord's home, readable only by you) and asks
  `GET /sunbird/hello` (header `X-HaloCord-Sunbird: 1`). The helper should answer only a loopback
  connection that belongs to your own Phoenix process, echo the challenge, and hand over a key the
  plugin sends on every request (`X-HaloCord-Sunbird-Key`) and a token the plugin checks on every
  answer (`X-HaloCord-Sunbird-Token`). A program that takes the port can't echo the challenge or
  show the token, so the plugin acts on nothing it says.
- The helper should turn away requests carrying `Origin`, `Referer` or any `Sec-Fetch-*` header (a
  web page), a non-loopback `Host`, or a body over 1 MB.
- `GET /sunbird/last-run` belongs to HaloCalls, a crash-rejoin plugin that is not in this repo
  (`hc-voice-rejoin` covers rejoining); a helper without it is fine.

## HaloCord builds and what is proven

- Seen working on Sunbird 0.8.1 with Discord Phoenix 2.0.100825 on Linux, as the daily driver of a
  desktop's mic widget, mute and deafen keys and voice overlay: the call, people, speaking rings,
  mute and deafen (`toggle_self_mute`, `toggle_self_deaf`) and the "LIVE · N watching" count.
- Only `voice_state`, `voice_participants`, `get_local_presence`, `toggle_self_mute` and
  `toggle_self_deaf` run on any HaloCord. On stock HaloCord's one-poll command runner a command that
  starts a Discord task can panic Phoenix, so every other action (leave, stream, watch, show,
  friends, read all) runs only on a build that grants the `commands-in-runtime` capability tweak (its command runner runs commands inside Discord's runtime; HaloCord's version ending in `-halo` counts too) and otherwise answers why.
  `leave_voice`, `start_stream`, `stop_stream`, `watch_stream` and `join_voice` haven't been seen
  to answer from a plugin on Linux even there. On a build with #12, "Show" brings the window
  forward and opens your call's channel with `select_channel`; on stock HaloCord Show and Friends
  answer that they need #12, since opening the window from the tray is a command too.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-bridge/src/logic.rs --crate-name hc_halo_bridge --out-dir target/logic && target/logic/hc_halo_bridge`
