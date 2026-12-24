# Music Link (hc-halo-music-link)

HaloCord’s /musiclink. `/musiclink <link>` takes a song shared from one music
service, asks song.link for it and posts the song.link page with a line for each music service it
is on, in the order and choice the "Services" setting gives ("Country" picks song.link's store
region). Song Link (`hc-song-link`) opens a shared song; this one shares it.

song.link's public API answers 401 now, so it reads the JSON song.link's page carries for the song.

## HaloCord builds and what is proven

Works on stock Sunbird. Loads and runs on Sunbird 0.8.1 with Discord Phoenix
2.0.100825 on Linux with no plugin errors. Not yet used to send a message.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-music-link/src/logic.rs --crate-name hc_halo_music_link --out-dir target/logic && target/logic/hc_halo_music_link`
