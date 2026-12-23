---
name: Windows bug report
about: Report trouble installing, updating, opening or running HaloCord on Windows.
---

Search [existing issues](https://github.com/DavidHiFi/HaloCordPhoenix/issues?q=is%3Aissue) first. If one matches, add any new details there. Use the [plugin issue tracker](https://github.com/DavidHiFi/HaloCord-Discord-Phoenix/issues) for problems limited to one plugin.

GitHub issues are public. Share only relevant excerpts. Remove usernames, personal paths, tokens, private messages and account details. Keep full logs, profile folders and crash dumps private.

## What happened?

<!-- Give the steps, what you expected and what happened. Include the exact error after removing private details. Say how often it happens. -->

## Versions

- Windows version and build (`winver`):
- Installed HaloCord release tag and Setup download link, if known:
- Install method (Setup or portable) and channel (Stable, Nightly, Developer or unknown):
- Discord Phoenix build, if known:

## Details for your issue

- **If install, repair or uninstall failed,** say where it stopped and whether this was a first install or a change to an existing one. If `%TEMP%\HaloCordPhoenix-Setup.log` is from the failed attempt, share only the relevant error line after reviewing it.
- **If an update failed,** say which channel or release you started on, which you selected and where it failed (HaloCord Updates, Setup or PowerShell). If your Setup supports `--check`, run the check below and include the selected release tag or error and the exit code.
- **If HaloCord fails to open,** say how you started it, what opened and whether regular Discord still opens from its original shortcut. If you already tried Repair, give the Setup version you used and what changed. For a read-only check, download [HaloCord.ps1](https://github.com/DavidHiFi/HaloCordPhoenix/blob/main/scripts/HaloCord.ps1) and run `.\HaloCord.ps1 doctor` in PowerShell from the download folder. Include the relevant status lines.
- **If HaloCord is slow,** say what you were doing and for how long. Include time to a usable window, or CPU usage and memory from Task Manager during a slowdown, if available. Mention the last version that worked well and any recent plugin or theme change.

For update reports, run this from the folder containing Setup. Replace `nightly` with the channel you wanted or the exact release tag. This checks the selected release without installing it.

```powershell
& .\HaloCordPhoenix-Setup.exe --check nightly | Out-Host
$LASTEXITCODE
```
