# Porter-1: Vencord and Equicord, ShowConnections and A to HopOn (11 December 2026)

Porter-1's batch had 32 plugins. 25 are ported as Sunbird plugins in HaloCord-Sunbird: 10 in full and 15 with a named gap. The other 7 cannot be ported yet, each for the reason below. 13 of the 25 ship switched off because they write to the account or a server, send messages, or ask an outside site. All target Sunbird's pinned Discord build 2.0.100825 and the pinned SDK (rev 19fe222). Nothing was switched on or tried on the owner's account: every plugin has host tests for its logic, and the whole plugins workspace builds for wasm.

Branch `porter-1`, pull requests: https://github.com/DavidHiFi/HaloCord-Sunbird/pull/11 (first 14, merged) and https://github.com/DavidHiFi/HaloCord-Sunbird/pull/18 (the other 11, merged into main as 837ae08 with both checks green).

## Ported

| Crate | Old plugin(s) | Result | Ships | Host tests | Commit |
|---|---|---|---|---|---|
| hc-show-connections | ShowConnections | partial | on | 6 | 02a45e3 |
| hc-at-someone | AtSomeone | ported | off | 5 | 8463997 |
| hc-better-invites | BetterInvites | ported | off | 3 | 640148c |
| hc-better-mutual-servers | BetterMutualServers | partial | on | 5 | caa7e78 |
| hc-better-plus-reacts | BetterPlusReacts | ported | off | 3 | e19511f |
| hc-better-poll-details | BetterPollDetails | partial | on | 4 | f19bdb5 |
| hc-better-time-mention | BetterTimeMention | partial | on | 7 | c1d1cd1 |
| hc-bypass-pin-prompt | BypassPinPrompt | partial | off | 2 | 6c0d630 |
| hc-bypass-status | BypassStatus | partial | on | 4 | 998030f |
| hc-cancel-friend-request | CancelFriendRequest | partial | off | 3 | 39d1252 |
| hc-channel-badges | ChannelBadges | partial | on | 4 | d864fe2 |
| hc-google-that | GoogleThat | ported | off | 3 | 134359c |
| hc-hop-on | HopOn | ported | off | 3 | cf1a395 |
| hc-decode-base64 | DecodeBase64 | ported | on | 3 | f075369 |
| hc-force-owner-crown | ForceOwnerCrown | ported | on | 3 | b412b1d |
| hc-fast-delete-channels | FastDeleteChannels | partial | off | 3 | d620e20 |
| hc-friend-invites | FriendInvites | ported | off | 3 | f7f3fea |
| hc-custom-commands | CustomCommands | partial | off | 3 | 8072f64 |
| hc-content-warning | ContentWarning | partial | on | 3 | f5ca29f |
| hc-duplicate-category | DuplicateCategory | ported | off | 3 | 5b9a52a |
| hc-friendship-ranks | FriendshipRanks | partial | on | 3 | 0caa024 |
| hc-custom-folder-icons | CustomFolderIcons | partial | on | 3 | 3ef8baf |
| hc-github-repos | GitHubRepos | ported | off | 3 | 2ae15d9 |
| hc-ghosted | Ghosted | partial | on | 3 | 64a646f |
| hc-gif-collections | GifCollections | partial | off | 3 | 213e34c |

## What the partial ports are missing

