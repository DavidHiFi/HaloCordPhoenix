# Contributing

For a Windows support report, run `.\scripts\HaloCord.ps1 health`. Add `-Report .\health.html` to save a snapshot to a new file. A responsive window doesn't prove that the user can sign in or join a call. Test the [portable commands](scripts/test-HaloCord.ps1) in Windows PowerShell 5.1 and PowerShell 7. See the [plugin example](https://github.com/DavidHiFi/HaloCord-Discord-Phoenix/tree/main/docs/voice-lab) for offline UI testing.

Read [AGENTS.md](AGENTS.md) before changing code. It maps the crates, the build and debug loops, and the signing, privacy and style rules. For bug reports and questions, see [Help and contributing](README.md#help-and-contributing) in the README.

## Where changes land

HaloCord Phoenix takes changes as GitHub pull requests on [DavidHiFi/HaloCordPhoenix](https://github.com/DavidHiFi/HaloCordPhoenix). Branch from `live/all`, the branch the owner's build comes from, open a pull request against it, and wait for `temp-build` to pass. A maintainer merges with a merge commit, so nobody rewrites or force-pushes a shared branch.

Feature work in progress goes on `swarm/<topic>` or `live/<topic>` branches. `temp-build` builds `phoenix.dll`, `HaloCordPhoenix.exe` and `HaloCordPhoenix-Setup.exe` on every push to them and keeps each as a workflow artifact.

## Upstream Sunbird

HaloCord Phoenix started from [Sunbird](https://github.com/sunbird-tools/sunbird) and still takes its fixes. `main` tracks Sunbird's `main` by fast-forward only: fetch `sunbird-tools/sunbird`, fast-forward `main`, push, then merge `main` into `live/all` through a pull request. `scripts/halocord-update.ps1` does the same merge locally. Changes meant for Sunbird itself go to Sunbird's own review at [review.sunbird.tools](https://review.sunbird.tools), not here.

Keep Sunbird's credit, its copyright lines and the EUPL-1.2 licence. The plugin ABI keeps the Sunbird names (`sunbird:plugin` WIT package, `sunbird-sdk` crates, `sunbird_native_*` exports, `X-Sunbird-Token`, `SUNBIRD_*` variables), so plugins built for either keep working.

## CI

circus (https://ci.amaanq.com) builds the flake's `checks` on Linux and macOS for each change's current patchset and votes Verified. The Checks tab on the change shows each check with its log, and a change imported from a GitHub PR also reports to the PR as the `circus` status.

CI runs on its own for patchsets that a `ci-trusted` member uploads. For anyone else, it starts after a `ci-trusted` member gives the current patchset Code-Review +1, and a new patchset with different code needs that +1 again.

## Plugin tests

A wasm plugin comes with tests in `crates/plugin-harness/tests/plugins/<name>.rs`, named after the plugin with `_` for `-`. They are plain Rust that never ends up in the plugin: circus starts the plugin you built, with no Discord running, and the tests do what a user would and check what the plugin did.

```rust
use plugin_harness::{Api, Message, scenario};

const DELETE: Api = Api::DeleteMessage {
   channel: 500,
   message: 900,
};

scenario!(says_when_discord_refuses, |app| {
   app.reply(DELETE, 403);
   app.action()
      .press(&Message::new(900).in_channel(500).by(app.me()));
   assert_eq!(app.toasts(), ["Delete failed: Discord returned HTTP 403"]);
});
```

Each `scenario!` runs once as every client the plugin supports (Android, Linux, macOS, Windows), on the Discord builds `web/discord.json` pins. Cover each thing the plugin offers once: a menu row gets pressed, a command gets run, an event it listens for arrives. Edge cases are up to you. Write fixtures by hand, never from a real account's messages.

For a new plugin, add its module to `main.rs` in that folder. Run the tests with `nu scripts/test-plugins.nu --linux <path to discord-phoenix>` (`--help` lists the other clients), plus a module name like `quick_delete` to run one plugin's. `quick_delete.rs` and `message_latency.rs` there are the examples to copy, and `crates/plugin-harness/src/app.rs` is what a test can do. When a test needs something `App` lacks, add it there in the same change.

## Before uploading

- Commit subjects read `area: lowercase imperative`, for example `runtime: add select settings`. A body is optional and explains why.
- Keep clippy clean on every target the change touches. AGENTS.md lists them.
- Test on a device or VM for anything that touches the bridge, hooks or UI. A clean build does not exercise them.
- Never include tokens, message content or private account details in commits, logs or screenshots.
