//! Identify later edits to an installed catalogue package.
//!
//! This local record cannot authenticate a package independently of the
//! installer. The caller also checks that the source catalogue remains enabled.
use std::{
   fmt::Write as _,
   path::{
      Path,
      PathBuf,
   },
};

use sha2::{
   Digest,
   Sha256,
};

pub(crate) const CATALOGUES: [&str; 2] = [
   "https://raw.githubusercontent.com/DavidHiFi/HaloCord-Discord-Phoenix/catalog/index.json",
   "https://raw.githubusercontent.com/DavidHiFi/HaloCord-Sunbird/catalog/index.json",
];

/// Sidecars are ignored by both engines, which only load .wasm and .js files.
#[must_use]
pub fn path(package: &Path) -> PathBuf {
   package.with_added_extension("catalogue")
}

/// Only the built-in catalogue and the two public `HaloCord` URLs have records.
/// Never carry private URLs, local paths or credentials into a peer profile.
#[must_use]
pub fn record(package: &Path, repo: Option<&str>, bytes: &[u8]) -> Option<String> {
   format_record(package, repo, Sha256::digest(bytes).into())
}

pub(crate) fn read_record(
   package: &Path,
   repo: Option<&str>,
   mut reader: impl std::io::Read,
) -> std::io::Result<Option<String>> {
   let mut digest = Sha256::new();
   let mut buffer = [0u8; 16384];
   loop {
      let read = reader.read(&mut buffer)?;
      if read == 0 {
         break;
      }
      digest.update(&buffer[..read]);
   }
   Ok(format_record(package, repo, digest.finalize().into()))
}

fn format_record(package: &Path, repo: Option<&str>, digest: [u8; 32]) -> Option<String> {
   if repo.is_some_and(|url| !CATALOGUES.contains(&url)) {
      return None;
   }
   let file = package.file_name()?.to_str()?;
   let source = repo.unwrap_or("site");
   let mut receipt = format!("v1\n{file}\n{source}\n");
   for byte in digest {
      write!(receipt, "{byte:02x}").ok()?;
   }
   receipt.push('\n');
   Some(receipt)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn catalogue_file_and_bytes_must_all_match() {
      let file = Path::new("example.js");
      let approved = Some(CATALOGUES[0]);
      let receipt = record(file, approved, b"abc").unwrap();
      assert_eq!(
         receipt,
         format!(
            concat!(
               "v1\nexample.js\n{}\n",
               "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n"
            ),
            CATALOGUES[0],
         )
      );
      for (package, repo, bytes) in [
         (file, None, b"abc"),
         (file, Some(CATALOGUES[1]), b"abc"),
         (file, approved, b"abd"),
         (Path::new("other.js"), approved, b"abc"),
         (Path::new("example.wasm"), approved, b"abc"),
      ] {
         assert_ne!(record(package, repo, bytes).unwrap(), receipt);
      }
      assert!(record(file, Some("https://example.invalid"), b"abc").is_none());
   }
}
