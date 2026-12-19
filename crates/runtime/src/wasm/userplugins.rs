use std::{
   collections::{
      BTreeMap,
      BTreeSet,
   },
   fs::{
      self,
      Metadata,
      OpenOptions,
   },
   io::{
      self,
      Read,
   },
   path::{
      Path,
      PathBuf,
   },
};

const MAX_COMPONENT_BYTES: u64 = 32 << 20;

/// A folder's own name identifies its component, with either that name or
/// `index.wasm` as the entry point. Ambiguous names are left out.
pub(super) fn discover(
   root: &Path,
   reserved: &BTreeSet<String>,
) -> io::Result<Vec<(String, PathBuf)>> {
   if !plain(&fs::symlink_metadata(root)?, Metadata::is_dir) {
      return Err(io::Error::other("expected a directory without links"));
   }
   let mut candidates = BTreeMap::new();
   let mut add = |name: &str, path: &Path| {
      let key = name.to_ascii_lowercase();
      if reserved.contains(&key) {
         return;
      }
      candidates
         .entry(key)
         .and_modify(|entry| *entry = None)
         .or_insert_with(|| Some((name.to_owned(), path.to_owned())));
   };
   for entry in fs::read_dir(root)?.filter_map(Result::ok) {
      let path = entry.path();
      let Ok(metadata) = fs::symlink_metadata(&path) else {
         continue;
      };
      if plain(&metadata, Metadata::is_file) {
         if let Some(name) = stem(&path).filter(|name| valid_name(name)) {
            add(name, &path);
         }
      } else if plain(&metadata, Metadata::is_dir)
         && let Some(name) = path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| valid_name(name))
         && let Ok(files) = fs::read_dir(&path)
      {
         for file in files.filter_map(Result::ok).map(|entry| entry.path()) {
            if stem(&file).is_some_and(|entry| {
               entry.eq_ignore_ascii_case(name) || entry.eq_ignore_ascii_case("index")
            }) && fs::symlink_metadata(&file).is_ok_and(|meta| plain(&meta, Metadata::is_file))
            {
               add(name, &file);
            }
         }
      }
   }
   Ok(candidates.into_values().flatten().collect())
}

pub(super) fn read(root: &Path, file: &Path) -> io::Result<Vec<u8>> {
   let parent = file
      .parent()
      .ok_or_else(|| io::Error::other("missing plugin folder"))?;
   // Hold the directories against renames while opening the component.
   #[cfg(windows)]
   let (_root, _parent) = (open_directory(root)?, open_directory(parent)?);
   if !plain(&fs::symlink_metadata(root)?, Metadata::is_dir)
      || !plain(&fs::symlink_metadata(parent)?, Metadata::is_dir)
      || !plain(&fs::symlink_metadata(file)?, Metadata::is_file)
      || !file.canonicalize()?.starts_with(root.canonicalize()?)
   {
      return Err(io::Error::other(
         "expected a regular file inside userplugins",
      ));
   }
   let mut options = OpenOptions::new();
   options.read(true);
   #[cfg(windows)]
   {
      use std::os::windows::fs::OpenOptionsExt;
      const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
      options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
   }
   let file = options.open(file)?;
   let metadata = file.metadata()?;
   if !plain(&metadata, Metadata::is_file) {
      return Err(io::Error::other("expected a regular plugin file"));
   }
   if metadata.len() > MAX_COMPONENT_BYTES {
      return Err(io::Error::other("plugin exceeds 32 MiB"));
   }
   let mut bytes = Vec::new();
   file.take(MAX_COMPONENT_BYTES + 1).read_to_end(&mut bytes)?;
   if bytes.len() as u64 > MAX_COMPONENT_BYTES {
      return Err(io::Error::other("plugin exceeds 32 MiB"));
   }
   Ok(bytes)
}

#[cfg(windows)]
fn open_directory(path: &Path) -> io::Result<fs::File> {
   use std::os::windows::fs::OpenOptionsExt;
   const FILE_SHARE_READ_WRITE: u32 = 0x0003;
   const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
   const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
   let dir = OpenOptions::new()
      .read(true)
      .share_mode(FILE_SHARE_READ_WRITE)
      .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
      .open(path)?;
   if !plain(&dir.metadata()?, Metadata::is_dir) {
      return Err(io::Error::other(
         "expected a plugin directory without links",
      ));
   }
   Ok(dir)
}

fn stem(path: &Path) -> Option<&str> {
   path
      .extension()
      .is_some_and(|ext| ext.eq_ignore_ascii_case("wasm"))
      .then(|| path.file_stem()?.to_str())
      .flatten()
}

