#!/usr/bin/env python3
"""Read-only preflight for one HaloCord catalogue plugin."""

import argparse
import json
import os
from pathlib import Path, PureWindowsPath
import re
import stat
import sys
import tomllib


NAME = re.compile(r"hc-[a-z0-9]+(?:-[a-z0-9]+)*")
NUM = r"(?:0|[1-9][0-9]*)"
PRE = rf"(?:{NUM}|[0-9]*[a-zA-Z-][0-9a-zA-Z-]*)"
VERSION = re.compile(
    rf"{NUM}\.{NUM}\.{NUM}(?:-{PRE}(?:\.{PRE})*)?"
    r"(?:\+[0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*)?"
)
# The spellings accepted by the pinned Sunbird runtime, including legacy aliases.
PERMISSIONS = set("gateway rewrite gateway-send discord discord-read discord-write "
                  "http messages voice clipboard hooks native".split())
PLATFORM = re.compile(
    r"(?:desktop|mobile|(?:windows|linux|macos|android|ios)"
    r"(?:-(?:x86|arm|arm64|aarch64|armv7|i686|x86_64))?)"
)
TEXT_LIMIT = 2 * 1024 * 1024
WASM_LIMIT = 64 * 1024 * 1024
COMPONENT_HEADER = b"\0asm\r\0\x01\0"
MODULE_HEADER = b"\0asm\x01\0\0\0"


class CheckError(Exception):
    pass


def checked_stat(path):
    """Inspect local paths before opening files, including their parent directories."""
    path = Path(os.path.abspath(path))
    if os.name == "nt" and (path.drive.startswith("\\\\") or ":" in str(path)[2:]):
        raise CheckError("Use a local path without a device prefix or alternate data stream.")
    for part in (*reversed(path.parents), path):
        info = part.lstat()
        if stat.S_ISLNK(info.st_mode) or (
            getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
        ):
            raise CheckError(f"{str(part)!r} is a link or junction. Use the actual local path.")
    return info


def present(path):
    try:
        checked_stat(path)
    except FileNotFoundError:
        return False
    return True


def read_bytes(path, limit=TEXT_LIMIT, hint=""):
    try:
        info = checked_stat(path)
        if not stat.S_ISREG(info.st_mode):
            raise CheckError("Expected a regular file.")
        if info.st_size > limit:
            raise CheckError(f"File exceeds the {limit // (1024 * 1024)} MiB preflight limit.")
        with path.open("rb") as source:
            data = source.read(limit + 1)
        if len(data) > limit:
            raise CheckError(f"File exceeds the {limit // (1024 * 1024)} MiB preflight limit.")
    except FileNotFoundError as error:
        raise CheckError(f"{str(path)!r}: File is missing. {hint}".rstrip()) from error
    except CheckError as error:
        raise CheckError(f"{str(path)!r}: {error}") from error
    return data


def utf8(data, path):
    try:
        return data.decode("utf-8")
    except UnicodeDecodeError as error:
        raise CheckError(f"{str(path)!r}: Invalid UTF-8 at byte {error.start}. Save as UTF-8.") from error


def read_toml(path):
    text = utf8(read_bytes(path, hint=f"Add {path.name} to the plugin folder."), path)
    try:
        return tomllib.loads(text)
    except (ValueError, RecursionError) as error:
        # Some parser errors include input text. Report the location without echoing values.
        location = re.search(r"\(at (?:line \d+, column \d+|end of document)\)$", str(error))
        where = f" {location[0]}" if location else ""
        raise CheckError(f"{str(path)!r}: Invalid TOML{where}. Fix the manifest syntax.") from error


def table(data, key, path, parent=""):
    value = data.get(key)
    if not isinstance(value, dict):
        raise CheckError(f"{str(path)!r}: Add the [{parent}{key}] table.")
    return value


def validate_metadata(data, required, path, label):
    missing = [key for key in required if not isinstance(data.get(key), str) or not data[key].strip()]
    if missing:
        raise CheckError(f"{str(path)!r}: Add non-empty text for {', '.join(missing)} in {label}.")


def validate_version(version, path, label):
    if not isinstance(version, str) or len(version) > 128 or not VERSION.fullmatch(version):
        raise CheckError(f"{str(path)!r}: Set {label} to a semantic version such as 0.1.0.")


def validate_platforms(values, path, label):
    if not isinstance(values, list) or not values or any(
        not isinstance(item, str) or not PLATFORM.fullmatch(item) for item in values
    ):
        raise CheckError(
            f"{str(path)!r}: Use a platform such as windows, desktop or linux-x86_64 in {label}, "
            "or omit it to allow all platforms."
        )


