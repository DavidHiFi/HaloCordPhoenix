# Clips (hc-halo-clips)

HaloCord Yapfast's Clips buttons, for Discord Phoenix. Phoenix's own clip recorder is
Windows-only, so the recording itself is done on the desktop, by HaloBridge's desktop helper
(the same helper `hc-halo-bridge` talks to). The helper keeps the last 30 seconds of your Go Live
stream while you are live, or of the stream you watch while you watch one, and this plugin gives
it buttons inside Discord:

- **Clip** (in the account row): saves the last 30 seconds. A toast says "Clip saved: NAME (30 s,
  31 MB)" once the new file is in the clips folder ("Couldn't confirm the clip was saved" when none
  came in the helper's own time), or why nothing was saved ("Clip not saved: disk low", "Nothing
  to clip: you're not in a call", "Nothing to clip: you're not live or watching a stream"). When
  the helper kept no replay (the GPU was busy, or Go Live began before the helper), it records the
  next 30 seconds instead, as Yapfast did, and the toast says so.
- **Record** beside it: starts a recording of the same stream. While one runs (started here or
  from the desktop) it shows a stop square in the accent colour and only stops it; a toast names
  the saved file.
- **`/clip`** in any message box: the same as Clip. `/clip record` and `/clip stop` start and stop
  a recording. It sends nothing to the chat; the answer is a toast.

The buttons show in a call, and while a recording runs (so it can be stopped after the call);
"Show the buttons: Always" keeps them up. The plugin's settings page also has "Clip now" and
"Record or stop now".

## Stock HaloCord and the desktop helper

- **On stock HaloCord alone** the plugin loads: the buttons, `/clip` and the settings are there. It
  uses the `http` and `voice` grants, a user command and the `account-actions` slot, nothing else.
- **Everything a press does needs HaloBridge's desktop helper**, with its clips routes, on
  `127.0.0.1` at the "Helper port" (47836, the same as HaloBridge's). Without it every press says
  "HaloBridge's desktop helper isn't answering"; with the helper up but its recorder not running,
  "The desktop clips helper isn't running". The helper is part of a Linux desktop setup and is not
  in this repo; "The helper's side" below is what one has to answer.

## The helper's side

The plugin speaks HTTP to `127.0.0.1:<Helper port>` and nothing else, with the headers
`X-HaloCord-Sunbird: 1` and `X-HaloCord-Sunbird-Plugin: hc-halo-clips`:

| Route | What the plugin wants back |
|---|---|
| `GET /sunbird/clips` | `recording`: whether a recording runs. |
| `GET /sunbird/clips?saved=clip` or `?saved=recording` | `saved`: the newest finished file of that kind in the clips folder (`kind`, `name`, `ageMs`, `megabytes`, `seconds`). |
| `POST /sunbird/clips/clip` | `result`: `saving`, or `recording-next` (no replay kept; `seconds` it records), or a reason nothing happened (`not-in-call`, `not-live`, `not-watching`, `disk-low`, `busy`, `failed`, `no-picture`, `unsupported`), with an optional `why`. |
| `POST /sunbird/clips/record` | `result`: `recording` (and `whose`: `mine` or `watched`), or a reason as above. |
| `POST /sunbird/clips/record/stop` | `result`: `stopping` or `not-recording`. |

Pairing, as HaloBridge does it: at start the plugin leaves a fresh challenge in its own HaloCord
storage file (`storage/hc-halo-clips.json` in HaloCord's home, readable only by you). Every answer
has to carry that challenge as `proof` and the port asked as `port`; the plugin believes nothing
else, so another program on the port can't fake a saved clip. The helper should answer only your
own Phoenix process and turn away web pages, as in HaloBridge's README.

## What was seen working

On Linux (HaloCord with Discord Phoenix 2.0.100825): the plugin loads with no error, and the
helper's replay buffer runs. A clip saved through the buttons or `/clip` has not been seen yet,
nor a recording started and stopped from them.

## Checks

`rustc --edition 2024 --test plugins/hc-halo-clips/src/logic.rs --crate-name hc_halo_clips --out-dir target/logic`
then `target/logic/hc_halo_clips`: the toast for every answer of the helper, `/clip`'s words, the
saved file's time against the press, and when the buttons show.
