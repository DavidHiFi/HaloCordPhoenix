# Batch 3: the account tools (11 December 2026)

Seven plugins that write to the account are now Sunbird plugins in HaloCord-Sunbird: the six HaloCord ones plus TestCord's PurgeDMs. Every one comes switched off, and none was switched on in the live client. Three more account-writing plugins stay out, each with its reason below.

Branch `batch3`, pull request #5: https://github.com/DavidHiFi/HaloCord-Sunbird/pull/5

| Plugin | Old plugin | Result | Commit |
|---|---|---|---|
| hc-pause-invites-forever | PauseInvitesForever | ported (one gap, fork V) | b306b69 |
| hc-mute-all-servers | MuteAllServers | ported (one gap, fork W) | bb61dc7, 230d05b |
| hc-quick-msg | QuickMsg | partial: a slash command instead of the chat bar button (fork X) | 2f7dd12 |
| hc-antilog-premium | AntilogPremium | partial: cannot wipe other loggers' copies (fork Y) | 1374f27 |
| hc-message-burst | MessageBurst | partial: Discord may show a failed copy of the stopped message (fork Z) | be9b946 |
| hc-lyrics-status | LyricsStatus | ported, with four gaps (forks AA to AD) | 3172698, f5ad0cc |
| hc-purge-dms | PurgeDMs (TestCord) | ported | 0af3836 |
| docs and workspace | - | README, changelog, port plan, workspace list | c55662f |

## What each one does and what is missing

Pause Invites Forever. A row in the server menu pauses that server's invites with no end date, and a second row resumes them. Settings: ask first, only servers you own, show the resume row, say when done (all on). Missing: Sunbird can't tell a plugin whether you have Manage Server, so if you turn "only servers you own" off the row shows on every server and Discord refuses it where you lack the right.

Mute All Servers. A row in the server menu mutes every server with no end date and marks them read. It asks first, sends one change at a time with a gap you set (500 ms by default, 60 s at most), and waits out Discord's "slow down" answers. Settings: ask first (on), mark read (on), include DMs (on), silence @everyone (on), silence role mentions (on), notification level (nothing), phone pushes (off), delay (500 ms), servers to skip (a list of ids), say when done (on). Missing: DMs whose last message id Sunbird doesn't have are skipped when marking read.

Quick Msg. `/quickmsg text` sends the text and deletes it after a wait you set (0 to 600,000 ms, 0 by default). Settings: wait, send silently (on), say when sent (off). HaloCord had a chat bar button that took the draft; Sunbird has no chat bar slot or draft read yet.

AntiLog Premium. "Delete without a trace" in the message menu edits your message first (so loggers keep the edit, not the text) and then deletes it. `/silentpurgeenhanced count` does the same to your newest messages in the channel, after asking. Settings: mode (ghost edit, direct delete or nonce; ghost edit by default), replacement text ("ₓ"), wait between edit and delete (150 ms), accent colour (#ed4245), gap between messages in a purge (500 ms), most messages per purge (100), ask before a purge (on). Missing: HaloCord also wiped its copy from other loggers on your own screen; Sunbird has no shared logger store.

Message Burst. Messages you send within a window you set (3 s by default) are merged into your last message by editing it. Settings: window (3 s, up to 3,600 s), merge messages with attachments too (off), join with a space instead of a new line (off). Missing: Sunbird can stop an outgoing message but not silently, so Discord may show a failed copy of the stopped one.

Lyrics Status. The current lyric line becomes your custom status while music plays. It reads Dopamine, Spotify, TIDAL or any music activity (your choice, Auto by default), gets synced lyrics from LrcLib (address is a setting), tries cleaned-up titles when the first look-up misses, and finds covers through iTunes. A panel above your user area shows the song, the line, progress and three buttons: lyrics on or off, earlier and later by a step you set (250 ms). Each song keeps its own timing. When music stops it puts back your old status, writes a message you set, or clears it, as the settings say. Writes follow the measured limit (5 quick saves, then Discord answers 429 with a 7 s wait): one save at most every 5 s (3 s floor), newest line wins, and a 429 waits out the time Discord gives. Missing: your own screen shows the new status only when the server echoes it (fork AA); Dopamine with its own rich presence off can't be seen and its cover can't be set (fork AB); Sunbird has no switch-off hook, so a lyric left by switching the plugin off is cleared at the next start (fork AD).

Purge DMs. A row on a person's right-click menu (never on yourself) deletes every message you sent in your DM with them, newest first. It asks first, finds the DM (or opens it), then opens a dialog with the counts (deleted, scanned, failed), the status, a feed of each line (DEL, GONE or FAIL with the message text, or what it held) and a Stop button that turns into Close when it ends. It deletes only plain messages and replies, the two types Discord lets you delete, pauses between deletes and waits out every 429 (Discord's wait plus 100 ms, up to 6 tries per request, as the original did). Settings: pause between deletes (200 ms, 50 to 10,000), ask first (on), most messages per purge (0 means all), keep going when the dialog closes (off, which stops it like the original), say when done (on), feed length (250, 10 to 1,000), menu row label ("Purge DMs"). Nothing missing.

