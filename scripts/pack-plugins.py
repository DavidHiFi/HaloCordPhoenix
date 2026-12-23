#!/usr/bin/env python3
"""Pack every published HaloCord plugin into one file for Setup.

    python scripts/pack-plugins.py <catalog folder> <plugins.pack>

The catalog folder is a checkout of the plugin repository's `catalog` branch:
`index.json` beside the plugins it lists. `crates/runtime/src/shipped.rs` reads
the result. Layout, with little-endian 32-bit numbers:

    HCPACK1\\n, plugin count, index length, index.json,
    then each plugin in index order as its length and bytes
"""

import hashlib
import json
import re
import struct
import sys
from pathlib import Path

NAME = re.compile(r"[a-z0-9][a-z0-9-]{0,63}")


def pack(catalog: Path) -> tuple[bytes, int]:
    index = (catalog / "index.json").read_bytes()
    entries = json.loads(index)
    if isinstance(entries, dict):
        entries = entries["plugins"]
    if not entries:
        raise SystemExit("The catalog lists no plugins.")

    parts = [b"HCPACK1\n", struct.pack("<II", len(entries), len(index)), index]
    seen = set()
    root = catalog.resolve()
    for entry in entries:
        name = entry["name"]
        if not NAME.fullmatch(name) or name in seen:
            raise SystemExit(f"Bad or repeated plugin name: {name!r}")
        seen.add(name)
        path = (root / entry["url"]).resolve()
        if root not in path.parents:
            raise SystemExit(f"{name} is outside the catalog: {entry['url']}")
        plugin = path.read_bytes()
        if entry.get("format") == "wasm" and not plugin.startswith(b"\0asm"):
            raise SystemExit(f"{name} is not a WebAssembly plugin.")
        if hashlib.sha256(plugin).hexdigest() != entry["sha256"].lower():
            raise SystemExit(f"{name} does not match its SHA-256.")
        parts += [struct.pack("<I", len(plugin)), plugin]
    return b"".join(parts), len(entries)


def main() -> None:
    if len(sys.argv) != 3:
        raise SystemExit(__doc__)
    data, count = pack(Path(sys.argv[1]))
    Path(sys.argv[2]).write_bytes(data)
    print(f"Packed {count} plugins, {len(data):,} bytes.")


if __name__ == "__main__":
    main()
