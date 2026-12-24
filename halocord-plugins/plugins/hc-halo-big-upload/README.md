# Big file upload (hc-halo-big-upload)

HaloCord Yapfast's Big file upload on HaloCord: a file too big for Discord goes to Catbox or
Litterbox instead, and its link lands in your message box for you to send.

- `/bigupload` asks for a file, asks "Upload <file> (<size>) to Catbox?" (a setting), uploads it,
  and types the link into the message box (or copies it). Nothing is sent to Discord: you send the
  link yourself. If the chat on screen is no longer the one you ran it in, the link is copied
  instead, so it never lands in another chat's draft.
- Catbox keeps files for good (up to 200 MB). Litterbox keeps them for 1, 12, 24 or 72 hours (up to
  1 GB). Anyone with the link can download the file.

## Limits on HaloCord

- HaloCord reads a command's file only up to 25 MB, and waits 15 s for a web request, so today this
  covers files between Discord's limit and 25 MB on a fast enough connection.
- Yapfast caught a too-big file as you dropped or picked it in the message box. HaloCord has no hook
  there: it needs one that hands a plugin the files staged in the message box (their path or
  bytes) before Phoenix checks their size, and lets it take a file out. With it, and a streamed
  upload from a path, this could work as Yapfast's did.

## Settings

| Setting | Default |
|---|---|
| File host | Catbox |
| Litterbox keeps files for | 72 hours |
| Ask before uploading | on |
| Put the link in the message box | on (off copies it) |

Ships off.

## HaloCord builds and what is proven

Works on stock Sunbird. Loads on Sunbird 0.8.1 with Discord Phoenix 2.0.100825
on Linux with no plugin errors; ships off. Not yet tried with a real upload. Files are capped at 25
MB, the most HaloCord hands a command's file option.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-big-upload/src/logic.rs --crate-name hc_halo_big_upload --out-dir target/logic && target/logic/hc_halo_big_upload`
