# Reveal All Spoilers

Uncovers every spoiler in a message at once, text and images. Ported from Vencord's RevealAllSpoilers.

This plugin is JavaScript, not Rust. HaloCord's script plugins can redraw a message on this device, which the Rust plugin interface cannot do yet.

## Install

Copy `hc-reveal-all-spoilers.js` into HaloCord's plugin folder (`%LOCALAPPDATA%\DiscordPhoenix\sunbird\plugins`) and start Discord.

## Use

Open a message's menu and pick Reveal Spoilers to uncover that message. Reveal Spoilers in Chat is available from any message in the chat and checks its newest 500 cached messages.

The desktop shortcuts start off. Ctrl-click a supported add-on's hidden spoiler to reveal the message's spoilers. For regular Discord messages, turn on the row shortcut and Ctrl-click anywhere on a message with spoilers. Add Shift to reveal spoilers in the chat. The modifier is Command on macOS.

## Settings

| Setting | Default | What it does |
|---|---|---|
| Menu row name | Reveal Spoilers | What the row on the message menu says. |
| Reveal images and files too | on | Also uncovers attachments marked as spoilers. |
| Reveal all spoilers automatically | off | Reveal spoilers as chat messages load, arrive or are edited. Reopen a chat already on screen. |
| Ctrl-click a spoiler to reveal more | on | Starts on hidden text spoilers drawn by supported add-ons. |
| Ctrl-click anywhere on a message with spoilers | off | Starts on the desktop message row, including regular Discord messages. |
| Double-click a message to reveal spoilers | off | Reveal that message's spoilers on desktop. |

Nothing is sent to Discord. Reloading the channel brings the spoilers back.

## What differs from Vencord

The Ctrl-click shortcuts require a HaloCord build with the new desktop click events. Regular Discord spoiler elements and attachments use the row shortcut. Automatic reveal covers chat messages. Spoilers in profiles and popouts are outside the message hooks.
