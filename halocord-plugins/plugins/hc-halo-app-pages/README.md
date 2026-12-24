# Performance and Caches (hc-halo-app-pages)

HaloCord Yapfast's Performance page and HaloCord's CacheResetButton, as pages opened with
`/performance` and `/caches`. Ships off.

- **Performance**: HaloCord's version, how long Discord's API takes to answer, how many gateway
  events arrived in the last minute (updated every 2 s while the page is open), and how much Discord
  keeps in its cache.
- **Caches**: each of Discord's cache tables with its rows and size.

A plugin can't read Phoenix's own memory or processor use, nor clear its caches, so CacheResetButton's
Clear is not ported. "Ask Phoenix for its own numbers" (off) adds what Phoenix's client commands
`store_memory_report`, `store_disk_usage`, `media_cache_budgets` and, in a call, `voice_media_stats`
report.

## HaloCord builds and what is proven

- The pages work on stock HaloCord.
- "Ask Phoenix for its own numbers" runs client commands. On stock HaloCord's one-poll command
  runner a command that starts a Discord task can panic Phoenix, so the setting ships off, and the
  plugin asks only on a build that grants the `commands-in-runtime` capability tweak (its command runner runs commands inside Discord's runtime; HaloCord's version ending in `-halo` counts too); elsewhere the page says so. There, `store_disk_usage` and `store_memory_report` answered from a plugin on Linux;
  `media_cache_budgets` and `voice_media_stats` are not yet tried.
- Loads and runs on Sunbird 0.8.1 with Discord Phoenix 2.0.100825 on Linux with no plugin errors.
  Not yet checked by a person.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-app-pages/src/logic.rs --crate-name hc_halo_app_pages --out-dir target/logic && target/logic/hc_halo_app_pages`