def check_rust(folder, manifest_path):
    manifest = read_toml(manifest_path)
    package = table(manifest, "package", manifest_path)
    if package.get("name") != folder.name:
        raise CheckError(f"{str(manifest_path)!r}: Set [package] name to {folder.name!r}.")
    version = package.get("version")
    validate_version(version, manifest_path, "[package] version")
    lib = table(manifest, "lib", manifest_path)
    types = lib.get("crate-type")
    if not isinstance(types, list) or "cdylib" not in types or any(
        not isinstance(crate_type, str) for crate_type in types
    ):
        raise CheckError(f"{str(manifest_path)!r}: Add crate-type = [\"cdylib\"] to [lib].")
    relative = lib.get("path", "src/lib.rs")
    if not isinstance(relative, str) or not relative:
        raise CheckError(f"{str(manifest_path)!r}: Set [lib] path to a relative Rust source path.")
    source = Path(relative)
    if PureWindowsPath(relative).anchor or source.is_absolute() or ".." in source.parts or (
        re.search(r"[\\:\x00-\x1f]", relative) or source.suffix != ".rs"
    ):
        raise CheckError(f"{str(manifest_path)!r}: Keep [lib] path inside the plugin folder, using /.")
    entry = folder / source
    if not utf8(read_bytes(entry, hint="Add the library source or fix [lib] path."), entry).strip():
        raise CheckError(f"{str(entry)!r}: Add the Rust plugin library source.")
    metadata = table(package, "metadata", manifest_path, "package.")
    hcs = table(metadata, "hcs", manifest_path, "package.metadata.")
    validate_metadata(hcs, ("section", "blurb", "source", "developer"),
                      manifest_path, "[package.metadata.hcs]")
    return version


def check_script(path, source):
    tags = {}
    for number, line in enumerate(source.split("\n"), 1):
        line = line.strip()
        if not line:
            continue
        if not line.startswith("//"):
            break
        tag = line[2:].strip()
        if tag.startswith("@"):
            key, _, value = tag[1:].partition(" ")  # The runtime splits on a literal space.
            if key in tags:
                raise CheckError(f"{str(path)!r}:{number}: Keep only one line per header tag.")
            tags[key] = value.strip()
    else:
        raise CheckError(f"{str(path)!r}: Add JavaScript after the opening // header.")
    validate_metadata(tags, ("description", "version", "author"), path, "the opening // header")
    validate_version(tags["version"], path, "// @version")
    if "platform" in tags:
        validate_platforms([part.strip() for part in tags["platform"].split(",")], path, "// @platform")
    if "enabled" in tags and tags["enabled"] not in {"true", "false"}:
        raise CheckError(f"{str(path)!r}: Set // @enabled to true or false.")
    if set(tags.get("permissions", "").split()) - PERMISSIONS:
        raise CheckError(f"{str(path)!r}: Unknown // @permissions value. Use space-separated names "
                         f"from {', '.join(sorted(PERMISSIONS))}.")
    return tags["version"]


def read_u32(data, start, end):
    value = 0
    for shift in range(0, 35, 7):
        if start == end:
            raise CheckError("Truncated WebAssembly section length.")
        byte = data[start]
        start += 1
        if shift == 28 and byte > 0x0F:
            raise CheckError("Invalid WebAssembly section length.")
        value |= (byte & 0x7F) << shift
        if byte < 0x80:
            return value, start
    raise CheckError("Invalid WebAssembly section length.")


def wasm_manifests(data, start, end, header, depth=0):
    if depth > 32:
        raise CheckError("WebAssembly nesting exceeds the preflight limit.")
    if end - start < len(header) or data[start:start + len(header)] != header:
        raise CheckError("Expected a WebAssembly component from `cargo hcs build`.")
    start += len(header)
    while start < end:
        section = data[start]
        size, payload = read_u32(data, start + 1, end)
        start = payload + size
        if start > end:
            raise CheckError("A WebAssembly section runs past the end of its container.")
        if section > (11 if header == COMPONENT_HEADER else 13):
            raise CheckError("Unknown WebAssembly section ID.")
        if section == 0:
            size, name = read_u32(data, payload, start)
            body = name + size
            if body > start:
                raise CheckError("A WebAssembly custom section name runs past its section.")
            if size == len(b"sunbird:manifest") and data[name:body] == b"sunbird:manifest":
                if start - body > TEXT_LIMIT:
                    raise CheckError("The embedded sunbird:manifest exceeds the 2 MiB preflight limit.")
                yield data[body:start]
        elif header == COMPONENT_HEADER and section in {1, 4}:
            nested = MODULE_HEADER if section == 1 else COMPONENT_HEADER
            yield from wasm_manifests(data, payload, start, nested, depth + 1)


