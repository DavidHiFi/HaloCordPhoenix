# HaloCord on Windows

Extra help for Windows 10 and 11 (64-bit). To install HaloCord, follow the [three steps in the README](../README.md#install).

## HaloCord won't open

1. Quit HaloCord, run Setup again and choose **Repair**.
2. Still stuck? Download [HaloCord.ps1](../scripts/HaloCord.ps1), open PowerShell in that folder and run `.\HaloCord.ps1 doctor`. It checks the install without changing anything or opening Discord.
3. If Setup itself fails, read `%TEMP%\HaloCordPhoenix-Setup.log`.

If your regular Discord shortcut opens HaloCord, run the official [Discord installer](https://discord.com/download) to put regular Discord back. Keep your profile folders.

Asking for help? [Open an issue](https://github.com/DavidHiFi/HaloCordPhoenix/issues) with your Windows version, HaloCord version and the error text. Remove names, paths and account details first. Never post tokens or private messages.

### Health report

This saves a page showing memory, CPU use and install problems. It stays on your computer and leaves out account details, messages and file paths.

```powershell
.\HaloCord.ps1 health -Report ".\HaloCord-$(Get-Date -Format yyyyMMdd-HHmmss).html"
```

## Updates

HaloCord checks your version's channel every four hours while it is open.

- **Update** downloads the new version and checks it before installing.
- **Remind later** waits a day. Closing the prompt does the same.
- **Skip version** hides that release only.

Restart when it finishes. If you are in a call, choose **Restart later**. To change between Stable, Nightly and Developer, open **HaloCord Updates** from Start.

## Command line

Run these in PowerShell from the folder with Setup in it. `Out-Host` makes PowerShell wait for Setup to finish.

```powershell
& .\HaloCordPhoenix-Setup.exe --list | Out-Host             # published versions
& .\HaloCordPhoenix-Setup.exe --check nightly | Out-Host    # look, don't install
& .\HaloCordPhoenix-Setup.exe --install stable | Out-Host   # or nightly, developer or an exact tag
& .\HaloCordPhoenix-Setup.exe --install --quiet | Out-Host  # the version inside this Setup
& .\HaloCordPhoenix-Setup.exe --repair | Out-Host
& .\HaloCordPhoenix-Setup.exe --remove | Out-Host
```

Exit codes are 0 for success, 1 for a failure and 2 for a wrong option.

## Portable versions

[HaloCord.ps1](../scripts/HaloCord.ps1) keeps several versions side by side in `%LOCALAPPDATA%\HaloCordBuilds`, with no shortcuts. It needs Discord Phoenix already installed.

```powershell
.\HaloCord.ps1 list
.\HaloCord.ps1 install nightly
.\HaloCord.ps1 status
.\HaloCord.ps1 run
```

Quit HaloCord before switching. `.\HaloCord.ps1 use TAG` picks a version you already have and `.\HaloCord.ps1 remove TAG` deletes it. Every version shares the same Discord profile.

## Add your own plugin

HaloCord already includes every plugin in the [HaloCord collection](https://github.com/DavidHiFi/HaloCord-Discord-Phoenix#features). These steps are for one you made yourself.

1. Open **User Settings > HaloCord Settings > Plugins** and choose **Open user plugins folder**.
2. Copy in your compiled plugin as `name.wasm`, `name\index.wasm` or `name\name.wasm`.
3. Restart HaloCord, check what the plugin asks for, then switch it on. Your own plugins start off.

To remove it, delete its file and restart. A plugin of yours can't replace a built-in one with the same name. [Local Toast](../examples/userplugins) is a working example to start from. Plugins written for TestCord or Vencord have to be ported first.
