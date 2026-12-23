//! Keeps the sign-in pointer files readable across unclean shutdowns.
//!
//! Discord keeps the account tokens in the Windows credential store and only a
//! small pointer in `session.json` and `accounts.json`. A power cut or a hard
//! kill while one of those is being written can leave it empty, NUL-filled or
//! half-written, and Discord then starts signed out even though the token is
//! still saved. This keeps a last-good copy of each file beside it and puts
//! that copy back before Discord reads a broken file.
//!
//! A missing file is left alone: that is what a deliberate sign-out or a fresh
//! profile looks like. Only a file that exists and is not valid JSON is
//! repaired. Nothing here reads, logs or copies the credential store.

use std::{
   fs,
   path::{
      Path,
      PathBuf,
   },
   time::Duration,
};

const GUARDED: [&str; 2] = ["session.json", "accounts.json"];
const GOOD: &str = "hc-good";
const REFRESH: Duration = Duration::from_secs(60);

/// What to do with one pointer file, decided from its bytes alone.
#[derive(Debug, PartialEq, Eq)]
enum State {
   Missing,
   Good,
   Broken,
}

fn classify(bytes: Option<&[u8]>) -> State {
   let Some(bytes) = bytes else {
      return State::Missing;
   };
   match serde_json::from_slice::<serde_json::Value>(bytes) {
      Ok(value) if value.is_object() || value.is_array() => State::Good,
      _ => State::Broken,
   }
}

fn good_path(file: &Path) -> PathBuf {
   let mut name = file.file_name().unwrap_or_default().to_os_string();
   name.push(".");
   name.push(GOOD);
   file.with_file_name(name)
}

/// Writes through a temporary file and a rename, so a crash leaves either the
/// old copy or the new one, never a torn one.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
   let mut name = path.file_name().unwrap_or_default().to_os_string();
   name.push(".hc-tmp");
   let tmp = path.with_file_name(name);
   {
      use std::io::Write as _;
      let mut file = fs::File::create(&tmp)?;
      file.write_all(bytes)?;
      file.sync_all()?;
   }
   fs::rename(&tmp, path)
}

/// Saves a last-good copy when the live file is valid and differs from it.
fn snapshot(file: &Path, bytes: &[u8]) {
   let good = good_path(file);
   if fs::read(&good).is_ok_and(|saved| saved == bytes) {
      return;
   }
   if let Err(err) = write_atomic(&good, bytes) {
      log::warn!(
         "session guard: could not save a copy of {}: {err}",
         file.display()
      );
   }
}

/// Puts the last-good copy back over a broken file, keeping the broken one
/// aside for diagnosis.
fn restore(file: &Path) -> bool {
   let good = good_path(file);
   let Ok(saved) = fs::read(&good) else {
      log::warn!(
         "session guard: {} is unreadable and there is no saved copy",
         file.display()
      );
      return false;
   };
   if classify(Some(&saved)) != State::Good {
      log::warn!(
         "session guard: the saved copy of {} is unreadable too",
         file.display()
      );
      return false;
   }
   let mut aside = file.file_name().unwrap_or_default().to_os_string();
   aside.push(".hc-broken");
   let _ = fs::rename(file, file.with_file_name(aside));
   match write_atomic(file, &saved) {
      Ok(()) => {
         log::warn!(
            "session guard: restored {} after an unclean exit",
            file.display()
         );
         true
      },
      Err(err) => {
         log::warn!("session guard: could not restore {}: {err}", file.display());
         false
      },
   }
}

/// One pass over the guarded files. Returns how many were restored.
fn check(dir: &Path) -> usize {
   let mut restored = 0;
   for name in GUARDED {
      let file = dir.join(name);
      let bytes = fs::read(&file).ok();
      match classify(bytes.as_deref()) {
         State::Missing => {},
         State::Good => snapshot(&file, bytes.as_deref().unwrap_or_default()),
         State::Broken => restored += usize::from(restore(&file)),
      }
   }
   restored
}

