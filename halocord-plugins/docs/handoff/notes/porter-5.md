# Porter 5: TestCord's own plugins, E to P

Branch `porter-5` on DavidHiFi/HaloCord-Sunbird, pull request #9 (merged, https://github.com/DavidHiFi/HaloCord-Sunbird/pull/9). Worktree `D:\Agent Work\sunbird-swarm\porter-5`. Target: Sunbird's pinned Discord build 2.0.100825.

The batch is every row in `testcord-halocord-own.tsv` marked port-now, starting E to P, and not in `vencord-equicord.tsv`: 70 plugins.

| Result | Count |
|---|---|
| Ported | 28 |
| Covered by another port in this batch | 1 |
| Owned by another batch | 3 |
| Not ported: unsafe | 15 |
| Not ported: Sunbird cannot do it | 11 |
| Not ported: not needed | 3 |
| Not ported yet: needs a new Sunbird hook | 9 |

## Ported (28)

Every crate has host logic tests that pass, a `[package.metadata.hcs]` section and blurb, and a line in `changes/porter-5.md`. "Off" means it ships switched off because it writes to the account, sends as you or changes what you send.

| Plugin | Crate | Commit | Ships | Left out |
|---|---|---|---|---|
| EmbedBuilder | hc-embed-builder | a37a77c | on | |
| FastPFP | hc-fast-pfp | 9103ab0 | off | |
| FemboyCommand | hc-femboy-command | 3a35430 | off | XBooru and TBIB (no free JSON), FemboyFinder |
| FirstMessageGuard | hc-first-message-guard | d461acd, 0122aa5 | off | the confirm dialog: no channel-select event, so it holds the message and sends on a second Enter |
| Freaky | hc-freaky | f706894 | off | |
| Friend joins note | hc-friend-joins-note | 5344fc3 | on | |
| GoodPerson | hc-good-person | aa4fdb5 | off | |
| Grammar | hc-grammar | 624d3c0 | off | |
| GrammarFix | hc-grammar-fix | 33bb38c | off | |
| IconExport | hc-icon-export | 1b22e5a | on | |
| LeaveAllGroups | hc-leave-all-groups | d39c1c4 | off | |
| LeetText | hc-leet-text | df880e4 | off | |
| MessageCleaner | hc-message-cleaner | 8ac1c08 | off | |
| MessageStatistics | hc-message-statistics | e988ef8 | on | |
| MessageTags | hc-message-tags | 2aa08d8 | on | |
| MetadataScanner (TestCord's MetadataViewer) | hc-metadata-scanner | 3f439dc | on | strip on upload: no upload hook |
| MiniGames | hc-mini-games | c3dba57 | off | |
| Mod alert | hc-mod-alert | b396a75 | on | |
| MuteUnmuteServers | hc-mute-unmute-servers | 50825ed | off | |
| MutualServerMembers | hc-mutual-server-members | e738175 | on | |
| Nyaaa | hc-nyaaa | d2819b1 | off | |
| OpSec | hc-op-sec | ef77591 | off | |
| Personify | hc-personify | b966c17 | off | the key starts empty (bring your own) |
| PollMaker | hc-poll-maker | 987ae15 | off | |
| ProfanityFilter | hc-profanity-filter | e7d7398 | off | |
| ProfileMedia | hc-profile-media | dced447 | on | |
| EventPinner | hc-event-pinner | 812083f | off | |
| Modes | hc-modes | c691e78 | off | switching plugins on and off (no API), game triggers (no running-games API; kept in shared files but never match), sending the file to a friend (no upload API: Copy to share and Import mode stand in), saving the current theme (no API to read it) |

Clippy fixes for the whole set are in 50fb188. Both Event Pinner and Modes read time windows in the computer's own time zone, with a setting to use a fixed one instead.

## Covered by another port (1)

- PurgeMessages: Message Cleaner already has its `/purge` command with amount, channel and gap, plus Stop. A second plugin would duplicate it.

## Owned by another batch (3)

- LyricsStatus and MuteAllServers: batch 3.
- PurgeDMs: porter-4 (came from batch 3, pull request #5).

## Not ported: unsafe (15)

Each reads or shows the account token, runs the account as a bot, spams or mass-pings, mass-kicks, copies servers or impersonates people.

- GetMyToken: shows the account token.
- GhostClient, GhostSelfbot, Huskbot, OwoSelf, GreedCmds: run the account as a selfbot.
- GifSpammer, MassMention: spam and mass pings.
- GroupKicker, LockGroup: mass-kick people from group DMs.
- GuildCopier: clones another server's channels, roles and emojis.
- Impersonate: fakes messages as other people.
- NitroSniper: claims gift codes automatically as the account.
- MultiInstance: opens extra client sessions, which means handling account tokens.
- GimmeAllPermissions: writes permission overrides across a whole server as the account.

## Not ported: Sunbird cannot do it (11)

- E2EEPrivateChat, FloeP2PService: need their own encrypted peer network inside the client.
- EasyMusic: needs an audio player inside the client.
- MessageListeningCover: needs each author's live listening activity, which Sunbird doesn't give plugins.
- MacOsButtons: draws macOS window buttons; Sunbird's window frame is native.
- OBS Remote Control: needs a websocket client to OBS.
- PowerSync: switches Windows power plans when a game starts; plugins can't see processes or change Windows settings.
- JSTextReplace: runs JavaScript; Sunbird has no JS engine.
- FileViewer, PdfViewer: need an inline document view.
- Pinterest Tool: searches Pinterest, which needs sign-in and has no free API.

## Not ported: not needed (3)

- HyprTilesPremium: only moves old HyprTiles settings over.
- PerformanceBoost: tweaks the Electron client; Sunbird's client is native.
- Eval: runs code typed in chat.

## Not ported yet: needs a new Sunbird hook (9)

- ProfileCommand: needs a call that opens someone's profile.
- EditChannels, EditRoles: need local overrides for channel and role names, colours and icons.
- HotkeyNav: needs a way to move to a channel, DM or server, with key hints drawn on them.
- LastFMRichPresence, MediaStatus: need a way to set the account's rich presence.
- LivingAccent: needs Spotify's now-playing art and a way to set the accent colour live.
- ExportDM: needs saving a file to disk.
- HideSuggestedChannels: needs a way to hide the built-in Suggested section.

## Batch 2: needs-fork rows, E to P (116)

Branch `porter-5b`, pull request #26 (merged, https://github.com/DavidHiFi/HaloCord-Sunbird/pull/26). Every port-now row in E to P was already ported, owned by another batch, or covered, so batch 2 took the 116 TestCord-only rows marked needs-fork. Many were sorted automatically, and 8 turned out to work on the pinned SDK. The fork hooks on `hooks-a`, `hooks-b` and `hooks-c` are only local branches in `repos\sunbird` and are not in the pin, so no row that depends on them can build yet. Each row's reason is in `porter-5b-needsfork.tsv`.

| Result | Count |
|---|---|
| Ported | 8 |
| Not ported: unsafe | 27 |
| Not ported: not needed | 10 |
| Needs a hook for parts of the window the SDK cannot reach | 33 |
| Needs voice state (join, leave, move, fake mute) | 17 |
| Needs local overrides for names, roles, colours or profiles | 10 |
| Needs rich presence | 4 |
| Needs file upload or save | 3 |
| Needs call audio | 2 |
| Needs global keys or an in-game overlay | 2 |

Ported: Encrypted Message (off), Freeze Presence, Ghost Typing (off), ID Translater, Invite Size Filter (off), Native Translate (off), No Edited Timestamp, Punishment Commands (off). Message Scheduler is covered by Scheduled Messages on main, which does more.

Fixes from TestCord: Invite Size Filter only matches real invite links (TestCord read `discord.com/channels/...` as an invite called "channels"). It also hides a live message after its lookup with a local delete, instead of re-sending an update. Native Translate copies your text and tells you when a translation or send fails, so nothing is lost. It uses Google's free endpoint with no key, not TestCord's built-in key.

## SDK notes for the hook builders

These exist and porters can use them: user-panel and account-row buttons (`Slot::AccountActions`, `add-user-panel`), header bar buttons (`Slot::HeaderActions`, Mana icons only), menu children, and the device time zone (`host::local_offset`). Still missing: message edit, channel select, async send, file save, role overrides, an upload hook, a sound API, buttons inside the settings derive, a plugin on/off API, a running-games API and a random source.

## Batch 3: rows the fork hooks unblock (13 rows, 7 plugins)

Branch `porter-5c`, pull request #29 (open, https://github.com/DavidHiFi/HaloCord-Sunbird/pull/29), worktree `D:\Agent Work\sunbird-swarm\porter-5c`. Built against the fork pinned at sunbird c83591c7 (#25, merged into the branch). Claimed on #14.

| Plugin | Crate | Rows it covers | Hook | Ships |
|---|---|---|---|---|
| Fake Voice | hc-fake-voice | FakeMuteDeafen, Fake mute, Fake deafen, Fake camera, FakeVoice, FakeVoicePremium, FakeVoiceStates | gateway send intercept | off |
| Jump to Start | hc-jump-to-start | Jump to start | navigate | on |
| Edit Channels | hc-edit-channels | EditChannels | rewrite rename_channel | on |
| Export DM | hc-export-dm | ExportDM | save file | on |
| Long Message to File | hc-long-msg-txt | LongMsgTxt | multipart upload | off |
| Navidrome RPC | hc-navidrome-rpc | NavidromeRPC | show activity | off |
| Last.fm Rich Presence | hc-lastfm-rich-presence | LastFMRichPresence | show activity | off |

Checks: clippy with `-D warnings` clean on all 7, `cargo hcs readme --check` clean (233 plugins), host logic tests pass. Not yet tried in a running Discord (the 2.0.100825 rollback belongs to another helper).

Navidrome RPC signs in with a Subsonic token, so the password is never sent, and the server address never goes into the activity. Covers come from Apple's free search. Last.fm Rich Presence needs the user's own free Last.fm key and Discord app id, both empty at first as in TestCord.

Rows in `testcord-halocord-own.tsv` stay as they are until #29 merges. Batch 2's 8 rows were marked hc-ported after #26 merged. Every other waiting row keeps its reason in `porter-5b-needsfork.tsv`.
