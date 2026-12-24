# Sunbird client options (Vencord-style window and app settings)

State file for the job the orchestrator queued on 2026-12-11, after hooks A, B and C are pushed.

## Ask

Sunbird's own settings page gets these, each with a switch or value, a default and a reset:
window transparency with opacity, no minimum window size, native Windows title bar, Mica or
acrylic backdrop, start in tray and close to tray, open links in browser or app, hardware
acceleration (if Phoenix has one), QuickCSS editor, plus any other Vencord or Equicord client
option that maps to Phoenix. List the ones that cannot map, with the reason.

Base: the result of the thread "Put Sunbird back on its Discord build" (fork moved to Discord
2.0.101368, rebased on upstream main). One phoenix.dll build, one Discord restart, never while
the owner is in a voice call. Prove each option by PrintWindow capture and by reading the window
style.

## Survey (hooks-a worktree, upstream dc138ec)

- Settings live in `launcher.conf` (`config.rs`, `LauncherConfig`: onboarded, auto_start,
  start_minimized, auto_update, patch_build_expiry, developer_mode, debug_shell, channel).
- The Sunbird page is `gpui/general.rs`: sections Developer and Startup. "Start minimized on
  login" already exists (tray at Windows sign-in only).
- Tray: `phoenix_ui_desktop::start_tray` in `lib.rs` `started()`.
- `titlebar.rs` plus `sigs/locate/titlebar.rs`: the `native-titlebar` tweak hooks GPUI's
  `request_decorations`, which only matters on Linux. Windows needs its own route.
- `backdrop.rs` and `mana_theme`: GPUI clears to transparent where nothing draws, and mana_theme
  keeps surfaces opaque unless a native library draws behind. Mica or see-through needs that
  gate opened.
- `os.rs` (Windows) already finds Discord's top-level windows with `EnumWindows` plus the process
  id and the Zed window class (`redraw_zed_window`, `set_icon_on`).

## Plan

| Option | Route | Needs a sig |
|---|---|---|
| Opacity | `WS_EX_LAYERED` plus `SetLayeredWindowAttributes` on each Discord window | no |
| Mica or acrylic | `DwmSetWindowAttribute(DWMWA_SYSTEMBACKDROP_TYPE)` plus the backdrop gate so surfaces go translucent | no |
| No minimum size | subclass the window (`SetWindowSubclass`), answer `WM_GETMINMAXINFO` | no |
| Close to tray | subclass, turn `WM_CLOSE` into hide; tray already exists | check Phoenix's own close setting first |
| Start in tray every launch | hide the first window when it appears | no |
| Native title bar | subclass `WM_NCCALCSIZE` and `WM_NCHITTEST`; hide GPUI's own buttons | yes, GPUI window options |
| Links in browser or app | Phoenix's open-url path | yes |
| Hardware acceleration | look for a WARP or software switch in GPUI's DirectX setup | yes, maybe impossible |
| QuickCSS | an editor box over the theme engine's `set_css` | no |

Rice overrides two rows above: no `DWMWA_SYSTEMBACKDROP_TYPE` 3 or 4 (Mica or acrylic). Glass is
rice's dark house sheet (accent off, blur-behind, accent 4 with a near-clear tint, frame extended
over the whole window, caption colour none) with our own even Mocha tint drawn by Discord's
surfaces. Opacity rides on the tint alpha, not `WS_EX_LAYERED`, which would fight GPUI's
swap chain.

## Window job (job A, owner 8:40 am 2026-12-11)

Worktree `D:\Agent Work\sunbird-swarm\window`, branch `halocord-window` from `halocord-stereo`
(9a96ee6). Built so it rebases onto the 2.0.101368 move later.

### Live window facts (probe, Discord 2.0.100825)

- Class `Zed::Window`, style `0x14CF0000` (caption, sysmenu, thick frame, min and max boxes),
  ex style `0x00040100`. GPUI's `WM_NCCALCSIZE` drops the caption and keeps 8 px side and bottom
  frame. DWM backdrop 0, dark mode 1. `WM_GETICON` big is 0 (no window icon set).
