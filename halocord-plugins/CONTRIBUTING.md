# Contributing to HaloCord plugins

Every HaloCord plugin lives in this folder, `halocord-plugins/`. Use it for plugin fixes, ports and ideas. For Windows installation, startup or update problems, see the [HaloCord Windows guide](https://github.com/DavidHiFi/HaloCordPhoenix/blob/main/docs/windows.md).

## Set up and build

Install Git and stable Rust with Clippy. On Windows, use the MSVC Rust toolchain and Visual Studio C++ Build Tools. In `plugins/`, run `rustup toolchain install` to pick up the [pinned plugin toolchain](plugins/rust-toolchain.toml). Return to `halocord-plugins/` for the commands below.

```sh
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings
cargo hcs build hc-better-gif-alt-text
```

Replace `hc-better-gif-alt-text` with your Rust plugin's folder name. The first build gets the pinned `plugin-pack` and Binaryen's `wasm-opt`. Built WebAssembly components go in `dist/`. To check the whole catalogue, run `cargo hcs build`, `cargo hcs index` and `cargo hcs index --check` in that order. See the [CI checks](../.github/workflows/plugin-checks.yml).

For a quick offline check with Python 3.11 or later, run `python -I scripts/check-plugin.py plugins/hc-better-gif-alt-text`. Add `--artifact dist/hc-better-gif-alt-text.wasm` to check the packed file too. The [preflight guide](docs/plugin-preflight.md) covers JavaScript plugins too. The [voice example](docs/voice-lab/README.md) shows how to check a control against Rust plugin logic without joining a call.

## Test the plugin

- The root Rust checks cover the build tool and shared logic. If your plugin has `src/logic.rs`, compile its tests with `rustc --edition 2024 --test` and run the resulting binary. For JavaScript use `node --test tests/script-plugins`. For Stream Deck use `node --test streamdeck/test/`. See the [command details](AGENTS.md#commands).
- Use a disposable test profile on a platform the plugin declares. Use the Discord Phoenix version your HaloCord build supports and a runtime compatible with the SDK pin in [plugins/Cargo.toml](plugins/Cargo.toml). On Windows builds with local plugin support, copy the `.wasm` into the [local plugin folder](https://github.com/DavidHiFi/HaloCordPhoenix/blob/main/docs/windows.md#add-your-own-plugin) and restart. With the developer shell on, use `cargo hcs install hc-better-gif-alt-text`. See the [test install commands](AGENTS.md#checking-on-a-real-install).
- Turn the plugin on in **HaloCord Settings > Plugins**. Try its controls and settings, restart to check saved preferences, and turn it off to check cleanup. For a port, compare its actions, settings and outputs with the original. Use sample data and an isolated test server for any action that affects other people.

HaloCord fetches new plugins and plugin updates on its own. On the [HaloCord Discord server](https://discord.gg/PETWgTfS9x), follow **#announcements** for the Windows Stable channel and **#changelog** for Nightly and plugin updates.

## Send a change or report a problem

Open a focused pull request against `main`. Keep Rust catalogue metadata in `Cargo.toml` and JavaScript metadata in `hcs.toml`. Add a short note in `changes/` for user-facing changes. Preserve saved settings keys and leave generated lists to automation. Include the platform, client build, checks you ran and any gaps. See the [port plan](docs/port-plan.md).

Search the [plugin issues](https://github.com/DavidHiFi/HaloCordPhoenix/issues) first. Include the plugin version, OS, HaloCord version, Discord Phoenix build, relevant settings and steps. Say what you expected, what happened and whether it still happens with only that plugin enabled. Use sample text and share only cropped screenshots or redacted error lines. Keep tokens, cookies, request headers, private messages, account details, personal paths, full logs and crash dumps private.

## Licence

HaloCord plugins and contributions are covered by the [EUPL-1.2 licence](LICENSE).