## Left out, with reasons

- FakeUrl. It sends links whose text shows one website while the link goes to another. That misleads the people who click them, so it stays out until the owner says yes himself.
- ProfileCopyButton. The original only fills Discord's profile editor with the other person's avatar, banner, bio, colours, name style and status, and the owner reviews it and presses Save. Sunbird has no way to fill the editor's unsaved changes (fork request AE), so a port would have to write straight to his live profile, with no review, and copy another person's whole look onto his account. It also joins that person's tag server on its own. It stays out until fork AE lands and the owner says yes.
- GifTransfer. Favourite GIFs live in Discord's packed settings store, which Sunbird plugins can neither read nor write (fork request AF). Nothing of it can be ported until then.

## Proof

- Host logic tests, built with `rustc --edition 2024 --test` on nightly-2026-11-20 and run on Warden: 46 passed, 0 failed. Lyrics Status 10, Purge DMs 8, Mute All Servers 7, AntiLog Premium 6, Message Burst 6, Pause Invites Forever 6, Quick Msg 3.
- Wasm build and lint: see "Build" below.
- Caches are capped: lyrics 200 songs, covers 500, per-song timings 500, the Purge DMs feed 250 lines (1,000 at most). No polling loops: every wait is a one-shot timer. No settings read blocks the UI thread; every network call is async.
- Number settings are read rounded and clamped, so a typed 1e9 or a negative can't run away.

## Build

- GitHub's checks on pull request #5 at head 0af3836: "Test and lint" passed and "Build plugins" passed. That job built every plugin's wasm with `cargo hcs build`, the seven above included (sizes: Lyrics Status 121,044 bytes, Purge DMs 76,994, AntiLog Premium 73,735, Pause Invites Forever 69,711, Mute All Servers 61,434, Message Burst 58,101, Quick Msg 47,642).
- Merged into HaloCord-Sunbird main at 3af1741 (a real merge commit; main had not moved, so no rebase was needed).
- The extra local wasm lint (clippy on the seven crates, not part of GitHub's checks) found the load gate full three times, 10 minutes each (the PC at 92% with 20 agent sessions open), so it has not run. Still to do when the gate is free: `sh D:\Agent Work\sunbird-swarm\batch3-scratch\lint.sh` through heavy.py; anything it finds goes in a follow-up change.

## Live load

- Discord was put back on Sunbird's pinned build 2.0.100825 by another helper and started at 6:10 am on 12 December. The seven built files were already in Sunbird's plugin folder and match the CI build byte for byte (SHA-256 checked), so they loaded on that start. Nobody here restarted Discord.
- The debug shell's plugin list (read with the token, which was never shown) has all seven: installed, supported, switched off, no error, version 0.1.0, with the expected permissions (Lyrics Status: gateway, Discord reads and writes, web requests; Purge DMs and Quick Msg: Discord reads and writes; the other four add gateway).
- Settings page: Sunbird lists a plugin's settings only while it runs. Of 87 plugins, none of the switched-off ones shows settings and all 48 running ones do, so the pages can't be shown without switching these on, which the brief rules out. Every setting of all seven is in the loaded files: 46 of 46 (Lyrics Status 12, Mute All Servers 10, AntiLog Premium 7, Purge DMs 7, Pause Invites Forever 4, Message Burst 3, Quick Msg 3).
- None was switched on, and no account-changing request was sent.
