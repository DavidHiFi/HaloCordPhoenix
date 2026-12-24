# Sunbird fork hooks, part B (letters F G I J K O P Q R S T U)

Branch `hooks-b` on DavidHiFi/sunbird, built on upstream main (dc138ec) plus six open upstream
changes picked from review.sunbird.tools (read only, nothing posted there).

Picked upstream changes, in order:

| Change | Commit | What it adds |
|---|---|---|
| 1833 | b9629f4 | wasm `gateway-send`: rewrite or drop outgoing gateway frames (not Identify or Resume) |
| 1834 | e9194f6 | SDK side of 1833 (`gateway_send` grant, send opcodes) |
| 1837 | 3befd32 | clears the gateway reentrancy flag when a wasm hook panics |
| 1838 | 5d3b464 | `textColor` / message-text decorator: mixes a colour into message body text |
| 1839 | 9ed104c | plugins read a message by id |
| 1840 | 3c029e2 | role-color-everywhere plugin |

Pushed as PR 1 on DavidHiFi/sunbird (https://github.com/DavidHiFi/sunbird/pull/1), head 9656581. Gated run: 140, 85 and 0 tests passed, clippy 0 warnings, role-color-everywhere wasm builds. Upstream has since merged 1838 itself (9a58ebf), so drop that pick when rebasing onto newer upstream.

## Per letter

Plugins waiting counts come from the `needs-fork:X` tags in `vencord-equicord.tsv`
(parity.tsv does not exist).

| Letter | Waiting | Status | Call | Commit | Proof |
|---|---|---|---|---|---|
| S local-only hide, rename, override | 7 | done | `rewrite.hide-message`, `hide-user`, `rename-user`, `rename-channel` (each returns a `local-override`; dropping it puts things back) | 9656581 | 15 host tests in `overrides.rs` |
| G presence send | 3 | done | `discord-write.show-activity(client-id, activity-json)` returns an `activity`; dropping it clears the status | dc024bd | 8 host tests in `activity.rs` |
| R name colour | 3 | done upstream | existing message `tint` recolours names; 1838 `textColor` recolours body text; 1840 role-color-everywhere | 5d3b464, 9ed104c, 3c029e2 | upstream tests |
| F voice join and voice state send | 6 | partial | 1833 `gateway-send.intercept(tag, 4)` rewrites voice state frames Phoenix sends (fake mute, deafen, camera flag) | b9629f4 | upstream tests |
| K profile slots | 5 | partial | upstream 292 (usrbg) plus the community usrbg plugin already installed | none | none |
| I upload hook | 3 | partial, nothing new needed | `intercept-requests` with `uploads()` and `attachment.set-filename` rename files; commands with an `attachment` option read a file locally | existing | existing tests |
| O spoiler reveal | 1 | covered by JS | `phoenix.messages.updateLocal` re-shows any message with `||` and `SPOILER_` removed; gateway `before` hooks do it for new messages | existing | read in `local.rs` |
| P text style on author names | 0 | covered by JS | `addMessageHeaderDecoration`, message `tint`, `ui.patchView` | existing | none needed |
| Q channel top bar | 0 | covered by JS | `ui.addHeaderButton` (channel toolbar), `ui.patchView` before / after / hidden | existing | none needed |
| T skip the blocked-person prompt | 0 | not built | | | |
| U merge or hide blocked message groups | 0 | not built (hide covered by S) | `rewrite.hide-user` | 9656581 | |

## What S does

A plugin holds a `local-override`. While it lives:

- Live gateway events are rewritten before Phoenix sees them: hidden messages and hidden people's
  messages and typing are dropped; a rename shows on the author name, member nickname, replies,
  member events and channel or thread names. A server-scoped rename wins in that server; the
  newest rename wins otherwise.
- Message history and pins replies are rewritten the same way (needs the HTTP fix on 101368
  before it shows there).
- Things already on screen are fixed straight away from the local cache: a hide sends a local
  delete, a rename sends local updates. Dropping the override sends back what was there.

Caps: 4096 overrides, 1000 cache rows per fix, names up to 100 characters. Nothing polls; cache
reads run off the UI thread.

Known limits:

- The member list sidebar (`GUILD_MEMBER_LIST_UPDATE`) is not rewritten.
- READY is never routed through hooks, so the cache fix at add time covers it.
- In DMs only the author name on messages changes; the DM list reads the users table.
- If Discord crashes while an override is live, the cache keeps the changed values until the next
  sync from Discord.

## What G does

Shows a plugin's activity through Discord's own local RPC socket (the same one games use), so it
needs no command layer, which is broken on 101368. The pipe server's process is checked to be our
own Discord before the handshake. Caps: 64 KiB frame, 8 connections, 16 skipped replies.
Dropping the handle closes the socket and Discord clears the status.

## Why the rest is partial or not built

- F: no plugin call can send a new frame; 1833 only rewrites frames Phoenix already sends, and
  the `join_voice` command fails on 101368. Testing a raw join would move the real account into
  a call, so it was not tried.
- J: 1329 edits `crates/sigs/src/locate.rs`, held by the stereo helper. Pick it once that
  thread is done. Per-person level meters are still not exposed.
- K: upstream 292 is old and no longer merges; the community usrbg plugin already covers banners.
- I: reading or replacing upload bytes is impossible: Phoenix sends the bytes straight to
  Discord's storage host after the request plugins can see.
  A plugin can now send its own files instead with `discord-write.send-multipart` (hooks-c).
- T and U: no plugin waits on them; the prompt is drawn by GPUI code that is not found on 101368.
