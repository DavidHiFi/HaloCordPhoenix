# HaloCord

Add plugins, themes and voice controls to Discord Phoenix on Windows 10 or 11 (64-bit).

[Plugin catalogue](https://github.com/DavidHiFi/HaloCord-Discord-Phoenix) · [Get help](https://github.com/DavidHiFi/HaloCordPhoenix/issues) · [Discord](https://discord.gg/PETWgTfS9x) · [Licence](LICENSE)

## Install

**Please wait before installing.** People have reported that Discord closes or fails to start with older releases. The replacement below is being tested. We haven’t marked it Stable.

The [clean Windows test](https://github.com/DavidHiFi/HaloCordPhoenix/actions/runs/50549487650) passed. Setup rolled back an interrupted upgrade and succeeded on retry. We also checked repair, removal, a broken local plugin, portable mode, an incompatible pending update and reopening regular Discord. The test ran without a Discord account. Sign-in, calls and updating from inside a live session still need testing.

**Already affected?** Quit HaloCord and open regular Discord from its original shortcut. If that shortcut also opens HaloCord, run the official [Discord installer](https://discord.com/download) to restore regular Discord. Keep your profile folders. When reporting a failed install, include the Windows version, the Setup version and the error text. Remove names, paths and account details from logs before sharing them.

![Preview of the Windows installer being tested, with Close, Check updates and Install](docs/images/halocord-setup.png)

### How the new Setup works

1. Run `HaloCordPhoenix-Setup.exe` and choose **Install**. No separate mod or administrator account is needed.
2. Setup checks for a supported Phoenix build. If it’s missing, Setup downloads about 230 MB directly from Discord, verifies the download and puts Phoenix in its own folder. An incompatible installation stays in place.
3. Open **HaloCord** from Start. Use the original Discord shortcut for regular Discord. Discord decides which accounts can use Phoenix. Installing the app does not grant access.

Open Setup again for **Repair** or **Uninstall**. Repair installs the version inside that copy of Setup, so check its version first. Uninstall removes HaloCord’s app files and shortcuts. It keeps Discord, your login, settings and personal plugins. To reinstall, run Setup again.

Open **HaloCord Updates** from Start to change builds. **Stable** is the tested release. **Nightly** is for trying recent changes. **Developer** is for testing a specific revision. Older installers that could change Discord shortcuts are excluded. If a channel has no compatible release yet, stay on your current build.

### Update prompts in the Windows preview

The [build under test](https://github.com/DavidHiFi/HaloCordPhoenix/actions/runs/50548058993) adds prompts for future releases installed through Setup. Older downloads won’t show them. With automatic checks on, HaloCord checks your channel in the background every four hours while it’s open.

- **Update** downloads the offered version and checks it against GitHub before installing.
- **Remind later** waits a day. Closing the prompt does the same thing.
- **Skip version** hides that release. You’ll still hear about the next one.
- After installation, choose **Restart now** or **Restart later**. If you’re on a call, reopen HaloCord when you’re finished.

Use **Check for Updates** in HaloCord to revisit a skipped release or a deferred restart, even with automatic checks off. Use **HaloCord Updates** in Start to change channels. Portable builds use the command line below.

### Use the command line

**Discord won’t open?** Download [HaloCord.ps1](scripts/HaloCord.ps1) and run `.\HaloCord.ps1 doctor` in PowerShell from the download folder. It checks the default install folders, shows the build number if available and flags missing files or a waiting update. It runs offline without launching Discord or changing anything. It can’t check sign-in or tell whether a plugin caused a crash.

In PowerShell, run these from the folder containing Setup. Piping to `Out-Host` waits for the windowless EXE. Exit codes are 0 for success, 1 for a failed operation and 2 for invalid arguments.

```powershell
& .\HaloCordPhoenix-Setup.exe --list | Out-Host
& .\HaloCordPhoenix-Setup.exe --check nightly | Out-Host
& .\HaloCordPhoenix-Setup.exe --install stable | Out-Host
```

Use a tag from the list in place of `stable` for a specific build. Use `--install --quiet` for the bundled version, `--repair` to repair it, or `--remove` to uninstall. For failures, check `%TEMP%\HaloCordPhoenix-Setup.log` locally.

### Check client health

Save [HaloCord.ps1](scripts/HaloCord.ps1) and run the following in PowerShell from the download folder. Open the new HTML file to see the result. It works even when Discord won't open.

```powershell
.\HaloCord.ps1 health -Report ".\HaloCord-$(Get-Date -Format yyyyMMdd-HHmmss).html"
```

The report checks the separate Phoenix folder, samples CPU use for a second and shows memory, uptime and installation problems. It stays on your computer. It excludes account information, messages and file paths. For just the numbers, use `.\HaloCord.ps1 health` without the report option.

### Keep versions side by side without Setup

Already have a supported Discord Phoenix installation? Use [HaloCord.ps1](scripts/HaloCord.ps1) from PowerShell. An empty list means there’s no compatible ZIP published yet. The script checks the download size and SHA-256 against GitHub before selecting a build. It stores each version in `%LOCALAPPDATA%\HaloCordBuilds` without adding shortcuts.

```powershell
.\HaloCord.ps1 list
.\HaloCord.ps1 install nightly
.\HaloCord.ps1 status
.\HaloCord.ps1 run
```

Quit the client before switching. Use `.\HaloCord.ps1 use TAG` to select an installed version offline or `.\HaloCord.ps1 remove TAG` to remove it. Replace `TAG` with the full tag from `status`. Builds share the active Discord profile. If a download fails, run `.\HaloCord.ps1 status` to check which build is still selected. If the tool reports a damaged build, move its folder aside before downloading it again. Keep your personal files.

### Add your own plugin

Open **User Settings → HaloCord Settings → Plugins → Open user plugins folder**. Copy a compiled HaloCord WebAssembly component into the folder. Restart Discord, review permissions, then switch on the plugin. Remove its file and restart to take it out.

- Use `name.wasm`, `name\index.wasm` or `name\name.wasm`. Give each plugin a unique name.
- New local plugins start disabled. A local file cannot replace a managed plugin of the same name.
- Source folders from TestCord need porting. Start with [Local Toast](https://github.com/DavidHiFi/HaloCordPhoenix/tree/9e5fb2ce6079a7594d44299444acde451cdb6313/examples/userplugins) for a working example.



HaloCord builds on [Sunbird](https://github.com/sunbird-tools/sunbird) under the [EUPL-1.2 licence](LICENSE). Discord may restrict accounts that use modified clients.

## Plugins

Open **User Settings > HaloCord Settings > Plugins**. In **Plugin Catalog**, choose **+ Repository** and paste the address below once.

```text
https://raw.githubusercontent.com/DavidHiFi/HaloCord-Discord-Phoenix/catalog/index.json
```

[Browse the catalogue](https://github.com/DavidHiFi/HaloCord-Discord-Phoenix#features) · [Read the changelog](https://github.com/DavidHiFi/HaloCord-Discord-Phoenix/blob/main/CHANGELOG.md) · [Report a plugin problem](https://github.com/DavidHiFi/HaloCord-Discord-Phoenix/issues)

For stereo controls, open the cogwheel on **Stereo Loader**. For help with a desktop release, include your channel and build number from Setup. Never post account tokens or private messages.

## Development

The [daily Windows check](https://github.com/DavidHiFi/HaloCordPhoenix/actions/workflows/windows-compat.yml) checks the official x64 Phoenix package against the Windows code and records the regular Discord version separately. A failed check leaves installed copies alone. Passing this check alone doesn't establish that sign-in or calls work.

The [development build](https://github.com/DavidHiFi/HaloCordPhoenix/tree/swarm/health20-baseline) adds **View health** in HaloCord settings. Refresh to see memory, CPU, uptime, plugin failures and patch results. If reporting a problem, share the failing checks and versions. Remove private information from any log excerpts.

- [Windows source and build instructions for the tested installer](https://github.com/DavidHiFi/HaloCordPhoenix/tree/9e5fb2ce6079a7594d44299444acde451cdb6313#building-from-source)
- [Runtime and plugin API](crates/runtime/phoenix.d.ts)
- [Cross-platform implementation notes and bundled plugins](docs/platform-reference.md)
- [Contributing](CONTRIBUTING.md) · [Windows issues](https://github.com/DavidHiFi/HaloCordPhoenix/issues)

HaloCord is independent of Discord.

## Contributors

The encoder settings and limiter come from [Phoenix Stereo](https://github.com/99f9) by Zak. Thanks to the upstream Sunbird contributors listed below.

<a href="https://github.com/sunbird-tools/sunbird/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=sunbird-tools/sunbird" alt="Contributors" />
</a>

<sub>Licensed under [EUPL-1.2](LICENSE). Not affiliated with Discord.</sub>
