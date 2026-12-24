# Sunbird parity swarm: shared brief (2026-12-11, 4:25 am)

The owner's order: every plugin, feature and setting from Vencord, Equicord, TestCord (Codeberg dev2), HaloCord (his own Chromium client, built on TestCord), MochaCord, and his own plugins must exist and work flawlessly on Sunbird. Sunbird mods Discord Phoenix, Discord's native Rust/GPUI client. The work must be fast, low-memory and bug-free, with not one plugin missed. Last time (the Yapfast port) many plugins were missed, and that must not happen again.

## Where things are
- Workspace: H:\Discord Configuration. Read AGENTS.md first.
- Our Sunbird fork: repos\sunbird (DavidHiFi/sunbird; upstream sunbird-tools/sunbird). The stereo helper owns crates/sigs/src/locate*, crates/runtime-desktop/src/stereo.rs and scripts/halocord-update.ps1. Don't edit those.
- Our plugins: repos\HaloCord-Sunbird (DavidHiFi/HaloCord-Sunbird, public, EUPL-1.2). These are Rust wasm32 plugins on sunbird-sdk, one crate per plugin under plugins\hc-*, with host-testable logic in src/logic.rs.
- Live Sunbird: program in %LOCALAPPDATA%\Sunbird; plugins and config in %LOCALAPPDATA%\DiscordPhoenix\sunbird.
- Debug shell: 127.0.0.1:4242, PUT /plugins/<name> with the X-Sunbird-Token header. Token path: notes\2026-12-11-sunbird-debug-shell.md, written after the 4:25 am restart. Never print the token.
- Status so far: notes\2026-12-11-halocord-sunbird-port-state.md (counts, done list, fork change requests A to S), notes\2026-12-11-halocord-sunbird-port-plan.md, notes\2026-12-11-halocord-sunbird-settings-parity.md. Old audit files: D:\Agent Work\halocord-sunbird\audit\.
- The master parity table is notes\sunbird-parity\parity.tsv. The inventory helpers write their parts to notes\sunbird-parity\<part>.tsv with these columns: name, sources (vencord|equicord|testcord|halocord|mochacord|own), owner_enabled (y/n/unknown), what_it_does, what_it_hooks, sunbird_status (sunbird-builtin|sunbird-store|hc-ported|port-now|needs-fork:<letter or new>|impossible:<reason>|not-needed:<reason>), notes.

## Rules (hard)
- Never click, type, move the mouse or bring a window to the front on his live desktop. Read windows with PrintWindow and UI Automation only. Never open dev tools.
- Never print a key or token. No console window may flash: launch windowless.
- Heavy builds go only through python "H:\System Configuration\agent-tools\LoadGate\heavy.py" run --reason "..." -- <cmd>. Exit 75 means wait and do other work, never go round it. Batch builds: build the whole cargo workspace once, not one crate per call. Use the shared target dir D:\Agent Work\halocord-sunbird\target.
- D: keeps 100 GB free. End every process you start.
- Git: work in your own git worktree under D:\Agent Work\sunbird-swarm\<your-name>, on a branch. Rebase onto origin main or master and push often, in small commits, one plugin or one hook per commit. Never force-push main or master. Never reset the shared checkouts in repos\.
- Don't restart Discord. Only the stereo helper does restarts. Live-load through the debug shell instead.
- Plugins that write to the account (send messages, change profile or settings server-side) ship switched off.
- Quality bar: every plugin has settings with sensible defaults and a reset, host tests for its logic, no unbounded memory (cap every cache), no polling loops, and no work on the UI thread that can block.
- Report in plain owner-facing English with exact numbers. Write your result file before you finish.
