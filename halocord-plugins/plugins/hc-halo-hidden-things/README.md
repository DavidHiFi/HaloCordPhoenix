# Show Hidden Things (hc-halo-hidden-things)

ShowHiddenThings, ShowHiddenChannels and ShowResourceChannels for Discord Phoenix. Ships off.

- "Invites paused" in a server's tooltip while its invites are paused.
- A **Hidden channels** row in a server's menu (and `/hiddenchannels`) opens a page of the channels
  Phoenix leaves out of the list: those you can't see, with who can (a setting) and their topics (a
  setting), and the Server Guide's resource channels. Phoenix's channel list takes no rows from
  plugins, so the channels are on a page.

Everything comes from Discord's own cache; nothing is asked of Discord.

`current_place()` names no server on desktop HaloCord (its `Platform::here` fills only the
channel), so the plugin finds the open server from the channel's row in Phoenix's cache (its key is
`<server id, 20 digits>:<channel id, 20 digits>`).

## HaloCord builds and what is proven

Works on stock Sunbird. Loads on Sunbird 0.8.1 with Discord Phoenix 2.0.100825 on
Linux with no plugin errors. Not yet checked by a person.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-hidden-things/src/logic.rs --crate-name hc_halo_hidden_things --out-dir target/logic && target/logic/hc_halo_hidden_things`
