# Manage HaloCord windows on Windows

Choose **Manage clients** (the overlapping windows in the title bar), or open **HaloCord Settings → General → Manage clients**. The **Clients** button in the settings header opens the same list. Each profile runs its own native Discord Phoenix client with HaloCord.

## Open another account

1. Select **New window**. The first launch needs space for another copy of Phoenix, its runtime, plugins and themes.
2. Sign in to Discord in that window. Check the account and voice devices before starting a call. Use headphones when two windows share a desk.
3. Choose **Rename** to give the profile a local label of up to 32 characters. **Cancel** discards the draft. Your Discord name stays the same.
4. Next time, choose **Open** beside that label. **New window** creates a fresh profile each time. Discord remembers each sign-in until you sign out or it asks for verification.

You can use more than two profiles. Keep an eye on memory and available disk space. The list shows six profiles per page. Use the page picker to jump through a longer list. **Refresh** checks which windows are running.

- **Open** starts a closed profile. A profile already starting or running cannot start a second copy.
- **Show** brings back a window from the notification area. If you quit it in the meantime, refresh and use **Open**.
- A profile marked **Unavailable** stays untouched. Check the install path, permissions and folder links. Keep the original folder in place.
- Quit a profile from its own window. Check the taskbar and notification area if it still appears open. You can keep the other windows running.

## Match the main window

The first launch copies installed plugins and themes, available appearance preferences and supported button settings. Each account then has its own settings. Private plugin storage, sign-ins and voice state stay separate. The main window keeps control of Windows startup, updates and the physical Stream Deck by default.

To bring an existing profile up to date, quit it and use **Copy from main** beside its name in the main window. Choose one action at a time.

| Action | What changes |
| --- | --- |
| **Copy layout** | Copies supported layout and account button preferences. Keeps existing plugin switches, voice state, active theme and sign-in. |
| **Add missing** | Adds missing plugins with recognised HaloCord catalogue records and unmodified bundled themes. It may restore a package you removed. It keeps installed files, edits and existing switches. New plugins follow explicit choices in the main window. Plugins with no saved choice stay off. |
| **Cancel** | Returns to the list without changing the profile. |

Add missing skips manually installed packages, custom themes and plugins without a recognised update source. Install those separately in the target profile. If a copy stops partway through, correct the disk or file error and try again. Files already copied stay in place.

Use **HaloCord Settings → General → Edit panel** in the window you want to change. If Panel Layout is missing, choose **Find Panel Layout** and install it. Enable it to edit the layout. A button also needs its own plugin enabled and its shortcut switched on. Some buttons appear only while you are connected to voice.

## Command line

Build the windowless launcher from the repository root with `cargo build --release --locked -p halocord-paths --bin second-client`. In PowerShell, run one command at a time. Use the profile number shown by the manager. Number 1 is the main client. Number 2 is the original second client.

```powershell
$client = ".\target\release\second-client.exe"
& $client --new
& $client --profile 2
& $client --profile 2 --prepare
& $client --profile 2 --copy-panel
& $client --profile 2 --copy-missing
```

A shortcut with no arguments reopens profile 2. Use `--prepare` to prepare a closed profile without opening Discord. Copy commands require a specific closed profile and run from the main installation.

### Bring over a TestCord panel

Quit the target profile first. Choose a TestCord settings export or a JSON file containing the panel layout. The first command previews supported preferences. It does not write them. The second applies them. Use `--profile 1` to import into the closed main client.

```powershell
& $client --profile 2 --import-panel ".\TestCord panel.json" | Out-Host
& $client --profile 2 --import-panel ".\TestCord panel.json" --apply | Out-Host
```

The import maps known buttons and supported settings. Unknown controls, account data and plugin activation stay out of the import. The first copy or import keeps the previous files beside the originals with the suffix `.bak-before-panel-copy`. To restore them, quit the target and back up the current files first. Restore only the corresponding files from that profile. A backup may predate more recent changes.

## Update, repair and removal

Close extra windows before updating the main installation. The launcher uses the selected Phoenix install and matching HaloCord runtime when you reopen a profile. If Discord reports an expired build, install a supported update in the main window first. Making a new profile will use the same installed build.

The original second profile lives in `%LOCALAPPDATA%\HaloCordProfiles\Native`. Later profiles use `Native-3`, `Native-4` and so on. They run under the same Windows user. Only install plugins you trust. Repairing HaloCord or removing the launcher shortcut leaves profile files on disk. To stop remembering an account, sign out inside that profile before closing it.

## Verification

Run `cargo test --locked -p halocord-paths -p phoenix-runtime-desktop -p phoenix-runtime` on Windows. [The clean Windows check](../scripts/smoke-multi-window.ps1) compares three native windows, loaded runtime files, independent settings, repeated launches, closed-profile copies and panel import. It uses a signed-out guest and never sends messages or joins calls.
