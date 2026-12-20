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
   input:  File,
   len:    u64,
   record: String,
}

impl Verified {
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
      return Ok(None);
   };
   let mut stored = Vec::new();
   receipt
      .take(513)
      .read_to_end(&mut stored)
      .map_err(|_| COPY)?;
   if stored.is_empty() || stored.len() > 512 {
      return Ok(None);
   }
   let mut input = File::options()
      .read(true)
      .share_mode(1) // FILE_SHARE_READ
      .open(from)
      .map_err(|_| COPY)?;
   let len = input.metadata().map_err(|_| COPY)?.len();
   let Some(record) = plugin_receipt::read_record(from, repo, &mut input).map_err(|_| COPY)? else {
      return Ok(None);
   };
   if len == 0 || record.as_bytes() != stored {
      return Ok(None);
   }
   input.rewind().map_err(|_| COPY)?;
   Ok(Some(Verified { input, len, record }))
}
