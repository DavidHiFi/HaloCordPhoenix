# StreamEnhancer (hc-halo-stream)

StreamEnhancer from HaloCord Yapfast, on Phoenix. Linux on x86-64 only. Off until turned on: it runs its own
native library (`native/`), and HaloCord asks "Allow Native Code" the first time.

- **Stream Settings in the account panel** (on): the screen-share icon opens StreamEnhancer's settings.
- **Custom Stream Preview shortcut** appears in the account panel when you start sharing.
  It opens a small dialog with your saved picture path and preview switch. Save applies
  them to the next preview Phoenix sends. Cancel discards the draft. Paste a local file
  path into the dialog.
- **Custom stream preview** (off, and the picture's path is empty at first): Phoenix
  uploads a still of a Go Live with `POST /streams/{key}/preview`, JSON `{"thumbnail":
  "data:image/jpeg;base64,..."}`. The plugin puts your picture in its place, scaled to fit 1280
  by 720 and made a JPEG (quality 92 from a JPEG, 85 from anything else). Yapfast sent a JPEG as
  it was; here every picture is decoded and made again, because the decoder fills damaged JPEG
  data with grey instead of failing. The file is read at each upload (one bounded, non-blocking
  read of a regular file), so a changed picture is picked up. If it can't be read, or the upload
  isn't the shape above, the stream's own still goes and the log says why.
- **Raise Go Live's bit rate cap** (off) and **Most video bit rate** (50 Mbit/s at first): hooks the
  engine's video send bit rate limits and lifts the most a stream may take to the cap. Only
  streams Discord already gives more than its lower default (3.5 Mbit/s) are raised, never
  lowered; with the switch off the hook, once on, passes Discord's values through.
- **Lift the encoder's own limit too** (on): the video encoder is set up apart from the send
  stream's limits, with Discord's 9 Mbit/s unless the app set a most; while the cap is raised, a
  second hook lifts the encoder layer's most to the cap as well (same rule: only over 3.5 Mbit/s,
  never lowered).
- **Go Live frame rate** (Discord's own at first; 90, 120, 144, 165 or 240): when you pick 60 fps
  in Go Live's menu, the stream runs at this rate instead. The app hands the engine 60 in two
  places, the Go Live quality and the screen capture's options; two hooks rewrite a requested 60
  (only 60: 5, 15 and 30 stay as picked) before Discord's own code reads it. PipeWire is then
  offered that rate, and your screen gives at most its refresh rate.
- **Stream picture** (on): a "Stream picture" row on a person's right-click menu opens
  StreamEnhancer's Picture panel: brightness, contrast, saturation, hue, warmth and Enhance, with
  Reset. Each streamer's picture is kept in the plugin's storage and drawn while theirs is the one
  stream you watch; with two or more watched, Discord's own picture is drawn (see below why). Until
  the plugin knows every stream you watch (from HaloCord's start, or once you leave a call, since
  a stream already on screen when it started is named by no event), and while none is watched,
  only the streamer whose panel is open is drawn, while it is open. Phoenix draws Go Live,
  cameras and its own previews as NV12 surfaces on the GPU through a 4x4 YCbCr to RGB matrix
  its renderer copies, for each surface it draws, from fixed BT.601/709/2020 tables; the library
  hooks that copy's function in the app itself and folds the colour change into the matrix
  (each column `A·c`, the offsets column `A·c + b`), so nothing is read back and no shader
  changes. While a picture is drawn it applies to every NV12 video Phoenix draws (cameras and
  your own preview too): that function sees a surface's colour description, not whose frame it
  is, and the frame is a pooled DMA-BUF there, so two watched streams get none. A plain picture
  (sliders at their marks, Enhance off)   hooks nothing.

- **Camera check** (off): logs where your camera's 720p at 30 fps comes from. The library reads
  the fields the media engine works the camera's pixel budget out from (it never writes them),
  and the plugin logs what it saw, numbers only, each time your camera turns on or off in a call.
  It raises nothing: a hook that raises the camera waits on what this shows.

- **Stream video format** (Auto at first): which codec Go Live sends. Discord's voice server
  picks one video codec every member of a stream can play (and picks again when someone joins or
  leaves); the official apps send exactly that one, and a viewer's app drops video in any other.
  Phoenix's media engine also keeps its own pick from what it knows of each viewer's codecs, and
  while a stream has viewers its send codec plan tries that pick before the server's, so a
  viewer whose app can't play AV1 can be sent AV1 anyway and sees "failed to start stream".
  **Auto** runs the plan with that preference off, so it takes the server's codec when there is
  one (and Phoenix's own pick when there isn't); **Phoenix's own pick** leaves Phoenix as it is.
  Only on the checked media build (below); another build leaves Phoenix's own pick and logs why.

Why native code: a wasm plugin can't read files (HaloCord's `http` grant reaches `http(s)` only),
the bit rate limits live in the media engine's own code, and the picture matrix is built in the
app's own code.

