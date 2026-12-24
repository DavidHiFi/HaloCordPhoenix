# Preview Message

Shows how a message will look before you send it. Ported from Vencord's PreviewMessage.

This plugin is JavaScript, not Rust. HaloCord's script plugins can show a message only on this device and hold back a send, which the Rust plugin interface cannot do yet.

## Install

Copy `hc-preview-message.js` into HaloCord's plugin folder (`%LOCALAPPDATA%\DiscordPhoenix\sunbird\plugins`) and start Discord.

## Use

Press the eye in the message box, then send. The message shows up only to you and is not sent. The eye turns blue while preview mode is on. Or type `/preview` followed by the message.

## Settings

| Setting | Default | What it does |
|---|---|---|
| Eye button in the message box | on | Shows the button that turns preview mode on and off. |
| Preview one message at a time | on | Preview mode turns off after one preview, so the next send goes to Discord. |
| Shown as | Preview, only you can see this | The name the preview is shown under. |
| /preview command | on | Adds `/preview`. |

Nothing reaches Discord. Previews go away when the channel reloads.

## What differs from Vencord

Vencord's eye read the message box as you typed. Phoenix gives plugins no way to read the box until you send, so the eye turns on preview mode for the next send instead. Attachments are not previewed.
