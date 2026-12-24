# Stereo Loader (hc-stereo-loader)

True stereo microphone audio at up to 384 kbit/s in Discord Phoenix, through a small native
library (`native/`) that carries 99f9's [PhoenixStereo](https://github.com/99f9/PhoenixStereo)
hook. Windows on x86-64 only. The plugin and its **Stereo Loader** switch start off. With the switch
off, the native library stays unloaded until stereo transmission is explicitly enabled.

Phoenix's voice engine hands the microphone to Opus as mono. The hook finds the encoder setup in
`discord_media_core.dll` by pattern on every start (never a fixed address) and keeps the left and
right channels apart at a fixed 384 kbit/s (our PhoenixStereo build caps it there; it fixes the bitrate and forces 2 channels
when on; there is no sample-rate setting, the device rate is kept, so the microphone must be
2 channels at 48,000 Hz in Windows sound settings). Its settings are gain (-12 to 30 dB), constant bit
rate, CELT-only mode, music signal, fullband, DTX off, encoder effort, sample depth, the APM
stereo guard, a diagnostics log and **Lossless microphone** (on by default). Lossless microphone
lets Discord's audio processing run, so speaking detection still works, then hands Opus the
untouched device PCM instead of its output: no 80 Hz low cut, noise suppression, echo cancelling
or auto gain. Use headphones with it. It needs the hook from the `hc/raw-pcm` branch of the
PhoenixStereo checkout, which adds the `raw_pcm` INI key. The hook's own floating overlay window is never shown: the native library always
writes `ui_enabled=false` to the hook's INI before loading the hook (the hook defaults that
window on when its INI or that line is missing). The plugin's cogwheel holds all its settings.

Because the hook locates its targets at runtime, it keeps working across Discord updates while
the plugin is enabled.

## Stereo Mode button

Turn on **Show Stereo Mode button** in the Stereo Loader cogwheel to add a headphones button
to the account panel. Press it to select Discord's Studio input profile. Press it again to
restore the profile you had before. If you chose another profile in Discord, the button keeps
that choice. If Studio was already selected, it leaves it in place.

The button starts hidden. Showing it and starting the client with it visible only check the
input profile. The encoder switch in the cogwheel controls stereo transmission separately.
Phoenix must support the account panel and input profile commands for the shortcut to work.

If a switch to Studio fails, the button tries to put the previous profile back and keeps it
available for another press if it can't confirm the restore. The plugin saves the profile for
the signed-in account. Restore it with the button before turning the plugin off. If you hide
the button while Studio is selected, show it again to restore the previous profile.

## Building

```powershell
plugins\hc-stereo-loader\build-native.ps1      # builds the hook and the library, writes native.sha256
cargo hcs build hc-stereo-loader
cargo hcs install hc-stereo-loader
```

`native.sha256` pins the library the plugin will load. HaloCord looks for `native/<sha256>.dll` in
its home first and never downloads it (the URL in `src/lib.rs` is a placeholder), so build it
yourself: the script builds 99f9's hook from `$PhoenixStereo` (default: the `PhoenixStereo`
folder beside this repo, or `$env:PHOENIX_STEREO_DIR`), embeds it in the wrapper, writes the hash
and saves the copy in HaloCord's home. At runtime the wrapper writes the hook and `phoenix_stereo.ini`
beside itself, and the hook logs to `phoenix_stereo.log` there.

## Credits and licence

The stereo engine is [PhoenixStereo](https://github.com/99f9/PhoenixStereo) by 99f9, MIT
licensed: Copyright (c) 2026 99f9. The plugin and its native wrapper are EUPL-1.2, like the rest
of this repo.