## Building

```sh
plugins/hc-halo-stream/build-native.sh        # builds the library, writes native.sha256, saves the copy
cargo hcs build hc-halo-stream && cargo hcs install hc-halo-stream
cargo +stable test --release --manifest-path plugins/hc-halo-stream/native/Cargo.toml --target-dir target/native
rustc --edition 2024 --test plugins/hc-halo-stream/src/logic.rs --crate-name hc_halo_stream --out-dir target/logic
```

## The engine map (Phoenix 2.0.100825, `libdiscord_media_core.so`)

Phoenix runs the media engine inside its own process here (`voice engine mode: in_process
(not_enrolled)` in `libdiscord.log`). It can also run it in a `discord_media` child process
(`LIBDISCORD_MEDIA_MODE=oop`, or an experiment); there, no hook in Phoenix's process reaches it.

| What | Where | Notes |
|---|---|---|
| Video send bit rate limits | media+0x46965c0 | Writes `{least 16 kbit/s, start 600 kbit/s, most}`. Most: the app's value (state +0x47a4) scaled by a helper (media+0x5041ef9) under a ceiling of 10,000,000 it is handed, else Discord's default 9,000,000 over 720 lines or 30 fps and 3,500,000 below; then held under an optional cap (+0x2d20/+0x2d28). Found in the library file (never in its live code) by `mov edx,9000000; mov esi,3500000` (unique), with the prologue, the stores and the 720-line test checked, then mapped to its live address through `/proc/self/maps`. Hooked by the plugin. |
| Encoder rate config | media+0x469b820 | Builds the encoder's own `{min, start, max}` layer (a 0x20-byte box: min +0, start +8, max +0x10): max is the app's value (+0x47a4) or the same 9,000,000 / 3,500,000 default, with no 10 Mbit/s ceiling. It hands `Vec{cap, ptr, len}` of layers (pointer +8, length +0x10) to media+0x4ff8d59 through the GOT slot media+0x639e6d8, that slot's only user, which sums them into the encoder's rate allocation. **Hooked** (`native/src/encoder.rs`): found by the caller's `mov edx, 9000000; mov ebx, 3500000` (unique), its box, stores, vector move and call in order; the slot's target read from memory must start with the callee's prologue. The hook raises each layer's max to the cap before the original runs. |
| Bit rate adjuster | media+0x467e1f0 | Logs `publication max` and `receivers' sink wants max`. |
| Stream quality in the send state | +0x4790.. | `DesktopVideoQuality { width, height (+0x4794), framerate (+0x4798), min, target, max_bitrate (+0x47a4) }`, from the app. |
| Encoder frame rate | media+0x4696bd0 | `max(framerate, 1)`, held under an optional cap (+0x4690/+0x4698). |
| Screen capture frame rate offer | media+0x47b32f0 | The capture start copies its options (0x6c bytes from rdx) and offers PipeWire `max(requested, 60)` (`cmp eax, 61; push 60; pop rcx; cmovae ecx, eax`; log `Offering max_framerate N/1 (requested M fps)`); requested is options+0x68. **Hooked** (`native/src/framerate.rs`): a requested 60 becomes the frame rate set. |
| Go Live quality into the send state | media+0x4684c60 | The video settings handler (message in rsi) copies the message's `DesktopVideoQuality` (option tag +0xe0, quality +0xe4, frame rate +0xec) into the state at +0x4790. **Hooked**: a frame rate of 60 becomes the one set, so the encoder's frame rate, its rate setup and the limits all see it. |
| Surface matrix (the app, `discord-phoenix`) | app+0x12f1f1f0 | GPUI's NV12 surface uniform (`wgpu_renderer/discord_surfaces.rs` `SurfaceExtra`), called by the DMA-BUF draw and the uploaded-plane draw for each surface: copies one of six 4x4 matrices (BT.601, 709, 2020; limited and full range; a second set for 16-bit pictures) into the uniform's `ycbcr_to_rgb` (+0x00, column-major, offsets in the fourth column), which `fs_discord_surface` draws as `(M · vec4(y, cb, cr, 1)).rgb`. Takes rdi (the uniform), rsi, rdx (the colour description), rcx, r8, r9, two stack slots and xmm0. **Hooked** (`native/src/picture.rs`): found by its table copy (unique), its prologue, one read of each stack slot, its table choice and the BT.601 limited matrix the 8-bit tables start with; only on app build `d63169ef...` (`VERIFIED_APP_BUILDS`). |
| Record builder (the app) | app+0x112b57e9 | Builds a frame's nine-coefficient `ycbcr_to_rgb` record; reached only from Phoenix's GStreamer player for videos in chat (the "owned lane": vtable app+0x1807f478, thread `video-owned`), never from Go Live. Not hooked since 0.3.0. |
| Camera budget | media+0x4505920 | "camera layer respecced for the pixel budget": on the camera send state (rdi; runs when +0x2c70 is 2) the budget is +0x3e58 × +0x3e5c, held under the pixel count at +0x37bc while the limit at +0x37b8 is set (and +0x41a0 clear), or the capture's size (+0x37ec or +0x3a8c) when +0x41a0 is set or +0x41af is 0; the frame rate +0x3e60, under +0x37c0. The limit is set from a video send command (media+0x4506c14). **Hooked for reading only** by the camera check (`native/src/camera.rs`): found by its start and the budget's reads; only on the checked media build. |
| Camera size | media+0x58cbd70 (fit to a box, `video-capture/src/negotiate.rs:435`), media+0x58cbfb0 (format choice, `:609`) | The box and pixel count come from the app's `StreamParams { max_pixel_count, max_framerate }` (`SetLocalStreams`). |
| Send codec plan | media+0x467aaa0 | Runs after every codec, encode offer or viewer change on a connection (from the codecs handler, media+0x4684c60 and media+0x4657fb0); takes the connection state in rdi and three more register arguments, no stack or float ones. Tries the engine's own pick (state+0x5a90, set by media+0x4657fb0 from the viewers' codecs) first while state+0x5a86 is set, else the server's negotiated codec (op 4 / op 14) first; a codec counts only when it is in the app's encode offer, hasn't failed and has an encoder (media+0x467d550). state+0x5a86 is written only by media+0x4657fb0 and media+0x45c25f0, never inside the plan. **Hooked** by the stream video format (`native/src/codec.rs`): found by its prologue and first field reads (unique) and the flag's two tests (the only two in the library, both inside it); only on the checked media build (`CODEC_VERIFIED_BUILDS`). |

