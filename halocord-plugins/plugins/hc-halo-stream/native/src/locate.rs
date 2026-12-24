//! Finds the engine's video send bit rate limits in Phoenix's media library
//! (`libdiscord_media_core.so`), build 2.0.100825: the function that gives a video send stream
//! its `{least, start, most}` bit rates (media+0x46965c0 in that build).
//!
//! What it does there: Discord's own most is 9,000,000 bit/s when the picture is over 720 lines or
//! over 30 frames a second, else 3,500,000; a value the app sets wins; a helper scales it and holds
//! it under a ceiling of 10,000,000 handed to it; the result is written as three `u64`s, the last
//! the most. The search is by the code's own bytes, never a fixed offset, and every landmark must
//! agree, else nothing is hooked.

/// `mov edx, 9000000 ; mov esi, 3500000`: Discord's two defaults, side by side. Unique in the
/// library.
pub const DEFAULTS: [u8; 10] = [0xBA, 0x40, 0x54, 0x89, 0x00, 0xBE, 0xE0, 0x67, 0x35, 0x00];
/// The function's prologue: `push r15; push r14; push r12; push rbx; push rax; mov r14, rsi;
/// mov rbx, rdi` (the result pointer in rbx, the stream's state in r14).
pub const PROLOGUE: [u8; 14] = [
   0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x53, 0x50, 0x49, 0x89, 0xF6, 0x48, 0x89, 0xFB,
];
/// `mov [rbx], r14 ; mov [rbx+8], rax ; mov [rbx+0x10], r15`: the three results written.
pub const STORES: [u8; 11] = [0x4C, 0x89, 0x33, 0x48, 0x89, 0x43, 0x08, 0x4C, 0x89, 0x7B, 0x10];
/// `cmp eax, 721`: the over-720-lines test.
pub const OVER_720: [u8; 5] = [0x3D, 0xD1, 0x02, 0x00, 0x00];
/// `mov ecx, imm32 ; call [rip+...]`: the ceiling handed to the helper.
const CEILING_CALL: [u8; 3] = [0xB9, 0xFF, 0x15];

/// How far the prologue may sit before the defaults, and the stores after them.
const PROLOGUE_WITHIN: usize = 0x100;
const STORES_WITHIN: usize = 0x100;

/// What was found, as offsets into the searched code and the values read from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
   /// Offset of the function's first byte.
   pub start:      usize,
   /// Discord's own most over 720 lines or 30 fps, bit/s.
   pub hd_default: u32,
   /// Discord's own most otherwise, bit/s.
   pub sd_default: u32,
   /// The ceiling the helper holds the most under, bit/s.
   pub ceiling:    u32,
}

fn find_all(code: &[u8], needle: &[u8]) -> Vec<usize> {
   if needle.is_empty() || code.len() < needle.len() {
      return Vec::new();
   }
   code
      .windows(needle.len())
      .enumerate()
      .filter(|(_, window)| *window == needle)
      .map(|(at, _)| at)
      .collect()
}

