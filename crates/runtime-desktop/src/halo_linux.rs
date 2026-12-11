//! Halo's private build: Linux versions of desktop calls that Sunbird (and
//! David's fork) has on Windows only. The save dialog behind `ui.save-file`,
//! and the player behind `ui.play-sound`.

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
      atomic::{
         AtomicU64,
         Ordering,
      },
   },
};

use phoenix_runtime::UiRefusal;

/// The path a save dialog printed: its output without the one line break it
/// ends with, so a chosen name that itself ends in one keeps it.
fn chosen_path(output: &str) -> Option<PathBuf> {
   let path = output.strip_suffix('\n').unwrap_or(output);
   (!path.is_empty()).then(|| PathBuf::from(path))
}

/// Asks where to save a file with zenity (else kdialog), suggesting `name`
/// in the downloads folder. `None` when the user cancels.
pub fn save_path(name: &str) -> Result<Option<PathBuf>, UiRefusal> {
   let suggested = phoenix_runtime::halo_files::downloads()
      .map_or_else(|| PathBuf::from(name), |dir| dir.join(name));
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
   Ok(chosen_path(&path))
}

/// The player of the last sound and the file it reads, so the next sound cuts
/// it off and the file goes with it.
static PLAYING: Mutex<Option<(Child, PathBuf)>> = Mutex::new(None);
static SOUNDS: AtomicU64 = AtomicU64::new(0);

/// A new file for one sound, created here and nowhere else (never through a
/// link or over a file already there), readable by this user only, in the
/// user's runtime folder.
fn new_sound_file(wav: &[u8]) -> std::io::Result<PathBuf> {
   use std::{
      io::Write as _,
      os::unix::fs::OpenOptionsExt as _,
   };
   let dir = std::env::var_os("XDG_RUNTIME_DIR")
      .map(PathBuf::from)
      .filter(|dir| dir.is_absolute())
      .unwrap_or_else(std::env::temp_dir);
   let nanos = std::time::SystemTime::now()
      .duration_since(std::time::UNIX_EPOCH)
      .map_or(0, |since| since.subsec_nanos());
   let path = dir.join(format!(
      "sunbird-sound-{}-{}-{nanos}.wav",
      std::process::id(),
      SOUNDS.fetch_add(1, Ordering::Relaxed)
   ));
   let mut file = std::fs::OpenOptions::new()
      .write(true)
      .create_new(true)
      .mode(0o600)
      .open(&path)?;
   if let Err(err) = file.write_all(wav) {
      drop(file);
      let _ = std::fs::remove_file(&path);
      return Err(err);
   }
   Ok(path)
}

/// Plays `wav` (already checked and scaled) through PipeWire, PulseAudio or
/// ALSA, cutting off the last sound; without one, only stops it. A file, not
/// a pipe: a player that quits early must never raise SIGPIPE in Discord.
pub fn play_sound(wav: Option<Vec<u8>>) -> Result<(), UiRefusal> {
   let mut playing = PLAYING.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some((mut child, path)) = playing.take() {
      // Our own child: stop it and reap it, then drop its file.
      let _ = child.kill();
      let _ = child.wait();
      let _ = std::fs::remove_file(path);
   }
   let Some(wav) = wav else {
      return Ok(());
   };
   let path = new_sound_file(&wav).map_err(|err| {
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
         *playing = Some((child, path));
         return Ok(());
      }
   }
   let _ = std::fs::remove_file(&path);
   Err(UiRefusal::NotOnThisPlatform)
}

#[cfg(test)]
mod tests {
   use std::path::PathBuf;

   use super::chosen_path;

   #[test]
   fn only_the_dialogs_own_line_break_goes() {
      assert_eq!(chosen_path("/home/a/x.txt\n"), Some(PathBuf::from("/home/a/x.txt")));
      assert_eq!(chosen_path("/home/a/x\n\n"), Some(PathBuf::from("/home/a/x\n")));
      assert_eq!(chosen_path("/home/a/x"), Some(PathBuf::from("/home/a/x")));
      assert_eq!(chosen_path("\n"), None);
      assert_eq!(chosen_path(""), None);
   }
}
