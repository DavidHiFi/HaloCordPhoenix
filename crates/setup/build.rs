#[path = "../loader/winres.rs"] mod winres;

use std::{
   env,
   fs,
   path::PathBuf,
};

/// Per-user, so it never asks for admin rights. Common Controls 6 and
/// per-monitor DPI keep the window sharp.
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#;

/// The payload: `HCP_PAYLOAD_DIR` holds the release `HaloCordPhoenix.exe`,
/// `phoenix.dll` and `plugins.pack` (from `scripts/pack-plugins.py`), and `SUNBIRD_VERSION` (what the loader was built with)
/// becomes `version.txt`. Without it the files are empty, so `cargo test`
/// and `cargo clippy` work, and the built Setup refuses to install.
fn main() {
   winres::embed(
      winres::Kind::App,
      "HaloCordPhoenix-Setup.exe",
      "HaloCord Setup",
      Some(MANIFEST),
   );
   println!("cargo:rerun-if-env-changed=HCP_PAYLOAD_DIR");
   println!("cargo:rerun-if-env-changed=SUNBIRD_VERSION");
   let out = PathBuf::from(env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
   let payload = env::var_os("HCP_PAYLOAD_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from);
   for name in ["HaloCordPhoenix.exe", "phoenix.dll", "plugins.pack"] {
      let bytes = match &payload {
         Some(dir) => {
            let path = dir.join(name);
            println!("cargo:rerun-if-changed={}", path.display());
            fs::read(&path).unwrap_or_else(|err| panic!("reading {}: {err}", path.display()))
         },
         None => Vec::new(),
      };
      fs::write(out.join(name), bytes).expect("writing the payload");
   }
   let version = env::var("SUNBIRD_VERSION").unwrap_or_default();
   fs::write(out.join("version.txt"), version.trim()).expect("writing version.txt");
}
