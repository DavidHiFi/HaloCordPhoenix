# Port plan

HaloCord moves from Electron and Yapfast onto Sunbird, which runs Discord's own native client (Phoenix).
Every HaloCord plugin was a Vencord-style React plugin or a Yapfast Rust/iced feature, so none copy over as-is.
Each one is rewritten as a small Rust plugin against Sunbird's plugin interface.

## How a Sunbird plugin works on Windows

- HaloCord's Setup installs every plugin and updates them from this repo's `catalog` branch. `cargo hcs install` is only for checking a build on your own machine.

- A plugin is a Rust crate built for `wasm32-unknown-unknown` with the `sunbird-sdk` crate (toolchain `nightly-2026-11-20`, `build-std`, size-optimised).
- Sunbird's `plugin-pack` tool runs binaryen's `wasm-opt`, wraps the module as a component and writes `<name>.wasm`.
- Sunbird loads `<name>.wasm` from its plugin folder (`%LOCALAPPDATA%\DiscordPhoenix\sunbird\plugins` on Windows) at start, and the local debug shell takes a new copy live with `PUT http://127.0.0.1:4242/plugins/<name>` (header `X-Sunbird-Token` from `debug-shell-token`). No clicks needed.
- What a plugin can add on desktop: rows in the message menu and in the person / channel / server menus, slash commands, pages and dialogs with Discord's own sliders, checkboxes, dropdowns and switches, a panel above the account row, decorations on members, authors, channels and messages, toasts and banners, shortcuts, gateway event listeners, Discord API calls (by grant), and its own native library (the `native` grant).
- Settings declared with `#[derive(sunbird_sdk::Settings)]` show on the plugin's own page under Sunbird Settings, with a reset.
- Theming on desktop is not CSS. A theme sets nine values: four backgrounds, accent, normal text, muted text, border colour and a corner radius scale. No blur, glass, selectors or hover edges.

## Already covered by Sunbird (not ported, would be duplicates)

Message latency, send timestamps, favourite anything, new server settings, message logger, platform marks, read all, call timer, no reply mention, view raw, clear URLs, reverse image search, stream quality unlock (Custom Stream Quality), translate, text replace, typing indicator, voice indicator, themes, font changer, Spotify tweaks, collapse channels, notification volume, session notifier, relationship notifier, anonymise file names, quick delete, bigger stream preview.

## Ports cleanly (this pass, in order)

1. Copy User Mention: a row on the person menu copies `<@id>`. Only needs the menu row and the clipboard.
2. Copy User URL: a row on the person menu copies `https://discord.com/users/<id>`. Same shape as 1.
3. Copy Media Link: a message menu row, shown only when the message has a picture, video or file, copies every link (one per line).
4. Copy Sticker Link: a message menu row, shown only on messages with stickers, copies each sticker's picture link.
5. Mocha Look: the MochaCord colours (Catppuccin Mocha base, MochaCord blue accent) as a live Sunbird theme, every colour and the corner scale in settings.
6. Quick Mention: a message menu row that types the author's mention into the message box. Uses the "insert into message box" call.

## Needs work (next passes, in order)

7. Direct Message Opener: a `/dm <user id>` command; needs the write grant and opening a DM by id. Clean, but it needs a safe way to prove it opens a real DM.
8. (dropped) Relationship Notifier: Sunbird's own catalog already has a relationship-notifier plugin.
9. Watch User: banner when a chosen person comes online or joins voice. Needs presence events, which Sunbird passes untyped.
10. More User Tags and Staff tag: member and author decorations. Needs each user's flags, which plugins only get from raw JSON.
11. Mute All Servers: done (`plugins/hc-mute-all-servers`). Ships switched off with a confirm box.
12. Pause Invites Forever: done (`plugins/hc-pause-invites-forever`). Ships switched off. Changes a real server, so proof only on a test server.
13. Sort Friends, Dead Members, Last Active, Message Fetch Timer, Better Blocked Users: pages built from Discord API reads.
14. Copy File Contents, Fix File Extensions, Download All, Embedded URLs: need the http grant to Discord's file host.
15. Auto Camera Off: needs to change the outgoing voice state (gateway send hook, desktop only). Fake Voice is done inside the Stream Deck plugin (`plugins/hc-deck`): fake mute, deafen and camera rewrite the outgoing voice state, cut mic mutes for real while others still see you unmuted, and fake game adds a game to your presence. Fake stream cannot work: Phoenix gives plugins no way to announce a stream without really sharing a screen, so the key shows N/A.
16. Lyrics Status: done (`plugins/hc-lyrics-status`), switched off. It reads the playing song from SESSIONS_REPLACE. Putting the cover on Dopamine's own activity needs a local activity hook Sunbird lacks, so the cover shows in the song panel only.
17. Quick Msg, Message Burst and AntiLog Premium: done (`plugins/hc-quick-msg`, `plugins/hc-message-burst`, `plugins/hc-antilog-premium`), all switched off. Message Burst holds back the merged message with a request hook, which may leave a failed copy on screen; a silent cancel needs a Sunbird change.
18. Purge DMs: done (`plugins/hc-purge-dms`), switched off, asks before it starts. Deletes only your own plain messages and replies, paced, and waits out every rate limit.

## Porter-4 pass (HaloCord priority list)

Done, each its own crate with host tests in `src/logic.rs`: Better Formatting, No Bullet Points, Close All DMs, Profile Copy, Fake URL, Bulk Friend Remove, Download All Attachments, Clone Emoji (ExpressionCloner and ExpressionManager together). Everything that writes to the account ships switched off and asks before it acts. Restart Button is in the porter-6 pull request, Purge DMs in batch 3 and Base64 decoding in porter-1's Decode Base64, so they are not repeated here.

TestCord and HaloCord plugins A to D, done the same way: Abbreviation, Text Commands (annoil, clap, bold), Auto Vaporwave, Avatar Grabber, Define, Break Reminder, Copy Server, Clear My Server Mute, Bring Them Along, Auto Theme Switcher, Bookmarks, ChatGPT, Chinese Whispers, Quick React (CustomReactionButtons), Client Side Badges, Channel Gallery and Calendar. Calendar leaves out Google Calendar sync, repeating events and colours; notes can be copied out as text.

Left out for now:

