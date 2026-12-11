//! Halo's private build: the downloads folder, and saving into it without
//! ever writing over a file (the `halo.save-download` import).

use std::{
   fs::OpenOptions,
   io::Write as _,
   path::{
      Path,
      PathBuf,
   },
};

/// The user's downloads folder: `XDG_DOWNLOAD_DIR` from `user-dirs.dirs`,
/// else `~/Downloads`.
#[must_use]
pub fn downloads() -> Option<PathBuf> {
   let home = PathBuf::from(std::env::var_os("HOME")?);
   if !home.is_absolute() {
      return None;
   }
   let config = std::env::var_os("XDG_CONFIG_HOME")
      .map(PathBuf::from)
      .filter(|dir| dir.is_absolute())
      .unwrap_or_else(|| home.join(".config"));
   let named = std::fs::read_to_string(config.join("user-dirs.dirs"))
      .ok()
      .and_then(|text| download_dir_of(&text, &home));
   Some(named.unwrap_or_else(|| home.join("Downloads")))
}

/// `XDG_DOWNLOAD_DIR` in a `user-dirs.dirs` file's `text`.
fn download_dir_of(text: &str, home: &Path) -> Option<PathBuf> {
   text.lines().find_map(|line| {
      let value = line.trim().strip_prefix("XDG_DOWNLOAD_DIR=")?.trim_matches('"');
      let path = match value.strip_prefix("$HOME") {
         Some(rest) => home.join(rest.trim_start_matches('/')),
         None => PathBuf::from(value),
      };
      (path.is_absolute() && path != home).then_some(path)
   })
}

/// `name`, then `stem (1).ext`, `stem (2).ext` and on.
fn candidate(name: &str, n: u32) -> String {
   if n == 0 {
      return name.to_owned();
   }
   match name.rfind('.').filter(|&dot| dot > 0) {
      Some(dot) => format!("{} ({n}){}", &name[..dot], &name[dot..]),
      None => format!("{name} ({n})"),
   }
}

/// Writes `bytes` into `dir` as `name` (already a bare file name), or the
/// first free numbered variant of it, creating each file only if it doesn't
/// exist yet so nothing is ever written over. The name it took.
pub fn save_unique(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<String> {
   std::fs::create_dir_all(dir)?;
   for n in 0..1000 {
      let taken = candidate(name, n);
      let path = dir.join(&taken);
      let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
         Ok(file) => file,
         Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
         Err(err) => return Err(err),
      };
      if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
         drop(file);
         let _ = std::fs::remove_file(&path);
         return Err(err);
      }
      return Ok(taken);
   }
   Err(std::io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn the_download_folder_comes_from_user_dirs() {
      let home = Path::new("/home/a");
      let text = "# comment\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_DOWNLOAD_DIR=\"$HOME/Down\"\n";
      assert_eq!(download_dir_of(text, home), Some(PathBuf::from("/home/a/Down")));
      assert_eq!(download_dir_of("XDG_DOWNLOAD_DIR=\"/data/dl\"\n", home), Some(PathBuf::from("/data/dl")));
      // An unset folder points at $HOME itself, which is no downloads folder.
      assert_eq!(download_dir_of("XDG_DOWNLOAD_DIR=\"$HOME/\"\n", home), None);
      assert_eq!(download_dir_of("XDG_DOWNLOAD_DIR=\"rel\"\n", home), None);
      assert_eq!(download_dir_of("", home), None);
   }

   #[test]
   fn taken_names_get_a_number_before_the_extension() {
      assert_eq!(candidate("a.png", 0), "a.png");
      assert_eq!(candidate("a.png", 2), "a (2).png");
      assert_eq!(candidate("a.tar.gz", 1), "a.tar (1).gz");
      assert_eq!(candidate(".env", 1), ".env (1)");
      assert_eq!(candidate("noext", 3), "noext (3)");
   }

   #[test]
   fn saving_never_writes_over_a_file() {
      let dir = std::env::temp_dir().join(format!("sunbird-save-test-{}", std::process::id()));
      let _ = std::fs::remove_dir_all(&dir);
      assert_eq!(save_unique(&dir, "x.txt", b"one").unwrap(), "x.txt");
      assert_eq!(save_unique(&dir, "x.txt", b"two").unwrap(), "x (1).txt");
      assert_eq!(std::fs::read(dir.join("x.txt")).unwrap(), b"one");
      assert_eq!(std::fs::read(dir.join("x (1).txt")).unwrap(), b"two");
      std::fs::remove_dir_all(&dir).unwrap();
   }
}
