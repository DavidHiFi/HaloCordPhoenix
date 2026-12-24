# IRC Colors

Gives every person their own colour, worked out from their id the way IRC clients do. Ported from Vencord's IrcColors, and each person gets the same colour Vencord gives them.

This plugin is JavaScript, not Rust. The colour comes from a 64-bit hash, which the script works out with JavaScript's big numbers, and its colour settings redraw without a reload.

## Install

Copy `hc-irc-colors.js` into HaloCord's plugin folder (`%LOCALAPPDATA%\DiscordPhoenix\sunbird\plugins`) and start Discord.

## Use

Turn it on. Each name in chat gets a dot in that person's colour after it, and so does each name in the member list and the DM list. Pick "Name and message text" to colour the whole message instead.

## Settings

| Setting | Default | What it does |
|---|---|---|
| How the colour shows | Dot after the name | A dot after each name, the name and message text in the person's colour, or both. |
| Lightness | 70 | 0 to 100. Raise it if the colours are too dark. |
| Saturation | 100 | 0 to 100. Vencord always used 100. |
| Apply colour only in DMs | off | Colours messages only in direct and group messages. The dots show everywhere. |
| Keep DM colours apart | on | In a DM, flips the other person's colour when it sits too close to yours. |
| Member list colours | on | A dot after each name in the member list and DM list. |
| Leave my own messages alone | off | Your own name and messages keep Discord's colours. |

## What differs from Vencord

Vencord swapped the colour Discord draws a name in. Phoenix gives plugins no way to recolour only the name: a plugin can colour the name and the message text together, or add a dot after the name. Both are here, with the dot as the default because it leaves the text readable.

Vencord's "only people without a role colour" switch is not ported. Telling which people have a coloured role needs their roles and the server's roles, which Phoenix often has not loaded when a message draws.

The member list shows a dot next to the role colour instead of replacing it.

Not tried in the live client yet.
