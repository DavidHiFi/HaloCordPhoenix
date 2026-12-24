# Porter-3: Vencord and Equicord, ServerInfo to ZipPreview (11 December 2026)

Porter-3's batch ended at 19 plugins after the overlap hand-off below. 17 are ported as Sunbird plugins in HaloCord-Sunbird: 6 in full and 11 with a named gap. The other 2 are not ported, each for the reason below. 11 of the 17 ship switched off because they write to the account, change status or voice state, send messages, sign in to an outside site, or ask one. All target Sunbird's pinned Discord build 2.0.100825 and the pinned SDK (rev 19fe222). Nothing was switched on or tried on the owner's account: every plugin has host tests for its logic, and the whole plugins workspace builds for wasm with no errors or warnings.

Branch `porter-3`, pull request: https://github.com/DavidHiFi/HaloCord-Sunbird/pull/21

## Handed to ven-qz

These were in porter-3's first list and went to the "Set up HaloCord maintenance tasks" thread (worktree ven-qz), so porter-3 did not start them: Signature, SilenceUsers, SplitLargeMessages, StopAutoUnread, TalkInReverse, ToneIndicators, UnitConverter, UserMessagesPronouns, WriteUpperCase, QuickThemeSwitcher, Quoter, RepeatMessages, ReplyPingControl, RPCEditor, SaveFavoriteGIFs, ScheduledMessages, SedEnhanced and SekaiStickers. The Gerrit 461, 294 and 462 items went with them.

## Ported

| Crate | Old plugin | Result | Ships | Host tests | Commit |
|---|---|---|---|---|---|
| hc-server-info | ServerInfo | partial | on | 5 | bbf9525 |
| hc-song-spotlight | SongSpotlight | partial | off | 7 | d6f1391, 7f08aba |
| hc-spotify-controls | SpotifyControls | partial | off | 4 | 251d8b7 |
| hc-spotify-share-commands | SpotifyShareCommands | ported | off | 3 | 7deb8db |
| hc-status-presets | StatusPresets | partial | off | 4 | 5f1bc9c |
| hc-status-while-active | StatusWhileActive | ported | off | 5 | 3146c68 |
| hc-streaks | Streaks | partial | off | 4 | 9ccc205 |
| hc-timezones | Timezones | partial | off | 5 | 9e0a297 |
| hc-translate-plus | Translate+ | partial | off | 5 | 7767525 |
| hc-trivia-ai | TriviaAI | partial | off | 5 | 08b9294 |
| hc-unindent | Unindent | partial | off | 7 | 5bf33f2 |
| hc-unread-count-badge | UnreadCountBadge | ported | on | 7 | 303fb37 |
| hc-voice-channel-log | VoiceChannelLog | partial | on | 6 | 2c01fed |
| hc-voice-chat-utilities | VoiceChatUtilities | ported | off | 3 | 391512a |
| hc-voice-join-messages | VoiceJoinMessages | partial | on | 4 | cf0744d |
| hc-voice-stats | VoiceStats | ported | on | 3 | 0b66fef |
| hc-zip-preview | ZipPreview | partial | on | 4 | 2287a67 |

Shared helpers went into `hcs-logic` first (commit 43af710: JSON, local message, time and voice helpers, 16 host tests). The four voice plugins each carry the same small tracker file, because a wasm plugin cannot share Sunbird calls with another plugin.

Translate+ and TriviaAI follow the outside-service rule: Translate+ uses Google's free keyless endpoint, TriviaAI is bring-your-own-key with the key setting empty, and both ship switched off.

## What the partial ports are missing

- hc-server-info: pictures open in the browser instead of Discord's image viewer, the server header menu takes no plugin rows, and opening the owner's profile needs the navigate call (fork E).
- hc-song-spotlight: previews open in the browser because plugins cannot play sound (fork change `new:play-sound`), so the preview volume setting is left out until then, sign-in has no user-install option, import reads a text box instead of the clipboard, the song list is a profile tab, and the "More" menu items are buttons. Ships switched off because it signs in to dc.songspotlight.nexpid.xyz with your Discord account and sends it your song list.
- hc-spotify-controls: no hover-only mode, no seek bar to drag (fork change `new:panel-slider`), volume is a list, and changes made in the Spotify app show on the next Spotify event.
- hc-status-presets: the save button inside Discord's custom status dialog needs a dialog slot (fork change `new:status-dialog-slot`). Saving and setting presets work from your own menu.
- hc-streaks: no hover tooltip on the streak, no badge on member list names, no move of old saved streaks, and the time zone is guessed from the clock offset.
- hc-timezones: the time sits after the name instead of in Discord's header spot, has no hover tooltip, and "is it their local time" is judged from offsets.
- hc-translate-plus: no translate button on the message hover bar, and Dismiss is a message row.
- hc-trivia-ai: earlier messages are read over the network and capped at 100, there is no hover-bar button, and the time given to the AI has no long zone name.
- hc-unindent: trimming code blocks other people sent needs a message render hook (fork change `new:render-rewrite`). Your own sent and edited messages are trimmed.
- hc-voice-channel-log: playing or saving a soundboard sound opens it in the browser, since plugins have no sound call (fork change `new:play-sound`) or save dialog (fork change `new:save-file`).
- hc-voice-join-messages: it only sees channels Discord sent this client, and it cannot load a DM that is not open yet or check channel permissions.
- hc-zip-preview: the panel opens as a page instead of inside the message, downloading one file needs a save call (fork change `new:save-file`), names sort by bytes instead of by language, and ZIP64 archives are not read.

