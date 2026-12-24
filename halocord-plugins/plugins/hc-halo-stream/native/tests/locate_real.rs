//! Runs the locator over the media library installed on this machine, when there is one.

use std::path::PathBuf;

use hc_halo_stream_native::locate;

/// `.text`'s address and bytes in the ELF file at `path`.
fn text(path: &PathBuf) -> Option<(u64, Vec<u8>)> {
   let data = std::fs::read(path).ok()?;
   let u16_at = |at: usize| Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?));
   let u32_at = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
   let u64_at = |at: usize| Some(u64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?));
   let shoff = usize::try_from(u64_at(0x28)?).ok()?;
   let (entsize, count, names) =
      (usize::from(u16_at(0x3A)?), usize::from(u16_at(0x3C)?), usize::from(u16_at(0x3E)?));
   let names_off = usize::try_from(u64_at(shoff + names * entsize + 0x18)?).ok()?;
   (0..count).find_map(|index| {
      let at = shoff + index * entsize;
      let name = usize::try_from(u32_at(at)?).ok()?;
      let start = names_off + name;
      let end = start + data[start..].iter().position(|&b| b == 0)?;
      if &data[start..end] != b".text" {
         return None;
      }
      let addr = u64_at(at + 0x10)?;
      let off = usize::try_from(u64_at(at + 0x18)?).ok()?;
      let size = usize::try_from(u64_at(at + 0x20)?).ok()?;
      Some((addr, data.get(off..off + size)?.to_vec()))
   })
}

#[test]
fn the_installed_library_has_the_limits_function() {
   // HC_MEDIA_CORE names the library to check; else Phoenix's install under ~/.local/opt.
   let path = match std::env::var_os("HC_MEDIA_CORE") {
      Some(set) => PathBuf::from(set),
      None => {
         let Some(home) = std::env::var_os("HOME") else { return };
         PathBuf::from(home).join(".local/opt/discord-phoenix/lib/discord-phoenix/libdiscord_media_core.so")
      },
   };
   if std::env::var_os("HC_MEDIA_CORE").is_some() {
      assert!(path.exists(), "HC_MEDIA_CORE names no file: {}", path.display());
   }
   if !path.exists() {
      eprintln!("no media library at {}; skipped", path.display());
      return;
   }
   let (addr, code) = text(&path).expect("the library's .text");
   let limits = locate::find(&code).expect("found");
   // Build 2.0.100825; another build may move it, but the values must hold.
   eprintln!("limits function at media+{:#x}", addr + limits.start as u64);
   assert_eq!(limits.hd_default, 9_000_000);
   assert_eq!(limits.sd_default, 3_500_000);
   assert_eq!(limits.ceiling, 10_000_000);

   // The way the library finds it in Discord's process: in the file, read in chunks.
   use std::os::unix::fs::MetadataExt as _;
   let inode = std::fs::metadata(&path).expect("metadata").ino();
   assert!(locate::find_in_file(&path, inode + 1).is_err(), "another inode is refused");
   let (offset, from_file) = locate::find_in_file(&path, inode).expect("found in the file");
   eprintln!("limits function at file offset {offset:#x}");
   assert_eq!(from_file.hd_default, 9_000_000);
   assert_eq!(from_file.ceiling, 10_000_000);
   assert_eq!(offset, addr + limits.start as u64, "file offset and .text address agree here");
}
