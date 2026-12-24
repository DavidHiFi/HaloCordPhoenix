# Open In App (hc-halo-open-in-app)

Vencord's OpenInApp idea: Spotify, TIDAL, Apple Music, Deezer and Steam links in a message open in
their desktop app, and `discord.com/channels` links open in HaloCord itself, never the browser.

## How it works

- Right-click a message with such a link: a row "Open in Spotify" (or TIDAL, Apple Music, Deezer,
  Steam, HaloCord) shows, only for the apps switched on and only when the message (its text, its
  link previews or a forwarded message) has that app's link. It opens the first one.
- HaloCord has no hook on Phoenix's own link clicks, so a plain click on a link still goes where
  Phoenix sends it; the menu row is the way in.
- The app links: `spotify:track:<id>`, `tidal://track/<id>`, `music://music.apple.com/...`,
  `deezer://www.deezer.com/track/<id>`, `steam://openurl/<the https link>`. A HaloCord build with
  loader patch #5 (being offered to HaloCord) lets plugins open `spotify:`, `music:`, `itms:`, `tidal:` and `deezer:` links, and
  opens `discord.com/channels/...` links with `select_channel` in Discord itself.
- A link this HaloCord refuses (Steam today: #5 has no `steam:` yet) opens its web page in the
  browser, with a note that it needs the newer HaloCord build.
- A Discord link opens only when its channel is a text channel, DM, group DM or announcement
  channel (`GET /channels/<id>`, types 0, 1, 3, 5): #5 runs `select_channel` on whatever the link
  names, and opening a voice or stage channel could join its call.
- The Discord row shows only on a build that grants the `app-links` and `commands-in-runtime`
  capability tweaks (or whose version ends in `-halo`); stock HaloCord would hand the link to the
  browser.

## Settings

The music apps start off: switch on the ones you have installed.

| Setting | Default | What it does |
|---|---|---|
| Spotify | off | Open in Spotify (switch on after installing Spotify). |
| TIDAL | off | Open in TIDAL. |
| Apple Music | off | Open in Apple Music (`music://`; Apple has no Linux app). |
| Deezer | off | Open in Deezer. |
| Steam | on | Open in Steam (store, community and help pages). |
| Discord links | on | Open in HaloCord for `discord.com/channels` links. |

## Tests

`rustc --edition 2024 --test plugins/hc-halo-open-in-app/src/logic.rs --crate-name hc_halo_open_in_app --out-dir target/logic && target/logic/hc_halo_open_in_app`

## HaloCord builds and what is proven

- On stock HaloCord the app links are refused by `open_url` and open their web page instead, with a
  note; only loader patch #5 lets them reach the app. Discord links need #5 too.
- Loads on Sunbird 0.8.1 with Discord Phoenix 2.0.100825 on Linux with no plugin errors; ships off.
  Not yet tried by a person: no row has been pressed.
