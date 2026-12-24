# PetPet (hc-petpet)

Vencord's PetPet on HaloCord: pat a picture and send the looping GIF.

- `/petpet` takes one picture to pat, the original's way:
  - `user:` a person, whose avatar is patted (their server avatar in the open server,
    unless `no-server-pfp:` is on),
  - `image:` a picture you attach,
  - `url:` a link to a picture.
- `delay:` is the milliseconds between frames (at least 20, default 20). `resolution:`
  is the GIF's size in pixels (default 128, from 16 to 512; bigger than the original's
  anything-goes is stopped at 512 so a huge GIF cannot freeze the making of it).
- The hand pictures are the original's, from VenPlugs' petpet repo on GitHub. They are
  fetched the first time you use `/petpet` and kept while Discord is open, so `/petpet`
  needs the internet the first time.
- The picture is squashed down as the hand comes down and rises again, over 10 frames,
  drawn from the first frame of animated pictures.

## Why it sends straight away

The original puts the GIF into your message box, ready for you to send with text or
edit first. HaloCord has no way for a plugin to add a file to the message box, so this
asks "Send a petpet GIF … here?" and sends it to the open chat as you. The missing
hook: something like `ui.stage-file(name, bytes)`.

## Settings

| Setting | Default |
|---|---|
| Ask before sending | on |

Ships off.

## HaloCord builds and what is proven

Builds against the current pin, with the `image` crate doing the picture work in
`src/making.rs` (host tests make a ten-frame GIF from generated pictures and check
what it refuses). The hand-picture fetch, avatar fetch and send follow the same
routes as GIF Maker and Voice Messages. Not yet tried with a real send.

## Tests

`rustc --edition 2024 --test plugins/hc-petpet/src/logic.rs --crate-name hc_petpet --out-dir target/logic && target/logic/hc_petpet`
