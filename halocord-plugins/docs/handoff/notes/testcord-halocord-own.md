# TestCord, HaloCord, MochaCord and own plugins: Sunbird status

Written 2026-12-11 by the inventory helper. Files beside this one:

- `testcord-halocord-own.tsv`: 1,001 rows, one per plugin or feature (name, sources, owner_enabled, what_it_does, what_it_hooks, sunbird_status, notes).
- `owner-settings.tsv`: 1,696 values (plugin, setting, value) that must carry over.

Scripts and indexes: `D:\Agent Work\sunbird-swarm\testcord-own\scripts\index.py` and `classify.py` (re-run with `python -I classify.py <workdir> "H:\Discord Configuration"`).

## What went in

- TestCord at its newest, branch dev2, cloned fresh into `D:\Agent Work\sunbird-swarm\src\testcord`: 927 plugin entries (Vencord 190, Equicord 212, TestCord 515, BetterDiscord 10; 33 are core helper layers). 19 names sit in two folders and were merged.
- The 4 Nov local TestCord (b3f14353c), read from a `git archive` copy: 870 entries. `repos\TestCord` was not touched.
- HaloCord (Chromium client) source: 737 entries.
- HaloCord for Yapfast (bundle b/rel/23): 201 plugins, matched to the TestCord rows by id and name. 164 matched by name; 30 are Yapfast-only rows and 7 more were folded into their TestCord twin by hand.
- His own packages: 16 plugins (CustomStreamQuality, MicSpamGuard, FakeVoice, StaffTag, LyricsStatus, FullVCPFP, HasStrip, PanelLayout, RoundedVCPFP, VoiceVUMeters and the rest).
- 28 hand-written rows for features that are not plugins: the MochaCord theme, quickCss, nine themes, fonts, acrylic blur, tray and startup, app icon, updater, launch guard, watchdog, global keybinds, overlay, Stream Deck, per-app share sound, the mic engine and its 117 voice-panel values, privacy guard, Navidrome CSP rule, settings pages, MochaCord-Client voice and camera.

## Counts per Sunbird status (all 1,001 rows)

| status | rows | switched on by him |
|---|---|---|
| port-now | 273 | 19 |
| needs-fork:new | 264 | 44 |
| impossible | 125 | 38 |
| needs-fork:A (voice settings) | 64 | 10 |
| sunbird-builtin | 58 | 36 |
| not-needed | 48 | 40 |
| needs-fork:H (composer) | 41 | 7 |
| needs-fork:K (profile slots) | 29 | 6 |
| hc-ported | 25 | 25 |
| needs-fork:F (voice join and state send) | 16 | 9 |
| needs-fork:E (navigate) | 10 | 7 |
| sunbird-store | 10 | 5 |
| needs-fork:G (presence send) | 8 | 3 |
| needs-fork:I (upload hook) | 7 | 5 |
| needs-fork:J (per-person volume) | 6 | 4 |
| needs-fork:L (icon and badge) | 4 | 4 |
| needs-fork:B, C, O, S, M, N, R | 3, 3, 2, 2, 1, 1, 1 | 3, 1, 1, 2, 1, 1, 1 |
| **total** | **1,001** | **272** |

How sure each row is:

- Rows he had switched on use the old hand verdicts (`D:\Agent Work\halocord-sunbird\audit\verdicts.tsv`), re-checked against today's source, plus 47 rows set by hand in `classify.py` (`HAND`). Only 37 switched-on rows were left to the automatic rule.
- 714 rows in all carry the note "auto: sorted from its hooks and description, not checked by hand". Almost all are plugins he never switched on. Their port-now count (273) is an upper bound: the rule calls a plugin port-now when it only uses menus, commands, gateway events or message decorations, and some of those still lean on a web UI part.

## His switched-on plugins: three lists that don't agree

