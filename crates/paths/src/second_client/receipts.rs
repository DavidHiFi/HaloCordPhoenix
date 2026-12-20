//! Keep the verified file open while installing the peer's safe settings.
//! The read-only share prevents a writer or a rename between check and copy.
use std::{
   fs::File,
   io::{
      self,
      Read,
      Seek,
   },
   os::windows::fs::OpenOptionsExt,
   path::Path,
};

use super::{
   COPY,
   Result,
   appearance::replace,
};
use crate::plugin_receipt;

pub(super) struct Verified {
   input:                  File,
   len:                    u64,
   record:                 String,
   pub(super) legacy:      bool,
   pub(super) has_receipt: bool,
}

impl Verified {
   pub(super) fn fingerprint(&self) -> &str {
      &self.record
   }

   // The runtime can inspect the exact reviewed bytes without opening the
   // path a second time or running the plugin. Bound temporary memory to the
   // component size accepted by the local plugin loader.
   pub(super) fn local_default(
      &mut self,
      file: &str,
      inspect_default: fn(&str, &[u8]) -> Option<bool>,
   ) -> Result<bool> {
      const MAX_COMPONENT_BYTES: u64 = 32 << 20;
      if self.len > MAX_COMPONENT_BYTES {
         return Ok(false);
      }
      let mut bytes = Vec::new();
      self
         .input
         .by_ref()
         .take(self.len)
         .read_to_end(&mut bytes)
         .map_err(|_| COPY)?;
      self.input.rewind().map_err(|_| COPY)?;
      if bytes.len() as u64 != self.len {
         return Err(COPY);
      }
      Ok(inspect_default(file, &bytes).unwrap_or(false))
   }

   pub(super) fn save_record(&self, to: &Path) -> Result<()> {
      if !self.has_receipt {
         return Ok(());
      }
      let path = plugin_receipt::path(to);
      drop(crate::file_guard(&path).map_err(|_| COPY)?);
      replace(&path, self.record.as_bytes())
   }

   pub(super) fn write_to(&mut self, output: &mut File) -> io::Result<()> {
      if io::copy(&mut self.input, output)? != self.len {
         return Err(io::Error::other("package changed during copy"));
      }
      Ok(())
   }
}

/// Open and hash each candidate once. Catalogue and local import consume
/// opposite outcomes of the same check, with the source handle still held.
enum Package {
   Catalogue(Verified),
   Local(Verified),
}

/// Open any valid plugin package (catalogue-receipted or local/unreceipted),
/// keeping its `.catalogue` receipt only when the source has a valid one.
pub(super) fn open_any(from: &Path, repo: Option<&str>) -> Result<Option<Verified>> {
   if repo.is_some_and(|url| !plugin_receipt::CATALOGUES.contains(&url)) {
      let _guard = crate::file_guard(from).map_err(|_| COPY)?.ok_or(COPY)?;
      return inspect(from, None);
   }
   Ok(match classify(from, repo)? {
      Some(Package::Catalogue(mut file)) => {
         file.has_receipt = true;
         Some(file)
      },
      Some(Package::Local(mut file)) => {
         file.has_receipt = false;
         Some(file)
      },
      None => None,
   })
}

#[cfg(test)]
pub(super) fn verified(from: &Path, repo: Option<&str>) -> Result<Option<Verified>> {
   Ok(match classify(from, repo)? {
      Some(Package::Catalogue(mut file)) => {
         file.has_receipt = true;
         Some(file)
      },
      _ => None,
   })
}

/// A deliberately unbound file always needs an explicit review, even if
/// its bytes happen to match a release. Never mint a receipt from the review.
pub(super) fn local(from: &Path, repo: Option<&str>) -> Result<Option<Verified>> {
   Ok(match classify(from, repo)? {
      Some(Package::Local(file)) => Some(file),
      _ => None,
   })
}

fn classify(from: &Path, repo: Option<&str>) -> Result<Option<Package>> {
   let _guard = crate::file_guard(from).map_err(|_| COPY)?.ok_or(COPY)?;
   if repo == Some("") {
      return Ok(inspect(from, None)?.map(Package::Local));
   }
   let Some(receipt) = crate::file_guard(&plugin_receipt::path(from)).map_err(|_| COPY)? else {
      // Before receipts, the only portable evidence is an exact published
      // filename and checksum. A damaged receipt must not take this route.
      let file = from.file_name().and_then(|s| s.to_str()).ok_or(COPY)?;
      let repo = repo.unwrap_or(plugin_receipt::CATALOGUES[0]);
      let Some(mut package) = inspect(from, Some(repo))? else {
         return Ok(None);
      };
      if package
         .record
         .lines()
         .last()
         .is_some_and(|digest| super::legacy_catalogue::matches(file, digest))
      {
         package.legacy = true;
         return Ok(Some(Package::Catalogue(package)));
      }
      return Ok(Some(Package::Local(package)));
   };
   let mut stored = Vec::new();
   receipt
      .take(513)
      .read_to_end(&mut stored)
      .map_err(|_| COPY)?;
   Ok(inspect(from, repo)?.map(|package| {
      if stored.len() <= 512 && package.record.as_bytes() == stored {
         Package::Catalogue(package)
      } else {
         Package::Local(package)
      }
   }))
}

fn inspect(from: &Path, repo: Option<&str>) -> Result<Option<Verified>> {
   let mut input = File::options()
      .read(true)
      .share_mode(1) // FILE_SHARE_READ
      .open(from)
      .map_err(|_| COPY)?;
   let len = input.metadata().map_err(|_| COPY)?.len();
   let Some(record) = plugin_receipt::read_record(from, repo, &mut input).map_err(|_| COPY)? else {
      return Ok(None);
   };
   if len == 0 {
      return Ok(None);
   }
   input.rewind().map_err(|_| COPY)?;
   Ok(Some(Verified {
      input,
      len,
      record,
      legacy: false,
      has_receipt: false,
   }))
}