fn valid_name(name: &str) -> bool {
   let upper = name.to_ascii_uppercase();
   let device_number = upper
      .strip_prefix("COM")
      .or_else(|| upper.strip_prefix("LPT"));
   !name.is_empty()
      && name
         .bytes()
         .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
      && !matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
      && !device_number.is_some_and(|number| matches!(number.as_bytes(), [b'0'..=b'9']))
}

fn plain(metadata: &Metadata, kind: fn(&Metadata) -> bool) -> bool {
   #[cfg(windows)]
   {
      use std::os::windows::fs::MetadataExt;
      const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
      if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
         return false;
      }
   }
   kind(metadata) && !metadata.file_type().is_symlink()
}

#[cfg(test)]
mod tests {
   use super::*;

   struct Fixture(PathBuf);

   impl Fixture {
      fn new(test: &str) -> Self {
         let mut at = std::env::temp_dir();
         at.push(format!(
            "halocord-userplugins-{}-{test}",
            std::process::id()
         ));
         fs::create_dir(&at).unwrap();
         Self(at)
      }

      fn put(&self, path: &str, bytes: &[u8]) -> PathBuf {
         let path = self.0.join(path);
         fs::create_dir_all(path.parent().unwrap()).unwrap();
         fs::write(&path, bytes).unwrap();
         path
      }
   }

   impl Drop for Fixture {
      fn drop(&mut self) {
         fs::remove_dir_all(&self.0).unwrap();
      }
   }

   #[test]
   fn local_entries_are_named_and_conflicts_are_skipped() {
      let fixture = Fixture::new("entries");
      let flat = fixture.put("Flat.WASM", b"flat");
      let folder = fixture.put("Folder/index.wasm", b"folder");
      let named = fixture.put("Named/Named.wasm", b"named");
      fixture.put("Managed.wasm", b"managed clash");
      fixture.put("Clash.wasm", b"duplicate");
      fixture.put("clash/index.wasm", b"duplicate");
      fixture.put("Ambiguous/index.wasm", b"duplicate");
      fixture.put("Ambiguous/Ambiguous.wasm", b"duplicate");
      fixture.put("Source.ts", b"ignored");
      fixture.put("TooDeep/child/index.wasm", b"ignored");
      fixture.put("Other/wrong-name.wasm", b"ignored");
      fixture.put("bad.name.wasm", b"ignored");
      assert_eq!(
         discover(&fixture.0, &BTreeSet::from(["managed".to_owned()])).unwrap(),
         vec![
            ("Flat".to_owned(), flat.clone()),
            ("Folder".to_owned(), folder),
            ("Named".to_owned(), named),
         ],
      );
      assert_eq!(read(&fixture.0, &flat).unwrap(), b"flat");
      assert!(!valid_name("CoM1"));
      assert!(!valid_name("NUL"));
   }

   #[test]
   fn reads_are_limited_to_regular_files_inside_the_root() {
      let fixture = Fixture::new("reads");
      let root = fixture.0.join("userplugins");
      fs::create_dir(&root).unwrap();
      let outside = fixture.put("outside.wasm", b"ignored");
      assert!(read(&root, &outside).is_err());
      assert!(read(&root, &root).is_err());
      let big = fixture.put("userplugins/big.wasm", b"");
      fs::OpenOptions::new()
         .write(true)
         .open(&big)
         .unwrap()
         .set_len(MAX_COMPONENT_BYTES + 1)
         .unwrap();
      assert!(read(&root, &big).is_err());
   }

   #[cfg(any(unix, windows))]
   #[test]
   fn linked_root_directory_and_component_are_skipped() {
      #[cfg(unix)]
      use std::os::unix::fs::{
         symlink as symlink_dir,
         symlink as symlink_file,
      };
      #[cfg(windows)]
      use std::os::windows::fs::{
         symlink_dir,
         symlink_file,
      };
      let fixture = Fixture::new("symlinks");
      let root = fixture.0.join("userplugins");
      fs::create_dir(&root).unwrap();
      let outside = fixture.put("Outside/index.wasm", b"ignored");
      let linked_root = fixture.0.join("linked-root");
      let linked = symlink_dir(&root, &linked_root);
      #[cfg(windows)]
      if matches!(&linked, Err(err) if err.raw_os_error() == Some(1314)) {
         eprintln!("creating symbolic links requires developer mode on this host");
         return;
      }
      linked.unwrap();
      assert!(discover(&linked_root, &BTreeSet::new()).is_err());
      let linked_file = root.join("link.wasm");
      symlink_file(&outside, &linked_file).unwrap();
      let linked_folder = root.join("Linked");
      symlink_dir(outside.parent().unwrap(), &linked_folder).unwrap();
      assert!(discover(&root, &BTreeSet::new()).unwrap().is_empty());
      assert!(read(&root, &linked_file).is_err());
      assert!(read(&root, &linked_folder.join("index.wasm")).is_err());
   }
}
