# The 10 plugins that broke on Discord 2.0.101368

On 11 December 2026 Discord updated itself to canary 2.0.101368. After that, 10 plugins stopped loading. Sunbird is pinned to 2.0.100825, and Discord is being rolled back to that build. All 10 plugins loaded with no error on 2.0.100825 (see `notes\2026-12-11-halocord-sunbird-receipt.md` and `qa.md`). Each failure came from a Sunbird locator that could not find its code in the new build. None came from a fault in the plugin itself.

## Status on 2.0.100825

| Plugin | What failed on 101368 | Why | On 100825 |
|---|---|---|---|
| call-timer | `not-found-in-this-build` | Its locator missed in the new build (not traced further) | Should work again, no change needed |
| favorite-anything | media favourite buttons `not-found-in-this-build` | The GIF favourite record gained a sixth field, and serde was removed from that type | Should work again, no change needed |
| game-activity-toggle | `not-found-in-this-build` | Its locator missed in the new build (not traced further) | Should work again, no change needed |
| permissions-viewer | `not-on-this-platform` | Its menu locator missed in the new build (not traced further) | Should work again, no change needed |
| hc-copy-media-link | `message row: not-on-this-platform` | The message menu now deep-copies the message first, so the menu locator missed | Should work again, no change needed |
| hc-copy-sticker-link | `message row: not-on-this-platform` | Same as above | Should work again, no change needed |
| hc-quick-mention | `message row: not-on-this-platform` | Same as above | Should work again, no change needed |
| hc-copy-user-mention | `menu row: not-on-this-platform` | The user menu locator missed (same menu code as the message menu) | Should work again, no change needed |
| hc-copy-user-url | `menu row: not-on-this-platform` | Same as above | Should work again, no change needed |
| hc-mocha-look | `themes need Sunbird on desktop` | The colour table locator missed. The message wrongly blamed the platform. | Should work again; message fixed (see below) |

None of these has been checked on 2.0.100825 since the rollback. At the time of writing, Discord was still running 2.0.101368 and the Sunbird debug shell was not answering. Once the rollback is done, the plugin list from the debug shell will confirm it.

## What was kept

- HaloCord-Sunbird: hc-mocha-look now shows "Sunbird cannot recolour this Discord build yet" when the colour table is missing. Before, it said "themes need Sunbird on desktop", which misled people on desktop. This is right on every build. Branch `fix/mocha-look-missing-theme-message`, commit 9b8467a, PR https://github.com/DavidHiFi/HaloCord-Sunbird/pull/10.

## What was parked, not merged

The fork `DavidHiFi/sunbird` has branch `plugins-101368` (commit a42a06d). It holds draft locator fallbacks for 2.0.101368 in `crates/sigs`:

- menu: copes with the deep copy, and picks the right submenu when two have the same shape.
- mana_theme: finds the colour names that are now compared inline, and scores `get_mut` by field reads.
- favorite_media: reads the item layout from the compact Debug output when serde is gone, through a new `serde_layout::debug` reader.

It has never been compiled or run, because the build queue was full the whole time. It is only for the next time Discord moves past 2.0.100825. Do not merge it as it stands.

## Hazard for future 101368 support

On 2.0.101368, `GifFavorite` has a sixth field at offset 0x30, which is 24 bytes and comes last in the Debug list. The runtime's `write()` zeroes the record and fills only five fields. If Sunbird ever writes favourites on 101368 or later, it must fill that sixth field too, or Discord could read an empty value.