/// Discord's data folder for a HaloCord home: the home sits one level inside
/// it (`DiscordPhoenix\sunbird` or `...\DiscordPhoenix\halocord`).
fn data_dir(home: &Path) -> Option<PathBuf> {
   let dir = home.parent()?;
   GUARDED
      .iter()
      .any(|name| dir.join(name).exists() || good_path(&dir.join(name)).exists())
      .then(|| dir.to_path_buf())
}

/// Repairs broken pointer files before Discord reads them, then keeps the
/// saved copies current while the app runs.
pub fn install(home: &Path) {
   let Some(dir) = data_dir(home) else {
      return;
   };
   check(&dir);
   let spawned = std::thread::Builder::new()
      .name("hc-session-guard".into())
      .spawn(move || {
         loop {
            std::thread::sleep(REFRESH);
            for name in GUARDED {
               let file = dir.join(name);
               if let Ok(bytes) = fs::read(&file)
                  && classify(Some(&bytes)) == State::Good
               {
                  snapshot(&file, &bytes);
               }
            }
         }
      });
   if let Err(err) = spawned {
      log::warn!("session guard: could not start the refresh thread: {err}");
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn temp_dir(tag: &str) -> PathBuf {
      let dir = std::env::temp_dir().join(format!("hc-session-guard-{tag}-{}", std::process::id()));
      let _ = fs::remove_dir_all(&dir);
      fs::create_dir_all(&dir).unwrap();
      dir
   }

   #[test]
   fn classifies_bytes() {
      assert_eq!(classify(None), State::Missing);
      assert_eq!(classify(Some(b"")), State::Broken);
      assert_eq!(classify(Some(&[0u8; 277])), State::Broken);
      assert_eq!(classify(Some(br#"{"user_id":"1""#)), State::Broken);
      assert_eq!(classify(Some(b"null")), State::Broken);
      assert_eq!(classify(Some(br#"{"user_id":"1"}"#)), State::Good);
      assert_eq!(classify(Some(b"[]")), State::Good);
   }

   #[test]
   fn snapshots_then_restores_a_torn_file() {
      let dir = temp_dir("restore");
      let session = dir.join("session.json");
      fs::write(&session, br#"{"user_id":"1"}"#).unwrap();
      assert_eq!(check(&dir), 0);
      assert_eq!(
         fs::read(good_path(&session)).unwrap(),
         br#"{"user_id":"1"}"#
      );

      fs::write(&session, [0u8; 64]).unwrap();
      assert_eq!(check(&dir), 1);
      assert_eq!(fs::read(&session).unwrap(), br#"{"user_id":"1"}"#);
      assert!(dir.join("session.json.hc-broken").exists());
      let _ = fs::remove_dir_all(&dir);
   }

   #[test]
   fn leaves_a_deleted_file_deleted() {
      let dir = temp_dir("missing");
      let session = dir.join("session.json");
      fs::write(&session, br#"{"user_id":"1"}"#).unwrap();
      check(&dir);
      fs::remove_file(&session).unwrap();
      assert_eq!(check(&dir), 0);
      assert!(!session.exists());
      let _ = fs::remove_dir_all(&dir);
   }

   #[test]
   fn no_copy_means_no_restore() {
      let dir = temp_dir("nocopy");
      fs::write(dir.join("accounts.json"), b"").unwrap();
      assert_eq!(check(&dir), 0);
      let _ = fs::remove_dir_all(&dir);
   }

   #[test]
   fn finds_the_data_dir_from_the_home() {
      let dir = temp_dir("home");
      let home = dir.join("halocord");
      fs::create_dir_all(&home).unwrap();
      assert_eq!(data_dir(&home), None);
      fs::write(dir.join("session.json"), b"{}").unwrap();
      assert_eq!(data_dir(&home), Some(dir.clone()));
      let _ = fs::remove_dir_all(&dir);
   }
}
