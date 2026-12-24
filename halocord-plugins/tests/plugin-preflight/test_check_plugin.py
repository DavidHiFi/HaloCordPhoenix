import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest


ROOT = Path(__file__).resolve().parents[2]
CHECK = ROOT / "scripts" / "check-plugin.py"
COMPONENT = b"\x00asm\x0d\x00\x01\x00"
MODULE = b"\x00asm\x01\x00\x00\x00"
METADATA = 'section = "Chat"\nblurb = "Example plugin"\nsource = "HaloCord"\ndeveloper = "Test"\n'
BANNER = "// @description Example plugin\n// @version 0.1.0\n// @author Test\n"


def leb128(length):
    result = bytearray()
    while length >= 128:
        result.append((length & 127) | 128)
        length >>= 7
    result.append(length)
    return bytes(result)


def section(kind, payload):
    return bytes([kind]) + leb128(len(payload)) + payload


def custom(name, data):
    return section(0, leb128(len(name)) + name + data)


def component(manifest):
    return COMPONENT + section(1, MODULE + custom(b"sunbird:manifest", manifest))


class PluginPreflightTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory(prefix="hc-plugin-preflight-")
        self.addCleanup(temp.cleanup)
        self.scratch = Path(temp.name).resolve()
        self.plugin = self.scratch / "hc-example"
        self.plugin.mkdir()
        self.manifest = self.plugin / "Cargo.toml"
        self.script = self.plugin / "hc-example.js"
        self.wasm = self.scratch / "hc-example.wasm"

    def run_check(self, folder=None, artifact=None):
        arguments = [sys.executable, "-I", str(CHECK), str(folder or self.plugin)]
        if artifact is not None:
            arguments.extend(("--artifact", str(artifact)))
        return subprocess.run(arguments, cwd=self.scratch, capture_output=True, text=True,
                              encoding="utf-8", timeout=10,
                              creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))

    def passes(self, result, expected):
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(expected, result.stdout)
        self.assertEqual(result.stderr, "")

    def fails(self, result, expected):
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn(expected, result.stderr)
        self.assertNotIn("Traceback", result.stderr)
        self.assertEqual(result.stdout, "")

    def rust(self, library='crate-type = ["cdylib"]', version='"0.1.0"', metadata=METADATA):
        self.manifest.write_text(
            f'[package]\nname = "hc-example"\nversion = {version}\n'
            f'[lib]\n{library}\n[package.metadata.hcs]\n{metadata}', encoding="utf-8"
        )
        src = self.plugin / "src"
        src.mkdir(exist_ok=True)
        # This crate must never compile, even when checking a matching artifact.
        (src / "lib.rs").write_text('compile_error!("Do not run plugin source");\n', encoding="utf-8")
        (self.plugin / "build.rs").write_text('compile_error!("Do not run build scripts");\n', encoding="utf-8")

    def javascript(self, banner=BANNER):
        (self.plugin / "hcs.toml").write_text("[hcs]\n" + METADATA, encoding="utf-8")
        self.script.write_text(banner + 'throw new Error("Do not run plugin code");\n', encoding="utf-8")

    def test_real_rust_folder(self):
        self.passes(self.run_check(ROOT / "plugins" / "hc-abbreviation"), "wasm, source only")

    def test_real_script_and_matching_staged_copy(self):
        folder = ROOT / "plugins" / "hc-deck"
        artifact = self.scratch / "hc-deck.js"
        shutil.copyfile(folder / artifact.name, artifact)
        self.passes(self.run_check(folder, artifact), "js, source and artifact")
        with artifact.open("ab") as output:
            output.write(b"\n")
        self.fails(self.run_check(folder, artifact), "Staged script differs")

    def test_valid_rust_component_metadata_without_building(self):
        self.rust(version='"0.1.0-rc.1+local"')
        embedded = json.dumps({"description": "Example plugin, " + "x" * 160, "author": "Test",
                               "version": "0.1.0-rc.1+local", "platform": ["windows-arm64", "linux"],
                               "enabled": False}).encode()
        self.wasm.write_bytes(COMPONENT + section(4, component(embedded)))
        self.passes(self.run_check(artifact=self.wasm), "0.1.0-rc.1+local (wasm, source and artifact)")

    def test_missing_folder_and_wrong_layout(self):
        self.fails(self.run_check(self.scratch / "hc-missing"), "Plugin folder is missing")
        self.fails(self.run_check(self.scratch / "Example"), "Use a plugin folder named")
        self.fails(self.run_check(), "Add Cargo.toml for Rust or hc-example.js")

    def test_damaged_toml_and_wrong_package_name(self):
        self.manifest.write_text('[package\nname = "private-value"\n', encoding="utf-8")
        result = self.run_check()
        self.fails(result, "Invalid TOML (at line 1")
        self.assertNotIn("private-value", result.stderr)
        self.rust()
        source = self.manifest.read_text(encoding="utf-8")
        self.manifest.write_text(source.replace('name = "hc-example"', 'name = "other"'), encoding="utf-8")
        self.fails(self.run_check(), "Set [package] name to 'hc-example'")

    def test_cargo_fields_have_fixes(self):
        self.rust(version='"v0.1.0"')
        self.fails(self.run_check(), "Set [package] version to a semantic version")
        self.rust(library='crate-type = ["rlib"]')
        self.fails(self.run_check(), 'Add crate-type = ["cdylib"]')
        self.rust(metadata=METADATA.replace('developer = "Test"', 'developer = " "'))
        self.fails(self.run_check(), "Add non-empty text for developer")

    def test_library_entry_stays_inside_plugin(self):
        for path in ("../elsewhere.rs", "/tmp/elsewhere.rs", "C:/elsewhere.rs", "C:relative.rs"):
            with self.subTest(path=path):
                self.rust(library=f'crate-type = ["cdylib"]\npath = "{path}"')
                self.fails(self.run_check(), "Keep [lib] path inside the plugin folder")
        self.rust(library='crate-type = ["cdylib"]\npath = "src/other.rs"')
        self.fails(self.run_check(), "Add the library source or fix [lib] path")
        shutil.copyfile(self.plugin / "src" / "lib.rs", self.plugin / "src" / "other.rs")
        self.passes(self.run_check(), "wasm, source only")

    def test_conflicting_formats_and_missing_script_manifest(self):
        self.javascript()
        self.passes(self.run_check(), "js, source only")
        (self.plugin / "hcs.toml").unlink()
        self.fails(self.run_check(), "Add hcs.toml to the plugin folder")
        self.rust()
        self.fails(self.run_check(), "Choose one plugin format")

    def test_invalid_script_banner(self):
        for banner, expected in (
            ('"use strict";\n' + BANNER, "in the opening // header"),
            (BANNER + "// @version 0.2.0\n", "one line per header tag"),
            (BANNER + "// @platform windows,\n", "Use a platform"),
            (BANNER + "// @permissions discord-read, http\n", "Unknown // @permissions"),
            (BANNER + "// @enabled no\n", "Set // @enabled to true or false"),
            (BANNER.replace("@version ", "@version\t"), "in the opening // header"),
        ):
            with self.subTest(expected=expected):
                self.javascript(banner)
                self.fails(self.run_check(), expected)
        self.script.write_bytes(BANNER.encode() + b"\xff")
        self.fails(self.run_check(), "Invalid UTF-8")

    def test_artifact_name_and_missing_output(self):
        self.rust()
        self.fails(self.run_check(artifact=self.scratch / "other.wasm"), "named hc-example.wasm")
        self.fails(self.run_check(artifact=self.wasm), "`cargo hcs build hc-example`")

    def test_wrong_or_damaged_component(self):
        self.rust()
        valid = component(b'{"description":"Example","version":"0.1.0","author":"Test"}')
        for payload, expected in (
            (MODULE, "Expected a WebAssembly component"),
            (valid[:-1], "past the end of its container"),
            (valid + b"\x00\x80", "Truncated WebAssembly section length"),
            (COMPONENT + b"\x00\xff\xff\xff\xff\x10", "Invalid WebAssembly section length"),
            (COMPONENT + section(0, b"\x09bad"), "name runs past its section"),
            (COMPONENT + section(1, COMPONENT), "Expected a WebAssembly component"),
            (COMPONENT + section(12, b""), "Unknown WebAssembly section ID"),
            (COMPONENT + custom(b"other", b"sunbird:manifest"), "Missing sunbird:manifest"),
            (valid + valid[len(COMPONENT):], "Multiple sunbird:manifest sections"),
        ):
            with self.subTest(expected=expected):
                self.wasm.write_bytes(payload)
                self.fails(self.run_check(artifact=self.wasm), expected)

    def test_invalid_or_stale_embedded_manifest(self):
        self.rust()
        for embedded, expected in (
            (b'{"private-value"', "valid UTF-8 JSON"),
            (b'{"unlisted":NaN}', "valid UTF-8 JSON"),
            (b'{"version":"0.1.0","version":"0.2.0"}', "unique keys"),
            (b"[]", "must be a JSON object"),
            (b'{"description":"Example","version":"0.1.0"}', "non-empty text for author"),
            (b'{"description":"Example","version":"0.1.1","author":"Test"}', "differs from Cargo.toml"),
            (b'{"description":"Example","version":"0.1.0","author":"Test","platform":null}', "Use a platform"),
            (b'{"description":"Example","version":"0.1.0","author":"Test","enabled":"false"}',
             "enabled must be true or false"),
        ):
            with self.subTest(expected=expected):
                self.wasm.write_bytes(component(embedded))
                result = self.run_check(artifact=self.wasm)
                self.fails(result, expected)
                self.assertNotIn("private-value", result.stderr)

    def test_refuses_links_when_supported(self):
        self.rust()
        linked = self.scratch / "link"
        try:
            linked.symlink_to(self.plugin, target_is_directory=True)
        except (NotImplementedError, OSError) as error:
            self.skipTest(f"Symlinks unavailable: {error}")
        self.addCleanup(os.rmdir if os.name == "nt" else Path.unlink, linked)
        target = self.scratch / "hc-linked"
        target.mkdir()
        (linked / "hc-nested").mkdir()
        self.fails(self.run_check(linked / "hc-nested"), "link or junction")
        (target / "Cargo.toml").symlink_to(self.manifest)
        self.fails(self.run_check(target), "link or junction")

    def test_oversized_input_has_a_bounded_read(self):
        self.rust()
        with self.wasm.open("wb") as output:
            output.truncate(64 * 1024 * 1024 + 1)
        self.fails(self.run_check(artifact=self.wasm), "64 MiB preflight limit")


if __name__ == "__main__":
    unittest.main()