- TestCord 4 Nov settings (`%APPDATA%\TestCord\dev\settings\settings.json`): 210 on.
- HaloCord 16 Nov settings (last HaloCord state, `backups\halocord-settings-20261116-1927.json`): 230 on.
- Yapfast HaloCord (4 Dec, `layout.json`): 113 of 201 on.
- Union after merging names: 272 rows marked owner_enabled y.
- Only on 16 Nov (31): CacheResetButton, ClipUpload, DisableCompression, DisableDeepLinks, Disguise, DownloadAllAttachments, ExpressionCloner, FakeConnections, ForceMono, FreeDictateMicRestore, HaloCalls, HaloCordToolbox, HaloDesktop, HaloKeybinds, HaloOverlay, Perf, "Plugins Shortcut Button", PluginsShortcutButton, RestartButton, ScreenShareDeck, StereoMode, StreamDeckRpc, StreamEnhancer, TestcordOptimizer, VoiceQualityReadout, WebContextMenus, WebKeybinds, WebPWA, WebScreenShare, WebScreenShareFixes, perf.
- Only on 4 Nov (10): BlockKrisp, ExpressionManager, "Force Mono", MessageBurst, NavidromeRPC, RoundedVCPFP, StereoLoader, TestcordToolbox, VoiceRejoin, WebRTCLeakPrevent.
- 62 setting values differ between 4 Nov and 16 Nov. `owner-settings.tsv` takes the 16 Nov value and falls back to 4 Nov.
- Three switched-on names have no source anywhere: FreeDictateMicRestore, VoiceQualityReadout, deraculpanellayout.

## TestCord since 4 Nov

- 80 plugins are new in dev2 since b3f14353c. Vencord 8: CosmeticsAPI, FixCdnImageReload, FixInvalidDate, FixVideoFilterAssets, HoverPerformance, VesktopPatches, BetterSearch, BetterYouTubeEmbeds. Equicord 5: BetterMutualServers, BetterPollDetails, BetterTimeMention, DuplicateCategory, OpenInMpv. TestCord 67, including AntiHackSpam, AutoScroll, BetterFriendList, ClickableMentions, CustomSendWarnings, EditChannels, EditRoles, FirstMessageGuard, HideMutedCategories, HotkeyNav, InviteSizeFilter, MassMention, MuteAlert, NotificationSounds, ProfileInCall, SlowmodeQueue, SpellCheck, StreamingStatus, TaskbarStatus, VoiceStatus and WPMTracker. Each is a row with the note "new in TestCord dev2".
- 20 plugins are gone from dev2: FixYoutubeEmbeds, FullUserInChatbox, YoutubeAdblock, AutoReact, TrustMeBro, ReactionLogger, RoundedVCPFP, SilentDelete, AntiMoveDeco, AutoDeleteDMs, AutoDeleter, AutoUnmute, CreateTheme, ExportDM, MuteAllServers, NSFWGateBypass, TimeDelete, FollowUser, VideoStartNotifier, VoiceGuard. HaloCord or his packages still hold 18 of them, so only SilentDelete and VoiceGuard carry the "removed" note.

## Findings

- TestCord moved. Codeberg has no dev2 branch any more; the live repo is `https://git.testcord.dev/testcord-devs/testcord.git`. The workspace AGENTS.md line that names Codeberg is out of date (not edited here).
- 16 of the 23 hc plugins built in `repos\HaloCord-Sunbird` are not in Sunbird's live plugins folder. Live holds only hc-copy-media-link, hc-copy-sticker-link, hc-copy-user-mention, hc-copy-user-url, hc-deck, hc-mocha-look and hc-quick-mention. Rows for the other 16 say "built, not in the live plugins folder yet".
- Sunbird themes take only about 37 CSS variables: colours, `--radius-scale` and fonts. The MochaCord layout, glass, blur and per-plugin styling (216 KB) and his 6.7 KB quickCss cannot carry over as CSS. Colours and corners already do, through hc-mocha-look.
- The nine HaloCord palettes can be written as `.theme.css` files for desktop-themes now, with no fork.
- Fork request A (voice settings) is the biggest single unlock among his switched-on plugins after "new": MicSpamGuard, StreamEnhancer, StereoMode, Force Mono, VoiceVUMeters, HaloCalls, VoiceQualityReadout and the mic engine rows.
- `needs-fork:new` covers 44 of his switched-on rows. The largest groups: theme and layout looks (MochaCord, RoundedVCPFP, PanelLayout, User area), global keybinds and overlay, crash handler, link-open hooks, forum sort and the server sidebar.

## Secrets

`owner-settings.tsv` keeps out one real secret (BigFileUploadEnhanced gofileToken) and two harmless hashes in the theme files. Values over 600 characters are replaced by their length and a short hash. The Yapfast account, cookie and device files and Sunbird's debug token were not read.
