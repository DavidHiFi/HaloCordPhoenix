# Ghost Ping (hc-halo-ghost-ping)

HaloCord's GhostPing on HaloCord: a banner (or a small note, a setting) when a message that pinged
you is deleted, with the start of what it said. It remembers recent pings from the gateway (how many
is a setting) so it can still name them after the delete. @everyone and @here pings count only when
that setting is on. Banners can stay up until you close them.

## HaloCord builds and what is proven

Works on stock Sunbird. Loads and runs on Sunbird 0.8.1 with Discord Phoenix
2.0.100825 on Linux with no plugin errors. Not yet seen to fire on a real deleted ping.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-ghost-ping/src/logic.rs --crate-name hc_halo_ghost_ping --out-dir target/logic && target/logic/hc_halo_ghost_ping`
