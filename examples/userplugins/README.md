# Local Toast user plugin

If you're coming from TestCord, keep the source in this checkout and copy a built plugin into your HaloCord Phoenix profile. `local-toast` is a small Rust plugin that uses the same SDK and WebAssembly packer as bundled plugins. Its settings button shows a toast on your own screen.

## Build

Install Rust through rustup and put Binaryen's `wasm-opt` on `PATH`. Run this command from the repository root.

```powershell
cargo run --locked --release -p plugin-pack --target-dir examples/userplugins/target -- examples/userplugins/local-toast --out examples/userplugins/dist
```

The packer uses this example's pinned Rust toolchain and dependency lockfile. It wraps the compiled module into the installable `examples/userplugins/dist/local-toast.wasm` component.

## Install and test

1. In a HaloCord Phoenix Windows test profile with local plugin support, open **Plugins** under **HaloCord Settings** and click **Open user plugins folder**. The folder is `<profile>/userplugins`, beside the managed `plugins` folder. Copy `local-toast.wasm` directly into `userplugins` and restart Discord.
2. Enable **Local Toast** in **Plugins** and open its settings with the gear. Press **Show test toast**. Expect **Your local plugin is working.** If the toast is hidden, look for that text in the HaloCord console.
3. Turn the plugin off to disable its action. To remove it, take `local-toast.wasm` out of `userplugins` and restart Discord.

## Customise

Change `TOAST_TEXT` or the button title in [`local-toast/src/lib.rs`](local-toast/src/lib.rs). Rebuild, replace the file in `userplugins`, restart, and press the button to see the new text. For a separate plugin, give the crate and its folder the same unique name, update `members` in this example's `Cargo.toml`, and pass that folder to the packer.
