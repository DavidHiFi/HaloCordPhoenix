//! Generate the peer-copy receipt from the same bytes the installer checked.
//!
//! Losing a receipt must only make a plugin ineligible for "Add missing".
use std::{
   fs,
   io,
   path::Path,
};

use halocord_paths::plugin_receipt::{
   path,
   record,
};

pub(super) struct Receipt {
   file:     String,
   contents: Option<String>,
}

impl Receipt {
   fn new(name: &str, bytes: &[u8], site: bool, repo: Option<&str>) -> Self {
      let ext = if bytes.starts_with(crate::WASM_MAGIC) {
         "wasm"
      } else {
         "js"
      };
      let file = format!("{name}.{ext}");
      let contents = if site || repo.is_some() {
         record(Path::new(&file), repo, bytes)
      } else {
         None
      };
      Self { file, contents }
   }

   pub(super) fn install(name: &str, bytes: &[u8], origin: &str, repo: Option<&str>) -> Self {
      let ext = if bytes.starts_with(crate::WASM_MAGIC) {
         "wasm"
      } else {
         "js"
      };
      let site =
         repo.is_none() && origin == format!("{}plugins/{name}.{ext}", crate::update::assets());
      Self::new(name, bytes, site, repo)
   }

   pub(super) fn site(name: &str, bytes: &[u8]) -> Self {
      Self::new(name, bytes, true, None)
   }

   pub(super) fn update(name: &str, bytes: &[u8], update: &crate::update::Update) -> Self {
      let Some(origin) = update.origins.get(name) else {
         return Self::new(name, bytes, update.plugin_crcs.contains_key(name), None);
      };
      Self::new(name, bytes, false, Some(&origin.index))
   }

   pub(super) fn publish(self) {
      if let Some(state) = crate::state() {
         self.save(&state.plugins_dir());
      }
   }

   pub(super) fn save(self, dir: &Path) {
      let file = dir.join(self.file);
      if let Some(contents) = self.contents {
         if let Err(error) = crate::atomic_file::replace(&path(&file), contents.as_bytes()) {
            forget(&file);
            log::warn!("Could not record the plugin for profile copy: {error}");
         }
      } else {
         forget(&file);
      }
   }
}

/// Upgrade old installations only when the configured catalogue identifies
/// the exact bytes on disk. A matching CRC or file name is insufficient.
pub(super) fn backfill(name: &str, repo: Option<&str>, expected: &str) {
   if !crate::repos::plugin_name(name) || expected.len() != 64 {
      return;
   }
   let Some(state) = crate::state() else { return };
   let dir = state.plugins_dir();
   let ext = if crate::runs_wasm(name) { "wasm" } else { "js" };
   let file = dir.join(format!("{name}.{ext}"));
   let sidecar = path(&file);
   if let Ok(old) = fs::read_to_string(&sidecar)
      && old.lines().nth(2) == Some(repo.unwrap_or("site"))
      && old.lines().nth(3) == Some(expected)
   {
      return;
   }
   if crate::is_user_plugin(name) || !crate::repos::still_bound(name, repo) {
      return;
   }
   if let Some(receipt) = checked_file(&file, name, repo, expected) {
      receipt.save(&dir);
   }
}

fn checked_file(file: &Path, name: &str, repo: Option<&str>, expected: &str) -> Option<Receipt> {
   if !fs::symlink_metadata(file).ok()?.is_file() {
      return None;
   }
   let bytes = fs::read(file).ok()?;
   if bytes.is_empty() || crate::repos::sha256(&bytes) != expected {
      return None;
   }
   let receipt = Receipt::new(name, &bytes, repo.is_none(), repo);
   (receipt.contents.is_some() && file.file_name()?.to_str()? == receipt.file).then_some(receipt)
}

pub(super) fn forget(file: &Path) {
   if let Err(err) = fs::remove_file(path(file))
      && err.kind() != io::ErrorKind::NotFound
   {
      log::warn!("Could not remove the plugin's profile copy record: {err}");
   }
}

pub(super) fn adopt(from: &Path, to: &Path) {
   if let Err(err) = fs::rename(path(from), path(to)) {
      forget(to);
      if err.kind() != io::ErrorKind::NotFound {
         log::warn!("Could not adopt a staged plugin's profile copy record: {err}");
      }
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn old_catalogue_install_requires_a_matching_file_type_and_digest() {
      let root = std::env::temp_dir().join(format!("hc-receipt-{}", std::process::id()));
      fs::create_dir(&root).unwrap();
      for (ext, bytes) in [
         ("wasm", crate::WASM_MAGIC),
         ("js", b"// installed".as_slice()),
      ] {
         let file = root.join(format!("example.{ext}"));
         let hash = crate::repos::sha256(bytes);
         fs::write(&file, bytes).unwrap();
         let receipt = checked_file(&file, "example", None, &hash).unwrap();
         assert_eq!(receipt.contents, record(&file, None, bytes));
         assert!(checked_file(&file, "example", Some("https://private.invalid"), &hash).is_none());
         assert!(checked_file(&file, "another", None, &hash).is_none());
         fs::write(&file, b"local edit").unwrap();
         assert!(checked_file(&file, "example", None, &hash).is_none());
         fs::remove_file(file).unwrap();
      }
      fs::remove_dir(root).unwrap();
   }

   #[test]
   fn local_sources_and_private_repositories_leave_no_shareable_record() {
      let site = Receipt::site("example", b"abc");
      assert!(site.contents.is_some());
      assert!(
         Receipt::install("example", b"abc", "example.js", None)
            .contents
            .is_none()
      );
      assert!(
         Receipt::install(
            "example",
            b"abc",
            "https://example.invalid/example.js",
            Some("https://example.invalid/index.json")
         )
         .contents
         .is_none()
      );
   }
}
