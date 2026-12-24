# Server Profiles Toolbox (hc-halo-server-profiles-toolbox)

ServerProfilesToolbox for Discord Phoenix. A row in a server's right-click menu copies your server
profile there (nickname, pronouns, bio and, with "Copy pictures too", the avatar and banner) as the
same JSON HaloCord put on the clipboard, pastes a copied one into this server, or resets it. Paste
and Reset ask first, since they change your profile. Ships off.

The editor buttons HaloCord drew inside the profile editor are not ported: HaloCord has no slot there.

## HaloCord builds and what is proven

Works on stock Sunbird. Loads on Sunbird 0.8.1 with Discord
Phoenix 2.0.100825 on Linux with no plugin errors. Not yet used by a person.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-server-profiles-toolbox/src/logic.rs --crate-name hc_halo_server_profiles_toolbox --out-dir target/logic && target/logic/hc_halo_server_profiles_toolbox`
