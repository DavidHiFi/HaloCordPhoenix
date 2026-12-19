<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/assets/sunbird-dark.svg">
  <img src=".github/assets/sunbird-light.svg" width="88" alt="">
</picture>

# HaloCord Phoenix

HaloCord's plugins and look for Discord Phoenix, as an app you install.

**Themes** includes 56 palettes, from HaloCord Original and MochaCord Original to 12 Catppuccin options. Switch them in Settings → Themes. Your selected theme and existing files stay in place. [Create or submit a theme](https://github.com/DavidHiFi/HaloCordPhoenix/tree/community-themes)

[Releases](https://github.com/DavidHiFi/HaloCordPhoenix/releases) · [Plugins](https://github.com/DavidHiFi/HaloCord-Discord-Phoenix) · [Plugin API](crates/runtime/phoenix.d.ts) · [Community](https://discord.gg/cfwuEE33aJ) · [License](LICENSE)

</div>

HaloCord Phoenix is a client modification for Discord Phoenix, Discord's native Rust client. It loads plugins, quality-of-life changes, custom UI and themes into Phoenix, managed from HaloCord Settings inside the client. Underneath is a sandboxed TypeScript runtime with its own typed plugin API.

HaloCord Phoenix is built on [Sunbird](https://github.com/sunbird-tools/sunbird) by the Sunbird contributors, under the same [EUPL-1.2](LICENSE) licence. It is its own project rather than a GitHub fork: the HaloCord team maintains it, merges what it needs from Sunbird by hand, and ships its own Windows installer. Credit for the runtime, the hooks and most of what is described below belongs to Sunbird.

On desktop the mod never patches Discord's files, so a Discord update does not undo it. Phoenix is still an unreleased alpha, so alpha bugs and missing Phoenix features are not HaloCord Phoenix bugs, and they are not worth reporting to Discord.

## Install

HaloCord Phoenix is installed on Windows 10 or newer (x86-64).

1. Install the official Discord Phoenix first. HaloCord Phoenix is a patcher, not a separate client: it adds HaloCord's plugins and look on top of the Phoenix you already have, and never replaces Discord's own files.
2. Download `HaloCordPhoenix-Setup.exe` from the [latest Stable release](https://github.com/DavidHiFi/HaloCordPhoenix/releases/latest/download/HaloCordPhoenix-Setup.exe) and run it. It needs no admin rights.
3. Pick **Install**. Setup puts the launcher (`HaloCordPhoenix.exe`) and the loader (`phoenix.dll`) in `%LOCALAPPDATA%\HaloCordPhoenix`, adds **HaloCord Phoenix** and **HaloCord Phoenix (access gate only)** to the Start menu and the desktop, and adds HaloCord Phoenix to **Settings → Apps → Installed apps**.

Open Discord through the **HaloCord Phoenix** shortcut. The access gate only shortcut starts Phoenix without plugins, for when a new Discord build gets ahead of the mod.

### Check for updates or switch builds

Open **HaloCord Phoenix Updates** from Start, or run Setup and choose **Check updates**. Older installations need the latest [Stable installer](https://github.com/DavidHiFi/HaloCordPhoenix/releases/latest/download/HaloCordPhoenix-Setup.exe) once to add this shortcut.

- **Stable** is the recommended build for everyday use.
- **Nightly** includes recent changes and may have bugs. New builds appear when the Windows source changes and passes the release checks.

Choose either channel to see its current release. Choose **Install build** to change versions. Setup checks the download against GitHub’s SHA-256 and keeps your login, plugins and settings. Restart Discord to use the new build. To roll back from Nightly, choose Stable even if it is older. Checks run when you ask. You can cancel before installing.

[Release history](https://github.com/DavidHiFi/HaloCordPhoenix/releases) · [Plugin catalogue](https://github.com/DavidHiFi/HaloCord-Discord-Phoenix#install) · [Plugin changelog](https://github.com/DavidHiFi/HaloCord-Discord-Phoenix/blob/main/CHANGELOG.md) · [HaloCord Discord](https://discord.gg/PETWgTfS9x)

Stable releases go to **#announcements**. Nightly builds and plugin updates go to **#changelog**.

To remove it, use **Settings → Apps → Installed apps → HaloCord Phoenix → Uninstall**, or run `HaloCordPhoenix-Setup.exe --uninstall`. That removes the shortcuts, the startup entry, the `discord://` link and `%LOCALAPPDATA%\HaloCordPhoenix`. Discord Phoenix, your login, and your plugins and their settings stay where they are.

### Moving from Sunbird

If you used Sunbird before, the first start of HaloCord Phoenix copies everything across:

- `%LOCALAPPDATA%\Sunbird` (loader, `version.txt`, `discord.txt`, staged Discord builds) to `%LOCALAPPDATA%\HaloCordPhoenix`.
- `%LOCALAPPDATA%\DiscordPhoenix\sunbird` (plugins, plugin settings and state, themes, `launcher.conf`) to `%LOCALAPPDATA%\DiscordPhoenix\halocord`.
- The Windows startup entry, the `discord://` link and the Sunbird shortcuts move to the HaloCord Phoenix launcher.

Nothing is moved or deleted: the old folders stay as a backup, and the copy finishes on a later start if it was cut short. Files already in the new folders are never overwritten. When the copy is complete, a `moved-from-sunbird.txt` file is left in each new folder, and the old folders can then be deleted by hand. Your Discord login lives in `%LOCALAPPDATA%\DiscordPhoenix` itself and is never touched.

The HaloCord Settings section of Discord's User Settings is where you toggle plugins, change their settings, install plugins from a URL or a file, edit their code, and open the JavaScript console. `Ctrl+Shift+X` opens DevTools.

Like other client mods, HaloCord Phoenix hooks client internals, and Phoenix is moving quickly while it is in alpha. If a new Discord build misbehaves, turn plugins off or start through **HaloCord Phoenix (access gate only)** until a newer HaloCord Phoenix ships.

Sunbird itself also runs on Android, iOS, Linux and macOS. Those installers come from [sunbird.tools](https://sunbird.tools/) and install Sunbird, not HaloCord Phoenix.

## Plugins

Plugins are how HaloCord Phoenix changes Discord. Each one is a small TypeScript bundle that HaloCord Phoenix runs in QuickJS with a typed `phoenix` object. A plugin can watch or change events as Discord handles them, add UI inside Discord, keep its own settings and data, and, only with permission, talk to Discord or the web.

Manage plugins in HaloCord Settings. You can turn a plugin on or off, open its page to change settings and see what it can reach, edit its code, apply updates, or uninstall it. The catalog installs bundled plugins from [assets.sunbird.tools](https://assets.sunbird.tools/). You can also install a plugin from a local `.js` file or an HTTPS link to one, including a GitHub file or a gist. TypeScript sources need to be bundled to JavaScript first.

The bundled plugins live in [`plugins/`](plugins/). CI bundles them with esbuild ([`web/tools/bundle-plugins.ts`](web/tools/bundle-plugins.ts)) and publishes them to the same site, so installed copies can update in place.

<details>
<summary>Bundled plugins</summary>

**Messages and media**

| Plugin | What it does |
|---|---|
| [`bigger-stream-preview`](plugins/bigger-stream-preview) | Opens the preview of someone's stream full size from the menu on them (Desktop) |
| [`clear-urls`](plugins/clear-urls) | Removes tracking parameters from links you send and receive |
| [`dearrow`](plugins/dearrow) | Replaces YouTube titles and thumbnails in embeds using DeArrow |
| [`fakenitro`](https://github.com/sunbird-tools/plugins/tree/main/fakenitro) | Sends custom and animated emojis as links, and renders fake emojis, stickers, and GIFs as real ones |
| [`fix-embeds`](plugins/fix-embeds) | Rewrites X/Twitter, Instagram, TikTok, and custom links for working embeds |
| [`keyword-notify`](https://github.com/sunbird-tools/plugins/tree/main/keyword-notify) | Notifies you when someone says one of your keywords or regexes in the servers you pick |
| [`message-latency`](plugins/message-latency) | Marks messages that took long to send with a clock in their header |
| [`message-logger`](https://github.com/sunbird-tools/plugins/tree/main/message-logger) | Keeps deleted messages and edit history |
| [`no-reply-mention`](plugins/no-reply-mention) | Stops your replies from pinging the person you reply to |
| [`quick-delete`](plugins/quick-delete) | Adds a message action that deletes your message without asking to confirm |
| [`send-timestamps`](plugins/send-timestamps) | Turns a time you send in backticks into a Discord timestamp |
| [`silent-message-toggle`](plugins/silent-message-toggle) | Sends messages without notifying anyone, always or when they start with a prefix |
| [`silent-typing`](plugins/silent-typing) | Prevents Discord from sending typing indicators |
| [`spoiler-mode`](plugins/spoiler-mode) | Adds a toggle to automatically spoiler everything you send |
| [`text-replace`](plugins/text-replace) | Rewrites your outgoing messages by find and replace rules |
| [`translate`](plugins/translate) | Translates messages from the message menu, or every message in selected channels, using Kagi or Google |
| [`unsuppress-embeds`](plugins/unsuppress-embeds) | Suppresses or unsuppresses embeds on messages from the message menu |
| [`view-raw`](plugins/view-raw) | Opens a message's raw text and JSON in a viewer |

**People and servers**

| Plugin | What it does |
|---|---|
| [`global-badges`](plugins/global-badges) | Shows user badges from other Discord client mods on profiles |
| [`member-count`](plugins/member-count) | Shows how many members a server has, and how many are online, in its tooltip in the server list (Desktop) |
| [`permissions-viewer`](https://github.com/sunbird-tools/plugins/tree/main/permissions-viewer) | Shows someone's roles and permissions on a server and in a channel |
| [`platform-indicators`](https://github.com/sunbird-tools/plugins/tree/main/platform-indicators) | Shows which devices people are online from: desktop, mobile, web or console |
| [`questify`](plugins/questify) | Notifies you of new and finished quests, and hides the ones you don't want |
| [`read-all`](plugins/read-all) | Adds a button under Home in the server list that marks every server as read (Desktop) |
| [`reviewdb`](https://github.com/sunbird-tools/plugins/tree/main/reviewdb) | Adds a ReviewDB tab to user profiles |
| [`server-list-indicators`](plugins/server-list-indicators) | Shows online friend and server counts under Home in the desktop server list |
| [`session-notifier`](plugins/session-notifier) | Notifies you when your account signs in on a new device |
| [`show-timeout-duration`](plugins/show-timeout-duration) | Shows remaining timeout duration beside usernames |
| [`view-icons`](plugins/view-icons) | Lets you copy and save avatars opened in the media viewer (Desktop) |
| [`voice-indicator`](plugins/voice-indicator) | Shows a speaker icon next to the name of anyone in a voice channel you can see |

**Interface**

| Plugin | What it does |
|---|---|
| [`always-expand-roles`](plugins/always-expand-roles) | Always expands the role list in profile popouts (Desktop) |
| [`collapse-channels`](plugins/collapse-channels) | Collapses the channel list to the server rail and brings it back, from a header button or a shortcut |
| [`ctrl-enter-send`](plugins/ctrl-enter-send) | Enter starts a new line and Ctrl+Enter sends (Desktop) |
| [`desktop-themes`](plugins/desktop-themes) | Live `.theme.css` themes on Desktop Phoenix |
| [`game-activity-toggle`](plugins/game-activity-toggle) | Adds a game activity button next to Mute button (Desktop) |
| [`gif-paste`](plugins/gif-paste) | Puts a GIF chosen in the picker into the message box instead of sending it (Desktop) |
| [`hide-composer-buttons`](plugins/hide-composer-buttons) | Hides extra buttons in the message bar (Gift, Voice Message, etc.) |
| [`no-accidental-calls`](plugins/no-accidental-calls) | Hides the call buttons at the top of a DM, so a stray tap can't ring someone |
| [`no-ads`](plugins/no-ads) | Hides Nitro, Shop and Quests in the DM list and the Gift button in the message box |
| [`no-animations`](plugins/no-animations) | Turns off various Discord animations (Desktop) |
| [`no-blocked-messages`](plugins/no-blocked-messages) | Hides messages from blocked (and optionally ignored) users completely |
| [`no-f1`](plugins/no-f1) | Stops F1 from opening Discord's help page (Desktop) |
| [`no-haptics`](plugins/no-haptics) | Disables haptic feedback and vibration across the app |
| [`no-pending-count`](plugins/no-pending-count) | Hides the badge counts of incoming friend requests and message requests (Desktop) |
| [`no-telemetry`](plugins/no-telemetry) | Blocks Discord's analytics events and client metrics |
| [`no-profile-themes`](plugins/no-profile-themes) | Strips profile themes, effects, avatar decorations, and name styles |
| [`notification-volume`](plugins/notification-volume) | Plays notification, call and other app sounds quieter (Desktop) |
| [`scroll-speed-fix`](plugins/scroll-speed-fix) | Fixes slow mouse wheel scrolling in messages and DMs when Discord is zoomed in (Linux desktop) |
| [`taptap`](plugins/taptap) | Double-tap a message to reply, or your own to edit |
| [`volume-booster`](plugins/volume-booster) | Lets the User Volume slider go to 400% (Desktop) |

</details>

## Writing a plugin

Start from [`plugins/example`](plugins/example/src/index.ts) for a tour of the API, or write one small bundle of your own. The plugin below adds a word count under long messages. It has two settings, and it changes the message only in this client; nothing extra is sent to Discord.

```ts
// @description Adds a word count below long messages
// @version 1.0.0
// @author you
// @permissions gateway

const settings = phoenix.settings.define({
  minWords: {
    type: "number",
    title: "Minimum words",
    description: "Only mark messages with at least this many words",
    default: 80,
  },
  includeBots: {
    type: "switch",
    title: "Include bots",
    default: false,
  },
});

phoenix.hook(phoenix.gateway.messageCreate, {
  before(message) {
    if (!settings.includeBots && message.author.bot) return;

    const words = message.content.trim().split(/\s+/).filter(Boolean).length;
    const minimum = Math.max(1, Math.round(settings.minWords));
    if (words < minimum) return;

    message.content += `\n-# ${words} words`;
  },
});
```

The settings appear on the plugin's page in HaloCord Settings. Read them where you use them, as above, because each property returns the user's current choice. Use `phoenix.on(...)` when a plugin only needs to observe an event after Phoenix handles it; use `phoenix.hook(...)` when it needs to change the payload in `before`, drop it by returning `false`, or run in `after` with the result Phoenix saw.

### Plugin files

An installed plugin is one JavaScript file. HaloCord Phoenix takes its name from the file name, or from the folder for entry files such as `index.js`. The `// @` lines at the top give its description, version, author, and permissions. The example above has no TypeScript-only syntax, so it can be saved as `word-count.js` and installed from a file as written. Other header lines can start a plugin turned off (`// @enabled false`) or name the oldest HaloCord Phoenix it needs (`// @min-sunbird ...`).

An optional `platform` limits which clients can enable a plugin. Use `mobile` (Android and iOS), `desktop` (Windows, Linux and macOS), or an OS name such as `android`, `ios`, `windows`, `linux` or `macos`. An OS can include a CPU family (`linux-x86` or `linux-arm`) or a specific architecture (`linux-x86_64`, `linux-arm64`, `android-armv7` or `android-i686`). `aarch64` is an alias for `arm64`. The architecture is the one the client process runs on.

Both TypeScript manifests and Rust plugin attributes accept a single target (`platform: "mobile"`) or alternatives (`platform: ["android", "linux-x86_64"]`). For a JavaScript bundle, write `// @platform android,linux-x86_64`. Omitting the field keeps the plugin available on every platform. Clients outside the declared targets show **Unsupported**.

Plugins in this repository are written in TypeScript instead:

```text
plugins/my-plugin/
  manifest.ts
  src/index.ts
```

`manifest.ts` carries the same information in typed form, and the bundler turns it into the header lines:

```ts
export default {
  description: "Adds a word count below long messages",
  version: "1.0.0",
  author: "you",
  permissions: ["gateway"],
} satisfies Phoenix.Manifest;
```

Run `node web/tools/bundle-plugins.ts --out <dir> my-plugin` to bundle one plugin for testing. On Windows, with the local debug shell enabled for the target client, `.\scripts\dev.ps1 -HotReload my-plugin` bundles it and reloads it through that shell. Leave that shell off outside development, because it can run code with your Discord session. For ordinary debugging, `phoenix.log` writes to the Console in HaloCord Settings.

### The API at a glance

[`crates/runtime/phoenix.d.ts`](crates/runtime/phoenix.d.ts) is the full reference. Most plugins only need a small part of it:

| API | Use it for |
|---|---|
| `phoenix.gateway`, `phoenix.on`, `phoenix.hook` | Watching or changing gateway events as Phoenix handles them. |
| `phoenix.ui` | Buttons, message accessories and actions, decorations, server tooltips, profile content, dialogs, pages, notifications, clipboard, and toasts. |
| `phoenix.commands` | Slash commands in the message box. |
| `phoenix.messages` | Local-only messages and interceptors for text you send. |
| `phoenix.settings`, `phoenix.storage`, `phoenix.log` | Settings controls, per-plugin JSON storage, and log lines. |
| `phoenix.stores` | Read-only SQL over Phoenix's local cache. |
| `phoenix.discord` | Discord API calls in your session, plus request and response interceptors. |
| `phoenix.fetch` | HTTP requests to other hosts. |
| `phoenix.bridge` | Android host modules by number, for low-level work. |
| `phoenix.themes` | `.theme.css` themes on Desktop Phoenix, when the current build supports them. |

Good bundled plugins to read next are [`silent-typing`](plugins/silent-typing/src/index.ts) for a four-line request interceptor, [`message-latency`](plugins/message-latency/src/index.ts) for settings with a gateway hook, [`hide-composer-buttons`](plugins/hide-composer-buttons/src/index.ts) for settings that add and remove UI as they change, and [`view-raw`](plugins/view-raw/src/index.ts) for a message action that opens a page.

### Permissions

Declare only what a plugin uses. Settings, storage, logging, commands, and high-level UI need no permission. Everything else is left out of the plugin's `phoenix` object or refused until it is declared in `// @permissions` (or `permissions` in `manifest.ts`):

- `gateway`: gateway events, and the message cache through `stores`
- `discord`: Discord API requests made as you, and request and response interceptors
- `http`: `fetch` to any host, and images and links from any host
- `messages`: reading and rewriting message and composer text through `messages`
- `gateway-send`: changing or dropping the gateway frames the client sends, like presence and voice state, through `gateway.onSend`
- `voice` (Rust plugins only, Desktop): your own calls through the `voice` import: who is talking and how loud, volume and mute per person on this device, and joining, leaving, muting and deafening
- `hooks`: host modules through `bridge` and the raw view tree. It includes everything above.

Each plugin page in Settings lists what the plugin can reach. An update that asks for more than the copy you have is refused until you remove the plugin and install it again.

A few notes from the type file are worth knowing before you start:

- Some members are optional or only exist on one kind of client. They are marked with `?` in `phoenix.d.ts`, so check for them before calling them.
- Use a setting with `type: "secret"` for API keys and tokens. It is shown masked and kept out of the plugin's log lines.
- A replacement gateway payload is turned back into JSON, so numbers above 2^53 lose precision. Discord IDs in the typed payloads are strings.
- Hooks and settings are removed when a plugin is turned off, reloaded, or uninstalled. If a plugin starts anything else, undo it in `phoenix.onUnload(...)` or with the remover a registration returned.
- QuickJS is not a browser. Do not assume DOM or web globals such as `URLSearchParams` exist.

## How it works

- **Loader:** [`crates/loader`](crates/loader) builds the native library that starts HaloCord Phoenix inside Discord: `libplm.so` in the Android APK through a renamed `DT_NEEDED`, a dylib in the iOS app, `phoenix.dll` loaded into the suspended Discord process by the Windows launcher, `libphoenix.so` through `LD_PRELOAD` on Linux, and `libphoenix.dylib` through `DYLD_INSERT_LIBRARIES` in the signed macOS copy.
- **Runtime:** [`crates/runtime`](crates/runtime) starts QuickJS, gives each plugin its permission-scoped `phoenix` object, and evaluates the bundled and installed plugin files. The mobile and desktop runtime crates provide the platform settings, UI, and transport pieces behind that API.
- **Hooks:** gateway events are hooked by walking Phoenix's event registry by name and swapping handler pointers. On mobile, Sunbird works through Phoenix's UI-op bridge, with [sunhook](https://github.com/sunbird-tools/sunhook) inline hooks on Android and vtable swaps on iOS. On desktop it hooks GPUI builders, `libdiscord/crates/http` vtables, and native settings directly.
- **Pre-release builds:** Phoenix is currently gated and changes often. HaloCord Phoenix finds the gate and its other targets from strings and code shape rather than fixed offsets, patches the gate in current builds, and ships no-plugin desktop fallbacks for builds it has not caught up with yet.
- **Signing:** Android builds are signed with the key in [`crates/patcher/keys/`](crates/patcher/keys/) using APK Signature Scheme v3, so updates install over each other and you stay signed in.
- **Updates:** on Windows, `HaloCordPhoenix-Setup.exe` installs and updates the launcher and loader, and Settings applies plugin updates in place. Sunbird's own channel, which publishes loaders and plugin bundles to assets.sunbird.tools, is off unless `HALOCORD_UPSTREAM_UPDATES=1` is set.

## Building from source

Most people only need the site above. To build HaloCord Phoenix itself, start with the layout, then the command for your platform.

<details>
<summary>Repository layout</summary>

| Path | What |
|---|---|
| `crates/loader` | The library Discord loads (`libplm.so`, `phoenix.dll`, `libphoenix.so`, `libphoenix.dylib`). |
| `crates/runtime` | The shared QuickJS plugin runtime and the `phoenix` API. |
| `crates/runtime-mobile` | Android and iOS: the UI-op bridge, Settings pages, and UI patches. |
| `crates/runtime-desktop` | Desktop: GPUI hooks, HTTP transport hooks, HaloCord Phoenix pages in User Settings, and the tray. |
| `crates/inject` | The Windows launcher (`HaloCordPhoenix.exe`). |
| `crates/setup` | The Windows installer (`HaloCordPhoenix-Setup.exe`): install, update and uninstall for one user. |
| `crates/paths` | Install and data folder names, and the one-time copy from Sunbird's folders. |
| `crates/hook`, `crates/sigs`, `crates/sigscan` | Native hooking, build-independent binary locators, and the `sigscan` CLI. |
| `crates/ui-mobile`, `crates/wire` | Mobile UI-op and bridge frame codecs. |
| `crates/ui-desktop` | Desktop host primitives: clipboard, URLs, notifications, tray, and GPUI surface hooks. |
| `crates/patcher`, `crates/patcher-web` | The APK and IPA patcher CLI, and its wasm build for the site. |
| `crates/stand-in*` | A fake gateway library for testing hooks without Discord. |
| `docs/` | Phoenix schema generated from the documented mobile build. |
| `plugins/` | Bundled TypeScript plugins. |
| `scripts/` | Desktop installers and dev build helpers. |
| `web/` | Assets CI deploys to assets.sunbird.tools. |
| `frida/` | Frida gadget bootstrap. |

</details>

<details>
<summary>Build commands</summary>

On Linux and Apple silicon macOS, `nix build` builds the patcher CLI by default.
Use `nix run .#patcher` or `nix run .#sigscan` to run either CLI.
`nix build .#patcher-web` puts the browser patcher in `result/pkg/`.
`nix build .#plugins` puts the public plugin bundles and their index in `result/plugins/`.

- **Android (Linux with Nix):**

  ```sh
  nix develop
  nu scripts/phoenix.nu base.apk config.arm64_v8a.apk config.xxhdpi.apk config.en.apk
  ```

  Pass `config.armeabi_v7a.apk` instead of the arm64 split for a 32-bit phone. This builds the loader and the patcher, bundles the plugins, patches the splits, and installs them with `adb`.

- **Android (Windows):** `.\scripts\dev.ps1` (needs `cargo-ndk`, the Android SDK and NDK, and a JDK).
- **Windows desktop:** `.\scripts\dev.ps1 -Desktop` for the dev loop, or `cargo build --release -p phoenix-loader -p phoenix-inject` for `phoenix.dll` and `HaloCordPhoenix.exe`. Then set `HCP_PAYLOAD_DIR` to the folder holding both and run `cargo build --release -p halocord-setup` for `HaloCordPhoenix-Setup.exe`. CI lints and tests the desktop crates on `windows-latest` (x86-64, MSVC) on every pull request, and builds both binaries with `-C target-feature=+crt-static`.
- **Linux desktop:** `cargo build --release -p phoenix-loader` (`target/release/libphoenix.so`).
- **macOS desktop:** `cargo build --release -p phoenix-loader` (`target/release/libphoenix.dylib`).
- **iOS:** built on macOS with Xcode for `aarch64-apple-ios` (see [`nix/darwin-checks.nix`](nix/darwin-checks.nix)).
- **Plugins and site assets:** `node web/tools/bundle-plugins.ts` and `nu scripts/site.nu web`.

The site itself lives in [sunbird-tools/site](https://github.com/sunbird-tools/site).

</details>

## Help and contributing

Bug reports are welcome in [GitHub Issues](https://github.com/DavidHiFi/HaloCordPhoenix/issues). Include the HaloCord Phoenix version shown in Settings, the plugin involved if there is one, and what you did before it happened. Logs help, but remove tokens, message content and anything private first.

If you are changing code, read [CONTRIBUTING.md](CONTRIBUTING.md) for how changes land, and [AGENTS.md](AGENTS.md) before touching code. AGENTS.md is the detailed map of the crates, build and debug workflows, signing and privacy rules, and code style. For Phoenix internals, start with the generated schema in [`docs/phoenix-356207.md`](docs/phoenix-356207.md) before decompiling anything again.

## Stereo voice

This fork adds a Stereo voice section to Discord's own Voice & Video settings page, just above Mic Test. It sends your mic in true stereo at a bitrate you pick (up to 510 kbps), with switches for constant bitrate, music mode, full bandwidth, silence skipping, encoder effort, sample depth and a gain boost with a soft limiter. Every control has its own reset and there is a Reset all button. Changes apply to a live call where the encoder allows; the stereo switch applies on the next call.

The encoder settings and the limiter come from [Phoenix Stereo](https://github.com/99f9) by Zak ([99f9](https://github.com/99f9)). The port finds the encoder in each Discord build by its code, not by fixed offsets, and turns itself off when it cannot.

To pull the newest Sunbird under this work, run `scripts/halocord-update.ps1`. It merges upstream Sunbird, rebuilds and installs into `%LOCALAPPDATA%\HaloCordPhoenix` (or the old `%LOCALAPPDATA%\Sunbird` until the first HaloCord Phoenix start has moved it). It builds for the channel picked in settings and writes that build's version to `version.txt`.

## Contributors

<a href="https://github.com/DavidHiFi/HaloCordPhoenix/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=DavidHiFi/HaloCordPhoenix" alt="HaloCord Phoenix contributors" />
</a>

HaloCord Phoenix builds on the work of the [Sunbird contributors](https://github.com/sunbird-tools/sunbird/graphs/contributors).

<sub>Licensed under [EUPL-1.2](LICENSE), as Sunbird is. Not affiliated with Discord or with the Sunbird project.</sub>
