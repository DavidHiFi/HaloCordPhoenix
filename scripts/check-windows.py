"""Prepare a disposable Windows x64 compatibility run. Never modify a live install."""
import argparse
import json
from pathlib import Path
import re
from urllib.request import Request, urlopen

KEY = "windows-x86_64"
ENDPOINT = "https://discord.com/api/updates/distributions/phoenix/manifests/latest"
LIMIT = 512 * 1024 * 1024


def package(full, channel):
    parts = full["host_version"]
    if not isinstance(parts, list) or len(parts) != 3 or any(
        type(n) is not int or not 0 <= n <= 4294967295 for n in parts
    ):
        raise ValueError("Invalid Discord version")
    version = ".".join(map(str, parts))
    url = f"https://{channel}.dl2.discordapp.net/distro/phoenix/{channel}/win/x64/{version}/full.distro"
    if full["url"] != url or not re.fullmatch("[0-9a-f]{64}", full["package_sha256"]):
        raise ValueError("Unexpected Discord package address or digest")
    return {"version": version, "url": url, "sha256": full["package_sha256"]}


def prepare(pins, new, size):
    old = pins["distros"][KEY]
    desktop = pins["desktop"]
    if desktop.get("windows") != old["version"]:
        raise ValueError("Setup and the legacy Windows version disagree in the source manifest")
    if not 0 < size <= LIMIT:
        raise ValueError("Unreasonable Discord package size")
    new = {**new, "size": size}
    previous = {k: old[k] for k in new}
    if new["version"] == old["version"]:
        if previous != new:
            raise ValueError("The published package changed without a new version")
        return False
    if tuple(map(int, new["version"].split("."))) < tuple(map(int, old["version"].split("."))):
        raise ValueError("The latest package would be a downgrade")
    # Only for this disposable x64 run. Other architectures keep their own
    # package records and must pass separately before any release.
    desktop["windows"] = new["version"]
    pins["distros"][KEY] = {**new, "previous": previous}
    return True


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("--channel", choices=["stable", "development"], default="stable")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    headers = {"User-Agent": "HaloCord/1.0 (+https://github.com/DavidHiFi/HaloCordPhoenix)"}
    endpoint = f"{ENDPOINT}?channel={args.channel}&platform=win&arch=x64"
    with urlopen(Request(endpoint, headers=headers), timeout=30) as r:
        new = package(json.loads(r.read(4_194_304))["full"], args.channel)
    with urlopen(Request(new["url"], method="HEAD", headers=headers), timeout=30) as r:
        if r.url != new["url"]:
            raise ValueError("Unexpected package redirect")
        size = int(r.headers["Content-Length"])
    pins = json.loads(args.source.read_text(encoding="utf-8"))
    old = pins["distros"][KEY]["version"]
    changed = prepare(pins, new, size)
    print(f"Windows x64 {args.channel} | installed target {old} | offered {new['version']} | changed {changed}")
    # Write a candidate in a separate file. The runner installs it only into its disposable tree.
    with args.output.open("x", encoding="utf-8", newline="\n") as out:
        json.dump(pins, out, indent=2, ensure_ascii=False)
        out.write("\n")


if __name__ == "__main__":
    main()
