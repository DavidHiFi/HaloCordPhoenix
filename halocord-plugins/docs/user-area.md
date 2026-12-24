# The HaloCord user area

The user area is the panel at the bottom of the sidebar. Use Discord’s microphone, headset and settings buttons for the normal controls. Change the panel in the window where you want the change to take effect.

## Open and manage native windows

On Windows clients with the manager, choose **Manage clients** (the overlapping windows near the top). If **Title bar buttons** is off or Discord’s title row is showing, look in the channel header. You can also open **User Settings → HaloCord Settings** and choose **Clients** at the top, or **General → Manage clients**.

- **New window** creates another native HaloCord profile. Sign in normally in that window. Each profile keeps its own sign-in, private plugin data and permissions.
- **Rename** sets a local label of up to 32 characters. Choose **Open** for a closed profile or **Show** for one in the tray. Use **Refresh** to check its state. The manager lists six profiles per page and supports more than two windows.
- A fresh profile copies recognised catalogue plugins and supported appearance choices from the main window. It keeps its own choices after that. Review its enabled plugins before using optional controls.

## Choose what appears

Open **User Settings → HaloCord Settings → General → Edit panel**. The **User panel** page has **Panel plugins** switches and **Plugin settings** buttons. Use the switches to turn whole plugins on or off. To keep a plugin running and hide its button, use Panel Layout.

Choose **Find Panel Layout** to open the **Plugin Catalog** and search for **PanelLayout**. It starts off. Choose **Turn on and edit layout** or **Edit layout** as shown. The **Panel Layout** button also opens the editor. If that button is hidden, return to **Edit panel**. On an older client, open the plugin’s cogwheel under **Plugins** and use **Edit panel layout** if offered, or use the settings on that page.

### Buttons and modules

- **Plugins Shortcut** adds **Plugins** to the account panel when enabled. Use **Open one plugin** to point it at a favourite plugin, or leave the field empty for the full list. Switching off **Plugins in the account panel** moves it to a separate row above the account.
- **Game Activity Toggle** adds the gamepad. **Spotify Activity Toggle** has its own **Where the button goes** setting. **Account Panel Server Profile** provides **Profiles** and a read-only **View Server Profile** where supported.
- **User Notes** adds **Notes Data** with the newer plugin. Its channel toolbar button defaults on and its account-panel button defaults off. Open it or use `/notes` to find and edit saved notes. Enable the plugin first. The toolbar button uses a supported channel header.
- **Solo Audio** starts off. When enabled, **Show Solo Audio button** defaults on. **Open Solo Audio** also works from its settings. Use **Stop Solo Audio** to restore your listening volumes before switching the plugin off.
- **Stereo Loader** starts off on Windows. Its cogwheel has **Show Stereo Mode button**, which defaults off. On a client that supports it, **Stereo Mode** selects Discord’s Studio input profile and can restore the previous profile. Restore it before disabling the plugin. Stereo transmission has its own **Stereo Loader** switch in the cogwheel.
- **Voice VU Meters** has a **Button by your name** switch. It defaults off. The button switches the meters on or off.
- **Modules** lists **Panel Clock**, **Music Controls** and **System Monitor**. The clock starts off and defaults to 12-hour time with seconds and the date. **Music and monitor plugin** runs both other modules. If **Modules** is missing, open their cogwheels in **Plugins**. **System Monitor** is called **Ping and memory line** there. Music playback controls need the HaloBridge desktop helper. The monitor can show ping, memory and uptime as those readings become available.

## Arrange the panel

In **Panel Layout**, use **Button position** to choose any of these layouts.

- **Beside account** places plugin icons alongside your account where space allows. **All plugin buttons above account** is the default.
- **Plugin buttons above account (row)** and its **2 columns**, **3 columns** and **4 columns** variants are the split layouts. Pick a button and use **Position in split layouts** to put it **Beside account** or **Above account**. Long labels and buttons that run out of room move above.
- **2-column grid**, **3-column grid** and **Vertical stack** arrange plugin buttons above the account. **Hide plugin buttons** hides those buttons. Discord’s normal controls stay available.

In a split layout, the drawer arrow says **Hide plugins** when open and **Show plugins** when closed. Open is the default. Choose **Collapse plugin drawer** in the editor to start closed. The arrow and buttons that fit beside the account stay visible.

