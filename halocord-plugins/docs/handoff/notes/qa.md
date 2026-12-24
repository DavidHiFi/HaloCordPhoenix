# Sunbird plugin QA, 11 December 2026

QA thread, run from 4:24 am to about 5:00 am. Two Discord builds were live during the run:

- 2.0.100825: DiscordDevelopment, pid 22628, started 4:24:11 am. It ran until the restart at about 4:30 am.
- 2.0.101368 (canary): DiscordCanary, pid 12536, started 4:30:59 am. It is still running.

Sunbird was 2026.12.10.1147-771cf46b9 on both. Every number below says which build it came from.

## The short version

- On canary 2.0.101368, Sunbird is not ready. It says itself: "running 2.0.101368, supported 2.0.100825". Five core hooks fail: access gate, the GPUI builders, the settings page, pop-ups, and Discord's web requests. Plugins have no way to run Discord commands. This is a Sunbird core job. The stereo thread owns the locator code, so I did not touch it.
- So 10 switched-on plugins fail at start on canary. Six of them are all the HaloCord plugins that draw something. The only one left working is the Stream Deck one (hc-deck).
- The Stream Deck plugin never started on the old build. It crashed when Discord opened before sign-in. It is fixed and is now live as 1.0.2. The bridge answers.
- Memory stays flat. Idle CPU does not: Discord on canary uses about 12% of one core with nobody touching it.
- Two code fixes, each with host tests: hc-deck, and the Dead Members cache cap.

## Plugins

Plugins switched on match `plugins.json` on both builds: 41 names, plus hc-deck. hc-deck is a script plugin that loads by default. 75 plugins are installed.

| Plugin | 2.0.100825 | 2.0.101368 canary | Memory / CPU notes | Fixed? |
|---|---|---|---|---|
| hc-deck (Stream Deck) | loaded 1.0.0, but its loops never started (crash on empty screen list) | loaded; 1.0.1 started at 4:31:10, 1.0.2 live since 4:50:56 | push loop woke every 250 ms forever and retried a closed bridge every 250 ms | yes, 5e8e4e7 + 04da73c |
| hc-copy-media-link | loaded, no error | error: `message row: not-on-this-platform` | no timers, no growing state | needs Sunbird core |
| hc-copy-sticker-link | loaded, no error | error: `message row: not-on-this-platform` | same | needs Sunbird core |
| hc-copy-user-mention | loaded, no error | error: `menu row: not-on-this-platform` | same | needs Sunbird core |
| hc-copy-user-url | loaded, no error | error: `menu row: not-on-this-platform` | same | needs Sunbird core |
| hc-quick-mention | loaded, no error | error: `message row: not-on-this-platform` | same | needs Sunbird core |
| hc-mocha-look | loaded, no error | error: `themes need Sunbird on desktop` | holds one look, nothing grows | needs Sunbird core |
| call-timer | loaded | error: `not-found-in-this-build` | – | needs Sunbird core |
| favorite-anything | loaded | error: media favorite buttons `not-found-in-this-build` | – | needs Sunbird core |
| game-activity-toggle | loaded | error: `not-found-in-this-build` | – | needs Sunbird core |
| permissions-viewer | loaded | error: `not-on-this-platform` | – | needs Sunbird core |
| message-logger | loaded | loaded, menu unavailable | its hook blocked Discord for 54.9 ms at 4:38:44, and 10.0 to 11.7 ms three more times | not ours (Sunbird built-in) |
| clear-urls | loaded | loaded | a hook blocked Discord for 34.7 ms at 4:46:36 | not ours |
| no-ads, view-icons, gif-paste, hide-composer-buttons, notification-volume, read-all, server-list-indicators | loaded | loaded, parts missing (`not-found-in-this-build`) | – | needs Sunbird core |
| the other 22 switched on | loaded | loaded, no error | – | – |

On the old build, `server-list-indicators` and hc-deck both asked for Discord commands before sign-in and got "no command layer". On canary, every command call fails that way even after sign-in: "command runners: [], plugins fall back to the UI".

From 4:46 am, other threads loaded seven more plugins live: detect-block, last-active, show-connections, show-hidden-things, usrbg, better-sessions and taptap. They are not in the table.

Plugins in the HaloCord-Sunbird repo that are not installed live: copy-file-contents, copy-profile-colors, dead-members, forward-meta, message-fetch-timer, new-user-indicator, normalize-links, reaction-logger, song-link, toast-notifications, voice-count, voice-download. I read their code but could not run them.

## Startup

| | 2.0.100825 | 2.0.101368 canary |
|---|---|---|
| Sunbird indexing Discord's code | 0.90 s | 1.40 s |
| Sunbird hooks matched | all 65 patches ok; 56 locators reused, 132 found new | 5 critical and about 20 feature patches failed; 24 reused, 99 found new |
| Sunbird "hooked Discord in" | 17.30 s | 10.67 s |
| Discord ready to draw (main_init) | 17.83 s | 11.39 s |
| First frame | 19.55 s (1,964 ms over a 1,000 ms budget) | 12.67 s (1,487 ms over the same budget) |
| Gateway ready | 62.31 s | 14.63 s |
| Fully loaded | messages at 66.10 s | 14.82 s |

The old build sat on the login screen ("first screen (login)") for about 40 s, which is why its gateway came up late. Canary went straight in. Canary hooks faster mostly because so many of the hooks failed to match.

## Idle use

Old build 2.0.100825: one reading at 4:26 am. Discord used 770.8 MB in use and 317.1 MB private, with 107.75 s of processor time so far. The 10-minute sampler never wrote its file, and the restart at 4:30 am would have cut it off anyway. There is no idle trend for this build.

