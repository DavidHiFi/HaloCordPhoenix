#!/usr/bin/env bash
# Builds HaloCordPhoenix-Setup.exe around the loader, the launcher and every
# plugin in the HaloCord catalogue. Build phoenix-loader and phoenix-inject
# first. payload/ keeps the files Setup carries, for the portable ZIP.
set -euo pipefail
cd "$(dirname "$0")/.."

catalog=$(mktemp -d)
trap 'rm -rf "$catalog"' EXIT
# Git must not change line endings: every plugin is checked by its SHA-256.
git clone --quiet --config core.autocrlf=false --depth 1 --branch catalog \
  https://github.com/DavidHiFi/HaloCord-Discord-Phoenix.git "$catalog"
echo "Plugin catalogue $(git -C "$catalog" rev-parse HEAD)"

rm -rf payload
mkdir payload
cp target/release/phoenix.dll target/release/HaloCordPhoenix.exe payload/
python scripts/pack-plugins.py "$catalog" payload/plugins.pack
HCP_PAYLOAD_DIR="$PWD/payload" cargo build --locked --release -p halocord-setup
