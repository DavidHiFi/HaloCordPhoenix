# HaloCord Engine (hc-halo-engine)

HaloCord's voice features inside Discord Phoenix's own voice engine, through a small native library
(`native/`). Linux on x86-64 only. The plugin loads on, but its **Voice engine** switch is off: with
it off, Discord's voice is left exactly as it is. Change it only outside calls.

- **Stereo loader**: the microphone's bit rate up to 510 kbit/s, on the microphone's encoder only
  (Discord's own rate put back after each frame and when switched off), paired with Phoenix's
  "studio" input profile (echo cancellation, noise suppression and auto gain off); your earlier
  profile comes back when switched off. The profile is put on at start and again after each READY
  (a start before sign-in, an account switch, a reconnect), trying for about a minute and a half
  while the commands don't answer yet, then once more 30 s later in case Discord put its saved
  profile back; the log says what it set.
- **HaloAudio** on the microphone: a sixteen-band equalizer with HaloAudio's presets, reverb, and a
  switch that sends silence. On call voices: a boost up to 1000%, an off switch and a pan for stereo
  voices.
- **MicSpamGuard** (dynamic volume, holding extreme loudness at silence) and **Force Mono** (every
  call voice the same in both ears), for this account alone.
- **Measure the microphone** logs once a second what Discord encodes and decodes.

The library finds Phoenix's Opus encoder and decoder by pattern in `libdiscord_media_core.so` on
disk (never by fixed address) and maps them to their live address; if any step fails it logs
"not found" and stays off. When Discord's voice runs out of process (`LIBDISCORD_MEDIA_MODE=oop`)
no hook in Phoenix's process reaches it, so the plugin says so and stays off.

## With a HaloCord build that has Stereo voice

HaloCord builds with Stereo voice (DavidHiFi/sunbird's `stereo`, on Linux too) hold the encoder's
channels and bit rate themselves while their **Stereo voice** switch is on: the engine's bit rate
setting then has no effect. With **Two channels** on, the microphone's encoder has two channels but
keeps Discord's voice application (2048), so the engine still finds it: HaloAudio's microphone
effects and the silence switch work on both channels. Everything on call voices (boost, pan,
MicSpamGuard, Force Mono) is unchanged. With Stereo voice off, the engine's bit rate
applies as before.

## Building

```sh
plugins/hc-halo-engine/build-native.sh        # builds the library, writes native.sha256, saves the copy
cargo hcs build hc-halo-engine && cargo hcs install hc-halo-engine
cargo +stable test --release --manifest-path plugins/hc-halo-engine/native/Cargo.toml --target-dir target/native
```

`native.sha256` pins the library the plugin will load. HaloCord looks for `native/<sha256>.so` in its
home first and never downloads it (the URL in `src/lib.rs` is a placeholder), so build it yourself:
the script rebuilds the library, writes its hash and saves the copy, then rebuild the plugin.

## HaloCord builds and what is proven

- The locator holds libopus's public assertion text and a few instruction signatures of 5 to 7
  bytes, as HaloCord's own `crates/sigs` locators do; nothing larger from Phoenix is in the repo.
- Needs HaloCord's `native` grant (HaloCord asks "Allow Native Code" once). No loader patch needed;
  the input profile is set with `voice_input_profile` / `set_voice_input_profile`, which answered
  safely on Linux.
- The locator finds the encoder in Phoenix 2.0.100825's library (`native/tests/locate_real.rs`
  reads the library named by `HC_MEDIA_CORE`, or Phoenix's install under `~/.local/opt`, and skips
  when there is none).
- Loads on Sunbird 0.8.1 on Linux with no plugin errors. Not yet checked in a real call: the
  bit rate, equalizer and guards are tested only by the native library's unit tests.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-engine/src/logic.rs --crate-name hc_halo_engine --out-dir target/logic && target/logic/hc_halo_engine`