fn u32_at(code: &[u8], at: usize) -> Option<u32> {
   code.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Finds the function in `code` (the library's executable bytes).
///
/// # Errors
///
/// Names the first landmark that is missing or not where it should be.
pub fn find(code: &[u8]) -> Result<Limits, &'static str> {
   let hits = find_all(code, &DEFAULTS);
   let [defaults] = hits.as_slice() else {
      return Err(if hits.is_empty() {
         "Discord's 9 and 3.5 Mbit/s defaults are not in the code"
      } else {
         "Discord's defaults appear more than once"
      });
   };
   let defaults = *defaults;
   let before = defaults.saturating_sub(PROLOGUE_WITHIN);
   let start = find_all(&code[before..defaults], &PROLOGUE)
      .last()
      .map(|at| before + at)
      .ok_or("the function's start is not where expected")?;
   let after_end = (defaults + STORES_WITHIN).min(code.len());
   let body = &code[start..after_end];
   let stores = find_all(body, &STORES);
   let [stores] = stores.as_slice() else {
      return Err("the three results are not written as expected");
   };
   let body = &body[..stores + STORES.len()];
   if find_all(body, &OVER_720).len() != 1 {
      return Err("the over-720-lines test is missing");
   }
   // The ceiling: `mov ecx, imm32` right before the helper's `call [rip+...]`.
   let ceiling = body
      .windows(7)
      .enumerate()
      .find(|(_, w)| w[0] == CEILING_CALL[0] && w[5] == CEILING_CALL[1] && w[6] == CEILING_CALL[2])
      .and_then(|(at, _)| u32_at(body, at + 1))
      .ok_or("the ceiling handed to the helper is missing")?;
   let hd_default = u32_at(code, defaults + 1).ok_or("short code")?;
   let sd_default = u32_at(code, defaults + 6).ok_or("short code")?;
   Ok(Limits {
      start,
      hd_default,
      sd_default,
      ceiling,
   })
}

/// How much of the file is read at a time, and how far chunks overlap so a match is never split.
const CHUNK: usize = 8 << 20;
const OVERLAP: usize = 0x400;

/// The library file's executable load segment: its file offset and size, from the program headers.
fn exec_segment(file: &mut std::fs::File) -> Result<(u64, u64), String> {
   use std::io::{
      Read,
      Seek,
      SeekFrom,
   };
   let mut header = [0u8; 64];
   file.read_exact(&mut header).map_err(|err| format!("no ELF header: {err}"))?;
   if &header[..4] != b"\x7fELF" || header[4] != 2 {
      return Err("not a 64-bit ELF file".to_owned());
   }
   let u16_at = |b: &[u8], at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
   let u32_at = |b: &[u8], at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
   let u64_at = |b: &[u8], at: usize| {
      let mut word = [0u8; 8];
      word.copy_from_slice(&b[at..at + 8]);
      u64::from_le_bytes(word)
   };
   let phoff = u64_at(&header, 0x20);
   let (entsize, count) = (usize::from(u16_at(&header, 0x36)), usize::from(u16_at(&header, 0x38)));
   if entsize < 56 || count == 0 || count > 64 {
      return Err("unexpected program headers".to_owned());
   }
   let mut table = vec![0u8; entsize * count];
   file.seek(SeekFrom::Start(phoff)).map_err(|err| err.to_string())?;
   file.read_exact(&mut table).map_err(|err| format!("no program headers: {err}"))?;
   (0..count)
      .map(|index| &table[index * entsize..index * entsize + 56])
      // PT_LOAD with PF_X.
      .find(|entry| u32_at(entry, 0) == 1 && u32_at(entry, 4) & 1 != 0)
      .map(|entry| (u64_at(entry, 8), u64_at(entry, 32)))
      .ok_or_else(|| "no executable segment".to_owned())
}

/// Finds the function in the library file at `path`, which must be the file with `inode` (the one
/// mapped), and gives its file offset with what [`find`] read. The file never changes while Phoenix runs, unlike its code in memory, where hooks rewrite
/// function entries and leave their pages writable.
///
/// # Errors
///
/// When the file can't be read or [`find`] refuses what it holds.
pub fn find_in_file(path: &std::path::Path, inode: u64) -> Result<(u64, Limits), String> {
   use std::{
      io::{
         Read,
         Seek,
         SeekFrom,
      },
      os::unix::fs::MetadataExt as _,
   };
   let mut file = std::fs::File::open(path).map_err(|err| format!("{}: {err}", path.display()))?;
   let opened = file.metadata().map_err(|err| format!("{}: {err}", path.display()))?.ino();
   if opened != inode {
      return Err(format!(
         "{} is not the library Phoenix loaded (replaced since?): inode {opened}, mapped {inode}",
         path.display()
      ));
   }
   let (seg_off, seg_size) = exec_segment(&mut file)?;
   let mut hits = Vec::new();
   let mut chunk = vec![0u8; CHUNK + OVERLAP];
   let mut at = 0u64;
   while at < seg_size {
      let want = usize::try_from((seg_size - at).min((CHUNK + OVERLAP) as u64)).unwrap_or(CHUNK);
      file.seek(SeekFrom::Start(seg_off + at)).map_err(|err| err.to_string())?;
      file.read_exact(&mut chunk[..want]).map_err(|err| err.to_string())?;
      for found in find_all(&chunk[..want], &DEFAULTS) {
         let absolute = at + found as u64;
         if !hits.contains(&absolute) {
            hits.push(absolute);
         }
      }
      at += CHUNK as u64;
   }
   let [hit] = hits.as_slice() else {
      return Err(if hits.is_empty() {
         "Discord's 9 and 3.5 Mbit/s defaults are not in the code".to_owned()
      } else {
         "Discord's defaults appear more than once".to_owned()
      });
   };
   // Check every landmark in a window around the one match.
   let lead = (*hit).min(PROLOGUE_WITHIN as u64);
   let window_start = hit - lead;
   let window_len = usize::try_from((seg_size - window_start).min(0x400)).unwrap_or(0x400);
   let mut window = vec![0u8; window_len];
   file.seek(SeekFrom::Start(seg_off + window_start)).map_err(|err| err.to_string())?;
   file.read_exact(&mut window).map_err(|err| err.to_string())?;
   let limits = find(&window).map_err(str::to_owned)?;
   Ok((seg_off + window_start + limits.start as u64, limits))
}

#[cfg(test)]
mod tests {
   use super::*;

   /// A made-up function with the landmarks the search needs, in the order build 2.0.100825 has
   /// them. No bytes are copied from Phoenix: `tests/locate_real.rs` checks the installed library.
   fn sample() -> Vec<u8> {
      let mut code = PROLOGUE.to_vec();
      code.extend([0x90; 16]);
      code.extend(OVER_720);
      code.extend([0x90; 8]);
      code.push(0xB9);
      code.extend(10_000_000_u32.to_le_bytes());
      code.extend([0xFF, 0x15, 0x00, 0x00, 0x00, 0x00]);
      code.extend([0x90; 8]);
      code.extend(DEFAULTS);
      code.extend([0x90; 8]);
      code.extend(STORES);
      code.push(0xC3);
      code
   }

   #[test]
   fn the_function_is_found() {
      let mut code = vec![0xCC; 0x300];
      code.extend(sample());
      code.extend(vec![0xCC; 0x300]);
      assert_eq!(
         find(&code),
         Ok(Limits {
            start:      0x300,
            hd_default: 9_000_000,
            sd_default: 3_500_000,
            ceiling:    10_000_000,
         })
      );
   }

   #[test]
   fn a_second_copy_is_refused() {
      let mut code = sample();
      code.extend(sample());
      assert!(find(&code).is_err());
   }

   #[test]
   fn a_changed_function_is_refused() {
      let sample = sample();
      let stores = find_all(&sample, &STORES)[0];
      let over_720 = find_all(&sample, &OVER_720)[0];
      for (what, from, to) in [("prologue", 0, 0x90), ("stores", stores, 0x90), ("over 720", over_720, 0x90)] {
         let mut code = sample.clone();
         code[from] = to;
         assert!(find(&code).is_err(), "{what}");
      }
      assert!(find(&[]).is_err());
      assert!(find(&DEFAULTS).is_err());
   }
}
