# Sunbird plugin API: everything that exists

Written 2026-12-11 from our fork `repos\sunbird` (origin/main 19fe222, v0.8.1-13). Sources: `wit\*.wit` (Rust/wasm plugins, package `sunbird:plugin@0.1.0`), `crates\sdk\src\lib.rs` (named ids), `crates\runtime\phoenix.d.ts` (JS plugins, 1993 lines) and `crates\runtime\src\remote.rs` (debug shell). Porters: check here first. If a hook is not on this page, Sunbird does not have it yet; look at the "pending upstream" list at the end before asking for a fork change.

Two plugin kinds:

- **Rust (wasm)**: `#[sunbird_sdk::plugin(platform, settings, grants:[...], description, version, author)]`, settings from `#[derive(sunbird_sdk::Settings)]` with `#[setting(key, title, description, default)]`. Every built-in plugin is one of these.
- **JS**: a `.js` file whose first lines are `// @description`, `// @version`, `// @author`, `// @permissions`. TypeScript must be stripped or bundled first (esbuild IIFE, es2023). Undeclared permissions leave that part off the `phoenix` object. `globalThis` is frozen.

## Grants (what a plugin may touch)

| Rust grant (world) | JS permission | Unlocks |
|---|---|---|
| base (always) | (always) | host, log, storage, settings, ui, tweaks, appearance, commands, regex, json |
| `gateway` (with-gateway) | `gateway` | gateway.subscribe, stores.sql |
| `rewrite` (with-rewrite) | via `gateway` hooks | rewrite.intercept, set-content, set-raw-json, enqueue, enqueue-update |
| `discord_read` (with-discord-read) | `discord` | discord.get, discord.observe, entities |
| `discord_write` (with-discord-write) | `discord` | discord-write.send, command, authorize, intercept-requests, intercept-responses |
| `http` (with-http) | `http` | http.fetch (outside servers), open-url |
| `messages` (with-messages) | `messages` | hook-send, hook-emoji-picks, hook-sticker-picks |
| `native` (with-native) | `native` | native.call into a bundled native library |
| none | `hooks` | JS only: before/after hooks on any `Sig` |

## Calls a plugin makes (imports)

| Interface | Call | What it does |
|---|---|---|
| host | running-on, sunbird-version, current-user, now, local-offset(at), sleep(ms), defer(tag, id) | platform (android, ios, windows, linux, macos), clock, your user id, delayed callback |
| log | write(level, text) | debug, info, warn, error into the plugin log |
| storage | get, set(key, json), delete, keys | per-plugin JSON store on disk |
| settings | define(specs), get(key) | kinds: switch (with holds), text, multiline, secret, select, number, button |
| tweaks | take(tweak), hide(id) | turn on a built-in behaviour change; hide a piece of Discord's UI |
| appearance | themes, apply-theme(file), theme-css(css), open-themes-folder, fonts, set-fonts(main, mono), import-font, restart | themes and fonts |
| commands | register, declare, declare-command(shape), suggest | slash commands: option kinds text, integer, number, boolean, user, channel, role, mentionable, attachment; choices, subcommands and groups |
| regex | pattern.parse(source, flags), replace, find | regular expressions |
| json | value.parse, get, fields, items, entries, set, remove, remove-deep, to-text | JSON values |
| gateway | subscribe(tag, event, filter) | watch gateway events after Discord handled them; payload gives event, id, channel, guild, author, content, message, channels, json |
| stores | sql(query, args) | read Phoenix's own SQLite cache (tables users, members, channels, guilds, messages, read_states, channel_overwrites ...), at most 10000 rows |
| rewrite | intercept(tag, event, filter), set-content, set-raw-json, enqueue(event, json), enqueue-update(message) | change or drop a gateway event before Discord sees it, or inject one |
| discord | get(path), observe(tag, route), on-response | read Discord's REST API as the user; watch responses |
| discord-write | send(request), command(name), authorize(client-id), intercept-requests, intercept-responses | write to Discord as the user; rewrite or block outgoing requests and incoming responses |
| entities | user, channel, media, embed, attachment, message, body | typed views of payloads; message has set-content, set-flags, remove-embeds, set-sticker-items, set-reply-ping, detach; attachment has set-filename, set-flags, clear-title; embed has set-title, set-thumbnail |
| http | fetch(request), open-url(url) | outside web requests (get, head, post, put, patch, delete) |
| messages | hook-send, hook-emoji-picks, hook-sticker-picks | edit or block your outgoing message; replace an emoji or sticker pick |
| native | call(library, name, bytes) | call into a native library shipped with the plugin |
| ui | see the next table | everything drawn |

