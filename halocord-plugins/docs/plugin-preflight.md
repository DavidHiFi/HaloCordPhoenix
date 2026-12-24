# Check a plugin offline

Run the preflight from the repository root with Python 3.11 or newer. Python's
standard library supplies the TOML reader without a package download.

```powershell
python -I scripts/check-plugin.py plugins/hc-voice-count
python -I scripts/check-plugin.py plugins/hc-deck
```

Pass the plugin folder. Use its `hc-` name and either a Rust crate or a JavaScript
file named after the folder. Rust uses `Cargo.toml` and a `cdylib` library source.
JavaScript uses `hcs.toml` and a `//` header at the top of the script. Both need
the catalogue's `section`, `blurb`, `source` and `developer` fields.

## Check an existing build

For trusted Rust source, `cargo hcs build hc-voice-count` produces the packed
component. The existing build may download tools and execute Cargo build scripts.
If you already have the build output, you can skip that command and check the
file directly.

```powershell
python -I scripts/check-plugin.py plugins/hc-voice-count --artifact dist/hc-voice-count.wasm
python -I scripts/check-plugin.py plugins/hc-deck --artifact dist/hc-deck.js
```

The Wasm check reads section boundaries and the embedded Sunbird manifest. If
the version differs, match the SDK plugin declaration to `Cargo.toml` and rebuild.
The JavaScript check compares the staged file byte for byte with the checked
source. For a local staged copy, copy the source file into an existing scratch
folder, keeping its name. `cargo hcs index` still handles the full catalogue and
`cargo hcs index --check` still verifies it.

`PASS` returns exit code 0. A failed check gives the file and a suggested fix
on stderr and returns 1. To check the script itself, run the focused tests.

```powershell
python -B -m unittest discover -s tests/plugin-preflight -v
```

The preflight is read-only. It treats plugin code as data and checks local
regular files, rejecting links and junctions. It caps text inputs at 2 MiB and
packed components at 64 MiB.

JavaScript syntax, full WebAssembly validation, imports, ABI compatibility and
plugin behaviour need separate checks. The embedded Wasm version only confirms
the declared version, so build from current trusted source to confirm freshness.
