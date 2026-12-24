# More User Tags (hc-halo-more-user-tags)

HaloCord Yapfast's MoreUserTags on HaloCord. In the open server, a tag after a member's name on
messages and in the member list for what they may do there: Owner, Admin, Staff (runs the server,
its channels or roles), Mod (deletes messages, kicks or bans), VC Mod (moves or mutes people in
calls) or Chat Mod (times people out), the first that fits. Each tag's text is a setting. Roles come
from what Discord already keeps. Use it in place of Staff Tag, not beside it. Ships off.

`current_place()` names no server on desktop HaloCord (its `Platform::here` fills only the
channel), so the plugin finds the open server from the channel's row in Phoenix's cache (its key is
`<server id, 20 digits>:<channel id, 20 digits>`).

## HaloCord builds and what is proven

Works on stock Sunbird. Loads on Sunbird 0.8.1 with Discord Phoenix 2.0.100825 on
Linux with no plugin errors. Not yet checked by a person; it shares Staff Tag's server lookup,
which is proven.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-more-user-tags/src/logic.rs --crate-name hc_halo_more_user_tags --out-dir target/logic && target/logic/hc_halo_more_user_tags`
