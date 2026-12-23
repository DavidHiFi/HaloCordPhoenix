//! Prompt-free Setup commands. The desktop entry point keeps its GUI subsystem.

use std::{
   env,
   fmt::Write as _,
   fs,
   io::{
      self,
      Write as _,
   },
   path::Path,
};

use crate::{
   actions::{
      self,
      Task,
   },
   updates,
};

const HELP: &str = r"HaloCordPhoenix-Setup.exe [command]

  --list                      List published Windows builds.
  --check <target>            Show the selected build without installing.
  --install <target>          Download, verify and install the selected build.
  --install --quiet           Install the build bundled with this Setup.
  --install --quiet --dir <folder>
                              Install into, or move to, a HaloCordPhoenix
                              folder inside that one.
  --repair                    Reapply the build bundled with this Setup.
  --remove                    Remove HaloCord for this Windows user.
  --help                      Show these commands.

A target is stable, nightly, developer or an exact release tag from --list.
Running Setup without arguments opens its window.
Use --uninstall --quiet for the same removal as --remove.

In PowerShell, pipe the command to Out-Host to wait and get $LASTEXITCODE.
  & .\HaloCordPhoenix-Setup.exe --list | Out-Host
  & .\HaloCordPhoenix-Setup.exe --install stable | Out-Host

Exit codes
  0  Success
  1  Operation failed
  2  Invalid command";

#[derive(Debug, PartialEq, Eq)]
pub enum Command<'a> {
   Gui {
      task:     Task,
      channels: bool,
      cleanup:  bool,
   },
   Bundled {
      task:    Task,
      cleanup: bool,
   },
   Check(&'a str),
   Install(&'a str),
   Repair,
   List,
   Help,
}

/// Splits `--dir <folder>` off the arguments.
pub fn take_dir(mut args: Vec<String>) -> Result<(Vec<String>, Option<String>), &'static str> {
   let Some(at) = args.iter().position(|arg| arg == "--dir") else {
      return Ok((args, None));
   };
   if args.get(at + 1).is_none_or(|dir| dir.is_empty() || dir.starts_with("--")) {
      return Err("--dir needs a folder.");
   }
   let dir = args.remove(at + 1);
   args.remove(at);
   if args.iter().any(|arg| arg == "--dir") {
      return Err("Use --dir once.");
   }
   Ok((args, Some(dir)))
}

/// Only installing the bundled build, with or without the window, takes a folder.
pub const fn takes_dir(command: &Command<'_>) -> bool {
   matches!(
      command,
      Command::Gui { task: Task::Install, channels: false, .. }
         | Command::Bundled { task: Task::Install, .. }
   )
}

pub fn parse(args: &[String]) -> Result<Command<'_>, &'static str> {
   let mut quiet = false;
   let mut cleanup = false;
   let mut command = Vec::new();
   for arg in args {
      match arg.as_str() {
         "--quiet" if !quiet => quiet = true,
         "--cleanup-self" if !cleanup => cleanup = true,
         other => command.push(other),
      }
   }
   let command = match command.as_slice() {
      ["--help" | "-h" | "/?"] if !quiet => Command::Help,
      ["--list" | "--list-versions"] if !quiet => Command::List,
      ["--check", target] if !quiet && updates::valid_target(target) => Command::Check(target),
      ["--install", target] if updates::valid_target(target) => Command::Install(target),
      ["--remove" | "--uninstall"] if quiet => {
         Command::Bundled {
            task: Task::Uninstall,
            cleanup,
         }
      },
      ["--remove"] => {
         Command::Bundled {
            task: Task::Uninstall,
            cleanup,
         }
      },
      ["--repair"] => Command::Repair,
      [] | ["--install"] if quiet => {
         Command::Bundled {
            task:    Task::Install,
            cleanup: false,
         }
      },
      ["--uninstall"] => {
         Command::Gui {
            task: Task::Uninstall,
            channels: false,
            cleanup,
         }
      },
      ["--check-updates"] | ["--install", "--check-updates"] | ["--check-updates", "--install"]
         if !quiet =>
      {
         Command::Gui {
            task:     Task::Install,
            channels: true,
            cleanup:  false,
         }
      },
      [] | ["--install"] => {
         Command::Gui {
            task:     Task::Install,
            channels: false,
            cleanup:  false,
         }
      },
      ["--check" | "--install", _] | ["--check"] => {
         return Err("Use Stable, Nightly, Developer, or an exact release tag from --list.");
      },
      _ => return Err("Unknown or conflicting Setup arguments."),
   };
   if cleanup
      && !matches!(
         command,
         Command::Gui {
            task: Task::Uninstall,
            ..
         } | Command::Bundled {
            task: Task::Uninstall,
            ..
         }
      )
   {
      return Err("Unknown or conflicting Setup arguments.");
   }
   Ok(command)
}

#[link(name = "kernel32")]
unsafe extern "system" {
   fn AttachConsole(process_id: u32) -> i32;
   fn GetStdHandle(which: u32) -> isize;
}

fn has_handle(which: u32) -> bool {
   // SAFETY: these calls only read the current process's standard handles.
   !matches!(unsafe { GetStdHandle(which) }, 0 | -1)
}

fn connect_output() {
   const STD_OUTPUT_HANDLE: u32 = (-11_i32).cast_unsigned();
   const STD_ERROR_HANDLE: u32 = (-12_i32).cast_unsigned();
   const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
   if !has_handle(STD_OUTPUT_HANDLE) && !has_handle(STD_ERROR_HANDLE) {
      // SAFETY: attaching to the existing parent console does not allocate a
      // window. If the parent has no console, the app can still use its log.
      unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
   }
}

