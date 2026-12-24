"""Offline checks for preparing a candidate, without contacting Discord."""
from copy import deepcopy
from pathlib import Path
import runpy
import unittest

check = runpy.run_path(str(Path(__file__).resolve().parents[2] / "scripts/check-windows.py"))
package = check["package"]
prepare = check["prepare"]
key = check["KEY"]


def manifest(build=10, channel="stable"):
    return {
        "host_version": [2, 0, build],
        "url": (f"https://{channel}.dl2.discordapp.net/distro/phoenix/"
                f"{channel}/win/x64/2.0.{build}/full.distro"),
        "package_sha256": "a" * 64,
    }


class TestUpdate(unittest.TestCase):
    def setUp(self):
        self.new = package(manifest(), "stable")
        self.old = dict(package(manifest(9, "development"), "development"), size=15)
        self.pins = {"distros": {key: dict(self.old, previous={}), "linux": {"keep": True}}}
        self.pins["desktop"] = {"windows": self.old["version"], "linux": "1.2.3"}
        self.original = deepcopy(self.pins)

    def test_refuse_inconsistent_source(self):
        self.pins["desktop"]["windows"] = "2.0.8"
        before = deepcopy(self.pins)
        with self.assertRaises(ValueError):
            prepare(self.pins, self.new, 16)
        self.assertEqual(self.pins, before)

    def test_channel_and_address(self):
        for spoof in [manifest(channel="development"), dict(manifest(), url=manifest()["url"]+"?x"),
                      manifest(channel="untrusted"), dict(manifest(), package_sha256="a"*63),
                      dict(manifest(), url=manifest()["url"].replace("https:", "http:"))]:
            with self.assertRaises(ValueError):
                package(spoof, "stable")

    def test_host_version(self):
        for version in ([True, 1, 0], [2, 0, -1], [1, 2], [1, 2, 2**32], "2.0.10"):
            with self.assertRaises(ValueError):
                package(dict(manifest(), host_version=version), "stable")

    def test_reject_downgrade(self):
        with self.assertRaises(ValueError):
            prepare(self.pins, package(manifest(8), "stable"), 20)
        self.assertEqual(self.pins, self.original)

    def test_bounds(self):
        for size in (0, -1, check["LIMIT"] + 1):
            with self.assertRaises(ValueError):
                prepare(self.pins, self.new, size)
        self.assertEqual(self.pins, self.original)

    def test_increment_and_replay(self):
        self.assertTrue(prepare(self.pins, self.new, 16))
        self.assertEqual(self.pins["distros"][key], dict(self.new, size=16, previous=self.old))
        self.assertEqual(self.pins["distros"]["linux"], {"keep": True})
        self.assertEqual(self.pins["desktop"], {"windows": "2.0.10", "linux": "1.2.3"})
        frozen = deepcopy(self.pins)
        self.assertFalse(prepare(self.pins, self.new, 16))
        for new, size in [(self.new, 15), (dict(self.new, sha256="b"*64), 16),
                          (package(manifest(channel="development"), "development"), 16)]:
            with self.assertRaises(ValueError):
                prepare(self.pins, new, size)
        self.assertEqual(self.pins, frozen)


if __name__ == "__main__":
    unittest.main()
