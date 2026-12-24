# Invite Defaults (hc-halo-invite-defaults)

InviteDefaults for Discord Phoenix. When Discord's invite dialog makes its first link, the plugin
changes the request so the link never expires and has no use limit, or lasts as long and works as
often as the two settings say. Only requests that carry Discord's first-link values (seven days)
change; a request it can't read is left alone. Ships off.

## HaloCord builds and what is proven

Works on stock Sunbird. Loads and runs on Sunbird 0.8.1 with Discord Phoenix
2.0.100825 on Linux with no plugin errors. Not yet seen on a real invite.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-invite-defaults/src/logic.rs --crate-name hc_halo_invite_defaults --out-dir target/logic && target/logic/hc_halo_invite_defaults`
