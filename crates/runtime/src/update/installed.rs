//! Keep an update tied to the exact installed file the user was offered.
//! A staged update also crosses a process boundary, so re-read its source
//! and check both files before the next runtime adopts it.

use std::{
   fs,
   io::{
      self,
      ErrorKind,
      Read,
   },
   path::{
      Path,
      PathBuf,
   },
};

use serde::{
   Deserialize,
   Serialize,
};
use sha2::{
   Digest,
   Sha256,
};

use crate::{
   atomic_file,
   repos,
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Installed {
   wasm: bool,
   hash: String,
}

impl Installed {
   #[cfg(test)]
   pub(super) fn example(wasm: bool, bytes: &[u8]) -> Self {
      Self {
         wasm,
         hash: repos::sha256(bytes),
      }
   }

   pub(super) fn running(name: &str) -> Option<Self> {
      Some(Self {
         wasm: crate::runs_wasm(name),
         hash: crate::code_sha256(name)?,
      })
   }

   pub(super) fn matches(&self, plugins: &Path, name: &str) -> io::Result<bool> {
      if !repos::plugin_name(name) {
         return Ok(false);
      }
      let (ext, other) = if self.wasm {
         ("wasm", "js")
      } else {
         ("js", "wasm")
      };
      if !missing(&plugins.join(format!("{name}.{other}")))? {
         return Ok(false);
      }
      let current = fingerprint(&plugins.join(format!("{name}.{ext}")))?;
      Ok(current.as_ref() == Some(&self.hash))
   }
}

fn missing(file: &Path) -> io::Result<bool> {
   match fs::symlink_metadata(file) {
      Ok(_) => Ok(false),
      Err(error) if error.kind() == ErrorKind::NotFound => Ok(true),
      Err(error) => Err(error),
   }
}

fn fingerprint(path: &Path) -> io::Result<Option<String>> {
   match fs::symlink_metadata(path) {
      Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
      Err(error) => return Err(error),
      Ok(meta) if !meta.is_file() => {
         return Err(io::Error::other("expected a regular plugin file"));
      },
      Ok(_) => {},
   }
   let mut file = fs::File::open(path)?;
   let mut digest = Sha256::new();
   let mut chunk = [0u8; 8192];
   loop {
      let n = file.read(&mut chunk)?;
      if n == 0 {
         break;
      }
      digest.update(&chunk[..n]);
   }
   Ok(Some(crate::hex(&digest.finalize())))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pending {
   filename:  String,
   installed: Installed,
   source:    Option<String>,
   candidate: String,
}

pub(super) fn sidecar(file: &Path) -> PathBuf {
   let mut path = file.as_os_str().to_owned();
   path.push(".update");
   path.into()
}

pub(super) fn remember(
   file: &Path,
   bytes: &[u8],
   installed: &Installed,
   source: Option<&str>,
) -> io::Result<()> {
   let filename = file
      .file_name()
      .and_then(|v| v.to_str())
      .ok_or(ErrorKind::InvalidInput)?;
   let pending = Pending {
      filename:  filename.to_owned(),
      installed: installed.clone(),
      source:    source.map(str::to_owned),
      candidate: repos::sha256(bytes),
   };
   let json = serde_json::to_vec(&pending)?;
   atomic_file::replace(&sidecar(file), &json)
}

// Returning false discards a superseded download. Transient I/O errors leave
// the pending file in place to retry after restart.
pub(super) fn eligible(
   file: &Path,
   plugins: &Path,
   trust: &repos::DiskSources,
) -> io::Result<bool> {
   let Some(name) = file
      .file_stem()
      .and_then(|v| v.to_str())
      .filter(|v| repos::plugin_name(v))
   else {
      return Ok(false);
   };
   let record = sidecar(file);
   match fs::symlink_metadata(&record) {
      Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
      Err(error) => return Err(error),
      Ok(meta) if !meta.is_file() || meta.len() > 64 * 1024 => return Ok(false),
      Ok(_) => {},
   }
   let Ok(expected) = serde_json::from_slice::<Pending>(&fs::read(record)?) else {
      return Ok(false);
   };
   if file.file_name().and_then(|v| v.to_str()) != Some(&expected.filename)
      || !trust.allows(name, expected.source.as_deref())
      || !expected.installed.matches(plugins, name)?
   {
      return Ok(false);
   }
   Ok(fingerprint(file)?.as_ref() == Some(&expected.candidate))
}
