# Show Roles In Chat

Shows a message author's highest server role on their messages, in the role's colour. Ported from Equicord's ShowRolesInChat.

This plugin is JavaScript, not Rust. It reads servers' roles and members from HaloCord's cache and draws text in message headers, and only script plugins can do both today.

## Install

Copy `hc-show-roles-in-chat.js` into HaloCord's plugin folder (`%LOCALAPPDATA%\DiscordPhoenix\sunbird\plugins`) and start Discord.

## Use

The role shows by itself on messages in servers. Messages in DMs show nothing.

To stop a role showing, open the menu on a message that shows it and pick Hide Role in Chat. The person's next highest role shows instead. To bring hidden roles back for that person, pick Unhide Roles in Chat on one of their messages. The settings button Show every hidden role brings them all back.

When a server's roles or someone's roles change, the messages on screen update.

## Settings

| Setting | Default | What it does |
|---|---|---|
| Show on bots | off | Whether to show the highest role on bots. |
| Use the role's colour | on | Draws the role name in the role's colour. Off uses the normal text colour. |
| Text before the role | empty | Shown before the role name, like a symbol. |
| Hide row name | Hide Role in Chat | What the message menu row that hides the shown role says. |
| Unhide row name | Unhide Roles in Chat | What the row that shows this person's hidden roles again says. |
| Show every hidden role | button | Empties the list of hidden roles. |

The hidden roles are kept in the plugin's own storage. Nothing is sent to Discord.

## What differs from Equicord

- HaloCord draws plugin text after a message's time, not right after the name, so the role shows there. It is text in the role's colour, without Equicord's small shield icon.
- Equicord hid a role from a right-click menu on the role itself, and unhid one role at a time from a submenu. Here both are rows on the message menu, and Unhide brings back all of that person's hidden roles at once.
- Equicord also added Hide and Show rows to the menu on a role mention and on a server's role list in settings. HaloCord has no menu on those yet.
- Text before the role and the two row names are new here.
- HaloCord's settings screen has no reset button for a script plugin's settings yet. Removing the plugin and adding it again puts every setting back to its default.

## Tests

`node --test tests/script-plugins/` from the repo root runs the plugin against a stand-in host.