### ui calls

| Call | What it does |
|---|---|
| node.create / update / insert / remove, create-select, create-segmented, create-progress, create-slider, create-radio, create-checkbox, create-badge | build views: stack, text, button, input, scroll, image, toggle, select, progress, slider, checkbox, badge |
| mount(slot, root) | put a view in a slot (list below) |
| open-page(title, root), open-dialog(dialog, root, footer) | full page or dialog (small, medium, large) |
| decorate(tag, where, priority) | add text or glyphs at a decoration spot (list below); decorator.invalidate(id) redraws |
| add-message-action | an item in the message menu |
| add-menu-action(target, action) | an item in the right-click menu of a user, channel or guild, with submenu children |
| add-gif-action | a row on GIFs in the picker |
| add-completions | rows in the composer's autocomplete |
| add-profile-tab, add-profile-section | a tab or section on a user's profile |
| current-place | where the user is (guild, channel) |
| insert-composer(text) | type text into the message box |
| add-shortcut | a keyboard shortcut (ctrl or alt required) |
| add-double-tap, add-double-tap-with-modifier(ctrl or shift) | double click on a message; the handler answers reply or edit |
| add-user-panel | a panel above the account row (image, title, subtitle, progress, buttons) |
| set-folder-icon(folder, url) | custom server folder icon |
| toast, notify(title, body, sticky), notify-picture(..., url, circle or square), copy, open-url | feedback and clipboard |

## Handlers a plugin answers (exports)

| Handler | Calls |
|---|---|
| lifecycle | init, deferred(tag, id) |
| settings-handler | on-change(key), on-press(key) |
| ui-handler | on-event(tag, event: press, input, submit, toggled, dismissed, opened(user)), render(tag, id), action-visible, on-message-action, double-tapped(tag, message) -> reply or edit |
| menu-handler | menu-action-visible, menu-children, on-menu-action |
| gif-handler | on-gif-action |
| commands-handler, arguments-handler, invocations-handler | run |
| suggestions-handler, option-suggestions-handler | suggest |
| gateway-handler | on-event (after Discord) |
| rewrite-handler | on-event -> keep or drop (before Discord) |
| discord-handler | on-response |
| discord-write-handler | on-request -> request-verdict, on-response |
| messages-handler | on-send -> verdict, on-emoji-pick, on-sticker-pick |
| account-handler | switched(user) |

## Named ids (from the SDK)

| Kind | Ids |
|---|---|
| Gateway events (23) | READY, READY_SUPPLEMENTAL, MESSAGE_CREATE, MESSAGE_UPDATE, MESSAGE_DELETE, MESSAGE_DELETE_BULK, CHANNEL_CREATE, CHANNEL_UPDATE, CHANNEL_DELETE, GUILD_CREATE, GUILD_DELETE, GUILD_EMOJIS_UPDATE, GUILD_STICKERS_UPDATE, RELATIONSHIP_ADD, RELATIONSHIP_UPDATE, RELATIONSHIP_REMOVE, TYPING_START, USER_UPDATE, USER_SETTINGS_PROTO_UPDATE, VOICE_STATE_UPDATE, VOICE_STATE_UPDATE_BATCH, CALL_CREATE, CALL_DELETE. Any other event name can be passed as a string. No STREAM_CREATE or STREAM_UPDATE, no typed PRESENCE_UPDATE (fork C). |
| Tweaks (21) | collapse-channels, ctrl-enter-send, expand-profile-roles, favorite-media, gif-paste, hide-friend-request-count, hide-message-request-count, keep-dm-calls, native-titlebar, no-afk-move, no-animation-message-fade, no-f1, no-haptics, open-unloaded-users, save-avatars, spotify-keep-activity-when-idle, spotify-keep-playing-in-voice, stay-after-forward, super-reactions, unlock-stream-quality, wheel-line-height; plus quick-reactions-N and sound-volume-N |
| Hide ids | composer.gift, dm.call, dm.nitro, dm.shop, dm.quests |
| Api (discord.get helpers) | messages, message, search, pins, attachments, typing, profile, badges, relationships, reaction |
| Slots (mount) | composer-actions, account-actions, header-actions, server-list, gif-picker, settings-page |
| Decorations | message-content, message-content-markup, message-header, member-name, author-name, channel-start, channel-end, server-tooltip |
| Menu targets | user (member list, message author, voice channel, DM), channel, guild |

## JS-only extras (phoenix.d.ts)

These exist for JS plugins and have no wasm form yet.

