# Plugins seen on Linux

A Linux check of 203 of the plugins in `main` as of 10 December 2026, including the ones that need the pinned Sunbird fork. Each was switched on once, its start error read from the debug shell's `GET /plugins` and its own messages from the console, then switched off again.

Setup: Linux x86-64, Discord Phoenix 2.0.100825, Sunbird 0.8.1 built locally with patches that add the pinned fork's plugin functions and run Discord commands inside Discord's runtime ([sunbird-tools/sunbird#617](https://github.com/sunbird-tools/sunbird/pull/617)). "Starts" means Sunbird started it with no error; what it does on screen was not checked.

| Result | Plugins |
|---|---|
| Starts | 182 |
| Windows only (refused by its manifest, by design) | 1 |
| Not switched on (they act on the account by themselves once on) | 20 |
| Broken | 0 |

## Windows only

- `hc-halo-keybinds`: Sunbird answers 409 "Unsupported on this platform" from its manifest.

## Not switched on

| Plugin | Why |
|---|---|
| `hc-bring-them-along` | Moves people into your voice channel by itself on a join |
| `hc-clear-my-server-mute` | Lifts a server mute by itself when one lands |
| `hc-event-pinner` | Remakes deleted events and undoes edits by itself |
| `hc-ghost-typing` | Sends typing as you |
| `hc-hop-on` | Opens links by itself when a message matches |
| `hc-mini-games` | May answer game messages in DMs by itself |
| `hc-modes` | Switches status and theme by itself on a timer |
| `hc-native-translate` | Rewrites what you send through an outside service |
| `hc-personify` | AI rewrite of what you send |
| `hc-status-while-active` | Changes your status by itself in voice |
| `hc-summarize-ai` | AI |
| `hc-testcord-ai` | AI |
| `hc-trivia-ai` | AI |
| `hc-tsundere-talk` | AI rewrite of what you send |
| `hc-wakatime` | Sends your Discord time to an outside service by itself |
| `hc-follow-majority` | Moves you to another voice channel by itself |
| `hc-voice-rejoin` | May rejoin your last voice channel by itself as it starts |
| `hc-lastfm-rich-presence` | Changes your presence by itself |
| `hc-navidrome-rpc` | Changes your presence by itself |
| `hc-quest-completer` | Fakes playing games for quests on your account by itself |

## Starts

`hc-abbreviation`, `hc-anti-move`, `hc-at-someone`, `hc-auto-vaporwave`, `hc-avatar-grabber`, `hc-better-formatting`, `hc-better-invites`, `hc-better-joined-date`, `hc-better-mutual-servers`, `hc-better-plus-reacts`, `hc-better-poll-details`, `hc-better-time-mention`, `hc-better-user-tools`, `hc-bookmarks`, `hc-bulk-friend-remove`, `hc-bypass-pin-prompt`, `hc-bypass-status`, `hc-calendar`, `hc-cancel-friend-request`, `hc-channel-badges`, `hc-channel-gallery`, `hc-chinese-whispers`, `hc-client-side-badges`, `hc-close-all-dms`, `hc-content-warning`, `hc-copy-server`, `hc-custom-commands`, `hc-custom-folder-icons`, `hc-custom-reaction-buttons`, `hc-decode-base64`, `hc-define`, `hc-direct-message-opener`, `hc-dm-read-receipt`, `hc-download-all-attachments`, `hc-duplicate-category`, `hc-edit-channels`, `hc-embed-builder`, `hc-encrypted-message`, `hc-export-dm`, `hc-expression-manager`, `hc-fake-url`, `hc-fake-voice`, `hc-fast-delete-channels`, `hc-fast-pfp`, `hc-femboy-command`, `hc-find-reply`, `hc-first-message-guard`, `hc-fix-file-extensions`, `hc-follow-user`, `hc-force-owner-crown`, `hc-freaky`, `hc-friend-invites`, `hc-friend-joins-note`, `hc-friendship-ranks`, `hc-ghosted`, `hc-gif-collections`, `hc-github-repos`, `hc-good-person`, `hc-google-that`, `hc-grammar-fix`, `hc-icon-export`, `hc-id-translater`, `hc-in-role`, `hc-invisible-chat`, `hc-invite-size-filter`, `hc-i-remember-you`, `hc-jump-to`, `hc-jump-to-start`, `hc-last-active`, `hc-leave-all-groups`, `hc-leet-text`, `hc-long-msg-txt`, `hc-message-cleaner`, `hc-message-colors`, `hc-message-link-embeds`, `hc-message-statistics`, `hc-message-tags`, `hc-metadata-scanner`, `hc-mod-alert`, `hc-more-commands`, `hc-mutual-group-dms`, `hc-mutual-server-members`, `hc-no-bullet-points`, `hc-no-edited-timestamp`, `hc-nyaaa`, `hc-op-sec`, `hc-pin-icon`, `hc-plugins-shortcut`, `hc-poll-maker`, `hc-profanity-filter`, `hc-profile-copy-button`, `hc-profile-media`, `hc-profile-sets`, `hc-punishment-commands`, `hc-quick-theme-switcher`, `hc-random-voice`, `hc-reaction-tracker`, `hc-realtime-timestamps`, `hc-relationship-indicators`, `hc-repeat-messages`, `hc-replace-google-search`, `hc-restart-button`, `hc-rich-magnet-links`, `hc-roblox-filter`, `hc-role-duplication`, `hc-roles-nahuy`, `hc-save-favorite-gifs`, `hc-scheduled-messages`, `hc-search-utility`, `hc-sed-enhanced`, `hc-self-destruct`, `hc-sent-from-my-uname`, `hc-server-backup`, `hc-server-diff`, `hc-server-info`, `hc-server-pruner`, `hc-server-search`, `hc-seven-tv-emotes`, `hc-show-connections`, `hc-shy-typing`, `hc-signature`, `hc-silence-users`, `hc-silent-edit`, `hc-silly-kitten`, `hc-slowmode-queue`, `hc-solo-audio`, `hc-song-spotlight`, `hc-split-large-messages`, `hc-spotify-activity-toggle`, `hc-spotify-share-commands`, `hc-status-presets`, `hc-streaks`, `hc-talk-in-reverse`, `hc-temp-mail`, `hc-testfetch`, `hc-text-commands`, `hc-timezones`, `hc-tone-indicators`, `hc-top-bar`, `hc-translate-plus`, `hc-translate-premium`, `hc-trigger-warning`, `hc-typing-friends`, `hc-unindent`, `hc-unit-converter`, `hc-unread-count-badge`, `hc-user-flags`, `hc-user-messages-pronouns`, `hc-user-notes`, `hc-v-analyzer`, `hc-versions`, `hc-view-raw-variant`, `hc-voice-channel-log`, `hc-voice-channel-search`, `hc-voice-chat-utilities`, `hc-voice-join-messages`, `hc-voice-server-info`, `hc-voice-stats`, `hc-voice-vu-meters`, `hc-webcam-start-notifier`, `hc-webhook-send`, `hc-wellbeing`, `hc-wiki-lookup`, `hc-word-bomb`, `hc-word-count`, `hc-yaoi`, `hc-yuri`, `hc-zip-preview`