- hc-show-connections: a person menu row opens a page of their connected accounts. Phoenix has no profile slot for plugins, so the list cannot sit inside the profile popout itself (fork K).
- hc-better-mutual-servers: the list opens as a page from the person menu, with join dates and top roles. The profile tab needs a profile slot on Desktop (fork K).
- hc-better-poll-details: counts, shares and bars under each poll from the message data. Discord's own "show results" button cannot be hidden from a plugin.
- hc-better-time-mention: `/time` with a list of every timestamp style as you type, which it types into your message box or replies with. Discord's own `@time` list cannot take plugin rows (fork change `new:time-completion`).
- hc-bypass-pin-prompt: its own Pin Now and Unpin Now rows beside Discord's, which pin at once. Discord's own Pin row still asks, since plugins cannot change its prompt. Ships switched off because it pins on the server.
- hc-bypass-status: banners for pings in chosen servers and channels and DMs from chosen people, your status read from the session list. Clicking the banner cannot jump to the message (fork E), the sound needs a sound call (fork change `new:play-sound`), and the open channel is skipped even when Discord is in the background (fork change `new:window-focus`).
- hc-cancel-friend-request: a right-click row on people with a pending outgoing request cancels it. The button on their profile needs a profile hook (fork K). Ships switched off because it changes your friends list.
- hc-channel-badges: every badge, label, color and the one-badge setting. The badges are colored text with no pill background or hover tooltip, since channel-row decorations draw text and icons only (fork change `new:decoration-pill`).
- hc-fast-delete-channels: a red right-click row deletes the channel at once, with an optional question first. The trash icon that appears on the channel row while a key is held needs a channel-row button and key state (fork change `new:channel-row-button`). Ships switched off because it deletes for the whole server.
- hc-custom-commands: commands are written one per line in the settings box, with blanks, defaults, `\\n` line breaks and the ephemeral option; `/tags` lists them. `/tags create` and `/tags delete` are left out because plugins cannot save their own settings (fork change `new:settings-write`); edit the settings box instead. Ships switched off because it sends messages as you.
- hc-content-warning: flagged messages are covered with a spoiler, live and in loaded history, with ignore-capitals, attachments and skip-own settings added. Reveal on hover needs plugin CSS (fork change `new:plugin-css`); a click reveals, which is the original's click setting.
- hc-friendship-ranks: the seven ranks and their times match the original, shown beside friends' names, on their right-click menu and as a section on phone profiles. Desktop profiles have no badge spot for plugins (fork change `new:profile-badge`).
- hc-custom-folder-icons: pick a picture link for a folder from a server's right-click menu, kept per folder and reset per folder. The solid backdrop behind a folder's picture waits on Sunbird drawing one (fork change `new:folder-icon-style`).
- hc-ghosted: the counter, the ghost list with Clear and Clear All, the orange ghost for questions, exempt channels, bots, group DMs and the inactive limit all match. Ghosts beside group DMs need a group DM decoration (fork change `new:group-dm-decoration`), and the counter's hover list shows as the list's subtitle.
- hc-gif-collections: collections, sorting, duplicates, rename, move, remove, information, import and export in the original's file format. Collections live in their own window from a button in the GIF picker, not as picker categories (fork change `new:gif-picker-categories`), and Add To Collection on images in messages needs a message image menu (fork change `new:message-image-menu`). Picking a GIF types its link into the message box. Ships switched off because it loads pictures from where the GIFs live.

## Not ported

| Original | Status | Why |
|---|---|---|
| ClipUpload | partial-blocked | Uploading a file from a plugin needs a file upload hook (fork change `new:file-upload`). |
| CollapsibleUI | partial-blocked | Collapsing panels with a hover reveal needs plugin CSS (fork change `new:plugin-css`). |
| CommandPalette | partial-blocked | The palette's actions are Discord's own client actions, which plugins cannot call (fork change `new:client-actions`). |
| CustomIdle | partial-blocked | Stopping auto-idle means changing what Discord sends to the gateway (fork change `new:outgoing-gateway`). |
| Declutter | partial-blocked | Hiding many small parts of the window needs plugin CSS (fork change `new:plugin-css`). |
| DisableCameras | partial-blocked | Keeping the camera off means changing what Discord sends to the gateway (fork change `new:outgoing-gateway`). |
| FriendCodes | covered | Its friend invite commands are in hc-friend-invites; the Add Friend panel part needs a slot there (fork change `new:add-friend-panel`). |

## Fork requests

Each names a hook Sunbird would need before the missing part can be built.

- `new:add-friend-panel`
- `new:channel-row-button`
- `new:client-actions`
- `new:decoration-pill`
- `new:file-upload`
- `new:folder-icon-style`
- `new:gif-picker-categories`
- `new:group-dm-decoration`
- `new:message-image-menu`
- `new:outgoing-gateway`
- `new:play-sound`
- `new:plugin-css`
- `new:profile-badge`
- `new:settings-write`
- `new:time-completion`
- `new:window-focus`

Some gaps fall under forks already on the shared list: fork K (a profile slot for plugins) and fork E (jumping to a message from a banner).

## Checks

- 88 host tests across the 25 plugins, all passing (55 in the first 14, 33 in the other 11).
- The whole plugins workspace builds for wasm32-wasip2 with no errors or warnings, run through the load gate.
- `cargo hcs readme --check` passes, so every plugin carries its README line in the new layout from pull request 15.
- Two fix commits after the plugin commits in pull request 18: 5979715 (Custom Commands name clash) and 5273880 (GitHub Repos fetch error text).
- The 32 rows in vencord-equicord.tsv are updated: 25 `hc-ported`, 6 `needs-fork:new:...` and 1 `not-needed` (FriendCodes).
