# AGENTS.md

Rules for coding agents working in this repo. Read all of it before you change anything. People should read [CONTRIBUTING.md](CONTRIBUTING.md); this file is the same workflow with the details an agent needs to copy it exactly.

## What this project is

This repository holds every plugin that comes with [HaloCord](https://github.com/DavidHiFi/HaloCordPhoenix), the patcher that opens Discord Phoenix, Discord's own native desktop client written in Rust with the GPUI toolkit. DavidHiFi is the main author. HaloCord Setup carries every plugin, and HaloCord then follows the `catalog` branch on its own, so users never add a repository. [VISION.md](VISION.md) is the short version.

In anything a user reads, the product is HaloCord. Never write Sunbird in a setting, toast, blurb or README line. Sunbird is the open source base HaloCord started from; its name stays only in the credits, the licence and real code names such as `sunbird-sdk`.

Phoenix is not Electron: there is no web page, no React and no CSS, so nothing from the old HaloCord copies over as it was. Every plugin is rewritten against HaloCord's plugin interface.

- Most plugins are small Rust crates built for WebAssembly with `sunbird-sdk`.
- A plugin that needs something the Rust interface cannot do yet is a single JavaScript file run by HaloCord's script plugin host (today only `hc-deck`).
- License: EUPL-1.2. The whole source is public; nothing is held back.

## Repo map

| Path | What it holds |
|---|---|
| `plugins/hc-<name>/` | One plugin each. Rust plugins have `Cargo.toml`, `src/lib.rs` and usually `src/logic.rs`. |
| `plugins/Cargo.toml` | The plugin workspace: `members = ["hc-*"]`, the Sunbird pin and the size-tuned release profile. |
| `plugins/.cargo/config.toml` | Builds for `wasm32-unknown-unknown` with `build-std`, as Sunbird's own plugins do. |
| `plugins/rust-toolchain.toml` | The nightly the plugins build with. It matches `plugins/rust-toolchain.toml` in Sunbird at the pinned commit. |
| `plugins/hc-deck/` | The JavaScript half of the Stream Deck keys (runs inside Discord). |
| `crates/hcs-logic/` | Plain logic shared by several plugins (mentions, links, sticker sizes, theme colours), tested on the host. |
| `plugins/shared/` | Source files that call Sunbird and are used by several plugins, included with `#[path]`: `hold.rs` holds a message while a plugin rewrites it, `title_bar.rs` puts a button in the title bar, `window.rs` builds the rows, grids and controls of a window. |
| `crates/hcs/` | The `cargo hcs` build tool. |
| `streamdeck/` | The Stream Deck plugin (Node.js) that talks to `hc-deck`. |
| `docs/parity/` | The commits of the originals the ports are compared with, and how many gaps each port may still have. |
| `docs/port-plan.md` | Which HaloCord plugins port, which need work, which cannot come across, and why. |
| `VISION.md` | What this project is, in short. |
| `CHANGELOG.md` | Written by `cargo hcs changelog` from `changes/*.md` after each merge. Never edited in a pull request. |
| `changes/` | One note per pull request (`changes/<branch-or-plugin>.md`), holding its CHANGELOG lines. |
| `../.github/workflows/plugin-checks.yml` | Runs `cargo test`, `cargo clippy --all-targets -- -D warnings` `cargo hcs readme --check`, `cargo hcs build`, `cargo hcs index` and `cargo hcs parity --check` on every pull request and every push to `main`; the built plugins are kept as a run artifact for 7 days. |
| `.github/workflows/lists.yml` | After each push to `main`, runs `cargo hcs readme` and `cargo hcs changelog` and commits any change. |
| `.github/workflows/catalog.yml` | After each push to `main`, builds every plugin and republishes the index on the `catalog` branch, which every HaloCord follows. |
| `.github/workflows/catalog-health.yml` | Weekly: rebuilds against the newest Sunbird commit and opens an issue when a plugin stops building or the published index is out of date. |

The repo root is a host workspace (`crates/*` only). `plugins/` is a separate workspace that only builds for wasm, so never add a plugin to the root `Cargo.toml`.

## Commands

Every command below exists and runs without opening a window. Run them from the repo root.

| Command | What it does |
|---|---|
| `cargo hcs build` | Builds and packs every plugin listed in `plugins/Cargo.toml` into `dist/<name>.wasm` and prints each size. |
| `cargo hcs build --dev` | The same, keeping panic messages for debugging. |
| `cargo hcs build hc-<name> ...` | Builds only the named plugins. |
| `cargo hcs install [hc-<name> ...]` | Loads the built plugins into a running HaloCord through its debug shell when that is on; otherwise copies them into HaloCord's plugin folder for its next start. |
| `cargo hcs status` | Asks HaloCord's debug shell whether it is up. |
| `cargo hcs list` | Names the Rust plugins that `build` would pack. |
| `cargo hcs readme [--check]` | Rebuilds the README's plugin list from each plugin's `[package.metadata.hcs]`. `--check` only fails on a plugin that has none. |
| `cargo hcs index [--check] [plugin...]` | Writes `dist/index.json`, the index HaloCord reads, one entry per plugin with its SHA-256 (the script plugins are staged in `dist/` too). `--check` fails when the index there does not match the plugins. Naming plugins writes just those, to try it without building every plugin. |
| `cargo hcs changelog` | Moves the lines in `changes/*.md` under `Unreleased` in `CHANGELOG.md` and deletes the notes. |
| `cargo hcs parity [plugin...]` | Compares each port with the source of the plugin it came from and lists the settings, defaults, choices, commands, menu rows and buttons it lacks. The first run fetches the originals named in `docs/parity/originals.tsv`. `--check` fails when a port falls further behind than `docs/parity/baseline.tsv` allows; `--write` updates that file. |
| `cargo test` | Tests `crates/hcs` and `crates/hcs-logic`. |
| `cargo clippy --all-targets` | Lints the host crates. |
| `rustc --edition 2024 --test plugins/hc-<name>/src/logic.rs --crate-name hc_<name> --out-dir target/logic` | Builds one plugin's `logic.rs` tests for the host (use underscores in `--crate-name`); then run `target/logic/hc_<name>`. If it uses `hcs_logic`, first run `rustc --edition 2024 --crate-type rlib --crate-name hcs_logic crates/hcs-logic/src/lib.rs --out-dir target/logic` and add `--extern hcs_logic=target/logic/libhcs_logic.rlib`. `cargo test` at the root does not reach these. |
| `node streamdeck/build.js` | Writes the Stream Deck manifest and default key pictures. |
| `node --test streamdeck/test/` | Runs the Stream Deck and `hc-deck` tests against stand-in hosts. |

`cargo hcs` with anything else prints its usage. There is no `cargo hcs test`.

The first `cargo hcs build` installs Sunbird's `plugin-pack` from the pinned commit into `.tools/` and downloads Binaryen's `wasm-opt` (it needs `curl` and `tar` on the PATH). Set `WASM_OPT` to use a `wasm-opt` you already have. `.tools/`, `dist/` and `target/` are ignored by git.

## Checks before every push

All three must pass, with no new clippy warnings in code you touched:

1. `cargo test`
2. `cargo clippy --all-targets`
3. `cargo hcs build`

When you changed a plugin's `logic.rs`, also build and run its tests with the `rustc --test` line above. When you changed `streamdeck/` or `plugins/hc-deck/`, also run `node --test streamdeck/test/`. After `cargo hcs build`, run `cargo hcs index`: it fails when a plugin has no blurb, which the catalog entry needs.

GitHub runs the same checks on every pull request that touches this folder (the `Plugin checks` workflow). Run them locally first anyway, say in the PR which ones you ran, and never merge while `Plugin checks` is red. Clippy warnings fail the run.

## How plugins are built

### Rust plugins

- Each crate is `crate-type = [ "cdylib" ]`, takes `sunbird-sdk = { workspace = true }`, and inherits `edition`, `license` and `publish` from the workspace. Add `hcs-logic = { workspace = true }` only when it uses the shared logic.
- `cargo hcs build` runs Sunbird's `plugin-pack`, which builds the crate for wasm, runs `wasm-opt`, wraps it as a component and writes `<name>.wasm`.
- Settings are a struct with `#[derive(sunbird_sdk::Settings)]`. HaloCord draws them on the plugin's own page under **User Settings > HaloCord Settings > Plugins**, with a reset.
- The `#[sunbird_sdk::plugin(...)]` attribute names the platform, the settings struct, the grants, a one-line description, the version and the author. Ask only for the grants the plugin uses (`http`, `native` and so on).
- Every `hc-*` folder is a member of the plugin workspace, except `hc-deck` (a script). A folder there must be a whole crate with a `Cargo.toml`, or the build fails.
- Each crate ends its `Cargo.toml` with `[package.metadata.hcs]`: a `section` and a one-line `blurb`. `cargo hcs readme` builds the README's plugin list from them, and the checks fail when one is missing. `hc-deck` keeps its pair in `hcs.toml`.

### JavaScript plugins

- One file, `plugins/hc-<name>/hc-<name>.js`, with a header HaloCord reads: `// @description`, `// @version`, `// @author`, `// @platform` and `// @permissions`.
- `"use strict"`, everything inside one function, settings through `phoenix.settings.define({...})` with a `type`, `title`, `description` and `default` for each, and cleanup in `phoenix.onUnload`.
- `cargo hcs` neither builds nor installs script plugins. Copy the file into HaloCord's plugin folder (`%LOCALAPPDATA%\DiscordPhoenix\sunbird\plugins` on Windows).
- Use JavaScript only when the Rust interface cannot do the job, and say why in the plugin's README.

## Adding a new plugin

1. Make a branch: `feat/hc-<name>`.
2. Copy the existing plugin closest to what you need, for example `plugins/hc-copy-file-contents/` for a message menu row that fetches something.
3. Rename it `plugins/hc-<name>/`. Every plugin name starts with `hc-` and is lower case with dashes. Set `name` in its `Cargo.toml` to the same name and its `version` to `0.1.0`.
4. Give it `[package.metadata.hcs]` at the end of its `Cargo.toml`:

   ```toml
   [package.metadata.hcs]
   section   = "Chat"   # Copy things, Chat, Voice, Notifications, People and servers, Account tools, Look or Stream Deck
   blurb     = '''**Plain Name:** What it does, in one short plain sentence.'''
   source    = "Vencord"   # HaloCord, TestCord, Equicord, Vencord or Sunbird: where this plugin was ported from
   developer = "zt"   # Who wrote the original plugin
   ```

   Keep the blurb under about 20 words, with no code words, and end it with `Off at first.` when the plugin starts switched off (the README shows that as *(off)*).
5. Write the settings first. Every label, colour, size, time, limit and on/off choice is a setting with a plain `title`, a one-line `description` that says what it does, and a sensible `default`. Hard-code nothing a user might want to change. Setting `key`s are camelCase and never change once released, since users' saved values hang off them.
6. Anything that changes the user's account, a server or other people (bulk mutes, invites, messages) ships switched off and asks before it acts.
7. Put every piece of logic that needs no Discord in `src/logic.rs`: only `std` and `hcs-logic`, no Sunbird calls, `#[must_use]` on pure functions, and a `#[cfg(test)] mod tests` that covers it. Logic two plugins share goes in `crates/hcs-logic` with its tests.
8. Keep the version in `Cargo.toml` and the `version` in the plugin attribute the same.
9. Run the checks, the `rustc --test` line for your `logic.rs`, then `cargo hcs build hc-<name>`.
10. Load it on a real install (see "Checking on a real install") and use every row, command and setting once.
11. Add `changes/hc-<name>.md` with its CHANGELOG line, and move it in `docs/port-plan.md`. Never edit `README.md`'s plugin list, `CHANGELOG.md` or the `members` line: the Lists job writes the first two after the merge.
12. Commit, push the branch and open a pull request.

Plugins send nothing off the machine unless that is their whole point and a setting says so.

## Keeping a port like its original

A port offers everything its original offers: the same settings with the same defaults and choices, the same commands, menu rows and buttons, and the same results. The Plugin checks workflow runs `cargo hcs parity --check`.

- The original is the folder that shares the plugin's name, taken from the project in `source` first. When the names differ, add `original = "folderName"` to `[package.metadata.hcs]`, or `original = "none"` for a plugin that is HaloCord's own.
- A difference that has to stay goes in the plugin's `parity.tsv`, one tab-separated row each: the kind (`setting`, `default`, `choices`, `command`, `menu row` or `button`), the item, and the reason in plain words. "Phoenix has no hook for it" needs the name of the missing hook.
- A released setting key never changes, so a port that named one differently gets a `renamed` row instead: `renamed`, the original's key, the port's key.
- After closing gaps, run `cargo hcs parity --write` and commit the smaller number. The number never goes up.
- The check reads what a plugin declares. It cannot see whether a button works, so use every row, command and setting once as well.

## Code style

- Rust is edition 2024, 3-space indent, lines up to 100 characters, following Sunbird's `.rustfmt.toml` (struct fields and `#[setting]` blocks aligned, one import per line in a vertical, crate-grouped `use` block). This repo has no `rustfmt.toml` of its own yet, so match the surrounding code by hand and keep unrelated files free of formatting churn. Never run stable `cargo fmt` over the whole repo.
- Clippy clean. When a lint must be silenced, use `#[expect(lint, reason = "...")]` on the one item that needs it, never a crate-wide `allow`.
- Comments say why, and only when the code cannot: a Discord or Phoenix quirk, a measured number, a limit. No comments that restate the code or narrate history. Doc comments (`///`) say what a function gives back.
- No em dashes in comments, docs or commit messages; use commas, colons or parentheses.
- Every program `cargo hcs` starts goes through its `quiet()` helper, so nothing opens a console window. Keep it that way for any new step.
- JavaScript (`hc-deck`, `streamdeck/`) uses 2-space indent, `"use strict"` and plain Node built-ins; no new npm dependencies.
- User-facing text (setting titles, toasts, README lines) is plain English a non-developer understands.

## The plugin SDK pin

The plugins build against one commit of this repository's own plugin SDK (`crates/sdk`, `crates/plugin-pack` and `wit/` at the top level). The tag `plugin-sdk` marks that commit; keep it, because the build fetches it. The pin appears in three places, and they always move together:

- the `git` and `rev` of `sunbird-sdk` in `plugins/Cargo.toml`
- `SUNBIRD_GIT` and `SUNBIRD_REV` in `crates/hcs/src/main.rs` (they pick the `plugin-pack` that packs the plugins)

To move the pin:

1. Pick a commit on `main`, never a branch. A new hook lands in the app through its own pull request first, then the pin moves to it.
2. Change both values to its full 40-character hash.
3. Compare `plugins/rust-toolchain.toml` with the app's `plugins/rust-toolchain.toml` (top level) at that commit, and copy the nightly date over if it changed.
4. Delete `.tools/bin/plugin-pack` (`plugin-pack.exe` on Windows). `cargo hcs build` reuses the installed copy, so without this the old one keeps packing.
5. Run every check and `cargo hcs build`, then load the plugins on a real install.
6. Commit on a `chore/sunbird-pin-<short hash>` branch and merge only when every check passes. If any check fails, leave the pin where it was and report what broke.

## Branches, commits and merges

- Every job gets its own branch named `<type>/<short-name>`: `feat/`, `fix/`, `docs/`, `chore/`.
- Small commits with plain messages: a short subject that says what changed (for example `Voice Count: port VoiceCount`), then a body if the why is not obvious.
- Agents working for the maintainer commit as `DavidHiFi <106938608+DavidHiFi@users.noreply.github.com>` and credit themselves only in a `Co-Authored-By:` trailer. Outside contributors commit as themselves.
- Stage only the files of your change (`git add <path>`), never `git add -A` in a shared checkout.
- Open a pull request into `main`. It merges only when every check passes, as a real merge commit (`gh pr merge --merge`), never squash or rebase, and the branch is deleted afterwards.
- Never force-push `main`. A ruleset on `main` blocks force pushes and deletion.
- Keep your branch rebased on `main` while it is open. The upkeep job below pushes pin bumps to `main` on its own.

## Automation: the upkeep job

A scheduled upkeep job runs twice a day for the maintainer. It checks:

- new Sunbird releases, and the Discord Phoenix build Sunbird is tested with (listed at <https://assets.sunbird.tools/discord.json>)
- the app against upstream Sunbird, and the plugin SDK pin against `main` (and that the two pin values agree)
- open pull requests, issues, branches, the latest `main` workflow run and Dependabot alerts on this repo
- the maintainer's own pull requests to upstream Sunbird
- new plugins in the Sunbird catalog (<https://assets.sunbird.tools/plugins/index.json>), so nothing gets ported that Sunbird already has
- the health of the installed app: Sunbird and Phoenix versions, crash files, unclean starts, and whether the Stream Deck bridge answers

It then bumps the pin when every check passes, merges green Dependabot pull requests and the maintainer's own branches, and reports everything else to the maintainer.

What this means for you:

- Expect commits on `main` titled as Sunbird pin bumps, made by the job. Rebase your branch on them.
- An open pull request that conflicts with `main` waits for you to rebase it; the job does not merge it.
- Your PR is read by a person; the job only flags it.

## Stereo and voice: the Stereo Loader plugin

Stereo and lossless audio come only from the Stereo Loader plugin (`plugins/hc-stereo-loader`, off at first), based on 99f9's [PhoenixStereo](https://github.com/99f9/PhoenixStereo). It is not built into the app, and nothing is added to Discord's own Voice & Video page.

- All of its settings (stereo on or off, gain, constant bit rate, CELT only, music signal, full band, DTX off, encoder effort, sample depth and more, each with its own reset) sit behind the plugin's cogwheel, on the plugin's own settings page. There is no standalone window: the hook's own floating overlay is never shown.
- The plugin loads a small native library (`native/`, through Sunbird's `native` grant) that carries the PhoenixStereo hook. Until Stereo Loader is on, the native library is never loaded and Discord's voice is left exactly as it is.
- The hook finds the encoder setup in `discord_media_core.dll` by pattern on every start, never by fixed address, and keeps the left and right channels apart at a fixed 510 kbit/s.
- Work in the fork (for the hooks plugins need) follows upstream Sunbird's own [AGENTS.md](https://github.com/sunbird-tools/sunbird/blob/main/AGENTS.md): its rustfmt and clippy rules, its `// SAFETY:` comments on `unsafe`, and its rule never to log or save anything that carries the Discord token.
- Anything useful to every Sunbird user is offered upstream as a pull request to `sunbird-tools/sunbird`. Upstream reviews on Gerrit, squashes each PR into one change and rejects merge commits, so send one clean commit per change.

## Stream Deck keys and the hc-deck bridge

Two halves work together:

1. `streamdeck/com.davidhifi.halocord.sdPlugin/` is a Stream Deck plugin (Node.js 24 inside Stream Deck 6.5 or newer). It serves a small bridge on `127.0.0.1:47830`.
2. `plugins/hc-deck/hc-deck.js` runs inside Discord. It asks the bridge for key presses one long request at a time, runs them with Discord's own commands, and sends back the voice state the keys draw.

The bridge answers only loopback, only requests with the `X-HaloCord-Deck: 1` header, never a request carrying a web page's `Origin` or `Sec-Fetch` headers, and never a body over 1 MB. The port and header are settings on both sides and must match. Keep every one of those guards when you change the bridge.

To add or change a key: describe it in `code/actions.js`, draw it in `code/icons.js`, handle its command in `hc-deck.js`, run `node streamdeck/build.js`, then `node --test streamdeck/test/`. The tests press every key against stand-in hosts and save each key picture to `streamdeck/test/out/`. `streamdeck/install.ps1` installs both halves on Windows (`-WaitForCallEnd` waits until no voice call is running, `-Undo <stamp>` puts everything back); `node streamdeck/repoint.js check` lists the keys it would repoint without changing anything.

## Checking on a real install

Tests prove the logic; only a real install proves the plugin.

1. `cargo hcs build hc-<name>`.
2. `cargo hcs status`. If the debug shell answers, `cargo hcs install hc-<name>` loads the plugin into the running HaloCord at once. If not, `cargo hcs install` copies it into the plugin folder and it loads the next time HaloCord starts.
3. Turn the plugin on under **User Settings > HaloCord Settings > Plugins**, change each setting once, and use every menu row, command and decoration it adds.
4. Read the plugin's output in HaloCord's Runtime Console, and Phoenix's own log in `%LOCALAPPDATA%\DiscordPhoenix\logs`.

Rules while checking:

- Never open DevTools or the Runtime Console by automation. A person turns the debug shell on; when it is off, use the copy route and a restart.
- The debug shell answers anything on loopback and can run code with the signed-in session. Leave it off outside development.
- Never send account-changing requests just to test something. Test anything that changes a server on a test server.

## What never goes in the repo

- Discord or Phoenix binaries, installers, or anything copied out of them.
- Sunbird's `debug-shell-token`, Discord tokens, request headers, cookies, or anything from Discord's local storage or `store/` folder.
- Logs or captures that might hold any of the above. Filter them before they leave your machine.
- `.env` files, API keys, personal paths, or names and IDs of real people and servers in tests (use made-up IDs).
- Build output: `dist/`, `target/`, `.tools/`.

## The catalog branch (there are no releases)

HaloCord Setup is built with the plugins on this repository's `catalog` branch, and every install then follows that branch. The `Plugin catalog` workflow rewrites it on every push to `main`. There are no GitHub releases, tags or `external.json` for these plugins, so never create one.

- `catalog` holds build output only: every packed plugin and `index.json`, nothing from the source tree.
- `index.json` is a JSON array, one entry per plugin: `name`, `title` (the human name from the blurb), `description`, `source` and `developer` (from `[package.metadata.hcs]`), `platform` (left out when the plugin runs everywhere), `format` (`wasm`), `url` (relative to the index) and `sha256`. `cargo hcs index` writes it and fails when a plugin has no source or developer. HaloCord's `crates/runtime/src/repos.rs` reads it.
- HaloCord reads `https://raw.githubusercontent.com/DavidHiFi/HaloCordPhoenix/catalog/index.json` on its own. Never tell a user to add it.
- The weekly `Plugin catalog health` workflow rebuilds against the newest plugin SDK on `main` and opens an issue when a plugin fails to build or the published index no longer matches the source.

## README

Keep the Discord join button in the README header and the Credits block in step with `CONTRIBUTORS.md`. The plugin list between the `plugins:start` and `plugins:end` markers is made by `cargo hcs readme` from each plugin's `[package.metadata.hcs]`; change a blurb there, never in the README. Blurbs are for people who don't code: one short sentence, about 15 words, no code words (menu row, proxy, raw data, regex, cache, script plugin), and `Off at first.` at the end when the plugin has `enabled: false`. Put the details in the plugin's settings descriptions or its own README.