ShadowHook leaves every page it patched writable (`rwxp`), so after any hook the library's code
shows in `/proc/self/maps` as several pieces. A locator that scans only the first `r-xp` piece, or
stops a segment at the first split, misses whatever lies past a hooked page; one that scans the
writable pieces races other plugins' hooks. Reading the file avoids both.

The camera above 720p30 has no raising hook yet: the app's `StreamParams` (pixel budget, frame
rate) reach the video settings handler as a list (message+0x80/+0x88/+0x90, 0x38-byte entries),
but there it only picks the sending stream and is dropped. The camera layer's budget is worked
out in media+0x4505920 (above); which of its inputs carries the 720p30, and whether the capture
itself is bigger than that, needs the camera check's read with a camera on. The 921,600 pixels at
30 fps written inline in media+0x4572680 and media+0x457c190 are the self preview's limits, not
the sent camera's.

Function bounds come from the library's `.eh_frame_hdr`: each hooked function must be the one
holding its landmarks, and the layers' GOT slot must point at a function's start.

## HaloCord builds and what is proven

- Needs HaloCord's `native` grant (HaloCord asks "Allow Native Code" once); no loader patch.
- The locator holds three short instruction signatures from Phoenix's code (10 to 14 bytes each:
  the two default rates, the function's prologue and its three stores), as HaloCord's own
  `crates/sigs` locators do. Nothing larger from Phoenix is in the repo; its unit tests use a
  made-up function built from those signatures.
  `native.sha256` pins the library: run `build-native.sh` on your machine, then rebuild the plugin.
