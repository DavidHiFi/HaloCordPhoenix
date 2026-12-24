# Porter 2: Vencord and Equicord plugins (PlainFolderIcon to ScheduledMessages)

Branch `porter-2` on DavidHiFi/HaloCord-Sunbird, PR #7. Target Discord build 2.0.100825.

## Counts

- 31 plugins in the batch.
- 18 built on this branch: 17 fully ported, 1 partial (Profile Sets). 6 of the 18 ship switched off.
- 5 now come from main (PR #12, another porter's versions), so mine were dropped in the merge.
- 3 are already covered by something else, so not ported.
- 4 wait on a Sunbird change (upstream or fork) before they can be ported.
- 1 not ported for safety (Login With QR).
- 75 logic tests across the 18 plugins, all passing.
- Second pass over the rest of my letter range (Husk to ScheduledMessages): 4 more plugins added to the same PR, so it now holds 22. See below.

## Plugins

| Plugin | Result | Commit | Tests | Ships | Notes |
|---|---|---|---|---|---|
| PlainFolderIcon | ported | 377dca1 | 7 | on | |
| UniversalMention | ported | 2578385 | 8 | on | `/mention` command types the mention into the message box. |
| Husk | ported | d0fcc31 | 3 | off | Adds reactions as you. |
| IgnoreActivities | ported | bb4fe9a | script plugin | on | Script plugin (.js) with an hcs.toml, kept out of the cargo workspace. |
| IgnoreCalls | covered | | | | Upstream Gerrit change 1816 does this. |
| ILoveSpam | ported | d65f548 | 2 | on | |
| ImplicitRelationships | ported | 3dd62bf | 4 | on | `/implicit` page. |
| Ingtoninator | ported | 121d415 | 5 | off | Changes the messages you send. |
| InRole | ported | ecdfe4f | 3 | on | Lists only members this client has loaded. |
| InvisibleChat | ported | see PR head | 7 | on | Same StegCloak format as Vencord and Equicord, checked both ways against the real library. Only fills the message box, never sends. Revealed text shows on a line under the message (plugins cannot add a button inside one). |
| IRememberYou | ported | 0e453fc | 4 | on | |
| LimitlessScreenshare | waits | | | | Needs upstream change 282 (stream settings hooks). |
| LoginWithQR | not ported | | | | Plugins have no camera or QR access, and approving a remote sign-in is the main account-takeover scam route. Marked not-needed:unsafe. |
| MessageColors | ported | 72b9deb | 3 | on | Swatches on a line under the message, since plugins cannot colour text in place. |
| MessageLinkEmbeds | ported | 3ead8ce | 4 | on | Quote under the message instead of a rich embed card. |
| MessageNotifier | covered | | | | hc-notify-user-changes already does this. |
| MoreCommands | ported | bbd4987 | 5 | off | 42 of 49 commands; the 7 left out need browser details, file upload, canvas or Unicode tables. Sends messages as you. |
| MusicControls | covered | | | | Community plugin verstummter/music-controls already does this. |
| MutualGroupDMs | ported | 661050f | 2 | on | |
| PetPet | waits | | | | Plugins cannot upload files; needs a fork change. |
| PingNotifications | ported | 2a1e3ee | 4 | off | Off so it does not double up with Toast Notifications. |
| PinIcon | ported | 60a5fc0 | 4 | on | Pin sits under the content, not in the corner. |
| PolishWording | ported | 142d026 | 5 | off | Changes the messages you send. |
| ProfileSets | partial | 6470f93 | 5 | off | Missing server profiles, decorations, effects, nameplates and name styles (no API). Changes your account, asks first. |
| QuickThemeSwitcher | from main | | | | Main's version from PR #12 replaces mine. |
| Quoter | waits | | | | Plugins cannot upload the quote picture; needs a fork change. |
| RepeatMessages | from main | | | | Main's version from PR #12 replaces mine. |
| ReplyPingControl | from main | | | | Main's version from PR #12 replaces mine. |
| RPCEditor | waits | | | | Needs upstream changes 281 and 283 (rich presence). |
| SaveFavoriteGIFs | from main | | | | Main's version from PR #12 replaces mine. |
| ScheduledMessages | from main | | | | Main's version from PR #12 replaces mine. |

Clippy fixes for Message Colors, Message Link Embeds, Pin Icon and Profile Sets: 220248d.
Merge of main's new plugin-list layout: c6f8a3b.

## Second pass: the rest of my letter range

The orchestrator asked for every remaining port-now row in my range, then every needs-fork row whose hook already exists. Every port-now row was already handled above. From the needs-fork rows:

| Plugin | Result | Tests | Ships | Notes |
|---|---|---|---|---|
| ReplaceGoogleSearch | ported | 4 | on | Searches the whole message (plugins cannot read a text selection). 11 engines plus your own. |
| RevealAllSpoilers | ported | script plugin, 13 stub checks | on | Menu row uncovers a message's spoilers through a local message update; a switch uncovers new ones. Never sends. |
| PreviewMessage | ported | script plugin, 13 stub checks | on | Eye button and `/preview` show the message only to you instead of sending it. |
| RichMagnetLinks | partial | 4 | on | Name, size and hash under the message, plus a copy row. No open button: Sunbird opens only web and discord links. |
| OpenInApp | cannot yet | | | Opening a link only allows https, http and discord links, so spotify: and steam: cannot open. |
| MoreUserTags | cannot yet | | | Name decorations get a user id only, so a server tag like Admin would show in every server. Needs a server-aware decoration. |
| NoSystemBadge | covered | | | Discord's own setting. |
| LastActive | covered | | | Community last-active plugin. |
| RoleColorEverywhere | waits | | | Upstream change 1840 is still an open review, not merged. |
| QuickReply | covered | | | Sunbird's taptap. |
| PinDMs | waits | | | Upstream change 320 is still an open review, not merged. |
| IrcColors | waits | | | Upstream change 1838 (text colour). |
| JumpTo, JumpToTop, KeepCurrentChannel, RecentDMSwitcher, NoUnblockToJump | wait | | | Need the fork's navigate hook. |
| KeyboardSounds, Moyai | wait | | | Need the fork's play-sound hook. |
| RichPresence, MusicRichPresence | wait | | | Need the fork's show-activity hook. |

The fork hooks (navigate, play-sound, upload, show-activity and the rest in hooks-a, hooks-b and hooks-c) exist only as local branches in repos\sunbird. They are not pushed to DavidHiFi/sunbird and the plugins' SDK pin does not include them, so nothing can be built against them yet. Once they are pushed and the pin moves, the 9 waiting rows above plus Quoter and PetPet (upload) can be ported.

## Third pass (branch porter-2b, PR #22)

- Reveal All Spoilers fix: its "Reveal new messages" switch listened for an event name Phoenix never uses (`MESSAGE_CREATE` instead of `messageCreate`), so it did nothing. Fixed; stub test 13 of 13.
- Ignore Calls: new script plugin, ships on. Right click a person or group chat, or a call message's menu, and their calls stop ringing. It clears the list of people a call rings on `callCreate` and `callUpdate`, and sends nothing. Stub test 28 of 28. Not tried on a live call.
- Sheet updated (35 rows, backup beside it): 22 rows now `hc-ported`; LoginWithQR `not-needed:unsafe`; MessageNotifier, MusicControls, LastActive, NoSystemBadge `not-needed`; QuickReply `sunbird-builtin`; PetPet and LimitlessScreenshare `needs-fork`; notes added to IgnoreCalls, RPCEditor, RoleColorEverywhere, IrcColors and PinDMs saying their upstream changes are still open reviews.
- My port-now rows are now all done or re-marked. MessageBurst and PauseInvitesForever belong to batch 3.

## Fourth pass (branch porter-2c, PR #23)

- IgnoreCalls marked `hc-ported` after PR #22 merged.
- IRC Colors: new script plugin, partial. Same colour per person as Vencord: the hash was checked against the library Vencord uses on 6 ids. Phoenix cannot recolour only a name, so it shows a dot after the name (default) or colours the name and text together. Stub test 25 of 25. Not tried live.
- Of the fork branches, only hooks-b is pushed (DavidHiFi/sunbird PR 1, not merged). It helps three of my rows, but only for Rust plugins, and the plugins' SDK pin still points at upstream: RichPresence, MusicRichPresence and RPCEditor (show-activity) wait for the pin to move. RoleColorEverywhere is covered by the fork's own plugin in that branch.
- hooks-a and hooks-c (navigate, play-sound, upload) are still not pushed, so JumpTo, JumpToTop, KeepCurrentChannel, RecentDMSwitcher, NoUnblockToJump, KeyboardSounds, Moyai, Quoter and PetPet still wait. PinDMs waits on upstream change 320.

## Still open

- IrcColors marked `hc-ported` after PR #23 merged.
- Moving the SDK pin to the fork is a shared change for whoever owns the pin; three of my rows can be ported the same day it moves.