def unique_json_keys(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate JSON key")
        result[key] = value
    return result


def reject_json_constant(_value):
    raise ValueError("nonstandard JSON constant")


def check_wasm(path, data, version):
    try:
        manifests = wasm_manifests(data, 0, len(data), COMPONENT_HEADER)
        embedded = next(manifests, None)
        if embedded is None:
            raise CheckError("Missing sunbird:manifest. Use the SDK plugin macro and run `cargo hcs build`.")
        if next(manifests, None) is not None:
            raise CheckError("Multiple sunbird:manifest sections. Rebuild with one plugin entry point.")
    except CheckError as error:
        raise CheckError(f"{str(path)!r}: {error}") from error
    try:
        manifest = json.loads(embedded.decode("utf-8"), object_pairs_hook=unique_json_keys,
                              parse_constant=reject_json_constant)
    except (ValueError, RecursionError) as error:
        raise CheckError(f"{str(path)!r}: sunbird:manifest must be valid UTF-8 JSON with unique keys.") from error
    if not isinstance(manifest, dict):
        raise CheckError(f"{str(path)!r}: sunbird:manifest must be a JSON object. Rebuild with the SDK.")
    validate_metadata(manifest, ("description", "version", "author"), path, "sunbird:manifest")
    validate_version(manifest["version"], path, "sunbird:manifest version")
    if manifest["version"] != version:
        raise CheckError(f"{str(path)!r}: Embedded version {manifest['version']} differs from Cargo.toml "
                         f"({version}). Match the SDK plugin version and rebuild with `cargo hcs build`.")
    if "platform" in manifest:
        validate_platforms(manifest["platform"], path, "sunbird:manifest platform")
    for key in ("enabled", "unlisted"):
        if key in manifest and not isinstance(manifest[key], bool):
            raise CheckError(f"{str(path)!r}: sunbird:manifest {key} must be true or false.")


def check(folder, artifact):
    if not NAME.fullmatch(folder.name):
        raise CheckError("Use a plugin folder named hc-<lowercase-name>, such as hc-voice-count.")
    try:
        info = checked_stat(folder)
    except FileNotFoundError as error:
        raise CheckError(f"{str(folder)!r}: Plugin folder is missing. Check the path.") from error
    if not stat.S_ISDIR(info.st_mode):
        raise CheckError(f"{str(folder)!r}: Pass the plugin folder, such as plugins/{folder.name}.")

    cargo = folder / "Cargo.toml"
    script = folder / f"{folder.name}.js"
    has_cargo, has_script = present(cargo), present(script)
    if has_cargo and has_script:
        raise CheckError(f"{str(folder)!r}: Choose one plugin format. Found Cargo.toml and {script.name}.")
    if has_cargo:
        version = check_rust(folder, cargo)
        kind = "wasm"
    elif has_script:
        metadata = folder / "hcs.toml"
        hcs = table(read_toml(metadata), "hcs", metadata)
        validate_metadata(hcs, ("section", "blurb", "source", "developer"), metadata, "[hcs]")
        source = read_bytes(script)
        version = check_script(script, utf8(source, script))
        kind = "js"
    else:
        raise CheckError(f"{str(folder)!r}: Add Cargo.toml for Rust or {script.name} for JavaScript.")

    if artifact is not None:
        expected = f"{folder.name}.{kind}"
        if artifact.name != expected:
            raise CheckError(f"{str(artifact)!r}: Choose the build output named {expected}.")
        if kind == "wasm":
            hint = f"For trusted source, run `cargo hcs build {folder.name}`."
            check_wasm(artifact, read_bytes(artifact, WASM_LIMIT, hint), version)
        else:
            hint = f"Stage a fresh byte-for-byte copy of {script.name}."
            if read_bytes(artifact, hint=hint) != source:
                raise CheckError(f"{str(artifact)!r}: Staged script differs from {script.name}. {hint}")

    checked = "source and artifact" if artifact is not None else "source only"
    return f"PASS {folder.name} {version} ({kind}, {checked})"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path, help="plugin folder, for example plugins/hc-voice-count")
    parser.add_argument("--artifact", type=Path, help="optional packed .wasm or staged .js file")
    args = parser.parse_args()
    try:
        print(check(args.folder, args.artifact))
    except CheckError as error:
        print(f"ERROR {error}", file=sys.stderr)
        return 1
    except OSError as error:
        print(f"ERROR {str(error.filename)!r}: Cannot read the path. Check access and spelling.",
              file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