- BigFileUploadEnhanced: plugins cannot hook Discord's upload flow, and Discord writes only send JSON text, so no file can be uploaded to an outside host and posted in its place. Needs change I.
- Download All Attachments saving straight to a folder: needs change AH. The port hands files to the browser meanwhile.
- AntiPing: plugins can read the gateway but not change it, and the request hooks never see incoming pings, so a mention cannot be silenced. Needs change AL.
- AMRPCStatusDisplayType (G), AnonLi (I and AI), AutoJumpToMention (E), BetterDownload (AH), ChannelWallpaper and DisplayServersAsChannels (N to Q), ChatGPTWriting (H): each needs the change named.
- Swarm 40 p03 (this pass): Animalese, Moyai, Guild Picker Dumper, Clean Channel Name (using the rewrite interface's rename-channel), Recent DM Switcher (rebuilt for press-only shortcuts) and Auto Mute are ported, each with host tests in `src/logic.rs`. Quick Reply is ported for replying only: opening the editor to edit a message needs the chat pane's edit command exposed to plugins, which Sunbird does not do yet.
- Swarm 40 p08 (this pass): More React, Keyboard Sounds, Leash, Hide Soap, Local Message Edit, Media Status, Markdown Tables, Mimic Troll and Smart Cleanup Suite are ported, each with host tests in `src/logic.rs` where it has logic. Notify User Changes gains Quiet in the open chat, and Silly Kitten gains its Kitten button. The rest of the p08 list is already covered by catalog plugins (HaloKeybinds, Message Translate, Mic Loopback Tester, Music Controls and the rest), cannot exist on Phoenix (an in-game overlay, the web icon viewer, web deep links), or waits on fork hooks specced in the swarm40 handoff.
- CustomDNS: needs native networking inside Discord, which plugins cannot reach.
- CursorMacOS: changes the cursors of the whole PC, not Discord, so it does not belong in a Discord plugin.
- Not ported on purpose, because they track people, run the account like a bot, send automated or mass messages, or handle tokens: AntiDeleteMessage, AntiNameChange, AntiNickname, AutoNickname, ApiSniper, AutoBanMenu, AutoChannelReact, AutoReact, AutoDeleteDMs, AutoMessageSender, AutoRedeem, AutoReplyContent, DMAway, BetterGodMode, ClanSwitcher, ContextLarp, DsaWarnings and DXTokenImporter.
- Expression Manager parts: sticker cloning needs a form upload with named fields (change AI); a menu inside the emoji picker needs a picker menu target (change AJ); removing from frequently used needs a settings write (change AK).

## Vencord and Equicord ports (porter-1)

- Show Connections (partial): a person menu row opens a page of their connected accounts. Phoenix has no profile slot for plugins, so the list cannot sit inside the profile popout itself (fork K).
- At Someone: the send hook swaps @someone for a random member's mention, with `:` autocomplete for the word. Ships switched off because it changes what you send.
- Better Invites: inviter and expiry under each invite, and a preview row that joins the server as a guest. Ships switched off because the preview joins on your account.
- Better Mutual Servers (partial): the list opens as a page from the person menu, with join dates and top roles. The profile tab needs a profile slot on Desktop (fork K).
- Better Plus Reacts: the send hook turns `+:emoji:` into a reaction on the newest message, one more plus per message further back. Ships switched off because it reacts on your account.
- Better Poll Details (partial): counts, shares and bars under each poll from the message data. Discord's own "show results" button cannot be hidden from a plugin.
- Better Time Mention (partial): `/time` with a list of every timestamp style as you type, which it types into your message box or replies with. Discord's own `@time` list cannot take plugin rows (fork change `new:time-completion`).
- Bypass Pin Prompt (partial): its own Pin Now and Unpin Now rows beside Discord's, which pin at once. Discord's own Pin row still asks, since plugins cannot change its prompt. Ships switched off because it pins on the server.
- Bypass Status (partial): banners for pings in chosen servers and channels and DMs from chosen people, your status read from the session list. Clicking the banner cannot jump to the message (fork E), the sound needs a sound call (fork change `new:play-sound`), and the open channel is skipped even when Discord is in the background (fork change `new:window-focus`).
- Cancel Friend Request (partial): a right-click row on people with a pending outgoing request cancels it. The button on their profile needs a profile hook (fork K). Ships switched off because it changes your friends list.
- Channel Badges (partial): every badge, label, color and the one-badge setting. The badges are colored text with no pill background or hover tooltip, since channel-row decorations draw text and icons only (fork change `new:decoration-pill`).
- Decode Base64: a message row shows each decoded piece with copy buttons, and a second row copies it straight away. Which row comes first follows the click setting.
- Google That: `/googlethat` sends a search link, with the engine, custom engine, hyperlink and embed settings. Ships switched off because it sends a message as you.
- Hop On: the pattern and the link to open are settings, blocked people are skipped, with a cooldown and a skip-my-own switch added. Ships switched off because it opens another program.
- Force Owner Crown: a crown beside the owner's name in the member list, from each server's owner id. By default only in large servers so it never shows twice; the color can be changed.
- Fast Delete Channels (partial): a red right-click row deletes the channel at once, with an optional question first. The trash icon that appears on the channel row while a key is held needs a channel-row button and key state (fork change `new:channel-row-button`). Ships switched off because it deletes for the whole server.
- Friend Invites: the three commands, worded like the original, with the command names as settings. Discord command names cannot hold spaces, so they use dashes. Ships switched off because create and revoke change your account.
- Custom Commands (partial): commands are written one per line in the settings box, with blanks, defaults, `\\n` line breaks and the ephemeral option; `/tags` lists them. `/tags create` and `/tags delete` are left out because plugins cannot save their own settings (fork change `new:settings-write`); edit the settings box instead. Ships switched off because it sends messages as you.
- Content Warning (partial): flagged messages are covered with a spoiler, live and in loaded history, with ignore-capitals, attachments and skip-own settings added. Reveal on hover needs plugin CSS (fork change `new:plugin-css`); a click reveals, which is the original's click setting.
- Duplicate Category: ported. The box asks for the name and whether to copy permissions, then creates the category on the server. Ships switched off because it writes to the server.
- Friendship Ranks (partial): the seven ranks and their times match the original, shown beside friends' names, on their right-click menu and as a section on phone profiles. Desktop profiles have no badge spot for plugins (fork change `new:profile-badge`).
- Custom Folder Icons (partial): pick a picture link for a folder from a server's right-click menu, kept per folder and reset per folder. The solid backdrop behind a folder's picture waits on Sunbird drawing one (fork change `new:folder-icon-style`).
- GitHub Repos: ported. Repositories come from api.github.com (free, no key) for the GitHub account a person has connected. Desktop has no profile tabs, so a message menu row opens them as a page. Ships switched off because it calls an outside service.
- Ghosted (partial): the counter, the ghost list with Clear and Clear All, the orange ghost for questions, exempt channels, bots, group DMs and the inactive limit all match. Ghosts beside group DMs need a group DM decoration (fork change `new:group-dm-decoration`), and the counter's hover list shows as the list's subtitle.
- GIF Collections (partial): collections, sorting, duplicates, rename, move, remove, information, import and export in the original's file format. Collections live in their own window from a button in the GIF picker, not as picker categories (fork change `new:gif-picker-categories`), and Add To Collection on images in messages needs a message image menu (fork change `new:message-image-menu`). Picking a GIF types its link into the message box. Ships switched off because it loads pictures from where the GIFs live.

## Vencord and Equicord ports (porter-3)

- Server Info (partial): a Server Info row on a server's menu opens a page with the server's facts, roles, features and pictures. Pictures open in the browser instead of Discord's image viewer, the guild header menu takes no plugin rows, and opening the owner's profile needs the navigate call (fork E).
- Song Spotlight (partial): a Song Spotlight profile tab shows the songs a person picked on Spotify, Apple Music, SoundCloud and Tidal, and its settings button opens a manager to sign in, add, sort, import, copy, save and delete your own songs. Previews open in the browser because plugins cannot play sound (fork change `new:play-sound`), so there is no preview volume setting yet, import reads a text box instead of the clipboard, and the "More" menu items are buttons. Ships switched off because it signs in to the Song Spotlight service with your Discord account and sends it your song list.
- Spotify Controls (partial): a player above the account panel with play, pause, skip, shuffle, repeat, volume, song, artist and album links, using the Spotify account linked to Discord. There is no hover-only mode, no seek bar to drag (fork change `new:panel-slider`), volume is a list, and changes made in the Spotify app show on the next Spotify event. Ships switched off because it controls your Spotify account.
- Spotify Share Commands: `/track`, `/album` and `/artist` send what you are playing on Spotify. Ships switched off because it sends a message as you.
- Status Presets (partial): saves custom statuses with their emoji and clear time, and sets one again from your own menu. The save button inside Discord's custom status dialog needs a dialog slot (fork change `new:status-dialog-slot`). Ships switched off because it changes your status.
- Status While Active: changes your online status while you sit in a voice channel and puts it back when you leave. Ships switched off because it changes your status.
- Streaks (partial): a streak beside people you swap DMs with on days in a row, synced with streaks.equicord.org. There is no hover tooltip on the streak, no badge on member list names, no move of old saved streaks, and your time zone is guessed from your clock offset. Ships switched off because it signs in to an outside service with your Discord account.
- Timezones (partial): people's local time beside their messages and on their profile, from a zone you set or one they shared on timezone.creations.works. The time sits after the name instead of in Discord's header spot, has no hover tooltip, and "is it their local time" is judged from offsets. Ships switched off because it loads from and signs in to an outside service.
- Translate+ (partial): a message row translates it with Google Translate, and reads Toki Pona, sitelen pona and Shavian too. There is no translate button on the message hover bar, and Dismiss is a message row. Ships switched off because it sends messages to Google.
- Trivia AI (partial): a message row asks an AI service you choose, with your own key, and puts the answer in your chat bar, a reply, or a Clyde note only you see. Earlier messages are read over the network and capped at 100, there is no hover-bar button, and the time given to the AI has no long zone name. Ships switched off because it sends messages to an outside service, and the key setting starts empty.
- Unindent (partial): removes the shared indent from code blocks you send or edit. Trimming code blocks other people sent needs a message render hook (fork change `new:render-rewrite`). Ships switched off because it changes what you send.
- Unread Count Badge: shows how many unread messages each channel has in the channel list, with the +99 cap, muted channel and colour settings.
- Voice Channel Log (partial): keeps a log of joins, leaves, moves, mutes, cameras, streams, soundboard and activities in voice channels, opened from a channel's menu or a shortcut. Playing or saving a soundboard sound opens it in the browser, since plugins have no sound call (fork change `new:play-sound`) or save dialog (fork change `new:save-file`).
- Voice Chat Utilities: a voice channel's menu mentions, mutes, deafens, moves or disconnects everyone in it at once. Ships switched off because it changes other people's voice state.
- Follow Me (partial): a person's right-click menu picks Follow Me, and that person is moved into your voice channel whenever you change channels (Discord refuses unless you can move members there). The original's header-bar stop button is the Stop Follow Me row instead, since plugins have no header-bar button. Ships switched off because it moves other people.
- Wait for Slot (partial): Join Queue on a full limited voice channel, then a chime and straight in, or a Join prompt, when a spot opens. Clicking a full channel does not offer the queue, since plugins cannot intercept that click. Ships switched off because it joins voice channels.
- Toggle Video Bind: a key (Ctrl+Shift+X by default) turns your camera on and off in a call. Needs Ctrl or Alt held with the key, since that is the only kind of key Sunbird lets a plugin take while Discord is focused.
- Voice Join Messages (partial): adds a note only you see to a friend's DM when they join a voice channel. It only sees channels Discord sent this client, and it cannot load a DM that is not open yet or check channel permissions.
- Voice Stats: counts how long you have spent in voice with each person and shows it in a Voice Time tab on their profile.
- Zip Preview (partial): a message row lists what is inside a ZIP attachment and shows its text and pictures. The panel opens as a page instead of inside the message, downloading one file needs a save call (fork change `new:save-file`), names sort by bytes instead of by language, and ZIP64 archives are not read.

## Vencord and Equicord ports (porter-2)

- Plain Folder Icon (partial): draws one picture on each server folder. Phoenix gives plugins no way to draw its own folder glyph in the folder colour, so the picture comes from a web link (Twemoji's folder by default). Fork change `new:plain-folder-glyph` would close the gap.
- Universal Mention (partial): a `/mention` command with a name list as you type, read from Discord's saved people. Phoenix gives plugins no way to add people to the `@` list itself, so fork change `new:mention-completions` would make it work the original way.
- Husk: a message menu row (Phoenix has no hover bar for plugins) that reacts with the husk emoji, looking for one of that name in the server first. Ships switched off.
- Ignore Activities (partial): a script plugin that takes hidden activities out of the presence Discord sends (gateway op 3). The Rust interface cannot rewrite outgoing frames yet (upstream changes 316, 1833 and 1834). Activities are listed by name or app id because plugins cannot add toggles to the Registered Games page.
- I Love Spam: clears the likely-spammer user flag from message authors on new messages and loaded history, so Discord has nothing to fold away. Not yet seen against a real flagged account.
- Implicit Relationships (partial): `/implicit` opens a page in place of the Implicit tab on the Friends page, which plugins cannot add to (`new:friends-tab`). It reads Discord's affinity list (a read, nothing is sent) and adds non-friends from your DMs.
- Ingtoninator: done. The send hook changes the text; the composer button needs the composer-actions slot, which this build may lack, so `/ingtoninator` flips it too. Ships off because it changes what you send.
- Reply Ping Control: done. Changes the mentions on incoming replies to you as they arrive (gateway rewrite), so nothing is sent.
- Ping Notifications: done. Mutes come from the cache (server mute, channel and category overrides). Not ported: the Do Not Disturb check, since plugins cannot read your status yet.
- In Role: done. `/inrole` plus a message menu row for role mentions. Not ported: the row on a role's own right-click menu, since plugins cannot add to role menus yet.
- Mutual Group DMs: done as a profile tab; desktop shows it from a message's menu. Missing fork hook: jumping straight into a channel, so rows open the group's link instead.
- Polish Wording: done. The send hook runs the same four fixes. Equicord's sentence splitter never split on a full stop, so capitals only came after ? and !; this one splits on full stops too, skipping "...", "e.g." and "Mr.". Ships off because it changes what you send.
- I Remember You: done. Saves from the client's cache (owners, members of servers you own, and the people in your DMs, which Equicord's skipped) and from your own sent messages (replies and mentions). The list lives in the plugin's storage and opens as a page from `/remembered`, since there is no settings-page slot.
| PinIcon | hc-pin-icon | Ported. Phoenix has no pinned flag in its cache, so the plugin reads `pinned` from loaded messages, the pins list and live message updates. The pin sits under the content, not in the top corner, since plugins can only draw there. |
| MessageColors | hc-message-colors | Ported. Plugins cannot restyle text inside a message, so the colors show as swatches on a line under it instead of coloring the code in place. Reads hex (short and long), rgb(), rgba() and hsl(); skips links and code. |
| MessageLinkEmbeds | hc-message-link-embeds | Ported. The preview is a quote drawn under the message (author, channel, text, attachment count) instead of a rich embed card, since plugins cannot draw embeds. Keeps the allow and block list. |
| MoreCommands | hc-more-commands | Ported, ships off. 42 of 49 commands. Left out: systeminfo and getuptime (no browser details), countdown (one message per command), friendcloud and imgtogif (need canvas and file upload), anime-boys (unreviewed Reddit posts), transform's normalize (no Unicode tables). |
| ProfileSets | hc-profile-sets | Partial, ships off. A `/profileset` command with a pick list replaces the settings tab; loading changes the profile through discord_write after asking, since Phoenix has no profile editor to fill. Covers display name, avatar, banner, about me, pronouns, colours and custom status. Missing: server profiles, decorations, effects, nameplates and name styles. |
| InvisibleChat | hc-invisible-chat | Ported. Same StegCloak format as Vencord and Equicord (AES-256-CTR, PBKDF2-SHA512, zero-width letters), checked both ways against the real StegCloak library. A lock button by the message box writes one and a message menu row opens one; plugins cannot add a button inside a message, so the revealed text shows on a line under it instead of an embed. Only fills the message box, never sends. |
| ReplaceGoogleSearch | hc-replace-google-search | Ported. A message menu row searches the whole message, because plugins cannot read the selected text. 11 engines plus your own; pick one to get a single "Search with" row, or leave it off for a submenu of all of them. Mentions, emoji codes and markdown marks are cleaned out first (a setting). |
| RevealAllSpoilers | hc-reveal-all-spoilers | Ported as a script plugin. A message menu row uncovers every spoiler in that message (text and attachments) instead of Ctrl-clicking one, through a local message update. A second row uncovers the whole chat, and a switch uncovers new and older messages as they load. Nothing is sent. |
| PreviewMessage | hc-preview-message | Ported as a script plugin. An eye button by the message box turns preview on; the next send shows the message only to you and is not sent. `/preview` does the same for one message. |
| RichMagnetLinks | hc-rich-magnet-links | Partial. Each magnet link's file name, size and (optionally) hash show on a line under the message, and a menu row copies the links. Sunbird only opens web and discord links, so there is no open button; paste the link into your torrent app. |
| IgnoreCalls | hc-ignore-calls | Ported as a script plugin. Right click a person or group chat (or a call message) to stop their calls ringing; the call arrives with nobody marked as rung, so Phoenix shows no popup and plays no ring. Phoenix gives plugins no button on the call popup, so the one-off Ignore button became the list. Not tried on a live call yet. |
| IrcColors | hc-irc-colors | Partial, script plugin. Same colour per person as Vencord (xxHash64 of the id as the hue, checked against the library Vencord uses). Phoenix cannot recolour only a name, so the colour is a dot after the name (default) or tints the name and message text together. Member list gets a dot beside the role colour. Not ported: the "only people without a role colour" switch. |
| QuietHours | hc-quiet-hours | Ported, ships off. Same Start and End hours (23 and 8). Holds Discord's sound volume at zero inside the window, waking once an hour instead of checking every minute; pop-up notifications still show. |
| SilentCall | hc-silent-call | Ported, ships off. Drops `POST /channels/{id}/call/ring` for DMs and group DMs, with the same four settings, chat bar phone button, person menu row and `/silentcall`. A chat seen for the first time is looked up and its ring sent again if it should ring. Differences: the button shows in every chat (no event says when the open chat changes), the menu row has no tick (no checkbox rows) and group DM menus get no row (no group DM menu target). |
| ServerPinner | hc-server-pinner | Ported, ships off. Same three settings and defaults. A server's right-click menu shows "📌 Pin this server" or "📌 Unpin this server"; pinning puts it first in the saved JSON list, with the original's notifications. The original never drew a pinned category either, so the list is only kept. |
| TimeDelete | hc-self-destruct | Merged into Self Destruct, ships off. Same two settings (off, 5 seconds). Each message you send is deleted after the delay; a clock button in the header turns it on or off. |
| VCOwnerDetector | hc-vc-owner-detector | Ported, ships off. Same two settings, the channel menu row "Check VC Owner", the check one second after you join a voice channel, the same notices and the Alt+V server list editor. A permission change to your voice channel re-checks it instead of a timer every two seconds. Not ported: the yellow speaking name when you own the channel (voice list names belong to the call tiles helper, and the SDK has no voice list name style). |

## Vencord and Equicord ports (porter-3b)

Needs-fork rows from S to Z that Sunbird's script plugins can already do, as JavaScript.

- Sticker Blocker: `hc-sticker-blocker` (script). Block from the message menu; the sticker is taken out of new messages and history, with a placeholder line. No picker menu and no gif.
- Show Badges In Chat: `hc-show-badges-in-chat` (script). Discord profile badges and Nitro beside names in chat. Vencord and Equicord donor and contributor badges come from their public lists, with the original's switch and position for each kind. Nitro after a profile is opened.
- Show Roles In Chat: `hc-show-roles-in-chat` (script). Highest role in its colour on each message, after the time. Hide and unhide from the message menu; no menu on role mentions or the server's role list.

## Vencord and Equicord ports (porter-3c)

Rows that waited on a fork hook, done once the hooks reached the fork's main.

- Server Search (partial): a button at the top of the server list opens a search for your servers and the text, announcement and forum channels you can see, and opens the one you pick with the navigate call. Discord's own quick switcher cannot be opened from a plugin, so the search is the plugin's own: it finds no people, DMs or voice channels. A server opens on the channel you last had open there, or on a setting-chosen channel, and a shortcut can open the search.

- HaloCord mic engine (partial): the Stereo Loader plugin (`plugins/hc-stereo-loader`, off at first, from 99f9's PhoenixStereo) covers stereo send up to 384 kbit/s, the Opus controls, gain and the raw voice switches, all behind the plugin's cogwheel. Nothing sits in Discord's own Voice & Video page. The equaliser, voice effects and extra mics and speakers stay in still-missing as `HaloCord: mic EQ and effects`. Force Mono stays too: plugins cannot switch the output to mono. The studio profile button is Stereo Loader's Show Stereo Mode button (off until that switch is on): it puts the mic on Phoenix's studio input profile (no echo cancelling, noise suppression or auto gain) and back to the profile it saved. There is no separate Stereo Mode plugin. Halo Engine stays in the tree for history and is not offered or loaded on Windows, because its library is a Linux .so.
## Cannot port (and why)

- The MochaCord glass, blur, hover rings, panel layout, rounded and full voice avatars, server rail and folder side looks: Phoenix draws with its own GPU renderer, not web pages, so there is no CSS to restyle. Only the nine theme values carry over (item 5).
- BetterDiscord and Vencord plugins that patch React components: there is no React in Phoenix.
- Old voice panel parts tied to the browser voice stack: Krisp and Speex switches, VST host, spatial audio, WebRTC stats chip. Phoenix's voice engine is native; these return only through the voice module below.

## Where the coming voice settings module plugs in

Update: stereo shipped as the Stereo Loader plugin (`plugins/hc-stereo-loader`), not as a section in Discord's Voice & Video page and not as a `halocord-voice` plugin. The plugin's cogwheel settings are the only controls, and there is no standalone window. What is still to come is the rest of the voice module: the equaliser, voice effects and extra mics and speakers, which need Phoenix audio graph hooks.
The old HaloCord voice panel had: echo cancellation, noise suppression, auto gain, stereo, adaptive packet time, Opus bitrate (min, target, max), constant bitrate, DTX, encoder complexity, error correction, packet time limits, capture rate, extra mics and speakers with gain, and an equaliser. The stereo, bit rate and processing switches now come from Stereo Loader; extra devices and the equaliser need Phoenix audio graph hooks and come later.

## Sunbird changes that would help (not sent upstream yet)

- B. Typed user flags in member and author decorations, so tag plugins need not read raw JSON. Helps items 9 and 10.
- C. A typed `PRESENCE_UPDATE` payload. Helps item 9.
- AH. A save-file call (pick a folder once, then write bytes there). Lets Download All Attachments save to disk.
- AI. Multipart bodies in `discord_write` (a file part plus JSON). Blocks sticker cloning and any upload.
- AJ. A menu target for emoji and sticker picker items. Blocks rename and delete from the picker.
- AK. A typed write for Discord's synced user settings (frecency). Blocks removing from frequently used.
- AL. A hook that can drop or quiet an incoming mention or notification before Discord shows it. Blocks AntiPing.

## TestCord ports (E to P)

Ported from TestCord's own plugins by porter-5. Every row ships switched off when it sends as you.
- Embed Builder (`plugins/hc-embed-builder`): slash commands that reply with embed JSON and copy it; the site link is a setting.
- Freaky (`plugins/hc-freaky`): slash command that sends as you, so it ships off; ending emojis and chance are settings.
- Grammar (`plugins/hc-grammar`): send hook; fixes the original blocking every capital when its block list was empty.
- Grammar Fix (`plugins/hc-grammar-fix`): send hook; the original's dictionary link is gone, so the list is a setting plus an optional link you choose; links are never capitalised.
- Leet Text (`plugins/hc-leet-text`): slash command that sends as you, so it ships off.
- Poll Maker (`plugins/hc-poll-maker`): slash command that sends as you, so it ships off; icon, option cap and error text are settings.
- Profanity Filter (`plugins/hc-profanity-filter`): send hook; fixes the original sending the unfiltered text; drops or sends a duck when nothing is left.
- Profile Media (`plugins/hc-profile-media`): person menu with four rows; reads the profile through Discord's own API; size, format and server profile are settings.
- Icon Export (`plugins/hc-icon-export`): slash command that copies, never sends; type and format are options, the default format is a setting.
- First Message Guard (`plugins/hc-first-message-guard`): send hook; there is no channel-select event, so moving channels is seen at your next send there, and the original's dialog became 'send it again', with a confirm window (0 for none); servers and DMs are separate settings.
- Nyaaa (`plugins/hc-nyaaa`): send hook plus a command; the header button became a shortcut, and edits are left alone because Sunbird has no edit hook; code, links, mentions and emojis are never touched.
- Message Statistics (`plugins/hc-message-statistics`): send hook that only counts, kept a year in local storage; the settings panel became `/mystats full`, and `/mystats reset` clears it.
- OpSec (`plugins/hc-op-sec`): send hook running the original's 745 rules through the host regex, cached once. Reading nearby messages for context was left out because the send hook cannot read the chat; the possessive fixer was dropped because it added 's to every capitalised word; ellipses and spaces before quotes now survive; curly quotes work (the original's were a no-op); the custom swaps default empty instead of an insult.
- Mute Unmute Servers (merged into `plugins/hc-mute-all-servers`): guild menu row with four children plus four slash commands; server list from GET /users/@me/guilds, private chats from GET /users/@me/channels; the same PATCH bodies as TestCord. The private chat mute sends only muted and mute_config for each chat, since the plugin can't read the client's existing override store.
- Metadata Scanner (`plugins/hc-metadata-scanner`): message action; downloads the picture with http fetch (link, then Discord's copy) and reads JPEG EXIF, WebP chunks and PNG tEXt, zTXt and iTXt with a small built-in inflate. Shown with choose, which gives the report and up to three buttons.
- Friend joins note (`plugins/hc-friend-joins-note`): gateway READY, GUILD_CREATE and VOICE_STATE_UPDATE keep a seat map; RELATIONSHIP_ADD, UPDATE and REMOVE plus a one-time read of your friends list keep the friend set. Names come from the event or the local store. Read-only.
- Mod alert (`plugins/hc-mod-alert`): gateway READY, GUILD_CREATE, VOICE_STATE_UPDATE and the role events keep owner, role permissions and seats; member roles come from the event or the local store. Read-only.
- Message Cleaner (`plugins/hc-message-cleaner`): channel menu action and declared /purge and /stoppurge commands; pages the channel with discord get and deletes with discord_write, waiting out 429s. PurgeMessages is folded in as /purge.
- Leave All Groups (`plugins/hc-leave-all-groups`): lists group DMs with discord get and leaves each with a discord_write DELETE, silent by default. The original had no keep list and left groups you own.
- Fast PFP (`plugins/hc-fast-pfp`): message action with two children; downloads with http fetch, base64-encodes in the plugin and sends PATCH /users/@me through discord_write.
- Personify (`plugins/hc-personify`): slash command (Sunbird's send hook is synchronous, so the rewrite can't run on every message); http fetch to an OpenAI-style chat endpoint, reply read with json Value.
- Good Person (`plugins/hc-good-person`): messages send hook for outgoing text; rewrite intercept on MESSAGE_CREATE and MESSAGE_UPDATE with set_content for incoming text.
- Message Tags (`plugins/hc-message-tags`): message action with one child per tag plus Clear; message-content decoration for the tag line; plugin storage per message; /tags command in place of TestCord's toolbox dialog.
- Femboy Command (`plugins/hc-femboy-command`): slash command plus http fetch of each site's JSON API; rating lock added to every search and checked on every post. XBooru, TBIB and FemboyFinder left out: no reliable safe filter, and FemboyFinder's site is gone.
- Mutual Server Members (`plugins/hc-mutual-server-members`): guild menu row opening a dialog with a server dropdown, search input and bots toggle; one SQL join over the client's member cache (members Discord has loaded, as TestCord's GuildMemberStore). TestCord's type-two-IDs mode is covered by the dropdown, which lists every server you are in.
- Mini Games (`plugins/hc-mini-games`): the game rides in zero-width characters after the fallback text, byte for byte TestCord's wire format; one throttled SQL scan of cached DM messages rebuilds each game; MessageContentMarkup decorator on the latest move; conditional Play message action with a choose list; user menu row with Tic-tac-toe and the three RPS opening moves; SHA-256 commit and reveal with a hand-written hash; nonces from an entropy pool stirred by gateway traffic and timestamps, since wasm32 has no random source. TestCord's in-chat buttons become the Play menu, because Sunbird has no buttons inside messages.
- Auto Reply (`plugins/hc-auto-reply`): gateway MESSAGE_CREATE with a channel-kind lookup for one-to-one DMs; every original setting (lines, people and chats lists, pick mode, cooldown, mention, quote, bot and delay settings); the button toggles the active setting. Ships off.
- ChatGPT Writing (`plugins/hc-chatgpt-writing`): send hook running the original's local tidy-up (word fixes, capitals, mood face or emoji); no AI is called, as in the original; the button toggles the feature.
- AntiFilter (`plugins/hc-anti-filter`): send hook with all seventeen original styles, links, custom emoji and mentions left as typed; the button toggles it; `/antifilter` shows the zero-width rewrite back to you only.
- AutoResponder (`plugins/hc-auto-responder`): gateway MESSAGE_CREATE with DM and server triggers (mention, reply, ten-minute follow-up), last-15 history, the original prompt, burst gathering, typing dots and answer delays; Groq or a custom OpenAI-style service in its own settings, since plugins cannot read TestcordAI's. Ships off.
- Chat Buttons Plus (`plugins/hc-chat-buttons-plus`): your own buttons that send a message each, with an editor page (label, message, icon drawing, on/off) opened from a settings button; icons checked the original's way. The old Meow and Woof starter buttons were not carried over.
- AI Translate (`plugins/hc-ai-translate`): send hook holds the message back, rewrites it through OpenCode Zen's free models (one retry without generation controls, a 60 s hold after rate limits, a content cache), then posts it; the button toggles it. The model list picker becomes a text setting (free names only, big-pickle otherwise), and the target language is a text setting holding the same language names the original listed. Ships off.
- RPC Editor (`plugins/hc-rpc-editor`): gateway-send intercept on outgoing presence applies your per-app replacements (type, name, details, state, images, stream URL, hiding assets or timestamps, with the original's `:tokens:` and `null`) before Discord sends it; the editor page lists your running activities and their app IDs, then one card per replacement. Ships off.
- Compose Mode (`plugins/hc-compose-mode`): holds Sunbird's `ctrl-enter-send` switch while on, so Enter starts a new line; button spot and show-button settings as the original. The message-box right-click toggle has no Sunbird menu spot and was left out.
- Auto Message Repeater (`plugins/hc-auto-message-repeater`): entries page (message and delay per line, saved as you type) opened from a settings button; per-entry timers with the ±25 ms wobble; filler sentences from the word setting every 1 to 5 sends. Ships off.
- Flood Panel (`plugins/hc-flood-panel`): dialog with the original phrases or a loaded .txt, delay choices, random or in-order picks, and the 1 s hold after a rate limit. Loading a file needs Sunbird's file picker, which does not answer on Windows yet. Ships off.
- Voice VU Meters, Kurtzon (`plugins/hc-voice-vu-meters`): left and right meters with a divider at the end of each person's row in a voice channel and on call tiles and screen shares, with the original's settings (nine tile spots, peak hold lines, peak numbers you click to reset, a button by your name). Sunbird measures and draws them, so it needs a build with the `voice-user`, `call-tile` and `stream-tile` places. Both bars move together, as Phoenix gives no stereo levels. The original's setting for streams you muted is left out, as Phoenix does not say which streams are muted.
- Voice Buttons, Equicord (`plugins/hc-voice-buttons` 0.3.0): chat, mute and deafen icons on each person's row under a voice channel, the same on their menu and in `/voicebuttons`. Muting one person's soundboard on this device has no host call, and the icons have no hover tip.
- Image Filename (partial, `plugins/hc-image-filename`): each picture's file name under its message (whole link for GIF sites, or everywhere when set), from uploads and link previews. The original's hover tooltip waits on an `image-hover-tooltip` fork hook.
- PetPet (`plugins/hc-petpet`): `/petpet` pats an attached picture, a linked picture or a person's avatar (server avatar unless `no-server-pfp:`) into a ten-frame looping GIF and sends it here after asking, with the original's `delay:` and `resolution:` (capped at 512). The hand pictures are fetched from VenPlugs' petpet repo on first use. Putting the GIF in the message box instead waits on a `ui.stage-file` fork hook.
- Follow User (switched off, `plugins/hc-follow-user`): Follow, Unfollow, Pin and Unpin rows on people, the original's follow window behind a button by your name, and its header button; the voice tracker sees where the followed person goes and `voice join` follows. Every original setting is kept. One person at a time, kept in the `followUserId` setting.
- Random Voice (`plugins/hc-random-voice`): a dice button by mute and deafen joins a random voice channel that passes the original's filters. The right-click server checklist is not ported: the server ids are typed in the settings instead.
- Solo Audio (`plugins/hc-solo-audio`): the original's Solo Audio Control panel, named groups with their own volume, background volume and keep friends audible. Its quick menu on the button needs a right-click, which mounted buttons do not report, so everything in it is in the panel.
- View Icons (`plugins/hc-view-icons`): avatar, server avatar, decoration, server icon and banner rows with the original's format and size settings. Group DM icons have no menu a plugin can add to.
- Send Timestamps (`plugins/hc-send-timestamps`): the original's picker and `replaceMessageContents`.
- Voice Rejoin (`plugins/hc-voice-rejoin`): remembers your voice channel and rejoins it after a restart, with the original's delay, time limit, ended-call and DM-only settings.
- Voice Fake Detector (`plugins/hc-voice-fake-detector`): a ghost in the member list and a notification for a faked mute, deafen or camera. The marks on voice channel rows and profiles need a loader decoration there, which does not exist yet.
- Follow Majority (switched off, `plugins/hc-follow-majority`): remembers who shared your channel and moves you when a set share of them (75% by default, at least 2) sit in one other channel of the same server.

## Swarm 40 p10 ports (13 December 2026)

From the p10 list (statuscommand to ZIPplus). Quest Completer (`plugins/hc-quest-completer`) shows requirements, deadlines and progress reported by Discord. Acceptance and claiming happen in Discord. The other ports include unreadBadgeCount (`plugins/hc-unread-count-badge`), streamerModeOnStream (`plugins/hc-halo-streamer-live`), timeDelete (`plugins/hc-time-alog`) and ZIPplus (split across `plugins/hc-auto-zipper` and `plugins/hc-zip-preview`; only zipping on upload is missing, for the upload hook).
- Status Command (switched off, `plugins/hc-status-command`): `/status` with a presence choice and a duration like `1h 30m`; the revert is saved, so a restart still puts the old status back on time.
- Steam Status Sync (switched off, `plugins/hc-steam-status-sync`): each Discord status maps to a Steam chat status through `steam://friends/status/`, which needs the newer Sunbird build (fork change `steam-friends-status`); until then it logs and changes nothing.
- Universal Volume (switched off, `plugins/hc-universal-volume`): everyone in your voice channel is set to one local volume through `voice set-local-volume`, including people who join later.
- Silent Typing (switched off, `plugins/hc-silent-typing`): typing requests are dropped while on, a button by the message box or in the header, `/silenttype`, and per-chat exceptions by server or user id. This is the never-send-typing rule, where Shy Typing only quiets places you have not spoken in lately.
- Anti Rickroll (`plugins/hc-anti-rickroll`): a warning under messages with known rickroll links (the original's lists) or your own custom links and video ids.
- Super Reactions (partial, switched off, `plugins/hc-super-reaction-tweaks`): every reaction you add is a super reaction, through the `super-reactions` switch. The cap on super reactions playing at once needs a fork hook in Discord's burst-effect code.
- Surface Translate (partial, switched off, `plugins/hc-surface-translate`): server channel and thread names translated through the keyless Google endpoint and shown through local renames, queued as names are drawn, with a 60 second pause on 429. Topics and search-result messages need fork hooks.
## Swarm 40 p07 ports (13 December 2026)

- Disable Cameras (`plugins/hc-disable-cameras`, switched off): a voice frame joining a new channel has `self_video` forced off, through the outgoing frame hook. Turning the camera on inside the same channel afterwards still works.
- Decibel Limiter (`plugins/hc-decibel-limiter`, no longer offered: Mic Spam Guard does the same job): voice levels watched ten times a second; past the trigger share of full scale (85% by default, about -1.4 dBFS) a person's sound goes off and their volume comes back after the mute time, with the original's per-person cooldown, notes and log lines.
- Custom Timestamps (`plugins/hc-custom-timestamps`, switched off): moment formats (tokens and the `LT`/`LLLL` presets) plus `[calendar]` and `[relative]`, written on the line under each message, with the four calendar format settings. The web original also rewrote hover tooltips and screen-reader labels; Phoenix gives plugins no door there, so those stay Discord's own. Compact mode has no separate Phoenix rendering either.
- Disconnect User (`plugins/hc-disconnect-user`, switched off): menu rows on people set the watched person; joining or moving voice there disconnects them when your member permissions hold MOVE_MEMBERS, through the same member update the web original sent. A header button names the watched person and pressing it stops the watch (the web original's icon cleared on right-click).
- File Preview (`plugins/hc-file-preview`): a Preview File row on messages with PDF, Office or 3D files opens the same Google, Microsoft or viewstl viewer pages the web original embedded in a pop-up frame, warns over 10 MB, and can force Google for Office files.
- Export Messages (`plugins/hc-export-messages`): an Export message row saves the one message as the original's text file (`message-<id>-<date>.txt`, files and previews listed), and the optional `/exportcontacts` copies friends, blocked and requests (types 1 to 4) to the clipboard as JSON. The original's open-the-file-afterwards setting is left out: Phoenix's save call does not hand back where the file went.

## Swarm 40 p06 ports, finishing touches (13 December 2026)

- Mod Alert (`plugins/hc-mod-alert` 0.3.0): AntiMod's alarm sound and volume join its notices, and MOVE_MEMBERS counts as a moderator under the broad rule, as AntiMod's permission list had it. AntiMod itself was already ported here.
- Do Not Disturb While Gaming (`plugins/hc-halo-game-dnd` 0.2.0): the status to set while playing is now a choice (Online, Idle, Do Not Disturb, Invisible), AutoDNDWhilePlaying's one setting. Holds saved before stored the old choice as Do Not Disturb.
- Anti Move (`plugins/hc-anti-move` 0.2.0): a wait before going back after a forced move or disconnect, AntiDeco's pause, with a recheck so a channel you pick yourself during the wait wins. AntiDeco itself was already ported here as the disconnect half.

## Swarm 40 p06 ports, batch 1 (13 December 2026)

- All Connections Enabled (`plugins/hc-all-connections-enabled`): every connection on a profile is switched on as it arrives, and the ones Discord had off get the original's `(Disabled)` mark. Two small settings of ours (the mark text and a note when one switches on) join the original, which had none.
- AntiGroup (`plugins/hc-anti-group`, switched off): a new group chat someone else made is left after the wait, with the leaving message first, unless its owner or anyone in it is whitelisted. Every original setting is kept; the wait is in seconds here.
- AntiPing (`plugins/hc-anti-ping`): the plan's AL hook exists now, so incoming server messages are rewritten before Discord handles them: everyone flag, mentions of you and of your roles come out as the settings say, with friend, server and person bypasses. The snooze the original hid in its toolbox menu is `/antiping-snooze`, and the whitelist toggles are rows on the server and person menus.
- Anti-Antilog (`plugins/hc-anti-antilog`): nonce lookalikes lose their nonce before Discord handles them, and embeds or attachments an edit removed are put back from the messages this client has seen, including the suppressed-embeds case.

## Swarm 40 p06 ports, batch 2 (13 December 2026)

- Hook, accroche (`plugins/hc-accroche`, switched off): a person's menu hooks them, and they are moved back to your channel when they change channels, or you change yours; anchoring returns you to their channel when you are moved, on the events and a five-second check. Every original setting is kept, with waits in seconds.
- AntiSnitch (`plugins/hc-anti-snitch`): the original's built-in list of watched ids is not shipped; yours comes from the settings or a person's menu, stored on this device. Joins and typing in your open chat alarm, with the original volume and typing settings (typing alerts are throttled per person, which the web original did not need because its toasts replaced each other).
- AutoDeco (`plugins/hc-auto-deco`, switched off): a person's menu picks the one person; when they join your voice channel you leave it.
- Auto Jump to Message (`plugins/hc-auto-jump-to-message`): a desktop notification jumps to its chat unless the chat, its category or its server is muted. Plugins can't read window focus, so the unfocused-only setting means "unless that chat is already open".

## Swarm 40 p06 ports, batch 3 (13 December 2026)

- Better Bios (`plugins/hc-better-bios`): desktop profiles have no plugin section slot, so the Member Since line is a row on the person's menu, with the account date under it. The original had no settings; the label and clock ones here match Better Joined Date.
- Better Ban Reasons (`plugins/hc-better-ban-reasons`, switched off): Phoenix has no ban modal for plugins, so `/betterban <person> [reason]` picks from your saved reasons (each with its delete window), Discord's plain ones, or a written reason, then confirms before banning.
- Audit Log Channel (`plugins/hc-audit-log-channel`): the channel-list row waits on a sidebar hook, so the page opens from the server's menu instead, with search over the loaded entries, loading older entries, and the name-hiding the original page did in Streamer Mode.
- Client Side Block (`plugins/hc-client-side-block`): the message-hiding core (blocked people and your list, server lists, a person's menu toggle) through the rewrite hide hook. Hiding voice channels, member list entries, empty role headings and reply bars waits on fork hooks; those settings stay and say so.

## Plugins that need HaloBridge's desktop helper (13 December 2026)

Both load on stock Sunbird; what they do comes from the same desktop helper `hc-halo-bridge` talks to, which is part of a Linux desktop setup and not in this repo.

- Clips (`plugins/hc-halo-clips`, from HaloCord Yapfast's Clips): Clip and Record buttons in the account row and `/clip`. Phoenix's own clip recorder is Windows-only, so the helper keeps the last 30 seconds of the stream you share or watch and saves or records it; without the helper every press says so.
- Music Controls (`plugins/hc-halo-music-panel`, from HaloCord PanelLayout's music and ping monitor modules): the song playing in any desktop media player, with its buttons, and a ping, memory and uptime line above the account. Plugins cannot read the desktop's players, so the helper reads them; the ping works without it. HaloCord's synced lyrics are not ported.

## o5 parity ports (15 December 2026)

- NSFW Gate Bypass (`plugins/hc-nsfw-gate-bypass`, off at first): rewrites the signed-in user in `READY` and `USER_UPDATE` (adult birthday, age group, verification status, `nsfw_allowed`, the two flags the original adds), clears `nsfw` and `nsfw_level` on servers and channels in `READY`, `GUILD_CREATE`, `CHANNEL_CREATE` and `CHANNEL_UPDATE`, and marks invite lookups age verified. Left out: the original's stage speaker override, a client store check with no gateway or API field (see `docs/handoff/o5-parity-hooks.md`).
- Custom Profile (`plugins/hc-custom-profile`, off at first): rewrites the answer to the client's own request for the account's profile, and renames the account on its messages with a local rename. Plugins' own requests skip that rewrite, so Profile Sets still saves the real profile. Left out: copying another person's profile, the email, phone and account age fields, and avatar decorations.

## Q to Z parity (18 December 2026)

- Relationship Notifier (`plugins/hc-relationship-notifier`): a notice when a friend, request, group chat or server goes, including while Discord was closed. Replaces Sunbird's own `relationship-notifier`, which lacks the notice that stays. Your own removals are told apart by the client's own request. The original's bar across the top is a notice that stays until closed, and pressing it can't open the profile: plugins have no call for that.
- Show Timeout Duration (`plugins/hc-show-timeout-duration`): clock and time left by the name in chat. Replaces Sunbird's own `show-timeout-duration`, which searches the message cache for every drawn message and redraws everything each minute. In the Tooltip shows the clock alone, since what plugins draw by a name has no hover tip.
- USRBG (`plugins/hc-usrbg` 0.2.0): puts the banner into the profile Discord reads, so it draws in Discord's own place. Voice backgrounds belong to the call tile work.
- Sort Friends: the native Pending tab keeps its own order. Reordering `READY` is out for a large account: the loader passes a `READY` over 2 MB unhooked.
- Questify (`plugins/hc-questify`, off at first): the Quests page half of the original, beside Quest Completer, which has the server list button and progress dashboard. Changes Discord's answer to the quest list, the quest decision and the profile badges. Left out: the tile's right click menu (a dialog of tick boxes picks ignored quests instead), the friends and member list promos and the moved quest notices, which Phoenix has no separate request for, and remembering the page's sort and filters, which Discord keeps itself.
- Toast Notifications (`plugins/hc-toast-notifications` 0.2.0): real banners in the chosen corner through `ui.show-banner`, with time, opacity and how many at once. Not here: hiding in Streamer Mode (plugins can't read it), right click to mark as read (a banner only reports a press), and the timer bar that stops under the pointer.
- Voice Fake Detector (`plugins/hc-voice-fake-detector` 0.3.0): the mark is on voice rows too, through the `voice-user` decoration.
