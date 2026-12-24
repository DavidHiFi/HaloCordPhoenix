# Sunbird upstream, store and community plugins

Written 2026-12-11. Research folder: `D:\Agent Work\sunbird-swarm\upstream-research\` (Gerrit dump, catalog clone, 30 community repo clones, staged installs, the TSV script). Companion files: [sdk-surface.md](sdk-surface.md) (every hook) and [sunbird-builtin.tsv](sunbird-builtin.tsv) (81 rows).

## 1. Our fork against upstream

- Our fork `DavidHiFi/sunbird` main is at 19fe222 (v0.8.1-13). Upstream `sunbird-tools/sunbird` main is 8 commits ahead, and it is a clean fast-forward (no merge needed):

| Commit | What it does |
|---|---|
| ec9509f | bubble over settings sliders |
| 613eece | macOS launcher |
| 3a0cbb4 | theme applies again when Discord's own theme changes |
| d5cbc55 | redraws when the Sunbird tab is picked |
| 6a7030e | themes take `@param` settings |
| 4c8ff3b | support server link |
| c30ff63 | slash commands wait for a signed-in client |
| 2aedbf3 | Linux distro launcher |

- Worth taking: all 8. 3a0cbb4 and 6a7030e matter to HaloCord's look (theme settings, re-apply on theme switch).
- How: from a worktree under `D:\Agent Work\sunbird-swarm\`, `git fetch upstream && git push origin upstream/main:main`. Never reset `repos\sunbird`: its uncommitted stereo changes belong to the stereo helper. The `halocord-voice` branch already sits on 6a7030e.
- Tags: v0.6.1 (1 Dec) to v0.8.1 (10 Dec). 326 commits since v0.7.0. Live Sunbird is 2026.12.10.1147-771cf46b9.

## 2. Upstream review queue

Upstream reviews on Gerrit (review.sunbird.tools); GitHub PRs are copied in as one squashed change tagged "GitHub #N". On 11 Dec there were **109 open Gerrit changes** and **61 open GitHub PRs**. Posting to either is public under the owner's name: ask him first.

Open changes that match our fork requests (letters from `notes\2026-12-11-halocord-sunbird-port-state.md`) or plugins he used:

| Need | Gerrit change |
|---|---|
| F voice send, G presence send | 1833, 1834; 1837 fixes re-entry |
| R name colour | 1838, 1839, 1840 |
| J per-person volume | 1329 |
| L app icon | 1835, 1836, 264 |
| H composer buttons | 842, 964 |
| K profile background (usrbg) | 292 |
| Account switch | 1857, 1858 |
| Voice double-click to join | 1850, 1851, 2008 |
| Auto-scroll | 1832 |
| Colour picker setting | 2018 |
| Fake responses from plugins | 2009, 2010 |
| Floating panels | 1819 |
| MessageLogger edit history | 278 |
| ShowHiddenChannels | 291 |
| JS modals and accessories | 841, 843, 844, 845 |
| MissMeNot | 962 |
| Pronouns | 294 |
| CSS element rules | 381, 1789 to 1801, 1869 to 1875 |
| Native slash commands | 1841 to 1868 |
| Plugin ports | 461, 1820 |
| Split long messages | 462 |
| PinDMs | 320 |
| `hooks` grant for wasm | 316 |
| Voice gateway send and codec | 265 |
| Channel rows | 288, 300 |
| Fake profile themes | 287 |
| RPC over IPC (Stream Deck, arRPC) | 283 |
| Go Live quality | 282 |
| setActivity (G, CustomRPC, NavidromeRPC) | 281 |
| Timers | 279 |
| GIF hooks | 274 |
| Windows UI surfaces | 271 |
| Folder column | 269 |
| Plugins page | 266 |
| Material You | 262 |
| Quests | 2019 |
| Hide Sunbird | 1817 |
| Ignore calls | 1816 |
| Privacy mode | 317 |
| Spotify listen-along | 1647 |
| Taskbar grouping | 1507 |

Full list with owners and dates: `D:\Agent Work\sunbird-swarm\upstream-research\gerrit-open.json`. Hook builders should rebase on these instead of building the same thing twice.

## 3. Plugin store

- `sunbird-tools/plugins` (EUPL-1.2), tags v0.1.0 to v0.4.0. Sunbird's `external.json` pins v0.3.0.
- 9 plugins: fakenitro, gif-provider-switcher, keyword-notify, message-logger, permissions-viewer, platform-indicators, relationship-notifier, reviewdb, shader-background. In the TSV they are `sunbird-store`.
- Installed live from the store: message-logger, permissions-viewer, platform-indicators, relationship-notifier (all on).

## 4. Community plugins

Searched GitHub (57 results for sunbird or phoenix plugins) and Codeberg. Codeberg's search API rate-limited every try (HTTP 429). A web search of codeberg.org found no Sunbird or Phoenix plugins, only Vencord-side repos (vee/cord, vap/vc-betterscreenshare, Mopigames/VenPlugPlus).

| Repo | Licence | What it has | Covers one of his? |
|---|---|---|---|
| zerobun0/sunbird-plugins | GPL-3 | detect-block, last-active, show-connections, whos-watching, pause-invites-forever | Yes: 3 installed (below) |
| mikhailfur/phoenix-plugins | GPL-3 | ShowHiddenThings, USRBG and more | Yes: 2 installed |
| hoangvu12/sunbird-plugins | GPL-3 | better-sessions, hidden-channels, always-trust, user-voice-show, FakeDeafen; PORTS.md tracker | Yes: better-sessions installed |
| hoangvu12/sunbird (fork) | EUPL-1.2 | adds tweaks.alwaysTrust, dontRoundTimestamps, messages.onEmojiAutocomplete, addContextMenuItem, addUserPanelButton, guildId on member decorations, spans in header decorations, search-result menu actions | Merge candidates for our fork |
| Vadinyt/SunbirdPlugins | GPL-3 | Android-only experiments, all shipped off | No |
| AutumnVN/sunbird-plugins | GPL-3 | small tweaks | No match |
| Johnnycyan/discord-plugins | GPL-3 | Equicord and mobile plugins | No match |
| frolleks/sunbird-plugins | MIT | samples | No match |
| verstummter/music-controls | GPL-3 | Spotify, Jellyfin, Cider controls and lyrics | No (he had MusicControls off) |
| adriantechguy/sunbird-lastfm | GPL-3 | Last.fm status | No (LastFMRichPresence was off) |
| daotheone/sunbird-nowplaying | Apache-2.0 | Linux media controls | No (Linux only) |
| hirotakaio/sunbird-plugin | MIT | auto-remove-embed, translate | No (Translate was off) |
| loyahdev/sunbird-circular-server-icons | EUPL-1.2 | round server icons, macOS | No |
| 01M/snowball-lab | MIT | snowball game stats | No |
| Zaxoosh/OpenCord-Revived-Phoenix | GPL-3 | opencord-* set | No match |
| LostMorality/Cindercord | GPL-3 | Equicord-style set, work in progress (only clearurls so far) | No (built-in clear-urls) |
| Baytowne/pulsar, yuuslokrobjakkroval/gryphon, CateDesu/NyaaCord | EUPL-1.2 / none | Sunbird forks; their extra plugins are the store ones built in | No |
| dariussbezy/Rusty | none | Android and iOS fork | No |
| typakon4/phoenix-sunbird-installer | MIT | Windows installer with 17 bundled plugins | No |
| BG-0o, Fokiiiiiii, ITSZXY, Lin-Siyuan, Sablinova, blavingadtheplushie (pronoundb), enzomtpYT, hh3di, refact0r (themes), doubleduoYT | none | various | Can't take: no licence |

### Installed live (all JS, sources read in full)

Each was read line by line: no `eval`, no token access, no account writes, no outside servers except USRBG's banner list. All six loaded with no errors.

| Plugin | From | Replaces | Network |
|---|---|---|---|
| detect-block | zerobun0 | Equicord DetectBlock | Discord profile read only |
| last-active | zerobun0 | LastActive | Discord message search only |
| show-connections | zerobun0 | ShowConnections | Discord profile read only |
| show-hidden-things | mikhailfur | ShowHiddenThings | none (local cache) |
| usrbg | mikhailfur | USRBG | HEAD to usrbg.is-hardly.online with the user id, only when a profile opens |
| better-sessions | hoangvu12 | BetterSessions | Discord session list; background check off, as he had it |

better-sessions was TypeScript; it was stripped to JS with Node's own type stripper and passed `node --check`. Staged copies: `D:\Agent Work\sunbird-swarm\upstream-research\install\`.

### Not installed

| Plugin | Why |
|---|---|
| hidden-channels, always-trust | need hoangvu12's fork changes |
| pause-invites-forever | writes to the account; left to the account-writing helper, ships off |
| user-voice-show | built-in voice-indicator does it |
| FakeDeafen | changes voice state; not one he used |

## 5. Live changes made (debug shell only)

Backup before any change: `%LOCALAPPDATA%\DiscordPhoenix\sunbird\plugins.json.bak-20261211-0443`. Full rollback: put that file back (Sunbird re-reads it on its next start) or run the per-change rollback below.

| Change | Old | New | Rollback |
|---|---|---|---|
| message-logger keepAcrossRestarts | false | true (as MessageLogger had it) | POST /plugins/message-logger/setting {"key":"keepAcrossRestarts","value":false} |
| taptap (double-click to reply or edit own) | off | on, defaults reply true, editOwn true, modifier none (matches MessageClickActions) | POST /plugins/taptap/disable |
| detect-block, last-active, show-connections, show-hidden-things, usrbg, better-sessions | not installed | installed and on | DELETE /plugins/<name> |

After: 81 plugins in the list, 49 on. plugins.json saved both setting changes; taptap is out of `disabled`.

## 6. Old HaloCord against live Sunbird

From the 2.13.9 settings backup: of the 81 rows, he had 40 on, 24 off, 17 unknown (new in Sunbird). One difference remains on purpose: session-notifier is off because better-sessions now does that job. Nothing is on live that he had off.
