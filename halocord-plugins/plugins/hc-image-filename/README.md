# Image Filename (hc-image-filename)

Vencord's ImageFilename on HaloCord: know a picture's file name without opening it.

- Under every message with a picture, the picture's file name is shown: uploads by
  their file name, link preview pictures and videos by the last piece of their link.
- Links from GIF sites (Tenor, Giphy, Imgur) always show the whole link, since they
  usually have no meaningful file name, as in the original.
- Only pictures get a line (png, jpg, jpeg, gif, webp, avif), and each name shows
  once per message.

## Why a line, not a tooltip

The original shows the name in a tooltip when you hover the picture. HaloCord has no
way for a plugin to put a tooltip on Discord's pictures, so the name is a line under
the message instead, always visible while the plugin is on. The missing fork hook:
an `image-hover-tooltip` on chat pictures.

## Settings

| Setting | Default (the original's) |
|---|---|
| Show the full link | off |
| Include link previews | on |

## HaloCord builds and what is proven

Builds against the current pin. Names are read from message events as they arrive
and from Discord's own cache for older messages, the same way Better Invites reads
invite codes. The naming rules are plain logic in `src/logic.rs` with host tests.
Not yet checked in a real chat.

## Tests

`rustc --edition 2024 --test plugins/hc-image-filename/src/logic.rs --crate-name hc_image_filename --out-dir target/logic && target/logic/hc_image_filename`
