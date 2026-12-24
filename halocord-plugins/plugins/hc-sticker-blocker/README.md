# Sticker Blocker

Hides stickers you block. Ported from Equicord's StickerBlocker.

This plugin is JavaScript, not Rust. Hiding a sticker means changing a message before Discord draws it, in new messages and in loaded history, and only HaloCord's script plugins can do that today.

## Install

Copy `hc-sticker-blocker.js` into HaloCord's plugin folder (`%LOCALAPPDATA%\DiscordPhoenix\sunbird\plugins`) and start Discord.

## Use

Open the menu on a message with a sticker and pick Block Sticker. The sticker goes away in that message, in new messages and in history as it loads, and a line under the message says a sticker was blocked. Pick Unblock Sticker on the same message to bring it back.

A message with more than one sticker gets a numbered row for each one. Lottie stickers (Discord's own animated ones) cannot be blocked, the same as in Equicord.

## Settings

| Setting | Default | What it does |
|---|---|---|
| Show a placeholder | on | Shows a line where a blocked sticker was. |
| Placeholder text | Blocked sticker | What that line says. |
| Show the sticker's id and name | off | Adds a line like `Blocked Sticker. ID: 123, NAME: cat`. |
| Show an Unblock row | on | Adds Unblock Sticker to the menu of a message whose sticker was hidden. |
| Block row name | Block Sticker | What the block row says. |
| Unblock row name | Unblock Sticker | What the unblock row says. |
| Unblock every sticker | button | Empties the block list. |

The block list is kept in the plugin's own storage. Nothing is sent to Discord.

## What differs from Equicord

- Equicord showed a cat gif in place of a blocked sticker. Phoenix gives plugins no way to draw a picture in a message, so the gif setting is now the placeholder line, which is on by default the same way.
- Equicord's Unblock button sat where the sticker was. Here it is the Unblock Sticker row on the message menu.
- Equicord could also block from the sticker picker's right-click menu. Phoenix has no menu on picker items yet, so blocking is from a message only.
- Other messages already on screen with a sticker you just blocked keep showing it until the channel reloads.

## Tests

`node --test tests/script-plugins/` from the repo root runs the plugin against a stand-in host.
