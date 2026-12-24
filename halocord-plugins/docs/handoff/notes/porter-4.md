# Porter-4: HaloCord priority list and TestCord A to D (11 December 2026)

Porter-4 ported 25 plugin crates into HaloCord-Sunbird, covering 33 rows of the plugin sheet. They target Sunbird's pinned Discord build 2.0.100825 and the pinned SDK (rev 19fe222). Anything that writes to the account ships switched off. Nothing was switched on or tried on the owner's real account: every plugin has host tests only, and the account-writing ones wait for an approved test channel.

Branch `porter-4`, pull request: https://github.com/DavidHiFi/HaloCord-Sunbird/pull/13 (docs and workspace list: 567d8ae)

## Ported

| Crate | Old plugin(s) | Result | Ships | Host tests | Commit |
|---|---|---|---|---|---|
| hc-better-formatting | Better formatting | ported | on | 5 || caf3923 |
| hc-no-bullet-points | No bullet points | ported | on | 3 || 94b29b3 |
| hc-close-all-dms | CloseAllDms | ported, asks first | off | 3 || 7c3815a |
| hc-profile-copy-button | ProfileCopyButton | ported; saves his own profile first, Undo puts it back | off | 8 || 596a1f2 |
| hc-fake-url | FakeUrl | ported | off | 5 || c57be58 |
| hc-bulk-friend-remove | BulkFriendRemove | ported, confirm and stop button | off | 5 || b39ffc7 |
| hc-download-all-attachments | DownloadAllAttachments | partial: browser or copied links; saving to a folder needs AH | on | 4 || 78de1d9 |
| hc-expression-manager | ExpressionCloner, ExpressionManager | partial: emojis only; stickers need AI, picker edits AJ, frequently used AK | off | 6 || 169bbcc |
| hc-text-commands | Annoiler, ClapText, BoldText | ported (/annoil, /clap, /bold) | off | 4 || 22ebb9d |
| hc-auto-vaporwave | AutoVaporwave | ported | off | 4 || 867c8fb |
| hc-avatar-grabber | AvatarGrabber | ported (/avatar) | on | 2 || 8d06def |
| hc-define | Define | ported (/define, free dictionaryapi.dev) | on | 2 || bdc6443 |
| hc-abbreviation | Abbreviation | ported | off | 6 || a41c634 |
| hc-break-reminder | Break reminder | ported | on | 3 || 9b8c6d3 |
| hc-copy-server | Copy server info, layout, emoji | ported (three menu rows) | on | 4 || 22ebd4f |
| hc-clear-my-server-mute | Clear my server mute, AskMeToMute | ported; AskMeToMute only its lift-the-mute half | off | 3 || 96da7d9 |
| hc-bring-them-along | Bring them along | ported | off | 3 || a024e50 |
| hc-auto-theme-switcher | AutoThemeSwitcher | ported | on | 4 || 89d869d |
| hc-bookmarks | Bookmarks | ported | on | 4 || bdd581a |
| hc-chat-gpt | ChatGPT | ported, bring your own key, key starts empty | on | 3 || db89527 |
| hc-chinese-whispers | ChineseWhispers | ported (free Google translate endpoint, no key) | on | 3 || c138f32 |
| hc-custom-reaction-buttons | CustomReactionButtons | ported as Quick React | off | 2 || f5e0c6c |
| hc-client-side-badges | ClientSideBadges | ported; rewrites only his own profile as it loads, nothing is sent | off | 3 || f7cd21b |
| hc-channel-gallery | ChannelGallery | ported (header button and /gallery) | on | 4 || cf8edaa |
| hc-calendar | Calendar | partial: notes, reminders, timestamps, copy-out; no Google sync, repeating events or colours | on | 5 || 8690187 |

## Already done elsewhere, not repeated

- RestartButton: porter-6, pull request #8.
- PurgeDMs: batch 3, pull request #5 (asks first with the count, has Stop).
- Base64 decoder: porter-1's hc-decode-base64.

## Needs a Sunbird fork change

- Plugins Shortcut Button: AG (no call opens Sunbird's plugins page).
- BigFileUploadEnhanced: I (no upload hook; writes send JSON only).
- AMRPCStatusDisplayType: G. AnonLi: I and AI. AutoJumpToMention: E. AutoMute: F. BetterDownload: AH.
- AntiPing: AL, new. The gateway is read-only and the request hooks never see incoming pings.
- ChannelWallpaper, DisplayServersAsChannels: new (no hook to draw behind messages or change the server list).
- CustomDNS: cannot port; it needs networking inside Discord itself.

New fork requests from this pass:

- AG. Open Sunbird's own plugins page, or one plugin's settings.
- AH. A save-file call: pick a folder once, then write bytes there.
- AI. Multipart bodies in `discord_write` (a file part plus JSON).
- AJ. A menu target for emoji and sticker picker items.
- AK. A typed write for Discord's synced user settings (frecency).
- AL. A hook that can drop or quiet an incoming mention or notification before Discord shows it.

## Left out on purpose

- Not needed: CursorMacOS (changes the whole PC's cursors, not Discord).
- Unsafe (track people, act as a bot, automate or mass-send, fake system messages, handle tokens): AntiDeleteMessage, AntiNameChange, AntiNickname, AutoNickname, ApiSniper, AutoBanMenu, AutoChannelReact, AutoReact, AutoDeleteDMs, AutoMessageSender, AutoRedeem, AutoReplyContent, DMAway, BetterGodMode, ClanSwitcher, ContextLarp, DsaWarnings, DXTokenImporter (18).
- Out of this batch: batch 3's six and the 16 already on main at 75db6d7.

## Batch 4

FakeUrl and ProfileCopyButton are done here and PurgeDMs came from batch 3, so batch 4 is done. The mark is in `notes\2026-12-11-halocord-sunbird-port-state.md`.

## Checks

- Host tests: 98 in the 25 plugins' `logic.rs` files, all passing.
- Wasm build: CI's Build plugins job built every plugin cleanly after three fix rounds (Discord writes by value, owned text and lists for `get` and `choose`, one renamed method).
- Lint: a local clippy pass found 13 errors in these plugins, all fixed. The final local lint run was cancelled at the orchestrator's request; #19 adds a plugin lint step online. Six plugins already on main fail lint too (dead-members, message-fetch-timer, forward-meta, new-user-indicator, boost-counts, better-blocked-users), posted to the board.
- Layout: after #15 each crate carries its README line in `[package.metadata.hcs]` and the changelog lines are in `changes/porter-4.md`. All 83 plugin folders have one.
- Target: Sunbird's pinned Discord build 2.0.100825, SDK rev 19fe222.
- Live use: nothing tried on a live account. The account-writing plugins wait for an approved test channel.
- Result: PR #13 merged at bedd80c on 2026-12-11 with both checks green.