- The locator finds the bit rate limits in Phoenix 2.0.100825's `libdiscord_media_core.so`
  (`native/tests/locate_real.rs`, which reads `HC_MEDIA_CORE` or Phoenix's install under
  `~/.local/opt` and skips when there is none).
- Loads on Sunbird 0.8.1 on Linux with no plugin errors; ships off. Not yet tried in a real Go
  Live: neither the custom preview nor the raised cap has been watched by a viewer.
- The encoder and frame rate locators find their places in 2.0.100825's library
  (`native/tests/video_real.rs`: the layers call at media+0x469ba29 through slot media+0x639e6d8
  to media+0x4ff8d59; the handler at media+0x4684c60 with the frame rate at message+0xec; the
  capture start at media+0x47b32f0 with the requested rate at options+0x68). None of the three has
  run in a Go Live yet.
- The shapes find these places; what they mean (the box still in rbx where the vector takes it,
  the quality's third word being the encoder's frame rate, each landmark inside its function) was
  read instruction by instruction in one build, so the encoder ceiling and frame rate hooks only
  hook that media library (GNU build id `ee5a57d0e8bb74d0e193fe72a2bc7c34473eaea6`, Phoenix
  2.0.100825, `VERIFIED_BUILDS` in `native/src/lib.rs`). Another build logs "is not one this
  library was checked against" and leaves them off until checked the same way
  (`native/tests/video_real.rs` prints its build id and what the locators find) and added. The
  bit rate cap's own hook is not gated.
- The send codec plan's locator finds media+0x467aaa0 in 2.0.100825's library
  (`native/tests/codec_real.rs`), and on HaloCord the plugin logs "hooked the send codec plan".
  Seen in Phoenix's own log before the fix: the server negotiated H.265 for a Go Live (op 14)
  and 0.24 s later the engine built its send core as AV1. A viewer who can't play AV1 watching
  the stream switch to H.265 with this on is not yet seen.
- The picture locator finds the surface uniform function at app+0x12f1f1f0 in 2.0.100825's app
  (`native/tests/picture_real.rs`). Until 0.3.0 it hooked the record builder at app+0x112b57e9,
  which Go Live never reaches. A watched stream's picture changing on screen is not yet seen.
- The camera check's locator finds the respec at media+0x4505920 in 2.0.100825's library
  (`native/tests/camera_real.rs`). It has not seen a camera yet.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-stream/src/logic.rs --crate-name hc_halo_stream --out-dir target/logic && target/logic/hc_halo_stream`
