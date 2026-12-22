//! HaloCordPhoenix-Setup.exe installs, updates and uninstalls HaloCord
//! for the current user, with no admin rights.
//!
//! - No arguments: the Setup window (install, or update and uninstall).
//! - `--help`: prompt-free install, repair, removal and published build
//!   commands.
//! - `--dir <folder>`: install into a `HaloCordPhoenix` folder inside that
//!   one, moving an existing install there.
//! - `--render <file.bmp> <screen> [dpi]`: draws a screen to a bitmap without
//!   showing anything, for screenshots and checks.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)] mod actions;
#[cfg(windows)] mod cli;
#[cfg(windows)] mod discord;
mod files;
#[cfg(windows)] mod picker;
#[cfg(windows)] mod system;
#[cfg(windows)] mod ui;
#[cfg(windows)] mod updates;

#[cfg(not(windows))]
fn main() {
   eprintln!("HaloCord Setup is for Windows.");
   std::process::exit(1);
}

#[cfg(windows)]
fn main() {
   use std::{
      env,
      path::Path,
   };

   use actions::Task;
   use ui::Screen;

   let Ok(args) = env::args_os()
      .skip(1)
      .map(std::ffi::OsString::into_string)
      .collect::<Result<Vec<_>, _>>()
   else {
      std::process::exit(cli::invalid("Setup arguments must be valid Unicode."));
   };

   // Internal IPC uses a pipe supplied by the desktop, never a console.
   if args.first().is_some_and(|arg| arg == "--desktop-update") {
      use std::io::Write as _;
      match updates::desktop(&args[1..]) {
         Ok(reply) => {
            let _ = writeln!(std::io::stdout().lock(), "{reply}");
            return;
         },
         Err(_) => std::process::exit(1),
      }
   }

   let (args, dir) = match cli::take_dir(args) {
      Ok(split) => split,
      Err(message) => std::process::exit(cli::invalid(message)),
   };
   // `--dir <folder>` installs into a HaloCordPhoenix folder inside it.
   let target = match dir.as_ref().map(std::path::absolute) {
      Some(Ok(dir)) => Some(halocord_paths::folder_in(&dir)),
      Some(Err(_)) => std::process::exit(cli::invalid("--dir needs a folder.")),
      None => None,
   };

   if args.first().is_some_and(|arg| arg == "--render") {
      let out = args.get(1).map_or("setup.bmp", String::as_str);
      let screen = match args.get(2).map(String::as_str) {
         Some("update") => Screen::Update,
         Some("repair") => Screen::Repair,
         Some("uninstall") => Screen::Uninstall,
         Some("busy") => Screen::Busy(Task::Install),
         Some("done") => Screen::Done(Task::Install),
         Some("removed") => Screen::Done(Task::Uninstall),
         Some("failed") => Screen::Failed(Task::Uninstall),
         Some("move") => Screen::Move,
         Some("badfolder") => Screen::BadFolder,
         _ => Screen::Install,
      };
      let dpi = args.get(3).and_then(|dpi| dpi.parse().ok()).unwrap_or(96);
      let message = match screen {
         Screen::Done(Task::Install) => {
            format!(
               "Installed {} in {}.\n\nStart Discord from the HaloCord shortcut in the Start menu.",
               actions::version(),
               actions::folder().display()
            )
         },
         Screen::Done(Task::Uninstall) => {
            "HaloCord is removed. Discord, your login, and your plugins and their settings are \
             untouched."
               .into()
         },
         Screen::BadFolder => r"D:\Games\HaloCordPhoenix already has other files in it. Pick an empty folder.".into(),
         _ => "Discord is still using phoenix.dll. Close Discord, then uninstall again.".into(),
      };
      std::process::exit(i32::from(
         ui::render(screen, dpi, &message, target, Path::new(out)).is_err(),
      ));
   }

   let command = match cli::parse(&args) {
      Ok(command) => command,
      Err(message) => std::process::exit(cli::invalid(message)),
   };
   if target.is_some() && !cli::takes_dir(&command) {
      std::process::exit(cli::invalid("--dir only works when installing this Setup's own build."));
   }
   let cli::Command::Gui {
      task,
      channels,
      cleanup,
   } = command
   else {
      std::process::exit(cli::run(command, target.as_deref()));
   };
   if task == Task::Uninstall
      && system::hand_over(&actions::folder(), &args).is_ok_and(|handed_over| handed_over)
   {
      return;
   }

   let screen = match task {
      Task::Uninstall => Screen::Uninstall,
      Task::Install if channels => Screen::Channels,
      Task::Install
         if actions::installed().is_some()
            || env::current_exe().is_ok_and(|exe| files::inside(&exe, &actions::folder())) =>
      {
         Screen::Update
      },
      Task::Install => Screen::Install,
   };
   ui::show(screen, target);
   actions::finish(cleanup);
}
