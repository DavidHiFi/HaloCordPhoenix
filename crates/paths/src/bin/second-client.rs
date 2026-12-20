//! Windowless companion for a Start menu shortcut, independent of Phoenix.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> std::process::ExitCode {
   let mut args = std::env::args_os().skip(1);
   let mut prepare_only = false;
   let mut copy_panel = false;
   let mut copy_missing = false;
   let mut sync_main = false;
   let mut import = None;
   let mut apply = false;
   let mut number = Some(2);
   let mut selected = false;
   while let Some(arg) = args.next() {
      match arg.to_str() {
         Some("--prepare") if !prepare_only => prepare_only = true,
         Some("--copy-panel") if !copy_panel && !copy_missing && !sync_main => copy_panel = true,
         Some("--copy-missing") if !copy_missing && !copy_panel && !sync_main => {
            copy_missing = true;
         },
         Some("--sync-main") if !sync_main && !copy_panel && !copy_missing => sync_main = true,
         Some("--import-panel") if import.is_none() => {
            let Some(file) = args.next().map(std::path::PathBuf::from) else {
               return 2.into();
            };
            import = Some(file);
         },
         Some("--apply") if !apply => apply = true,
         Some("--new") if !selected => {
            number = None;
            selected = true;
         },
         Some("--profile") if !selected => {
            let Some(n) = args.next().and_then(|n| n.to_str()?.parse::<u32>().ok()) else {
               return 2.into();
            };
            if n == 0 {
               return 2.into();
            }
            number = Some(n);
            selected = true;
         },
         _ => return 2.into(),
      }
   }
   if let Some(file) = import {
      let Some(profile) =
         number.filter(|_| selected && !copy_panel && !copy_missing && !sync_main && !prepare_only)
      else {
         return 2.into();
      };
      return match halocord_paths::second_client::import_panel(&file, profile, apply) {
         Ok(count) => {
            let action = if apply {
               "Applied"
            } else {
               "Preview only. Found"
            };
            println!("{action} {count} supported panel settings for profile {profile}.");
            std::process::ExitCode::SUCCESS
         },
         Err(why) => {
            eprintln!("{why}");
            std::process::ExitCode::FAILURE
         },
      };
   }
   if apply || number == Some(1) {
      return 2.into();
   }
   let result = if copy_panel || copy_missing || sync_main {
      let Some(n) = number.filter(|_| (selected || sync_main) && !prepare_only) else {
         return 2.into();
      };
      if copy_panel {
         halocord_paths::second_client::copy_panel(n)
      } else if sync_main {
         halocord_paths::second_client::sync_from_main(n).map(|(plugins, themes)| {
            println!("Synced {plugins} plugins and {themes} themes to profile {n}.");
         })
      } else {
         halocord_paths::second_client::copy_missing(n).map(|(plugins, themes)| {
            println!("Added {plugins} plugins and {themes} themes to profile {n}.");
         })
      }
   } else {
      halocord_paths::second_client::open_profile(number, prepare_only)
   };
   match result {
      Ok(()) => std::process::ExitCode::SUCCESS,
      Err(why) => {
         eprintln!("{why}");
         if !prepare_only && !copy_panel && !copy_missing && !sync_main {
            notify(why);
         }
         std::process::ExitCode::FAILURE
      },
   }
}

/// Explorer gives a Start menu app no console. Report a launch error
/// without opening a dialog or taking focus from either client.
#[cfg(windows)]
fn notify(reason: &str) {
   use std::{
      ptr::null_mut,
      time::Duration,
   };

   use windows_sys::{
      Win32::UI::{
         Shell::{
            NIF_INFO,
            NIIF_INFO,
            NIM_ADD,
            NIM_DELETE,
            NOTIFYICONDATAW,
            Shell_NotifyIconW,
         },
         WindowsAndMessaging::{
            CreateWindowExW,
            DestroyWindow,
            HWND_MESSAGE,
         },
      },
      core::w,
   };
   // SAFETY: STATIC is a system class. HWND_MESSAGE creates a nonvisual
   // owner for this notification only, on the calling thread.
   let owner = unsafe {
      CreateWindowExW(
         0,
         w!("STATIC"),
         w!(""),
         0,
         0,
         0,
         0,
         0,
         HWND_MESSAGE,
         null_mut(),
         null_mut(),
         null_mut(),
      )
   };
   if owner.is_null() {
      return;
   }
   let mut data = NOTIFYICONDATAW {
      cbSize: u32::try_from(size_of::<NOTIFYICONDATAW>()).unwrap_or_default(),
      hWnd: owner,
      uID: 1,
      uFlags: NIF_INFO,
      dwInfoFlags: NIIF_INFO,
      ..Default::default()
   };
   for (dest, src) in data
      .szInfoTitle
      .iter_mut()
      .zip("HaloCord Second Client".encode_utf16())
   {
      *dest = src;
   }
   for (dest, src) in data.szInfo.iter_mut().take(255).zip(reason.encode_utf16()) {
      *dest = src;
   }
   // SAFETY: data has its ABI size, valid owner and terminated strings.
   if unsafe { Shell_NotifyIconW(NIM_ADD, &raw const data) } != 0 {
      std::thread::sleep(Duration::from_secs(4));
      // SAFETY: remove only the icon added above before releasing its owner.
      unsafe { Shell_NotifyIconW(NIM_DELETE, &raw const data) };
   }
   // SAFETY: this thread created owner and is finished with it.
   unsafe { DestroyWindow(owner) };
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
   std::process::ExitCode::FAILURE
}
