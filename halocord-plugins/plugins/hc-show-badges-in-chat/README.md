# Show Badges In Chat

Shows a message author's Discord badges beside their name in chat. Ported from Equicord's ShowBadgesInChat.

This plugin is JavaScript, not Rust. Drawing beside a name in chat needs HaloCord's message header decorations, and only script plugins can use those today.

## Install

Copy `hc-show-badges-in-chat.js` into HaloCord's plugin folder (`%LOCALAPPDATA%\DiscordPhoenix\sunbird\plugins`) and start Discord.

## Use

Badges show by themselves. Hover one to see its name. Discord's own badges come from each person's public flags, read from messages as they arrive and load, and from HaloCord's cache. Donor and contributor badges come from Vencord's and Equicord's public badge lists, which are read whole every six hours. Nothing is sent to Discord.

The Nitro badge needs the person's Nitro type, which Discord only sends with their profile. It shows for people whose profile you opened since Discord started, the same as Equicord.

## Settings

| Setting | Default | What it does |
|---|---|---|
| Equicord donor badges | on | Show Equicord donor badges. |
| Equicord contributor badge | on | Show the Equicord contributor badge. |
| Vencord donor badges | on | Show Vencord donor badges. |
| Vencord contributor badge | on | Show the Vencord contributor badge. |
| Discord profile badges | on | HypeSquad, Discord Staff, Early Supporter, Bug Hunter and the rest. |
| Nitro badge | on | Nitro, Nitro Classic or Nitro Basic. |
| A place for each of the six | 0, 1, 4, 5, 6, 7 | Lower numbers come first after the name. |
| Colour the stand-in shapes | on | Colours the shape drawn where a badge's picture cannot be. |
| Badge corner roundness | 0 | How round each badge's corners are, in pixels. |

## What differs from Equicord

- Equicord kept its contributor lists inside the program. Here they are read from Equicord's badge server, so new contributors show too.
- Equicord had a drag-and-drop layout for its six badge sources. Here each has a place number, with the same defaults.
- HaloCord draws eight pictures beside a name at most.
- The stand-in colours and badge corner roundness are new here.
- HaloCord's settings screen has no reset button for a script plugin's settings yet. Removing the plugin and adding it again puts every setting back to its default.

## Tests

`node --test tests/script-plugins/` from the repo root runs the plugin against a stand-in host.
