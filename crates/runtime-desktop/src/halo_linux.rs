//! Halo's private build: Linux versions of desktop calls that Sunbird (and
//! David's fork) has on Windows only. The save dialog behind `ui.save-file`,
//! the player behind `ui.play-sound`, and the downloads folder.

use std::{
   path::PathBuf,
   process::{
      Child,
      Command,
      Stdio,
   },
   sync::{
      Mutex,
      PoisonError,
   },
};

use phoenix_runtime::UiRefusal;

/// The user's downloads folder: `XDG_DOWNLOAD_DIR` from `user-dirs.dirs`,
/// else `~/Downloads`.
pub fn downloads() -> Option<PathBuf> {
   let home = PathBuf::from(std::env::var_os("HOME")?);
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
fn download_dir_of(text: &str, home: &std::path::Path) -> Option<PathBuf> {
   text.lines().find_map(|line| {
      let value = line.trim().strip_prefix("XDG_DOWNLOAD_DIR=")?.trim_matches('"');
      let path = match value.strip_prefix("$HOME") {
         Some(rest) => home.join(rest.trim_start_matches('/')),
         None => PathBuf::from(value),
      };
      (path.is_absolute() && path != home).then_some(path)
   })
}

/// Asks where to save a file with zenity (else kdialog), suggesting `name`
/// in the downloads folder. `None` when the user cancels.
pub fn save_path(name: &str) -> Result<Option<PathBuf>, UiRefusal> {
   let suggested = downloads().map_or_else(|| PathBuf::from(name), |dir| dir.join(name));
   let suggested = suggested.to_string_lossy().into_owned();
   let mut zenity = Command::new("zenity");
   zenity
      .args(["--file-selection", "--save", "--confirm-overwrite", "--title=Save File"])
      .arg(format!("--filename={suggested}"));
   let mut kdialog = Command::new("kdialog");
   kdialog.args(["--title", "Save File", "--getsavefilename", &suggested]);
   // The first dialog that starts decides; a cancel there is final.
   let Some(output) = [zenity, kdialog].into_iter().find_map(|mut dialog| {
      dialog
         .stdin(Stdio::null())
         .stderr(Stdio::null())
         .output()
         .ok()
   }) else {
      return Err(UiRefusal::NotOnThisPlatform);
   };
   if !output.status.success() {
      return Ok(None);
   }
   let path = String::from_utf8(output.stdout).map_err(|_| UiRefusal::Failed)?;
   let path = path.trim_end_matches('\n');
   if path.is_empty() {
      return Ok(None);
   }
   Ok(Some(PathBuf::from(path)))
}

/// The player of the last sound, so the next one cuts it off.
static PLAYING: Mutex<Option<Child>> = Mutex::new(None);

/// Where the sound being played is kept while its player reads it: one file
/// per Discord process, in the user's runtime folder.
fn sound_file() -> PathBuf {
   let dir = std::env::var_os("XDG_RUNTIME_DIR")
      .map(PathBuf::from)
      .filter(|dir| dir.is_absolute())
      .unwrap_or_else(std::env::temp_dir);
   dir.join(format!("sunbird-sound-{}.wav", std::process::id()))
}

/// Plays `wav` (already checked and scaled) through PipeWire, PulseAudio or
/// ALSA, cutting off the last sound; without one, only stops it. A file, not
/// a pipe: a player that quits early must never raise SIGPIPE in Discord.
pub fn play_sound(wav: Option<Vec<u8>>) -> Result<(), UiRefusal> {
   let mut playing = PLAYING.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some(mut child) = playing.take() {
      // Our own child: stop it and reap it before its file is rewritten.
      let _ = child.kill();
      let _ = child.wait();
   }
   let path = sound_file();
   let Some(wav) = wav else {
      let _ = std::fs::remove_file(&path);
      return Ok(());
   };
   write_private(&path, &wav).map_err(|err| {
      log::warn!("play-sound: {}", err.kind());
      UiRefusal::Failed
   })?;
   let players: [(&str, &[&str]); 3] = [("pw-play", &[]), ("paplay", &[]), ("aplay", &["-q"])];
   for (program, args) in players {
      let spawned = Command::new(program)
         .args(args)
         .arg(&path)
         .stdin(Stdio::null())
         .stdout(Stdio::null())
         .stderr(Stdio::null())
         .spawn();
      if let Ok(child) = spawned {
         *playing = Some(child);
         return Ok(());
      }
   }
   let _ = std::fs::remove_file(&path);
   Err(UiRefusal::NotOnThisPlatform)
}

/// Writes `bytes` to `path`, readable by this user only.
fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
   use std::{
      io::Write as _,
      os::unix::fs::OpenOptionsExt as _,
   };
   let mut file = std::fs::OpenOptions::new()
      .write(true)
      .create(true)
      .truncate(true)
      .mode(0o600)
      .open(path)?;
   file.write_all(bytes)
}

#[cfg(test)]
mod tests {
   use std::path::Path;

   use super::download_dir_of;

   #[test]
   fn the_download_folder_comes_from_user_dirs() {
      let home = Path::new("/home/a");
      let text = "# comment\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_DOWNLOAD_DIR=\"$HOME/Down\"\n";
      assert_eq!(download_dir_of(text, home), Some(Path::new("/home/a/Down").to_path_buf()));
      let text = "XDG_DOWNLOAD_DIR=\"/data/dl\"\n";
      assert_eq!(download_dir_of(text, home), Some(Path::new("/data/dl").to_path_buf()));
      // Unset folders point at $HOME itself, which is no downloads folder.
      assert_eq!(download_dir_of("XDG_DOWNLOAD_DIR=\"$HOME/\"\n", home), None);
      assert_eq!(download_dir_of("XDG_DOWNLOAD_DIR=\"rel\"\n", home), None);
      assert_eq!(download_dir_of("", home), None);
   }
}