## Not ported

| Old plugin | Result | Reason |
|---|---|---|
| StickerPaste | needs-fork:new:composer-stickers | Sunbird's sticker pick hook can take a pick, but nothing lets a plugin put a sticker into the message box's pending stickers. Taking the pick without that would swallow the sticker, so a port would be fake. It needs a fork change that stages a sticker in the composer. |
| VoiceMessageTranscriber | impossible:on-device speech model | The original runs OpenAI's Whisper on the device (transformers.js, ONNX and WebGPU in a web worker, with models from 40 MB to 1.1 GB). A wasm plugin has no ML runtime or GPU. Sending the audio to an outside service instead would break the plugin's promise that voice messages never leave the PC. |

## Fork changes asked for

Named fork changes, in porter-1's style, for the port-state note: `new:composer-stickers` (StickerPaste), `new:panel-slider` (Spotify Controls seek bar), `new:status-dialog-slot` (Status Presets save button), `new:render-rewrite` (Unindent on others' messages), `new:play-sound` (Voice Channel Log, Song Spotlight previews), `new:save-file` (Voice Channel Log, Zip Preview), plus fork E (navigate, Server Info).

## Checks

- Wasm build of all 17 plugins through the load gate: finished with no errors or warnings.
- Host logic tests: 81 tests across the 17 plugins, all passing, plus 16 in hcs-logic.
- Root tests, root clippy with warnings as errors, and the README list check: all pass on Warden through the load gate (hcs-logic 21 tests, hcs 5, clippy clean, 111 plugins have a README line).

## Batch 2: hook-tagged rows S to Z (branch porter-3b)

Every port-now row in S to Z was already in batch 1 (19 rows). This batch took the needs-fork rows in S to Z whose job Sunbird's upstream script plugins can already do. The repo must pin upstream Sunbird, so a hook that only exists on the DavidHiFi/sunbird branches cannot be used yet.

Ported, all as script plugins (JavaScript, no Rust interface for this), each live-loaded through the debug shell with no errors and removed again:

| Old plugin | New plugin | Ships | Tests |
|---|---|---|---|
| StickerBlocker | hc-sticker-blocker | on (local only) | 10 |
| ShowBadgesInChat | hc-show-badges-in-chat | on (local only) | 9 |
| ShowRolesInChat | hc-show-roles-in-chat | on (local only) | 11 |

The 30 tests run with `node --test tests/script-plugins/` against a stand-in host. CI does not run them yet; the shared workflow was left alone.

Left in S to Z, with the reason:

| Old plugin | Tag | Reason |
|---|---|---|
| ShowSongName | needs-fork:C | Equicord swaps only the short "Listening to" line. The only plugin route rewrites the whole Spotify activity, which would also replace the artist line in profiles and the player. Needs a status-line text hook. |
| ServerSearch | needs-fork:E | Needs `ui.navigate`, which exists only on the fork branch. Opening a channel without it would move the owner's view. |
| WhitelistedEmojis | needs-fork:S | It filters the emoji autocomplete list. No hook upstream or in the fork reaches that list (S is the local hide and rename hook). |
| VCPanelSettings | needs-fork:A | The voice settings slot was deferred (hooks-a). |
| ToggleVideoBind, VoiceChatDoubleClick, VoiceRejoin, WaitForSlot | needs-fork:F | A plugin cannot send a new voice frame; fork F only rewrites frames Discord already sends. |
| VolumeBooster | needs-fork:J | Change 1329 is not picked; it edits a file the stereo helper holds. |
| ShowHiddenThings, USRBG, UserPFP | needs-fork:K | Profile slots are partial. Avatars and banners are hashes, so a plugin cannot point them at outside pictures; the community usrbg plugin already covers banners. |
| Title | needs-fork:L | L swaps the app icon, not the window title. No window title call exists. |

The 26 needs-fork:new rows in S to Z (SekaiStickers among them, which ven-qz has) need hooks nobody has built, so they were not started.
