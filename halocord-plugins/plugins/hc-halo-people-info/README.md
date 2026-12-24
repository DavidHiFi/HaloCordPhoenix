# People Info (hc-halo-people-info)

HaloCord Yapfast's LastActive and ModView on HaloCord. Ships off.

- **Find their last message** (its switch starts off) in a person's menu searches the open server
  or chat for what they wrote last and offers to open it.
- **Mod View** opens a page of what a server knows about a member: when they made their account and
  joined, their roles, a running timeout, their member flags and, if "Count their messages" is on,
  how many messages they have there.

Both only read: nothing is changed on Discord. `hc-last-active` already does the first part (with
the fork's `navigate`), so that part starts off here; it is kept for HaloCord builds without
`navigate`. Mod View is new.

`current_place()` names no server on desktop HaloCord (its `Platform::here` fills only the
channel), so the plugin finds the open server from the channel's row in Phoenix's cache (its key is
`<server id, 20 digits>:<channel id, 20 digits>`).

## HaloCord builds and what is proven

Works on stock Sunbird. Loads on Sunbird 0.8.1 with Discord Phoenix
2.0.100825 on Linux with no plugin errors. Not yet checked by a person.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-people-info/src/logic.rs --crate-name hc_halo_people_info --out-dir target/logic && target/logic/hc_halo_people_info`
