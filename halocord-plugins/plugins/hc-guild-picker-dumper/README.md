# Guild Picker Dumper

Adds Download Emojis and Download Stickers to a server's right-click menu.
Each downloads everything the server holds and offers one zip file to save.
Ported from Equicord's GuildPickerDumper by Cortex, Samwich, Synth and
thororen, keeping its file names, sizes, APNG-to-GIF sticker fallback and
zip layout (stored uncompressed here, which suits pictures).

Notes on the port:

- Pictures come from Discord's own CDN addresses instead of the media
  proxy the original builds.
- Pictures that fail to download are skipped and counted in the note
  afterwards; the save dialog still decides where the zip lands.

Ships switched off.
