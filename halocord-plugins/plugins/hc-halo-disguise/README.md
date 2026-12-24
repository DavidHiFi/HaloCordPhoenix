# Disguise and Fake Connections (hc-halo-disguise)

HaloCord Yapfast's Disguise and FakeConnections on HaloCord, both only for what you see. Ships off.

- **Disguise**: "Disguise as..." in someone's menu, yours too, gives them a name you choose, drawn
  after their own on their messages, in the member list and in your DMs. Phoenix lets plugins draw
  beside a name, not in its place, so the name shows as a label. "Remove disguise" takes it away.
  Kept in the plugin's storage.
- **Fake connections**: accounts you write show in the Connections of your own profile, as this
  client reads it. Nobody else sees them and nothing goes to Discord: only the answer Phoenix gets
  for your own profile is changed.

## HaloCord builds and what is proven

Works on stock Sunbird. Loads on Sunbird 0.8.1 with Discord Phoenix 2.0.100825 on Linux with no
plugin errors. Not yet checked by a person.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-disguise/src/logic.rs --crate-name hc_halo_disguise --out-dir target/logic && target/logic/hc_halo_disguise`
