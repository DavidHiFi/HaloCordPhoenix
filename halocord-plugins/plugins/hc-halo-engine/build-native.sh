#!/bin/sh
# Builds hc-halo-engine's native library for this machine (x86-64 Linux), writes its SHA-256 to
# native.sha256 for the plugin to pin, and saves the library in Sunbird's home as
# native/<sha256>.so, where Sunbird looks before it would download anything. Nothing is uploaded.
# Run from the repo root, then `cargo hcs build hc-halo-engine` and `cargo hcs install hc-halo-engine`.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
# Sunbird's home, as its scripts/dev-linux.sh finds it.
home=${SUNBIRD_HOME:-${LIBDISCORD_DATA_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/discord-phoenix}/sunbird}

# Outside plugins/ so the wasm-only cargo config there doesn't apply.
cd "$root"
RUSTFLAGS="--remap-path-prefix=$root=. --remap-path-prefix=$HOME=~" cargo +stable build --release --manifest-path "$here/native/Cargo.toml" --target-dir "$root/target/native"
lib=$root/target/native/release/libhc_halo_engine_native.so
sum=$(sha256sum "$lib" | cut -d' ' -f1)
printf '%s\n' "$sum" > "$here/native.sha256"
mkdir -p "$home/native"
install -m 0644 "$lib" "$home/native/$sum.so"
echo "hc-halo-engine native library $sum saved to $home/native/$sum.so"
