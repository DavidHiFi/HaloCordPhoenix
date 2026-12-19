//! HaloCordPhoenix-Setup.exe installs, updates and uninstalls HaloCord
//! Phoenix for the current user, with no admin rights.
//!
//! - No arguments: the Setup window (install, or update and uninstall).
//! - `--install` / `--uninstall`: that screen. Add `--quiet` to run it with no
//!   window; the result goes to `%TEMP%\HaloCordPhoenix-Setup.log` and the
//!   exit code.
//! - `--render <file.bmp> <screen> [dpi]`: draws a screen to a bitmap without
//!   showing anything, for screenshots and checks.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)] mod actions;
mod files;
#[cfg(windows)] mod updates;
#[cfg(windows)] mod system;
#[cfg(windows)] mod ui;

#[cfg(not(windows))]
fn main() {
   eprintln!("HaloCordPhoenix-Setup is for Windows.");
   std::process::exit(1);
}

#[cfg(windows)]
fn main() {
   use std::{
      env,
      fs,
      path::Path,
   };

   use actions::Task;
   use ui::Screen;

   let args: Vec<String> = env::args().skip(1).collect();
   let has = |flag: &str| args.iter().any(|arg| arg == flag);

   if let Some(at) = args.iter().position(|arg| arg == "--render") {
      let out = args.get(at + 1).map_or("setup.bmp", String::as_str);
      let screen = match args.get(at + 2).map(String::as_str) {
         Some("update") => Screen::Update,
         Some("uninstall") => Screen::Uninstall,
         Some("busy") => Screen::Busy(Task::Install),
         Some("done") => Screen::Done(Task::Install),
         Some("removed") => Screen::Done(Task::Uninstall),
         Some("failed") => Screen::Failed(Task::Uninstall),
         _ => Screen::Install,
      };
      let dpi = args.get(at + 3).and_then(|dpi| dpi.parse().ok()).unwrap_or(96);
      let message = match screen {
         Screen::Done(Task::Install) => format!(
            "Installed {} in {}.\n\nStart Discord from the HaloCord Phoenix shortcut in the Start menu.",
            actions::version(),
            actions::folder().display()
         ),
         Screen::Done(Task::Uninstall) => "HaloCord Phoenix is removed. Discord Phoenix, your login, and your \
                                           plugins and their settings are untouched."
            .into(),
         _ => "Discord is still using phoenix.dll. Close Discord, then uninstall again.".into(),
      };
      std::process::exit(i32::from(ui::render(screen, dpi, &message, Path::new(out)).is_err()));
   }

   let task = if has("--uninstall") { Task::Uninstall } else { Task::Install };
   if task == Task::Uninstall {
      let dir = actions::folder();
      match system::hand_over(&dir, &args) {
         Ok(true) => return,
         Ok(false) => {},
         // Still uninstall: everything but Setup's own copy goes.
         Err(_) => {},
      }
   }

   if has("--quiet") {
      let result = actions::run(task);
      let line = match &result {
         Ok(message) => format!("{task:?}: ok. {message}\n"),
         Err(message) => format!("{task:?}: failed. {message}\n"),
      };
      let _ = fs::write(env::temp_dir().join("HaloCordPhoenix-Setup.log"), line);
      actions::finish(has("--cleanup-self"));
      std::process::exit(i32::from(result.is_err()));
   }

   let screen = match task {
      Task::Uninstall => Screen::Uninstall,
      Task::Install if has("--check-updates") => Screen::Channels,
      Task::Install if actions::installed().is_some() => Screen::Update,
      Task::Install => Screen::Install,
   };
   ui::show(screen);
   actions::finish(has("--cleanup-self"));
}
