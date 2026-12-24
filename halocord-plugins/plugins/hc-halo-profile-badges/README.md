# Profile Badges (hc-halo-profile-badges)

HaloCord's profile popout extras on Phoenix: BetterJoinedDate, ShowConnections' icons on the
popout, UserVoiceShow's "In voice" and NewUserIndicator's badge. Desktop Phoenix draws no plugin
profile sections, so each one is a **profile badge** in the row under the name, with its words as
the badge's tooltip. They go after Discord's own badges, in this order:

| Badge | Picture | Tooltip | Setting (default) |
|---|---|---|---|
| In voice | 🔊 | "In voice: #channel", the voice channel they are in now | In voice (on) |
| New account | 🆕 | "New account: made 3 days ago", for accounts younger than "New for (days)" | New account (on), New for (days) (30) |
| Account created | 🗓️ | "Account created Apr 30, 2016 at 11:18 AM (2,473 days ago)", in the device's local time | Account created (on) |
| Connections | each service's logo | "GitHub: name ✓" (the tick when verified); pressing it opens the account's page where one can be found from the profile | Connections (on), Connection icons (logos) |

How it works: the plugin rewrites Discord's `GET /users/{id}/profile` answer, adding entries to its
`badges` list (`icon` as `phx_u_` plus the picture's address in hex, which Desktop HaloCord's badge
hook fetches). The date comes from the user id. Who is in which voice channel comes from the
gateway (`READY`, `GUILD_CREATE`, `GUILD_DELETE`, `VOICE_STATE_UPDATE`, `PASSIVE_UPDATE_V2`) and the
channel's name from Phoenix's cache (`stores.sql`); a plugin switched on after Discord started
knows only who moved since, until the next start.

Pictures: Twemoji 15.1 (CC-BY 4.0) from jsDelivr for the voice, new and created badges and the
globe on linked domains; Simple Icons' logos from `cdn.simpleicons.org`, drawn in Discord's light
text colour, for connections. "Connection icons: Site icons" uses each service's own site icon (a
PNG from Google's favicon service) instead; services Simple Icons has no logo for (Xbox, Amazon
Music) always use their site icon.

Connections show in Streamer Mode too (Discord's own profile hides them there): switch Connections
off while streaming if that matters.

## HaloCord builds and what is proven

Works on stock HaloCord: it uses only `intercept-responses`, gateway subscriptions and `stores.sql`.
It needs the `http` grant because the badges point Discord at picture and page addresses outside
Discord; without it HaloCord drops the rewrite. Profile badges are drawn by Desktop HaloCord's badge
hook (as `platform-indicators` does); phones draw them through the mobile sink.

Seen on Linux (Sunbird 0.8.1, Discord Phoenix 2.0.100825): loads with no plugin
error. Not yet seen drawn: the pictures, especially whether Phoenix draws the SVG logos (if they
show blank, pick "Site icons").

## Tests

`rustc --edition 2024 --test plugins/hc-halo-profile-badges/src/logic.rs --crate-name hc_halo_profile_badges --out-dir target/logic && target/logic/hc_halo_profile_badges`
(the date of Discord's documented example id, local time, the badges' words, connection logos and
pages, the badge JSON and where ours go in the list).
