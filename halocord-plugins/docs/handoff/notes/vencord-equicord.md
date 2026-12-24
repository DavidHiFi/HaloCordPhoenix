# Vencord and Equicord plugins against Sunbird

Every plugin in Vencord and Equicord, counted from the source folders, with what Sunbird can do for each one. The full table is [vencord-equicord.tsv](vencord-equicord.tsv): one row per plugin, 404 rows.

## What was counted

- Vencord at commit d2ca11f (8 Dec 2026, v1.15.22) and Equicord at commit 96c4bc8 (10 Dec 2026). Both are shallow clones in `D:\Agent Work\sunbird-swarm\src\`. Nothing was built.
- A plugin is a folder under `src/plugins` or `src/equicordplugins`, plus each file in their `_api` and `_core` folders. The script read each `definePlugin` call with the TypeScript parser and ran no plugin code.
- Vencord has 170 entries (14 API helpers and 6 core). Equicord has 167 in `src/plugins` (15 API and 6 core) and 210 in `src/equicordplugins` (6 API and 1 core).
- Plugins that both mods ship are merged into one row, matched by folder path where the two forks gave it different names. That leaves 404 different plugins: 185 in both, 216 in Equicord only and 3 in Vencord only (oneko, SpotifyControls and VencordToolbox).
- Neither repo has a userplugins folder. Vencord keeps it out of git, and Equicord has no `src/userplugins`. Userplugins that HaloCord or TestCord carry are in the TestCord, HaloCord and own-plugins inventory.

## What he had on

His TestCord settings file was read and not changed. It lists 850 plugin entries, 210 of them switched on.

- 132 of the 404 plugins were on. 130 of those match the port-state audit, and the other 2 (DisableDeepLinks and VesktopPatches) are web-only or Vesktop-only.
- 272 were off. 20 of them are not in his settings at all. Most are newer than the file (4 Nov) or only run on the web or Equibop.
- The other 78 plugins he had on are TestCord, HaloCord or own plugins, or old names. The other inventory covers them.

## Status counts

| Status | All plugins | He had on |
|---|---|---|
| Needs a fork hook | 167 | 45 |
| Works on today's Sunbird API (port-now) | 95 | 5 |
| Not needed in Phoenix | 61 | 33 |
| Sunbird built-in | 53 | 28 |
| Ported to HaloCord-Sunbird (hc-*) | 11 | 11 |
| Sunbird plugin store | 9 | 4 |
| Cannot be done | 8 | 6 |
| **Total** | **404** | **132** |

- The 5 plugins he had on that can port now are MessageBurst, PauseInvitesForever, PlainFolderIcon, ShowConnections and UniversalMention. MessageBurst and PauseInvitesForever write to his account or server, so they wait for his say-so.
- Most of the 33 "not needed" plugins he had on are Vencord's API helper layers. Sunbird's SDK does that job itself.
- The 6 he had on that cannot be done are BetterForwards, EquiTweaks, GifMaker, NoMosaic, PermissionFreeWill and TidalEmbeds.

## Sunbird's side

- 62 built-in plugin folders in `repos\sunbird\plugins`, at commit 6a7030e (10 Dec). One of them is `example`, so 61 are real plugins.
- The store (`sunbird-tools/plugins`, commit 7147543) has 9 plugins: fakenitro, gif-provider-switcher, keyword-notify, message-logger, permissions-viewer, platform-indicators, relationship-notifier, reviewdb and shader-background. The web page pins the store at v0.3.0.
- The live catalogue (`assets.sunbird.tools/version.json`) lists 70 wasm plugins and 1 JS plugin (show-me-your-name).
- HaloCord-Sunbird has 23 hc-* plugins. 11 of them are straight ports of Vencord or Equicord plugins he had on.

## The 15 hooks that would unlock the most plugins

Each count is the number of plugins still marked needs-fork that the hook would move to portable. Fork letters are the ones from the port-state file. A "new:" name is a hook that no letter covers yet.

| # | Hook | Plugins | He had on | Which |
|---|---|---|---|---|
| 1 | E: navigate to a channel or message | 12 | 5 | AutoJumpToMessage, ChannelTabs, DraftNavigator, FindReply, JumpTo, JumpToTop, KeepCurrentChannel, KeyboardNavigation, LastActive, NoUnblockToJump, RecentDMSwitcher, ServerSearch |
| 2 | H: composer text, selection, paste and attachments | 8 | 4 | AddAttachments, BetterUploadButton, CharacterCounter, DraftNavigator, KeyboardSounds, NoMaskedUrlPaste, PreviewMessage, ReplaceGoogleSearch |
| 3 | S: local-only hide and rename | 7 | 0 | CleanChannelName, ClientSideBlock, EditUsers, HideMedia, HideMessages, StickerBlocker, WhitelistedEmojis (it would also finish ContentWarning) |
| 4 | F: voice join and voice state send | 6 | 2 | FollowVoiceUser, RandomVoice, ToggleVideoBind, VoiceChatDoubleClick, VoiceRejoin, WaitForSlot |
| 5 | K: profile banner, avatar and theme slots | 5 | 2 | Decor, FakeProfileThemes, ShowHiddenThings, UserPFP, USRBG |
| 6 | new:markdown-rule, new message markup | 5 | 0 | MarkdownTables, RichMagnetLinks, ShikiCodeblocks, UrlHighlighter, WigglyText |
| 7 | new:play-sound, plugins play audio | 5 | 0 | Animalese, Equissant, ExitSounds, KeyboardSounds, Moyai |
| 8 | new:window-overlay, drawing over the window | 5 | 0 | CursorBuddy, Equissant, oneko, PartyMode, Snowfall |
| 9 | B: user flags and roles in decorations | 3 | 2 | MoreUserTags, ShowBadgesInChat, ShowRolesInChat |
| 10 | C: typed presence | 3 | 2 | BetterActivities, CopyStatusUrls, ShowSongName |
| 11 | I: upload hook | 3 | 2 | AutoZipper, FileUpload, FixFileExtensions |
| 12 | G: presence send | 3 | 1 | CustomRPC, MusicRichPresence, RichPresence |
| 13 | new:link-open-hook | 3 | 1 | AlwaysTrust, DirectFileDownload, OpenInApp |
| 14 | R: name colour override | 3 | 1 | CustomUserColors, IrcColors, RoleColorEverywhere |
| 15 | three tied | 3 each | 0 | new:media-player-hook (MediaPlaybackSpeed, PictureInPicture, VoiceMessagesInBackground), new:notification-sound-hook (CustomSounds, OnePingPerDM, SecretRingToneEnabler), new:save-file (DownloadAllAttachments, ExportMessages, GuildPickerDumper; it would also improve SaveFavoriteGIFs) |

The 175 rows that name a hook ask for 98 different hooks in all. Most of the rest unlock one plugin each.

## New upstream in the last three months

22 plugins are new since 10 Sep 2026. Each is new if its folder and name were both missing from the trees of 9 and 10 Sep. 2 more were only renamed (BetterAudioPlayer and MoreStickers), so they are not counted.

- In both mods: BetterSearch, BetterYouTubeEmbeds, DirectFileDownload, EditUsers, ExpressionManager, FixDiscordCss, GifProviderSwitcher, JumpToTop, MutedServersActivityBadge, VesktopPatches.
- In Equicord only: BetterBackreading, BetterImageEditor, BetterMutualServers, BetterPollDetails, BetterTimeMention, DraftNavigator, DuplicateCategory, EquiTweaks, FavoriteAnything, FlattenCopyServerInfo, OpenInMpv, ReactionTimestamps.
- 4 can port now (BetterMutualServers, BetterPollDetails, BetterTimeMention, DuplicateCategory). 2 are already in Sunbird (FavoriteAnything built in, GifProviderSwitcher in the store). 11 need a hook, 3 are not needed and 2 cannot be done.

## Sunbird features that change older verdicts

Reading Sunbird's `phoenix.d.ts` and `wit/ui.wit` turned up features the port-state audit did not use.

- `gateway.onSend` can rewrite outgoing op 3 (presence) and op 4 (voice state) on desktop. That makes DisableCameras, CustomIdle, IgnoreActivities and RPCEditor portable now. It also gives CustomRPC (fork G) a partial route. Joining voice (fork F) still needs a fork, because onSend only rewrites what Phoenix sends.
- `add-profile-section` and `add-profile-tab` exist, so ShowConnections moves from "needs a fork" to port-now. Fork K is now only for replacing the banner, avatar, decoration and profile theme.
- `messages.addLocal`, `updateLocal` and `deleteLocal` make local-only messages work today, as VoiceJoinMessages needs. Fork S is still needed to hide or rename real messages and people. Rewriting incoming gateway events covers new messages only, not history.
- `add-completions` exists, so UniversalMention moves to port-now. Check that it can offer people who are not in the channel.
- `set-folder-icon` exists, so PlainFolderIcon and CustomFolderIcons move to port-now.
- `patchView` (Desktop x86-64 only) draws above or below any native view, or hides it. That makes Declutter and CollapsibleUI portable now, and it may cover HomeTyping.
- `phoenix.discord.onRequest` can change outgoing API calls, so ReplyPingControl and StopAutoUnread are portable now.
- The built-in taptap plugin already does double-click to reply or edit, so MessageClickActions is now marked built-in. Fork M is still needed for QuickReply's keys.
- The SDK has no audio playback, no websocket and no way to write a file. These gaps are named new:play-sound, new:websocket-client and new:save-file.

## How it was made

Scripts are in `D:\Agent Work\sunbird-swarm\ve-tools\`:

- `extract.js` reads the plugins into `plugins.json`.
- `merge.js` joins the two mods and his on or off state into `merged.json`.
- `status.txt` holds one hand verdict per plugin. The 130 audit rows were re-checked against the API above.
- `write.js` builds the TSV. It fails if any plugin has no verdict, a verdict is badly formed, or a named built-in, store or hc plugin is missing from the catalogue.

Re-run with `node write.js <out.tsv>`.
