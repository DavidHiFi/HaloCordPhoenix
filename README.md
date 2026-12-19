# HaloCord Phoenix

HaloCord's plugins and look for Discord Phoenix, as an app you install.

[Releases](https://github.com/DavidHiFi/HaloCordPhoenix/releases) · [Plugins](https://github.com/DavidHiFi/HaloCord-Discord-Phoenix) · [Plugin API](crates/runtime/phoenix.d.ts) · [Community](https://discord.gg/PETWgTfS9x) · [License](LICENSE)



HaloCord Phoenix is a client modification for Discord Phoenix, Discord's native Rust client. It loads plugins, quality-of-life changes, custom UI and themes into Phoenix, managed from HaloCord Settings inside the client. Underneath is a sandboxed TypeScript runtime with its own typed plugin API.

HaloCord Phoenix is built on [Sunbird](https://github.com/sunbird-tools/sunbird) by the Sunbird contributors, under the same [EUPL-1.2](LICENSE) licence. It is its own project rather than a GitHub fork: the HaloCord team maintains it, merges what it needs from Sunbird by hand, and ships its own Windows installer. Credit for the runtime, the hooks and most of what is described below belongs to Sunbird.

On desktop the mod never patches Discord's files, so a Discord update does not undo it. Phoenix is still an unreleased alpha, so alpha bugs and missing Phoenix features are not HaloCord Phoenix bugs, and they are not worth reporting to Discord.

The Windows installer is built from [the release branch](https://github.com/DavidHiFi/HaloCordPhoenix/tree/live/all). The default branch retains the underlying cross-platform source.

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
- **Developer** is for testing a specific reviewed build. It appears in three-channel versions of Setup and may be unavailable between tests.

Choose a channel to see its current release. Choose **Install build** to change versions. Setup checks the download against GitHub’s SHA-256 and keeps your login, plugins and settings. Restart Discord to use the new build. To roll back from Nightly or Developer, choose Stable even if it is older. Checks run when you ask. You can cancel before installing.

[Release history](https://github.com/DavidHiFi/HaloCordPhoenix/releases) · [Plugin catalogue](https://github.com/DavidHiFi/HaloCord-Discord-Phoenix#install) · [Plugin changelog](https://github.com/DavidHiFi/HaloCord-Discord-Phoenix/blob/main/CHANGELOG.md) · [HaloCord Discord](https://discord.gg/PETWgTfS9x)

Stable releases go to **#announcements**. Nightly builds and plugin updates go to **#changelog**.

To remove it, use **Settings → Apps → Installed apps → HaloCord Phoenix → Uninstall**, or run `HaloCordPhoenix-Setup.exe --uninstall`. That removes the shortcuts, the startup entry, the `discord://` link and `%LOCALAPPDATA%\HaloCordPhoenix`. Discord Phoenix, your login, and your plugins and their settings stay where they are.

## Release maintenance

The [Windows workflow](https://github.com/DavidHiFi/HaloCordPhoenix/actions/workflows/windows-channels.yml) checks for changed client code daily. Nightly builds are prereleases. Maintainers select Stable in the manual workflow after testing. Both channels build Setup and the loader from the same commit, run Windows tests and verify the public download. A documentation edit alone does not publish a build.

## Plugins

Open **User Settings > HaloCord Settings > Plugins**. In **Plugin Catalog**, choose **+ Repository** and paste the address below once.

```text
https://raw.githubusercontent.com/DavidHiFi/HaloCord-Discord-Phoenix/catalog/index.json
```

[Browse the catalogue](https://github.com/DavidHiFi/HaloCord-Discord-Phoenix#features) · [Read the changelog](https://github.com/DavidHiFi/HaloCord-Discord-Phoenix/blob/main/CHANGELOG.md) · [Report a plugin problem](https://github.com/DavidHiFi/HaloCord-Discord-Phoenix/issues)

For stereo controls, open the cogwheel on **Stereo Loader**. For help with a desktop release, include your channel and build number from Setup. Never post account tokens or private messages.

## Development

- [Windows source and build instructions](https://github.com/DavidHiFi/HaloCordPhoenix/tree/live/all#building-from-source)
- [Runtime and plugin API](crates/runtime/phoenix.d.ts)
- [Cross-platform implementation notes and bundled plugins](docs/platform-reference.md)
- [Contributing](CONTRIBUTING.md) · [Windows issues](https://github.com/DavidHiFi/HaloCordPhoenix/issues)

Discord may restrict accounts that use modified clients. HaloCord is independent of Discord.

## Contributors

The encoder settings and limiter come from [Phoenix Stereo](https://github.com/99f9) by Zak. Thanks to the upstream Sunbird contributors listed below.

<a href="https://github.com/sunbird-tools/sunbird/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=sunbird-tools/sunbird" alt="Contributors" />
</a>

<sub>Licensed under [EUPL-1.2](LICENSE). Not affiliated with Discord.</sub>
