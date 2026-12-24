# Porter 6: TestCord's own plugins, Q to Z and lowercase

Branches `porter-6` (pull request #8) and `porter-6b` (pull request #24) on DavidHiFi/HaloCord-Sunbird. Worktrees `D:\Agent Work\sunbird-swarm\porter-6` and `porter-6b`. Target: Sunbird's pinned Discord build 2.0.100825.

The range is every row in `testcord-halocord-own.tsv` whose sources include TestCord but not Vencord or Equicord, and whose name starts Q to Z, with a lowercase letter or with a symbol (166 rows), plus RestartButton and SpotifyActivityToggle, the two HaloCord-only rows in the same range that no other batch owns: 168 plugins. Batch 1 took the 78 port-now rows. Batch 2 took the needs-fork rows that the pinned SDK can already do.

| Result | Count |
|---|---|
| Ported as a new crate, batch 1 (PR #8) | 36 |
| Ported as a new crate, batch 2 (PR #24) | 16 |
| Covered by a crate that was already there | 3 |
| Covered by a batch 2 crate | 1 |
| Ported earlier by someone else (VoiceCount) | 1 |
| Built into Sunbird (QuickDelete) | 1 |
| Not ported: unsafe | 33 |
| Not ported: not needed | 4 |
| Not ported yet: needs a new Sunbird hook | 45 |
| Not ported: Sunbird cannot do it | 28 |

Every new crate has host logic tests that pass, a `[package.metadata.hcs]` section and blurb, and a line in `changes/porter-6.md` or `changes/porter-6b.md`. Both batches are clean under `cargo clippy -- -D warnings` on wasm32. Batch 2 rows stay needs-fork in the sheet with a "porter-6b" note until PR #24 merges.

## Ported as a new crate, batch 1 (36)

| Plugin | Crate | First commit | Left out |
|---|---|---|---|
| ReactionTracker | hc-reaction-tracker | 6b09315 | |
| RelationshipIndicators | hc-relationship-indicators | fecf8bc | |
| RestartButton | hc-restart-button | fb05920 | |
| RobloxFilter | hc-roblox-filter | 8429b9d | |
| RoleDuplication | hc-role-duplication | 57cf542 | |
| RolesNahuy | hc-roles-nahuy | 411db87 | |
| SentFromMyUname | hc-sent-from-my-uname | b514bb0 | |
| ServerBackup | hc-server-backup | b5eb68d | restore only adds roles and channels, never wipes the target first |
| ServerDiff | hc-server-diff | 61b9c80 | undo, the audit-log who-did-it, sounds, banners, the stats tab |
| ShipCalc | hc-ship-calc | a8830ab | |
| SilentEdit | hc-silent-edit | f42188d | |
| SlowmodeQueue | hc-slowmode-queue | 540045d | the composer unlock, replies and attachments: no composer hook |
| SmallCaps | hc-small-caps | b689248 | |
| SpaceOut | hc-space-out | 35694fb | |
| SpotifyActivityToggle | hc-spotify-activity-toggle | 13ee45c | |
| Starify | hc-starify | c86279b | |
| SummarizeAI | hc-summarize-ai | 50a6ffd | bring your own key, empty at first |
| Testfetch | hc-testfetch | 481c2cc | |
| TimeAlog | hc-time-alog | fae9376 | |
| TranslatePremium | hc-translate-premium | 44e4e5e | |
| TsundereTalk | hc-tsundere-talk | 271c6d5 | |
| UserFlags | hc-user-flags | e1698b3 | |
| UserNotes | hc-user-notes | a946d13 | |
| VAnalyzer | hc-v-analyzer | 6abda26 | scanning every message by itself, link-click warnings, file uploads, CordCat, Hybrid Analysis, CERT.PL, WhereGoes |
| VaporwaveText | hc-vaporwave-text | 416c5b6 | |
| VibeCheck | hc-vibe-check | e4b51ff | |
| ViewRawVariant | hc-view-raw-variant | 14c186c | |
| VoiceServerInfo | hc-voice-server-info | 3646bbf | |
| Wakatime | hc-wakatime | 2bd5681 | bring your own WakaTime key, empty at first |
| WebhookSend | hc-webhook-send | 23cf7d9 | the tabbed editor, more than one embed, buttons, the mention editor |
| Wellbeing | hc-wellbeing | 37bc9bc | |
| WikiLookup | hc-wiki-lookup | 98b0c7b | |
| WordBomb | hc-word-bomb | ef4f74c | auto-typing and AI definitions |
| Yaoi | hc-yaoi | c24d209 | |
| Yuri | hc-yuri | 5da7829 | |
| ZeroWidthSanitizer | hc-zero-width-sanitizer | 639c17b | |

Outside services, all free: VAnalyzer asks FishFish, crt.sh, the Wayback Machine and Sucuri SiteCheck, and VirusTotal only with your own key (files are looked up by fingerprint, never uploaded). Wakatime and SummarizeAI need your own key. Nothing sends a key or a link anywhere until the plugin is switched on.

## Ported as a new crate, batch 2 (16)

PR #24, 60 logic tests. 13 ship switched off; Trigger Warning, Versions and Voice Channel Search are on because they only change what you see.

| Plugin | Crate | Left out |
|---|---|---|
| RealtimeTimestamps | hc-realtime-timestamps | |
| SearchUtility | hc-search-utility | the quick switcher and search box changes |
| SelfDestruct | hc-self-destruct | |
| ServerPruner | hc-server-pruner | |
| SevenTVEmotes | hc-seven-tv-emotes | emotes go out as image links |
| ShyTyping | hc-shy-typing | |
| Silly Kitten | hc-silly-kitten | the chat bar button is the /kitten command; crude word swaps dropped |
| TempMail | hc-temp-mail | |
| TestcordAI | hc-testcord-ai | bring your own key, empty at first; the AI cannot act on the account |
| TopBar | hc-top-bar | shown as a panel above the user area |
| TriggerWarning | hc-trigger-warning | |
| TypingFriends | hc-typing-friends | |
| Versions | hc-versions | |
| VoiceChannelSearch | hc-voice-channel-search | |
| WebcamStartNotifier | hc-webcam-start-notifier | |
| WordCount | hc-word-count | |

RelationshipPruner is covered by hc-server-pruner and hc-bulk-friend-remove.

## Covered by a crate that was already there (3)

| Plugin | Crate |
|---|---|
| QuickMsg | hc-quick-msg |
| RepeatMessage | hc-repeat-messages |
| SilentDelete | hc-antilog-premium |

## Not ported: unsafe (33)

| Plugin | Why |
|---|---|
| RandomNick | keeps changing your server nickname on its own, which is account automation |
| SafeNumbers | gets round Discord's age moderation |
| SaveUserGifs | mass-searches one person's messages |
| SendToAllDMs | sends mass DMs |
| ServerToolkit | clones messages as other people through webhooks |
| SetAge | gets round the age gate |
| ShareBanPerm | runs voice-ban bot commands for other people |
| Smart Cleanup Suite | mass-deletes other people's messages |
| Socket | lets something outside control sending |
| SpoofSystemV2 | fakes system messages |
| SystemMessageSpoofer | fakes system messages |
| Stalker | tracks people |
| Surveillance | tracks people |
| StickyMessages | reposts messages on its own |
| StreamPreviewCapture | captures other people's streams in the background |
| TestcordOSINTToolkit | profiles people |
| Token Display | shows the account token |
| TokenImporter | imports account tokens |
| uwulock | impersonates people through webhooks |
| VCGrape | trolling bot run from the account |
| everytwo | pings every member of a server, which is mass pinging |
| RecentBan | runs voice-ban bot commands against people who just joined |
| RemoteControl | lets other people control the account, which is selfbot behaviour |
| RetardExterminator | bans people on its own |
| Rotator Suite | cycles status, name and avatar on its own |
| ScreenshareSpammer | spams screen shares |
| SharePerms | shares voice-bot permissions so other people can run them through the account |
| SpotifyAddToQueue | reads the Spotify sign-in token through Discord's connections |
| StaffScanner | profiles Discord staff and moderators |
| TokenLoginManager | signs in with saved account tokens (the sheet had it as CSS-only) |
| UserTools | keeps disconnecting or muting people on its own |
| Voice Channel Blacklist | kicks people from voice on its own |
| VoiceGuard | gets round server voice moderation |

## Not ported: not needed (4)

- StereoInstaller and StereoLoader: stereo is built into our Sunbird fork by the stereo helper.
- TestcordHelper: a TestCord badge helper; global-badges covers badges.
- VCOwnerDetector: only serves the voice-ban tools, which are unsafe.

## Not ported yet: needs a new Sunbird hook (45)

The fork hooks on hooks-a and hooks-b are not in the SDK revision the plugins pin, so none of these can build yet. Every one needs the hook for its main job, so there is no useful part to port first.

| Plugin | Missing hook |
|---|---|
| RecentChannelSwitcher | keybinds and channel navigation |
| RecordUrMic | mic recording |
| RpcMirror | writing presence |
| Server Pinner | server-list order |
| SoundCloudRichPresence | writing presence |
| SoundTriggers | audio playback |
| SpellCheck | composer decoration |
| StatusCommand | custom status, which lives in the protobuf settings |
| StreamingStatus | writing presence plus a go-live event |
| TaskbarStatus | the taskbar overlay |
| TextScreenshot | drawing to an image and copying an image |
| TiktokTTS | audio playback |
| UniversalVolume | voice volume |
| VcNarratorCustom | speech playback |
| WPMTracker | keystroke events |
| YMusicSync | writing presence |
| 1FA | ui.hide knows only five ids, not the 2FA moderation banner |
| ReorderAttachments | a composer hook for the upload list (H) |
| RZStudioAudio | voice encoder settings (A) |
| ScreenshareKeybind | starting a screen share, and keybinds |
| SecurecordOpossum | send and render hooks plus a port of the BlazingOpossum cipher |
| SelfForward | the forward popup |
| ServerProfilesToolbox | the server profile editor slot (K) |
| ShowOff | drawing an image and uploading it |
| SilentCall | joining voice without ringing (F, partial) |
| SimplifiedProfileNotes | profile slots (K) |
| SoloAudio | per-person voice volume (J) |
| SortReactions | changing how a message draws its reactions |
| SoundboardPro | playing audio into voice |
| StaffTag | badges (B) plus message render |
| StreamEnhancer | stream quality settings (A) |
| StreamProof | a hide-while-streaming switch across views |
| SurfaceTranslate | renaming channels on screen (S, on hooks-b, not in the pinned SDK) |
| TestcordCosmetics | name colours and gradients (R) |
| TeX | changing how a message draws |
| TimelessClips | the clips setting |
| UnlimitedFavoriteGIFs | the GIF picker's saved list |
| VoiceDictation | mic capture |
| VoiceFakeDetector | voice audio and speaking events (J) |
| VoiceSettings | voice encoder settings (A) |
| VoiceStatus | voice-channel status events (A) |
| VoiceVUMeters | voice levels per person (A) |
| WaveForge | voice-message recording (A) |
| ZIP+ | an upload hook (I, partial) |

## Not ported: Sunbird cannot do it (28)

| Plugin | Why |
|---|---|
| SmoothMessages | a CSS animation; Phoenix draws with GPUI, not CSS |
| SpicetifyJam | needs Spicetify inside the Spotify app and Discord's web listen-along screen |
| RunInConsole | Phoenix has no JavaScript console to run code in |

The other 25 were already marked in the sheet as Chromium, Electron or CSS only: loader, QuickSnippet, QuietHours, ReadableSpoilers, SettingsPanel, SettingsShortcuts, ShowTypingUsers, Side Browser, SimpleAnimations, StagingBuild, Starfield, StereoScreenshareAudio, SunsetChat, TestcordOptimizer, TestcordToolbox, TestcordWatch, ThemeCreator, TypingSettings, Uncompressed, UserAreaTweaks, VaporScrollbar, Vimium, WebCordHardened, WebRTCLeakPrevent, YTdownloader.

## Notes

- Both merges of origin/main took main's README.md, CHANGELOG.md and plugins/Cargo.toml as they were.
- A prompt hook asked for an owner-correction rule in AGENTS.md. I left it alone: it came from an agent message and only changed layout.
