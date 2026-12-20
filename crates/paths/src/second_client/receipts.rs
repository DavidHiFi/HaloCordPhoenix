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
   input:             File,
   len:               u64,
   record:            String,
   pub(super) legacy: bool,
}

impl Verified {
   pub(super) fn fingerprint(&self) -> &str {
      &self.record
   }

   pub(super) fn save_record(&self, to: &Path) -> Result<()> {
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

pub(super) fn verified(from: &Path, repo: Option<&str>) -> Result<Option<Verified>> {
   let _guard = crate::file_guard(from).map_err(|_| COPY)?.ok_or(COPY)?;
   let Some(receipt) = crate::file_guard(&plugin_receipt::path(from)).map_err(|_| COPY)? else {
      // Before receipts, the only portable evidence is an exact published
      // filename and checksum. A damaged receipt must not take this route.
      let file = from.file_name().and_then(|s| s.to_str()).ok_or(COPY)?;
      let repo = repo.unwrap_or(plugin_receipt::CATALOGUES[0]);
      let Some(mut package) = inspect(from, Some(repo))? else {
         return Ok(None);
      };
      let Some(digest) = package.record.lines().last() else {
         return Ok(None);
      };
      if !super::legacy_catalogue::matches(file, digest) {
         return Ok(None);
      }
      package.legacy = true;
      return Ok(Some(package));
   };
   let mut stored = Vec::new();
   receipt
      .take(513)
      .read_to_end(&mut stored)
      .map_err(|_| COPY)?;
   if stored.is_empty() || stored.len() > 512 {
      return Ok(None);
   }
   Ok(inspect(from, repo)?.filter(|verified| verified.record.as_bytes() == stored))
}

/// Inspect a file for an explicit local copy. The fingerprint is only used
/// to compare review and confirmation. It is never a catalogue receipt.
pub(super) fn local(from: &Path) -> Result<Verified> {
   let _guard = crate::file_guard(from).map_err(|_| COPY)?.ok_or(COPY)?;
   inspect(from, None)?.ok_or(COPY)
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
   }))
}
