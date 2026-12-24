// Run only local SDK tests. A call into Discord is a test failure, never a mock success.
"use strict";
const fs = require("node:fs");
const { WASI } = require("node:wasi");
const [path, ...args] = process.argv.slice(2);
if (!path) throw new Error("Expected the path of a WASI test module.");
const wasi = new WASI({
  version: "preview1",
  args: [path, "--test-threads=1", ...args],
  env: {},
  preopens: {},
  returnOnExit: true,
});
const mod = new WebAssembly.Module(fs.readFileSync(path));
const imports = Object.assign(Object.create(null), wasi.getImportObject());
for (const { module, name, kind } of WebAssembly.Module.imports(mod)) {
  if (module === "wasi_snapshot_preview1") continue;
  // Async component exports also import task-return intrinsics. Resolve
  // their names at link time, but never simulate a successful host call.
  const sdk = module.replace(/^\[export\]/, "");
  if (kind !== "function" || (sdk !== "$root" && !sdk.startsWith("sunbird:plugin/"))) {
    throw new Error(`Unexpected ${kind} import ${module}.${name}`);
  }
  imports[module] ??= Object.create(null);
  imports[module][name] = () => { throw new Error(`Test called the live host at ${module}.${name}`); };
}
const instance = new WebAssembly.Instance(mod, imports);
process.exitCode = wasi.start(instance);
