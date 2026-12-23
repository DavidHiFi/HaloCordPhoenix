# Open a second Discord account on Windows

In HaloCord settings, open **General → Multi Instance → Open second client**. You can also search **Plugins** for “multi instance” or “second client” with the filters set to All. Multi Instance is built in. It doesn't need access to your plugins or a second copy of Phoenix.

The new window runs Discord Web. Sign in to the other account in that window. Discord and the browser remember the sign-in until you sign out, clear the profile or Discord asks you to verify again. The second window has Discord Web's features. It doesn't run HaloCord plugins.

## Using both windows

- Check the account name in the second window before testing. Use a private conversation with a consenting test account.
- Close the second window when you're finished. You can leave Phoenix open. To change the second account, log out inside the second window.
- If the window is already open, select it on the taskbar. If you opened another link in that browser and just closed Discord, allow ten seconds for startup to finish before reopening.
- For voice tests, use headphones and check the microphone and speaker selected in each window. Permissions for the second window belong to its browser profile.

## Where the sign-in lives

The first launch picks an installed browser in this order — Edge, Chrome, Brave, Helium. Both the HaloCord button and the optional shortcut use the same profile in `%LOCALAPPDATA%\HaloCordProfiles\Secondary`. They never read the primary client's sign-in. Don't share that folder in bug reports or copy it to another machine.

If the browser is missing, restore the same browser. If a policy redirects its profile or the folder is a Windows link, the launcher stops. A system administrator can check the browser's user data directory policy. Keep the original folder in place when upgrading HaloCord.

## Optional Start menu launcher

Build `cargo build --release --locked -p halocord-paths --bin second-client` from the workspace root. Running `second-client.exe --prepare` checks the profile without opening Discord. A shortcut to the executable with no arguments opens the window. To remove the shortcut, sign out inside the second window, close it and remove the shortcut and the companion executable. Removing the executable leaves the profile intact.

## Testing

`cargo test --locked -p halocord-paths` exercises profile selection, duplicate launches, interrupted setup and reuse without any Discord account. The Windows smoke test opens and closes the app twice on a clean hosted runner. It reports whether the signed-out page was visible separately. It never signs in, sends messages, joins calls or reads browser data.