- Discord already titles the window "<channel> | <server> - Discord".
- Discord subclasses the window itself (`window hooks: ...` strings) and sets or clears the DWM
  accent in its `discord-desktop-platform` `backdrop.rs`, so ours is re-applied on show,
  activate, `WM_DWMCOMPOSITIONCHANGED` and `WM_SETTINGCHANGE`.
- Discord's strip is GPUI element `title-bar-strip` (in `discord-desktop/src/ui/title_bar.rs`),
  with `inbox`, back and forward, help, and the caption buttons from
  `platform/title-bar-{minimize,maximize,close}.svg`. Resize zones `resize-n/s/w/e/...` come from
  its `window_controls.rs`.

### Parts list (tick with proof)

- [ ] Native title bar switch (default on): Windows caption with title, icon, min, max, close,
      snap layouts; Discord's strip and its buttons hidden; off keeps today's look.
- [ ] Strip icons (back, forward, inbox, help): setting to move into the page header or hide.
- [ ] Maximise and restore correct with the native bar on and off (no overhang, no taskbar cover).
- [ ] Glass switch (default on): house sheet on Discord's main window, caption and body one sheet,
      focused and unfocused, no seam (defects 111, 115).
- [ ] Glass tint colour and strength settings; blur on or off; unfocused: keep glass or go opaque.
- [ ] Opaque Mocha fallback when the window is inactive (if chosen), battery saver, transparency
      effects off.
- [ ] Floating surfaces (menus, pop-ups, tooltips, modals) stay opaque Mocha.
- [ ] Opacity setting (tint alpha).
- [ ] No minimum window size switch.
- [ ] Close to tray, start in tray (every launch).
- [ ] App icon: HaloCord Mocha (default), HaloCord green, stock Discord, custom file. Window big
      and small icon, taskbar, Alt+Tab, tray, relaunch icon, Desktop and Start menu shortcuts
      (each backed up). Icons shipped in Sunbird's data folder. Reset puts stock back everywhere.
- [ ] "Window" section on Sunbird's page with every item above, each with default and reset.
- [ ] Host tests for config parse and render, icon choice, glass colour maths.
- [ ] Gated build, phoenix.dll installed with a backup, one restart coordinated with "Put Sunbird
      back on its Discord build", not in a voice call or game.
- [ ] Ship gate: PrintWindow 4x of caption and body join focused, unfocused, maximised, restored;
      glass-check.py; taskbar and Alt+Tab icon captures; shortcut icon paths read; style bits read.

### Build state (11 Dec, afternoon)

Written, in the worktree, not committed yet:

- `crates/themes/src/glass.rs`: which theme tokens are the window base, in-flow panels or
  floating surfaces, and how each is glazed (base clear, panels capped at the shade, floating
  untouched so menus stay opaque Mocha).
- `crates/sigs/src/locate/titlebar.rs`: `strip()` finds the `title-bar-strip` render function.
  The LOCATORS check-list entry belongs in `locate.rs`, which the stereo helper owns: left for
  the orchestrator.
- `crates/runtime-desktop/src/window.rs` plus `window/windows.rs` and `window/windows/links.rs`:
  settings file `window.conf` in Sunbird's data folder, the strip hook, a window thread
  (WinEvent hook for new windows, subclass, DWM glass, opaque fallback, icons, tray icon by an
  import hook on `Shell_NotifyIconW`, shortcuts with one backup each).
- `crates/runtime-desktop/src/gpui/window_card.rs`: the Window card on the General tab.
- `mana_theme.rs` glazes the panel colours while the glass is live and re-applies on change.

Not built in this pass, with why:

- Strip icons (back, forward, inbox, help): with the Windows titlebar on, the whole strip hides,
  so these four go with it. Moving them needs element surgery inside the strip; open item.
- Close to tray, start in tray: not started.
- Relaunch icon (the taskbar's AppUserModel icon): the pinned shortcut carries the icon instead.

## Done

- Survey of the live window and the binary (above).
