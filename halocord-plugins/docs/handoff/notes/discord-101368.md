# Discord 2.0.101368 (canary): where Sunbird stands (11 Dec 2026)

Fork head 9a96ee6a (PR https://github.com/DavidHiFi/sunbird/pull/2), which includes the
parked 101368 fallbacks (0391712a) and the GifFavorite sixth-field fix (ba345e2a).

## sigscan results (8:37 am)
| Binary | ok | missed |
|---|---|---|
| 2.0.100825 DiscordDevelopment.exe | 123 | 1 (opus encoder, which lives in the media dll) |
| 2.0.101368 DiscordCanary.exe | 68 | 56 (55 real; opus encoder lives in the media dll) |
| 2.0.101368 discord_media_core.dll | opus encoder ok | new 0x180a0d630, create 0x182c70ff0, ctl 0x182c714e0, encode_float 0x182c71430 |
| 2.0.100825 discord_media_core.dll | opus encoder ok | new 0x1812b2ff0, create 0x1828f7f30, ctl 0x1828f8420, encode_float 0x1828f8370 |

Stereo is ready for 101368. The exe is not: the switch stays parked on 2.0.100825.

The biggest blockers: the http transport (plugin requests and responses hang off it),
the GPUI builders (Button::on_click before ActionRow), which 8 other locators need,
the message header, and the commands and context menus.

## Every 101368 exe miss
```
MISS  http transport       the request call takes None, not a method and URL
MISS  http responses       the request call takes None, not a method and URL
MISS  plugin requests      the request call takes None, not a method and URL
MISS  host allocator       no http transport
MISS  access enforced      client_access::enforced matched 0 times
MISS  gpui layouts         needs the builders
MISS  style offsets        needs the layouts
MISS  hover style          needs the GPUI builders and layouts
MISS  img builders         needs the layouts
MISS  native modal         needs the builders
MISS  header text          needs the message header
MISS  header name style    needs the message header
MISS  gpui builders        Button::on_click not found before ActionRow
MISS  gpui text styles     Button::on_click not found before ActionRow
MISS  composer insertion   composer Window/Context arguments changed
MISS  message header       header child_node matched 0 times
MISS  header name color    header child_node matched 0 times
MISS  composer gift        gift button stores no Some
MISS  native text fields   FieldState text_get is ambiguous ([(8, 14a3c4f50), (6, 14787c9b7), (5, 14368136e)])
MISS  gif picker           GIF picker render matched 4 times
MISS  message context menu MenuItem::with_icon not found
MISS  target context menus MenuItem::with_icon not found
MISS  pane commands        message command 0 callbacks: []
MISS  clickable            toolbar button tooltip placements: [], and Button::on_click not found before ActionRow
MISS  commands             command runners: []
MISS  built-in commands    built-in command anchors: [None, None]
MISS  built-in command lists built-in command anchors: [None, None]
MISS  profile roles        profile roles expanded byte matched 0 times
MISS  member row           member row id slot not found
MISS  message to_value     Message to_value matched 0 times
MISS  mouse move           on_drag_move wrappers disagree: []
MISS  selectable text      SelectableText::new layouts: []
MISS  message body         message body builder matched 2 times
MISS  settings label       settings label loader matched 4 times
MISS  settings visibility  settings visibility guard matched 0 times
MISS  settings sidebar rows Log Out's click at 0x58 is outside its row
MISS  settings sidebar group Log Out's click at 0x58 is outside its row
MISS  settings title       settings label loader matched 4 times
MISS  GPUI view notify     composer Window/Context arguments changed
MISS  GPUI app borrow      FieldState text_get is ambiguous ([(8, 14a3c4f50), (6, 14787c9b7), (5, 14368136e)])
MISS  mana theme           SemanticColors max token offset not found in 0x14ea97a13
MISS  user panel           user panel render matched 2 times
MISS  sound volume         0x148b57956 passes no volume to a sound player
MISS  opus encoder         Opus encoder creation failure matched 0 times
MISS  pending counts       dm-friends-badge load matched 0 times
MISS  home count           dm-friends-badge load matched 0 times
MISS  home badge           dm-friends-badge load matched 0 times
MISS  favorite media       0 MediaItem serializers; 4 MediaItem Debug impls disagree
MISS  favorite poster      0 MediaItem serializers; 4 MediaItem Debug impls disagree
MISS  gif menu             GIF picker menu: 3 calls between the item and the push
MISS  gif item             0 GifItem serializers
MISS  autocomplete         autocomplete return copy matched 0 times
MISS  avatar viewer        nothing loads can_copy_image
MISS  server list entry    the server list entries have 5 callers, not 2..=3
MISS  server folder grid   Button::on_click not found before ActionRow
MISS  channel sidebar      sidebar width publish matched 0 times
```

## Files
- Saved 101368 app: D:\Agent Work\sunbird-rollback\discord-app-2.0.101368 (689 MB)
- Scan output: check-101368-exe.txt, check-101368-media.txt in the same folder
- To switch once the misses are fixed: `halocord-update.ps1 -StageFrom "D:\Agent Work\sunbird-rollback\discord-app-2.0.101368" -Restart`
  (sets hold_discord_at_pin=false; back up launcher.conf and plugins.json first; restart only when voice-state.ps1 says clear)
- Rollback: phoenix.dll.bak-* in %LOCALAPPDATA%\Sunbird and the 100825 app copy that Save-AppCopy makes.
