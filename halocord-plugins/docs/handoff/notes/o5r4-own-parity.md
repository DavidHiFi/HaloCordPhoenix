# Own-plugin parity: hooks still needed (2026-12-15)

What each port still lacks against its TestCord/HaloCord original, and the Sunbird hook that would close it.

| Plugin | Missing | Hook it needs |
| --- | --- | --- |
| hc-dead-members (DeadMembers) | Name struck through in the message header | `author-name` decoration that can style the name (strikethrough), not only add pieces |
| hc-reaction-logger (ReactionLogger) | Clicking the notification jumps to the message; reactor names in DMs | `ui.notify` click callback (or a `navigate` target on the notification); a user-by-id lookup for people outside a guild member list |
| hc-follow-majority (FollowMajority) | Bots left out of the crowd count | `bot` flag on the voice tracker's `Moved` entries |
| hc-message-fetch-timer (MessageFetchTimer) | `location` (chat bar, header bar, channel toolbar) and the tooltip with "x ago" | Chat bar, header bar and channel toolbar button slots with a tooltip; until then the time sits at `channel-end` |
| hc-forward-meta (BetterForwardMeta) | Server left out when it is the one you are in; server icon; channel click opening the exact message | Selected-guild read; picture pieces in `message-content-markup`; channel element with a message target |
| hc-antilog-premium (AntilogPremium) | `purgeLocalLoggers` | Nothing to purge yet: Sunbird has no local message logger plugin. Needs one, plus a way for plugins to drop a message from it |