Canary 2.0.101368: 21 readings every 30 s from 4:35:02 to 4:45:03 am.

- 4:35:02 to 4:40:02, nobody using Discord: 35.8 s of processor time in 300 s, which is 11.9% of one core, 3.1 to 4.4 s every 30 s. Memory in use was 757.4 to 763.1 MB. Private memory was 290.6 to 296.0 MB. No growth.
- At 4:40:20 Discord came to the front and its audio started (mic capture, two new high-priority threads). From then on it used 4.4 to 8.6 s every 30 s, about 16% of one core. Memory went up once, by 18 MB to 779 MB, and stayed there. Threads went from 139 to 167 and back down to 156. Handles went from 1,893 to 2,045 and back down to 1,997.
- Whole 10 minutes: 88.7 s of processor time in 601 s (14.8% of one core). Memory in use was 758.0 MB at the start and 777.2 MB at the end. Private memory was 292.8 MB at the start and 298.4 MB at the end.
- In a 20 s check at about 4:47 am, Discord's window thread used 812 ms, or 4% of one core, with nothing on screen changing. The threads Sunbird started at 4:31:10 used about 0.5 s, about 2.5% of one core.
- Discord logged 33 "foreground hang" warnings in the first 5.5 minutes on canary. The median was 96 ms and the longest 946 ms, almost all while nobody was using it. The worst one shows drawing at 216 ms and the Friends page at 82 ms.

Sunbird has no per-plugin CPU or memory figure. The only per-plugin costs it reports are the "blocking hook took" lines in the plugin table.

## Stream Deck bridge

- 2.0.100825, 4:27 am: `GET 127.0.0.1:47830/state` with the deck header answered `{"ok":false,"error":"Sunbird is not running, or its hc-deck plugin is off"}`. Without the header it answered 403, which is correct. Fail.
- Canary with 1.0.1, about 4:37 am: `ok: true, ready: true`. Pass.
- Canary with 1.0.2, 4:51 am: `ok: true, version 1.0.2, ready: false`. The plugin marks itself ready from Discord's next outgoing voice update, or from a voice-state command. Commands are broken on canary, so it stays not ready until the next mute or channel change. That is expected after a reload.

## Fixes

All on branch `qa` of HaloCord-Sunbird, in the worktree at `D:\Agent Work\sunbird-swarm\qa`. Main came in through a merge commit (8fc1780); nothing was rebased after the push.

1. `5e8e4e7`, hc-deck: the plugin starts before sign-in, and the state push runs only on change.
   - With no screens listed yet, the screen layout code read a field of nothing and crashed. On 1.0.0 that killed start-up quietly.
   - The push loop woke every 250 ms forever, and tried every 250 ms while the Stream Deck was closed.
   - Now it sleeps until the voice state changes, sends a heartbeat every 5 s (new Heartbeat setting), and waits the retry time after a failed send.
   - Two host tests in `streamdeck/test/sunbird.test.js`. Both fail on the old file and pass on the new one. 21 of 21 Stream Deck tests pass.
2. `04da73c`, hc-deck 1.0.2: the stereo thread's 1.0.1 start-up retry (merged to main as #3) plus fix 1. The README gained the missing Startup read timeout row. Live-loaded through the debug shell at 4:50:56 am. The 1.0.1 file is kept at `qa-data\hc-deck-1.0.1-live.bak.js`.
3. `fa78c89`, hc-dead-members: its who-is-still-in-the-server cache grew with every join and leave and was never capped. It now empties at 6,000 entries like the plugin's other caches. Host test `capped_cache_stays_under_its_limit` passes (3 of 3 logic tests).

4. `76dcacb`, hc-notify-user-changes: it kept the name, online status and voice seat of every person in every server, even with nobody watched. In big servers that grows all session. Each of the three now empties at 10,000 people. Host test `remembered_people_stay_under_the_cap` passes (5 of 5 logic tests). Main (75db6d7, with the 16 new ports) came into `qa` through merge commit `6bc72ed` first.

Code read of every other HaloCord-Sunbird plugin, including the 16 new ports:

- No polling loops, threads, `unwrap` or `expect` calls.
- One timer: Last Online wakes once a minute to age its "3h" labels and drop people offline longer than its Days setting. That is light and it is what keeps the labels right.
- Forward Details caps at 4,000. Last Online caps at 20,000. Reaction Logger trims past 512. Voice Count removes people as they leave.
- Message Load Timer keeps one entry per channel opened. The blocked-users list keeps only people in your friends and blocked list. Both stay small.

## Last Online and Last Active

They do not show the same thing, so nothing appears twice.

- Last Online (HaloCord port) writes a small "offline 3h" label next to names in your DM list, and in server member lists when you turn that on. It comes from online and offline changes Discord sends.
- Last Active (community plugin, live-loaded by another thread at 4:46 am) adds "Last message here" to the user menu and a `/lastactive @user` command. It searches for that person's last message and shows it in a sheet. It draws nothing on name rows.

## Left for others

- Sunbird core on canary 2.0.101368: the locators need updating (stereo thread owns `crates/sigs/src/locate*`). Until then the six HaloCord drawing plugins and the command layer stay off on canary.
- Idle CPU of about 12% of one core on canary, with Discord's window thread at about 4% when nothing changes. Worth a second look once Sunbird matches this build, to split Discord's own share from Sunbird's.
- message-logger's 54.9 ms blocking hook (Sunbird built-in plugin).
