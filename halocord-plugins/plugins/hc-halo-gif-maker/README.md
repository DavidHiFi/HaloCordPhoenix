# GIF maker (hc-halo-gif-maker)

Equicord's GifMaker on HaloCord, with a command that joins pictures into one looping GIF.

- **Make GIF** on a message with a picture, a GIF or a Tenor or Giphy link opens the editor. Choose
  no caption, a caption above the picture (with its words, any Google font and a size from 10 to
  100) or a speech bubble (with where its tip points and how wide its base is), and a width and
  height from 32 to 1024. **Export** saves `export.gif`; **Send** posts it to the chat the editor
  was opened in. The last choices are kept. Closing the window stops a GIF being made.

- `/gifmaker 3` (any number from 2 to 10) asks for that many pictures one after another, joins them
  into a looping GIF, asks "Send a GIF of 3 pictures (480 by 270, 1.2 MB) here?" and sends it to
  the open chat as you, with the optional `text:`. Cancelling a picker or the question sends
  nothing. If you leave the chat (or switch account) while the GIF is made or uploaded, nothing is
  sent and the upload is thrown away.
- The first picture sets the size (shrunk to fit inside Max width by Max height, never grown); the rest are fitted inside it,
  centred on a clear background. PNG, JPEG, WebP and GIF pictures work (a GIF's first frame).
- HaloCord reads each picked file up to 25 MB.

## What differs from GifMaker

- The caption and bubble are drawn when you press Export or Send. A plugin can only show pictures
  that have an address, so the preview is the picture itself at the chosen size.
- The bubble's tip is placed with two sliders, because pictures don't report where they are clicked.
- **Edit GIF** in the GIF picker has no place to go: HaloCord has no menu hook there. Use Make GIF
  on the message.
- Real videos (MP4, WebM) aren't read; Tenor and Giphy links use their GIF instead. The first 200
  frames are used.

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
| Ask before sending (`/gifmaker` only) | on |

Ships off. The GIF making is plain `image` code in `src/making.rs`,
tested on the host (three pictures of different sizes and kinds, frame count, size, timing and
the clear sides). Captions and the bubble are in `src/captions.rs`, with tests.

## HaloCord builds and what is proven

Works on stock Sunbird. Loads on Sunbird 0.8.1 with Discord Phoenix
2.0.100825 on Linux with no plugin errors; ships off. One picture is made per step to stay under
HaloCord's 5 s plugin time limit. The editor and
sending are not yet tried in a live chat.
