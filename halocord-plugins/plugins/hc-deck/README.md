# HaloCord Deck (HaloCord side)

The HaloCord half of the HaloCord Stream Deck keys. It runs inside Discord and does what the keys ask; the Stream Deck half lives in [`streamdeck/`](../../streamdeck/README.md).

This one plugin is JavaScript, not Rust. HaloCord's script plugins can send Discord's own voice commands and rewrite what the client sends to Discord's gateway, which the Rust plugin interface cannot do yet.

## How it works

1. The Stream Deck plugin serves a small bridge on `127.0.0.1:47830`. It answers only this computer, only with the `X-HaloCord-Deck: 1` header, and turns away anything a web page sends.
2. This plugin asks the bridge for key presses, one long request at a time, runs each one with Discord's own commands, and sends back the voice state the keys draw.
3. Fake mute, fake deafen and fake camera change only the voice state Discord sends out (gateway op 4). Other people see the fake; your client keeps the real state.
4. Cut mic really mutes you, while others still see you unmuted.
5. Fake game adds a game to your presence (gateway op 3). It shows the next time Discord sends your presence.
6. Fake stream shows N/A: Phoenix gives plugins no way to announce a stream without really sharing a screen.

## Fake mute and fake deafen with Fake Voice

When the Fake Voice plugin (`hc-fake-voice` 0.4.3 or newer) is on, it owns fake mute and fake deafen, so the keys and the Fake Voice buttons always agree:

- A fake mute or fake deafen key press rides on the next voice state Discord sends, as a marker Fake Voice reads and removes before the frame leaves. Fake Voice switches its own setting, so its buttons light up too.
- Fake Voice marks your own voice state echo with its switches, and the keys copy them. A press on the Fake Voice buttons reaches the keys the same way.
- While linked, this plugin no longer forces mute or deafen itself; Fake Voice does. Fake camera, cut mic and fake game work as before.
- If your own voice state comes back without Fake Voice's mark (it was turned off or removed), the keys unlink and go back to faking on their own.

Limits: outside a call a key press waits for the next join to reach Fake Voice, and the keys see a Fake Voice button press on the next voice state Discord sends for you.

At start it asks Discord for its list of commands and hands the bridge a copy, so a key whose command is missing shows N/A with the reason.

## Install

Copy `hc-deck.js` into HaloCord's plugin folder (`%LOCALAPPDATA%\DiscordPhoenix\sunbird\plugins`) and start Discord. `streamdeck/install.ps1` does this for you.

## Settings

All are on the plugin's page under **User Settings > HaloCord Settings > Plugins**, each with a default:

| Setting | Default | What it does |
|---|---|---|
| Bridge port | 47830 | Where the Stream Deck plugin listens. |
| Bridge header | `X-HaloCord-Deck: 1` | Header the bridge needs on every request. |
| Wait per request | 10000 ms | How long one request waits for a press. |
| Retry after a failed request | 3000 ms | Pause when the Stream Deck is closed. |
| State check | 250 ms | How often a changed voice state reaches the keys. |
| Resend wait | 600 ms | Wait for Discord to resend the voice state after a fake switch. |
| Resend by toggling mute | on | If Discord does not resend, toggle mute twice so it does. |
| Fake keys switch fake voice on | on | A fake key pressed while fake voice is off turns it on. |
| Fake game name | Minecraft | What others see you playing. |
| Screen order | auto | Or four screen numbers for slots 1 to 4, like `2,1,3,4`. |
| Log every press | off | Writes each press to the HaloCord console. |
