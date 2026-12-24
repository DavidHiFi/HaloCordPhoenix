# Fake plugins and Questify: what Sunbird still lacks

Checked on 2026-12-15 against TestCord's originals (`src/testcordplugins/…`) and Sunbird rev `dc7c5ba`.
Each line names the hook a port would need. Everything else in these plugins is ported.

## FakeVoiceStates and FakeMuteDeafen → hc-fake-voice

- **Fake stream.** Ported in 0.4.0 through the loader's `announce_stream` and `end_announced_stream`
  commands, which send op 18 and 19 in place of the next voice state. Switching the plugin off
  mid-call leaves the stream up until the call ends: there is no hook for a plugin going away.
- **Fake game.** Ported in 0.4.0 through Discord's own `launch_activity` and `leave_activity`.
  The original also keeps the activity's window closed, which needs a hook on that window.
- **Master switch in the voice panel and the audio device menu.** The originals put a switch in
  the user area and rows in the mic and headset right-click menus. hc-fake-voice has the user-area
  buttons. The mic and headset menus need a `menu-target` for the audio device buttons.

## FakePerm → hc-fake-perm

Ported: Change Nickname, Server Mute, Server Deafen, Disconnect, Timeout (lengths and reason),
Kick (reason), Ban (reasons and delete choice) and Delete message, all on your screen only.

- **Roles and Move to submenus.** These list the server's roles and voice channels as the menu
  opens. `menu-children` is not async, so a plugin can't read the store there. Needed: an async
  `menu-children`, or `entities.guild-roles(guild)` and `entities.guild-channels(guild)` that don't
  wait.
- **Mute, deafen, kick and disconnect showing on screen.** The original draws mute and deafen
  badges on the person and hides them from the member list and voice list. Needed: a per-user
  decorator on member-list and voice-list rows, and a `rewrite.hide-member(guild, user)` that
  takes someone off those lists only.
- **Names in the menu rows.** The original says "Kick bob". Needed: a `menu-children`-style
  label hook for rows without a submenu, or `entities.user(id)` that doesn't wait.
- **Mod view.** The original patches Discord to show the moderator view and the server settings
  invite row. Needed: a permission-override rewrite for your own permissions on screen.
- **Delete message only in servers.** `message-action` rows have no visibility hook, so the row
  shows in DMs too and says it works in servers only. Needed: `message-action-visible`.

## FakeFriends → hc-halo-fake-friends

Ported: fake friends and fake requests (`/fakefriend` and the person menu rows), kept after a
restart.

- **Server menu "Fake Friend Request" flood.** It adds a request from many members of a server
  at once. The same async store read as Roles above is needed to list members as the menu opens,
  or a `menu-action` that gets the member list.

## FakeConnections → hc-fake-connections

- **Text colour (`textColor`: white or black).** Sunbird can't restyle text inside the profile's
  connections list. Needed: a style override for the profile connection rows.

## Questify → hc-quest-completer (and Sunbird's built-in `questify`)

Not changed this round: the main checkout holds another worker's open edits to this plugin.

- **Quest page tiles.** Tile colours, gradients, ordering and hiding of quests that can't be
  completed automatically all restyle Discord's Quests page. Needed: a decorator for quest tiles
  and a sort hook for that page.
- **Promotion hiding** (`disableAccountPanelPromo`, `disableFriendsListPromo`,
  `disableMembersListPromo`, `disableRelocationNotices` and the rest). Needed: `tweaks.hide` ids
  for each promo spot.
- **Quest button indicator, badge and per-click actions.** hc-quest-completer puts a button in
  the server list. Needed: a badge count on slot buttons and middle- and right-click events.
- **Mobile video quests on desktop and keeping video quests from pausing.** Needed: a hook into
  the Quests page's video player.
