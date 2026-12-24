# Try the voice controls offline

Save [voice.html](voice.html) from the raw file view and open it in a browser. It works without Discord, a microphone or an internet connection. Sam and You are sample participants.

1. Turn on Fake Mute. The microphone badge appears next to You.
2. Turn on Fake Deafen. Both badges appear. This example has auto-mute on.
3. Turn Fake Deafen off. Both badges disappear. The last two icons stay unchanged throughout.
4. Use Reset to return to the initial state. Tab and Space also work.

The two buttons use a table generated from the [plugin's Rust logic](../../plugins/hc-fake-voice/src/logic.rs). The sample shows how the plugin decides which badges to draw. Discord can display a different set of badges in a real call. This example cannot check sound, what other participants see, or the client's layout.

## Check the example after a code change

From this folder with Rust installed, run these commands in PowerShell.

```powershell
rustc --edition 2024 fixture.rs -o "$env:TEMP/halo-voice-fixture.exe"
& "$env:TEMP/halo-voice-fixture.exe" --check
```

If a change is intentional, run the executable without `--check` and replace the `const states` line in the HTML with the output. Rerun the check, then try all four steps at narrow and wide window sizes. The fixture reads the plugin source directly. It doesn't load a compiled plugin.
