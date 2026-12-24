# GIF maker (hc-halo-gif-maker)

HaloCord Yapfast's GIF maker on HaloCord: pictures you pick become one looping GIF.

- `/gifmaker 3` (any number from 2 to 10) asks for that many pictures one after another, joins them
  into a looping GIF, asks "Send a GIF of 3 pictures (480 by 270, 1.2 MB) here?" and sends it to
  the open chat as you, with the optional `text:`. Cancelling a picker or the question sends
  nothing. If you leave the chat (or switch account) while the GIF is made or uploaded, nothing is
  sent and the upload is thrown away.
- The first picture sets the size (shrunk to fit inside Max width by Max height, never grown); the rest are fitted inside it,
  centred on a clear background. PNG, JPEG, WebP and GIF pictures work (a GIF's first frame).
- HaloCord reads each picked file up to 25 MB.

## Why a command, not a button

Yapfast had a button by the message box that put the GIF into your message as a file waiting to be
sent. HaloCord has no way for a plugin to add a file to the message box, so the GIF is uploaded and
sent after asking. The missing hook: something like `ui.stage-file(name, bytes)` that adds a file to
the open message box. A command with a picker per picture stands in for a picker that takes
several files at once.

## Settings

| Setting | Default (GifMaker's) |
|---|---|
| Time on each picture | 0.5 seconds |
| Max width | 1024 |
| Max height | 576 |
| Ask before sending | on |

Ships off. The GIF making is plain `image` code in `src/making.rs`,
tested on the host (three pictures of different sizes and kinds, frame count, size, timing and
the clear sides).

## HaloCord builds and what is proven

Works on stock Sunbird. Loads on Sunbird 0.8.1 with Discord Phoenix
2.0.100825 on Linux with no plugin errors; ships off. One picture is made per step to stay under
HaloCord's 5 s plugin time limit. Not yet tried with a real send.