Under **Buttons**, pick a button and use **Move earlier**, **Move later**, **Hide button** or **Show button**. A group can change several buttons together. Use **Use active colour** or choose **Colour when active** and **Colour when inactive** for an individual button. Enter a hex colour such as `#abc` or `#89B4FA`, or use the colour reset. The **Button order** preview shows the draft order, visibility and colour samples as you edit. If you know a custom button’s ID, enter it and choose **Add button** before saving.

Choose **Shortcut in this client** for a single button, or **No shortcut** to clear it. The picker offers available Ctrl or Alt combinations and some Ctrl+Shift letters. Shortcuts work inside the active HaloCord client. A hidden button can still have a working shortcut. Clear its shortcut to stop it responding. Reserved keys and other plugin shortcuts can make a choice unavailable.

| Setting | Default | Range |
| --- | --- | --- |
| **Minimum button box size** | 34 px | 24–48 px. The box grows if the icon needs more room. |
| **Icon size** | 22 px | 12–28 px |
| **Gap between buttons** | 10 px | 0–12 px |
| **Rounded corners** | 8 px | 0–24 px. Zero uses the shape’s default. |
| **Panel background opacity** | 25% | 0–100% |

**Hide mic and headset arrows** starts on. Switch it off to see the arrows. **Button shape** defaults to **Rounded**. **Button hover** defaults to **Custom colour**. Clear **Panel background** to use the theme.

Choose **Save** to apply the draft or **Cancel** to close without saving. **Revert** reloads the saved settings in the editor. **Reset defaults** prepares a fresh draft. **Undo reset** brings back the draft you had before the reset.

The manager, module switches, drawer, split placement, shortcuts and preview depend on having the newer client or matching plugin. Panel shortcuts are available on supported Windows clients. A **Panel Layout settings** button opens the settings page when the editor is unavailable.

TestCord’s drag-and-drop editor, linked buttons, module marketplace, module reordering and separate **Call Bar** styling have no equivalent here. The native editor also lacks TestCord’s switches for hiding the entire account row and changing all buttons’ opacity. Saved outline shapes display as **No fill**. Saved scale and brighten hovers use **Custom colour**. **Stream Settings** and **Custom Stream Preview** belong to the Linux-only **StreamEnhancer** in the current plugin source.

## Fix a panel that looks different

1. In that window, open **Edit panel → Refresh**. Check the plugin is installed, turned on and supported. Check its own button switch, then **Button position**, the drawer and the button’s visibility. Some controls only register when relevant. For a crowded window, try a split layout or fewer columns.
2. To match the main layout, fully quit the target profile, including its tray window. In the main window, choose **Clients → Copy from main → Copy layout** beside the closed profile. This replaces supported layout and button preferences. It keeps the target’s plugin switches and active theme.
3. For missing packages, use **Add missing** instead. It adds recognised catalogue plugins and unchanged bundled themes and keeps existing files and choices. A newly added plugin without a saved switch follows its package default. If **Review local** is available, it shows eligible missing local plugins and which will be on. Review every page and copy only if you trust the listed files. Choose **Cancel** before the review or **Back** from the review if you prefer to leave them out.
4. Reopen the profile and check **Edit panel** again. Compare the active theme under **Themes** separately. For an existing Discord build expiry notice, update the main installation to a supported HaloCord build before reopening the extra windows.

## Bring over a TestCord panel

Use a TestCord settings export or a JSON file containing the Panel Layout settings. The newer Windows launcher has a command-line import. Quit the target profile first. In PowerShell, run the preview from the folder containing the launcher and your export, replacing `2` with the profile number shown in **Clients**. Use `1` for the main profile.

```powershell
.\second-client.exe --profile 2 --import-panel ".\TestCord panel.json" | Out-Host
```

The preview counts supported settings. Add `--apply` before `| Out-Host` to write those choices. The import carries supported layout, button order, colour, visibility and compatible shortcuts. It keeps your sign-in, plugin switches and private notes. Install and enable the plugins you want in the target profile.

Before repeating a copy or import, keep a separate backup of the target’s settings. When existing files change, the launcher saves the previous settings with `.bak-before-testcord` for an import or `.bak-before-panel-copy` for a layout copy. Restore only the corresponding files for the closed target profile and keep a backup of its current settings first.
