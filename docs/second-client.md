# Two HaloCord clients on Windows

Open **HaloCord Settings → General → Multi Instance → Open second client**. You can also search **Plugins** for **multi instance** with the filters set to **All**. This control is built into HaloCord. It opens another native Discord Phoenix window with HaloCord loaded.

The first launch copies the installed Phoenix program and HaloCord runtime into a separate folder. Allow space for another copy of those files. Sign in to the second account in the new window. On later launches Phoenix reuses that account until you sign out or Discord asks you to verify again.

## Using both windows

- The second client has its own plugins, themes, settings and audio devices. Check the account and microphone in each window before a call. Headphones prevent feedback when both clients use the same desk.
- You can close the second window and keep the first one running. To change the second account, sign out in the second window only.
- If the second client is already open or starting, another click leaves it alone. Look on the taskbar. If it's closing, wait for it to exit before opening it again.
- Change Windows startup and update preferences in the main client. Close the second client before updating. The next launch refreshes its program files from the installed build and keeps its own settings.

## Requirements and privacy

This Windows launcher expects the supported **Discord Phoenix** installation in `%LOCALAPPDATA%\DiscordPhoenix\app` and a matching HaloCord Phoenix installation. If you have an older launcher, update HaloCord before using this feature. A separately packaged companion can supply its own matched runtime under `%LOCALAPPDATA%\HaloCord\SecondClient\Runtime`.

Both the button and the shortcut use `%LOCALAPPDATA%\HaloCordProfiles\Native`. The launcher copies program files only. It doesn't import browser sessions, account files or plugins. Keep the profile private. The two accounts still share a Windows user, so this is not a security boundary against untrusted software. Only install plugins you trust.

If preparation fails, check disk space, use the standard install folders and close the second client. The launcher refuses folder links and unrecognised profiles. Keep the profile in place when repairing HaloCord.

## Optional Start menu shortcut

Build `cargo build --release --locked -p halocord-paths --bin second-client` from the repository root. Run `target\release\second-client.exe --prepare` to prepare the private copy without opening Discord. A shortcut to the companion with no arguments opens the second window. To remove the shortcut, close the second client and remove the shortcut and companion executable. The private profile stays on disk. Sign out inside the second window first if you don't want the account remembered.

## Testing

Run `cargo test --locked -p halocord-paths` to check profile reuse, missing files and overlapping launches. The Windows test in [smoke-multi-window.ps1](../scripts/smoke-multi-window.ps1) uses a clean hosted machine. It checks both native windows, their loaded HaloCord modules, separate settings, duplicate prevention and reopening with the first client still running. It doesn't sign in, send messages or join calls.
