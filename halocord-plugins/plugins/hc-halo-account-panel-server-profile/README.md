# Account Panel Server Profile (hc-halo-account-panel-server-profile)

AccountPanelServerProfile for Discord Phoenix. In a server where you set a nickname or a server
picture, a one-line panel above your account row shows them. Where you have no server profile it
shows nothing, as HaloCord did. The picture is a setting.

The **Profiles** button beside the account row provides **View Account Profile** and,
inside a server, **View Server Profile** and a switch that changes which appears first.
The account entry sends Discord its own account profile link. The server entry reads
the current server's nickname, pronouns and bio and opens a read-only dialog, even
with the optional nickname and picture panel hidden or no custom nickname or picture.
The optional panel also offers a direct shortcut to the server profile.

`current_place()` names no server on desktop HaloCord (its `Platform::here` fills only the
channel), so the plugin finds the open server from the channel's row in Phoenix's cache (its key is
`<server id, 20 digits>:<channel id, 20 digits>`).

## HaloCord builds and what is proven

On supported HaloCord desktop builds, right-click your account avatar to open Profiles. Left-click still belongs to Discord. The Profiles button remains available on older builds. Server details use a read-only dialog because the client has no public server-profile opener.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-account-panel-server-profile/src/logic.rs --crate-name hc_halo_account_panel_server_profile --out-dir target/logic && target/logic/hc_halo_account_panel_server_profile`