fn installed_line() -> String {
   match actions::installed() {
      Some(version) => format!("Installed  {}", updates::describe(&version)),
      None => "Installed  None".into(),
   }
}

fn list() -> Result<String, String> {
   let (releases, capped) = updates::list()?;
   let mut output = installed_line();
   if releases.is_empty() {
      output.push_str("\nNo published Windows builds with verified Setup metadata were found.");
   } else {
      output.push_str("\n\nChannel    Release tag");
      for release in releases {
         let _ = write!(output, "\n{:<11}{}", release.channel.name(), release.tag);
      }
   }
   if capped {
      output.push_str("\n\nShowing recent releases. Use an exact tag to select an older build.");
   }
   Ok(output)
}

fn check(target: &str) -> Result<String, String> {
   let release = updates::resolve(target)?;
   Ok(format!(
      "{}\nSelected   {}   {}\nSetup      {} bytes, SHA-256 {}",
      installed_line(),
      release.channel.name(),
      release.tag,
      release.size(),
      release.digest()
   ))
}

fn output(result: &Result<String, String>) {
   match result {
      Ok(message) => {
         let _ = writeln!(io::stdout().lock(), "{message}");
      },
      Err(message) => {
         let _ = writeln!(io::stderr().lock(), "{message}");
      },
   }
}

pub fn invalid(message: &str) -> i32 {
   connect_output();
   output(&Err(format!("{message} Run Setup with --help.")));
   2
}

pub fn run(command: Command<'_>, dir: Option<&Path>) -> i32 {
   connect_output();
   let (result, log_label, cleanup) = match command {
      Command::Gui { .. } => unreachable!("GUI commands are handled by the desktop entry point"),
      Command::Bundled { task, cleanup } => {
         let label = if task == Task::Install {
            "Install"
         } else {
            "Uninstall"
         };
         (actions::run(task, dir), Some(label), cleanup)
      },
      Command::Install(target) => {
         (
            updates::resolve(target).and_then(|release| release.install(None)),
            Some("Install"),
            false,
         )
      },
      Command::Repair => (actions::run(Task::Install, None), Some("Repair"), false),
      Command::Check(target) => (check(target), None, false),
      Command::List => (list(), None, false),
      Command::Help => (Ok(HELP.into()), None, false),
   };
   if let Some(label) = log_label {
      let line = match &result {
         Ok(message) => format!("{label}: ok. {message}\n"),
         Err(message) => format!("{label}: failed. {message}\n"),
      };
      let _ = fs::write(env::temp_dir().join("HaloCordPhoenix-Setup.log"), line);
      actions::finish(cleanup);
   }
   output(&result);
   i32::from(result.is_err())
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn legacy_and_new_commands_have_the_expected_mode() {
      for (args, expected) in [
         (vec![], Command::Gui {
            task:     Task::Install,
            channels: false,
            cleanup:  false,
         }),
         (vec!["--install"], Command::Gui {
            task:     Task::Install,
            channels: false,
            cleanup:  false,
         }),
         (vec!["--check-updates"], Command::Gui {
            task:     Task::Install,
            channels: true,
            cleanup:  false,
         }),
         (vec!["--uninstall"], Command::Gui {
            task:     Task::Uninstall,
            channels: false,
            cleanup:  false,
         }),
         (vec!["--quiet", "--install"], Command::Bundled {
            task:    Task::Install,
            cleanup: false,
         }),
         (vec!["--repair"], Command::Repair),
         (vec!["--remove"], Command::Bundled {
            task:    Task::Uninstall,
            cleanup: false,
         }),
         (vec!["--uninstall", "--quiet"], Command::Bundled {
            task:    Task::Uninstall,
            cleanup: false,
         }),
         (vec!["--check", "Nightly"], Command::Check("Nightly")),
         (
            vec!["--install", "developer-abc", "--quiet"],
            Command::Install("developer-abc"),
         ),
         (vec!["--list"], Command::List),
         (vec!["--help"], Command::Help),
      ] {
         let args = args.into_iter().map(str::to_owned).collect::<Vec<_>>();
         assert_eq!(parse(&args), Ok(expected), "{args:?}");
      }
   }

   #[test]
   fn a_folder_only_goes_with_installing() {
      let owned = |args: &[&str]| args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
      let (rest, dir) = take_dir(owned(&["--install", "--dir", r"D:\Games", "--quiet"])).unwrap();
      assert_eq!(dir.as_deref(), Some(r"D:\Games"));
      assert!(takes_dir(&parse(&rest).unwrap()));
      for args in [vec!["--repair"], vec!["--uninstall"], vec!["--check-updates"], vec!["--install", "stable"]] {
         assert!(!takes_dir(&parse(&owned(&args)).unwrap()), "{args:?}");
      }
      for args in [vec!["--dir"], vec!["--dir", "--quiet"], vec!["--dir", "a", "--dir", "b"]] {
         assert!(take_dir(owned(&args)).is_err(), "{args:?}");
      }
   }

   #[test]
   fn invalid_commands_cannot_fall_back_to_the_bundled_install() {
      for args in [
         vec!["--install", "https://example.com/setup.exe", "--quiet"],
         vec!["--install", ".\\setup.exe"],
         vec!["--install", "nightly-../setup"],
         vec!["--install", "--uninstall", "--quiet"],
         vec!["--check"],
         vec!["--list", "--install"],
         vec!["--quiet", "--quiet"],
         vec!["--cleanup-self"],
      ] {
         let args = args.into_iter().map(str::to_owned).collect::<Vec<_>>();
         assert!(parse(&args).is_err(), "{args:?}");
      }
   }
}
