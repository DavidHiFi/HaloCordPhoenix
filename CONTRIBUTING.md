# Contributing to HaloCord

This repository covers the Windows app, Setup and the updater. Send changes to individual catalogue plugins to the [HaloCord plugin repository](https://github.com/DavidHiFi/HaloCord-Discord-Phoenix/blob/main/CONTRIBUTING.md).

## Develop and test on Windows

Run `python -I tests/windows-compat/test_windows.py` to test the Windows update rules offline. The [scheduled compatibility check](.github/workflows/windows-compat.yml) stages the proposed package in a temporary checkout of `live/all`. It never writes to your installation. Check both the current and previous package in the job log. Report the channel, architecture and exact version that failed. Android results are separate.

Use 64-bit Windows 10 or 11 and a disposable test profile or VM. Check the supported Discord Phoenix build for the revision you are testing in [web/discord.json](web/discord.json). Discord determines which accounts can use Phoenix.

For Windows build prerequisites and commands, see the [Windows source instructions](https://github.com/DavidHiFi/HaloCordPhoenix/tree/9e5fb2ce6079a7594d44299444acde451cdb6313#building-from-source). From the repository root, run the portable updater's offline tests in PowerShell:

```powershell
pwsh -NoProfile -File scripts/test-HaloCord.ps1
```

Use `powershell` in place of `pwsh` to test Windows PowerShell 5.1. For changes to Setup or updates, try a clean install, repair, removal and reinstall. Check that regular Discord still opens on its own, and that switching channels and an interrupted update preserve your test profile.

For a first local WebAssembly plugin, build [Local Toast](https://github.com/DavidHiFi/HaloCordPhoenix/tree/9e5fb2ce6079a7594d44299444acde451cdb6313/examples/userplugins), then follow the [local plugin steps](README.md#add-your-own-plugin). Enable it, press **Show test toast**, then remove it and restart to confirm it is gone. See the [plugin API](crates/runtime/phoenix.d.ts) and [project notes](AGENTS.md).

## Builds and feedback

**Stable** is for everyday use, **Nightly** is for trying recent changes and **Developer** is for testing a specific revision. Check [Windows install status](README.md#install) before selecting a build. On the [HaloCord Discord server](https://discord.gg/PETWgTfS9x), follow **#announcements** for Stable and **#changelog** for Nightly and plugin changes.

For install, update or startup problems, search the [Windows issues](https://github.com/DavidHiFi/HaloCordPhoenix/issues) first. Include your Windows and Discord Phoenix versions, HaloCord tag and channel, Setup or portable install, steps to reproduce and what happened. If it will not open, run `.\HaloCord.ps1 doctor` from the script's folder for a read-only check. See the [PowerShell instructions](README.md#use-the-command-line).

Issues are public. Share only redacted error lines or cropped screenshots. Keep tokens, cookies, request headers, private messages, personal paths, full logs and crash dumps out of reports.

## Pull requests

Open a GitHub pull request against `main` with one focused change. List the platform and Discord Phoenix build you tested, the checks you ran and anything you could not test.

## Licence

HaloCord and contributions are covered by the [EUPL-1.2 licence](LICENSE), the same licence as Sunbird.