| Area | Calls |
|---|---|
| Gateway hooks | `phoenix.gateway.<sig>` for every hook point; `phoenix.on(sig, fn)`; `phoenix.hook(sig, {before, after})` (needs `hooks`); `phoenix.dispatch(sig, payload)` inside a hook; `gateway.onSend` for outgoing op 3 (presence) and op 4 (voice state) |
| Local messages | messages.addLocal, updateLocal, deleteLocal (local-only messages, nothing sent) |
| REST | discord.me, discord.get, discord.onRequest, discord.onResponse({method, pathPrefix}) returning a changed body |
| View tree | ui.onEvent, intercept, dispatch, onNode, patchProps, update, find, findDown, node, root, mount |
| patchView | `ui.patchView(name, {before, after, hidden})`: draw around or hide any GPUI view by its Rust type name. Desktop x86-64 only. The strongest tool for fork requests N, O, P, Q |
| Buttons and slots | addHeaderButton, addComposerButton (SVG on desktop), addAccountButton, addServerListButton |
| Decorations | addMessageAccessory (content or header), addMemberDecoration, addChannelDecoration (start, leading, end; Windows), addMessageHeaderDecoration, addServerTooltip |
| Menus | addMessageAction (children submenu), addMenuAction(user, channel, guild; children; relabel; visible) |
| Profiles | addProfileSection (text or {text, color}), addProfileTab (ProfileBlock list: text, entry, buttons, images) |
| Pages and pickers | openPage (code, text, buttons sections), showSheet, choose |
| Behaviour switches | hide(accessibilityId), hideCount(friendRequests, messageRequests), disableCallIdle(dmCall, guildAfk), unlockAvatarViewer, unlockStreamQuality, collapseChannels, stayAfterForward, disableHaptics |
| Feedback | notify(title, body, accent, durationMs, onPress, image, imageShape), toast, copy, openUrl, addUserPanel |
| Fonts and themes | importFont, setDefaultFont, themes API with 9 CSS variables, `@param` theme settings |
| Settings | switch, text, multiline, secret, select, multiselect, number, button, notice; onChange |
| Commands | Commands.register (options, choices up to 25, min/max, length, channelTypes, autocomplete, subcommands and groups up to 25), Commands.list |
| Other | spotify, fonts, native init, onAccountSwitch, onUnload, fetch, sleep, stores.sql, storage |

Desktop Phoenix runs only part of the JS UI API: unsupported calls are no-op shims in `crates\runtime-desktop\src\js\ui.rs`. Check there before counting on one.

## Debug shell (127.0.0.1:4242, header X-Sunbird-Token)

| Route | Does |
|---|---|
| GET /status | version, staff, remote_shell, every plugin with settings |
| GET /plugins, POST /plugins/reload-all | list, reload all |
| GET, PUT, POST /plugins/<name> | read or install the source (JS text or wasm bytes) |
| DELETE /plugins/<name> | uninstall |
| POST /plugins/<name>/reload, /enable, /disable | load state |
| POST /plugins/<name>/setting {key, value} | value is a bool, number, text or list |
| POST /plugins/<name>/press | press a button setting |
| GET /catalog, POST /catalog/refresh, POST /catalog/install {name or url} | the plugin store |
| GET /logs, POST /clear | plugin log |
| POST /eval, POST /complete | run JS in the runtime |
| GET /events, GET /http | live event and request traces |
| GET /update, POST /update/check, POST /update/apply | Sunbird updater |
| POST /debug/staff | staff unlock |

Every route saves `plugins.json` itself. A plugin is on unless it is in `disabled`; plugins that start off are listed in `enabled` when switched on.

## Pending upstream (on Gerrit, not merged) that adds hooks

| Fork request | Gerrit change |
|---|---|
| F voice join and state send, G presence send | 1833, 1834 (gateway send hooks and op grants) |
| R name colour override | 1838, 1839, 1840 (colour decorators, role-color-everywhere) |
| J per-person voice volume | 1329 (volume-boost) |
| L app icon | 1835, 1836, 264 |
| H composer slots | 842, 964 (button context menus, selection button) |
| K profile slots | 292 (usrbg) |
| G, CustomRPC, NavidromeRPC | 281 (setActivity) |
| Stream Deck, arRPC | 283 (RPC over IPC) |
| CustomStreamQuality | 282 (Go Live quality) |
| Voice codec and send | 265 (voiceGateway onSend and codec) |
| Modal and message accessories | 843, 844, 845 |
| Account switch | 1857, 1858 |
| Upload hook (I) | none found on Gerrit |
| Navigate (E), start-reply and start-edit (M) | none found; taptap's double-tap answer (reply or edit) already covers M on desktop for double click |
