# Sunbird fork hooks, part A (letters A B C D E H L M N)

Branch `hooks-a` on DavidHiFi/sunbird, rebased onto upstream main (dc138ec). Five commits, one
hook each. None adds a binary locator, so nothing here depends on the Discord build: the hooks
work the same on the pinned 2.0.100825 and on 2.0.101368. Not tried live (Discord was not
restarted and no new phoenix.dll was installed).

Plugins waiting counts come from the `needs-fork:X` tags in `vencord-equicord.tsv` (parity.tsv
does not exist; `testcord-halocord-own.tsv` uses its own letters).

| Letter | Waiting | Status | Call | Commit | Proof |
|---|---|---|---|---|---|
| E navigate | 11 | done | `ui.navigate(guild, channel, message)`: opens a channel or jumps to a message through Discord's own `discord://` link handler | f69e6de | host test `links_name_the_guild_or_dms_and_the_message` |
| C typed presence | 3 | done | gateway `payload.presence()`; SDK `Event::PresenceUpdate` (status, per-device status, up to 16 activities) | 13f8216 | host tests `presence*`, `subject*` |
| D debug shell at launch | infra | done | `debug_shell=true` in launcher.conf starts the shell with the token file only (no DevTools, no clipboard); switch in Sunbird's General page | a09818c | host tests in `config::` |
| B user badges | 3 | partial | `user.flags()` returns typed `user-flags` (15 badges: staff, partner, HypeSquad, bug hunter, early supporter, verified bot and developer, moderator, active developer...) | 5795262 | host test `user_flags_read_public_flags_then_flags` |
| L app icon and badge | 2 | done | `ui.set-app-icon(png)` swaps the window and taskbar icon (PNG up to 1 MiB; `none` puts Discord's back). Badge: Discord's own "Enable Unread Message Badge" setting already covers NoSystemBadge | ab581e2 | host test `app_icons_are_capped_pngs` |
| M double-tap reply or edit | 1 | already upstream | `add-double-tap` with `gesture {reply, edit}` | upstream | upstream tests |
| H composer | 7 | partial, blocked | the button slot already exists (`composer-actions`). Reading text, selection, paste and attachments needs the composer locators, which miss on 101368 (owned by the "Fix Sunbird core on Discord 101368" threads) | none | none |
| A voice settings slot | 2 | deferred | slots only draw icon buttons, and the Voice & Video anchor sits in `composer.rs`, which the stereo helper is editing. Plugins can use their own settings page until then | none | none |
| N no typing animation | 1 | not built | JS cannot hide it on desktop (`ui.hide` knows only five ids). A locator for `leyline/src/typing_dots_native.rs`, built like `message_fade`, would work but needs a sigscan and a live check | none | none |

## Limits

- E queues at most 8 links and opens them through `Discord.exe --url`, windowless. Zero ids
  are refused.
- B: roles and the member and author decorations are not done; they need the `rows::member_row`
  and `header::message_header` locators, which miss on 101368.
- L is Windows only and changes windows that are open at the time. New windows keep Discord's
  icon until the plugin sets it again. Old icons are freed only when every window took the new one.

## Upstream review changes checked (read only, nothing posted)

- 842 (JS header, composer button menus): edits `crates/sigs/src/locate.rs`, held by the stereo
  helper, and adds about 21,000 lines. Not picked.
- 964 (selection button): sends a fake Ctrl+C and draws a topmost window. Both break the house
  rules. Not picked.
- 1835, 1836, 264: Android launcher icon only, nothing for the desktop icon.

## Part C: porter fork requests (branch `hooks-c`, stacked on `hooks-a`)

Porter-1 (16 requests) and porter-4 (AG to AL) folded into one list, duplicates merged, ranked
by how many plugins each unblocks. The top four are built, one commit each.

| Rank | Hook | Plugins | Status | Call | Commit | Proof |
|---|---|---|---|---|---|---|
| 1 | play a sound | 6: Animalese, Equissant, ExitSounds, KeyboardSounds, Moyai, hc-bypass-status | done | `ui.play-sound(wav, volume)`: plays a WAV (up to 4 MiB, 8/16/24/32-bit or float) at 0 to 100%; `none` stops it | d2f2753 | host tests in `wav.rs` |
| 2 | file upload (porter-1 file-upload, porter-4 AI, part of fork I) | 5: ClipUpload, Quoter, SekaiStickers, BigFileUploadEnhanced, AnonLi | done | `discord-write.send-multipart(request, files)`: the body goes as `payload_json`, files as `files[0..]` | db9cedb | host test `multipart_bodies_carry_payload_then_files_and_refuse_header_breaks` |
| 3 | save a file (AH) | 4: DownloadAllAttachments, ExportMessages, GuildPickerDumper, BetterDownload | done | `ui.save-file(name, bytes)`: Windows Save As box, returns false if the user cancels; up to 256 MiB | 5afdc27 | host test `save_names_keep_only_a_windows_file_name` |
| 4 | quiet a mention or notification (AL) | 4: CustomSounds, OnePingPerDM, SecretRingToneEnabler, AntiPing | AntiPing covered, sounds blocked | the existing `rewrite.intercept` drops or strips an incoming MESSAGE_CREATE. Swapping Discord's own sounds needs a locator in the 2.0.100825 binary, which is not unpacked here | none | none |
| 5 | plugin CSS | 3: CollapsibleUI, Declutter, hc-content-warning | not buildable | Phoenix draws with GPUI and has no CSS. Each hidden part needs its own tweak and locator | none | none |
| 6 | outgoing gateway | 2: CustomIdle, DisableCameras | duplicate | already in `hooks-b` (upstream 1833 `gateway-send`) | hooks-b | upstream tests |
| 7 | emoji and sticker menu (AJ) | 2: CopyEmojiMarkdown, ExpressionManager | not built | needs a GPUI menu locator in the binary | none | none |
| 8 | settings write (porter-1 settings-write; AK frecency is the same as AF) | 1: hc-custom-commands | done | `settings.set(key, value)`: a plugin saves its own setting; the value must fit the setting's kind | 956b1d2 | host test `plugins_set_only_values_that_fit_the_setting` |
| 9 | client actions | 1: CommandPalette | covered | `discord-write.command` already runs the client's own named commands | existing | existing |
| 10 | open the plugins page (AG) | 1: Plugins Shortcut Button | not built | needs a locator for Sunbird's own settings page entry | none | none |
| 11 | one plugin each | time-completion, window-focus, decoration-pill, channel-row-button, folder-icon-style, group-dm-decoration, gif-picker-categories, message-image-menu, add-friend-panel | not built | each needs its own GPUI locator | none | none |
| covered | profile badge, mutual servers, cancel friend request | porter-1 says fork K covers them | see hooks-b | | | |
| covered | jump to a message (hc-bypass-status) | fork E | done in part A | | | |

Limits of the new hooks:

- One sound plays at a time; a new one cuts off the last.
- Save As asks every time; a pick-a-folder-once mode is not built.
- Uploads are capped at 10 files and 256 MiB. A file name with quotes, slashes or line breaks, or
  a content type with spaces or `;`, is refused as `bad-path`. These calls act as the account, so
  plugins that use them ship switched off.
- `settings.set` saves to disk off the UI thread and redraws the settings page once per burst.

## Test run

Final gated run on 2026-12-11 (1,879 s through the load gate, exit 0):

- hooks-a: 113 tests passed in phoenix-runtime, 85 in phoenix-runtime-desktop, 0 failed. Clippy 0 warnings.
- hooks-c: 119 tests passed in phoenix-runtime, 85 in phoenix-runtime-desktop, 0 failed. Clippy 0 warnings.
- hooks-b: role-color-everywhere wasm build exit 0.

Pull requests: hooks-a is https://github.com/DavidHiFi/sunbird/pull/3 (head ab581e2), hooks-c is
https://github.com/DavidHiFi/sunbird/pull/4 (head db9cedb, based on hooks-a). The fork runs no
checks on these branches. Nothing was installed and Discord was not restarted for these.
