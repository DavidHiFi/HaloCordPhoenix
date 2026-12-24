//! Reading Phoenix's media library file for the video hooks: its executable segment, searched for
//! code shapes with wildcard bytes, and addresses turned into file offsets and back.

use std::{
   fs::File,
   os::unix::fs::{
      FileExt as _,
      MetadataExt as _,
   },
   path::Path,
};

/// One byte of a code shape, or any byte.
pub type Pat = Option<u8>;

/// A shape from text: two hex digits a byte, `..` for any byte, spaces ignored.
///
/// # Panics
///
/// On a malformed shape; shapes are constants in this crate, checked by its tests.
#[must_use]
pub fn pat(text: &str) -> Vec<Pat> {
   let digits = text.split_whitespace().collect::<String>();
   digits
      .as_bytes()
      .chunks(2)
      .map(|pair| {
         let pair = std::str::from_utf8(pair).unwrap_or("zz");
         if pair == ".." { None } else { Some(u8::from_str_radix(pair, 16).expect("a hex byte in a shape")) }
      })
      .collect()
}

/// Whether `bytes` starts with `shape`.
#[must_use]
pub fn matches(bytes: &[u8], shape: &[Pat]) -> bool {
   bytes.len() >= shape.len() && shape.iter().zip(bytes).all(|(want, have)| want.is_none_or(|want| want == *have))
}

/// Every offset in `code` where `shape` starts.
#[must_use]
pub fn find(code: &[u8], shape: &[Pat]) -> Vec<usize> {
   let Some(Some(first)) = shape.first().copied() else {
      return Vec::new();
   };
   let mut found = Vec::new();
   let mut at = 0;
   while at + shape.len() <= code.len() {
      let Some(next) = code[at..].iter().position(|&byte| byte == first) else {
         break;
      };
      let here = at + next;
      if code.get(here..).is_some_and(|rest| matches(rest, shape)) {
         found.push(here);
      }
      at = here + 1;
   }
   found
}

/// The function start at or before `addr` in sorted `starts`.
#[must_use]
pub fn function_of(starts: &[u64], addr: u64) -> Option<u64> {
   let at = starts.partition_point(|&start| start <= addr);
   at.checked_sub(1).and_then(|index| starts.get(index).copied())
}

/// Whether `code` holds bytes that could be an instruction writing rbx (or ebx): `pop rbx`, a
/// REX.W `mov`/`lea`/`movsxd`/`xchg`/`movzx` into it or register-to-rbx `mov`, or the 32-bit
/// `mov`/`lea` into ebx. Read as bytes, so a look-alike displacement also answers yes, which
/// refuses: the safe side.
#[must_use]
pub fn may_write_rbx(code: &[u8]) -> bool {
   code.iter().enumerate().any(|(at, &byte)| {
      let next = |ahead: usize| code.get(at + ahead).copied();
      let previous = at.checked_sub(1).and_then(|before| code.get(before)).copied();
      let plain = !matches!(previous, Some(0x40..=0x4f));
      match byte {
         0x5b => true,
         0x48 | 0x49 => match (next(1), next(2)) {
            (Some(0x89), Some(modrm)) => modrm & 0xc7 == 0xc3,
            (Some(0x8b | 0x8d | 0x63 | 0x87), Some(modrm)) => (modrm >> 3) & 7 == 3,
            (Some(0xc7), Some(0xc3)) => true,
            (Some(0x0f), Some(0xb6 | 0xb7 | 0xbe | 0xbf)) => next(3).is_some_and(|modrm| (modrm >> 3) & 7 == 3),
            _ => false,
         },
         0x8b | 0x8d if plain => next(1).is_some_and(|modrm| (modrm >> 3) & 7 == 3),
         0x89 if plain => next(1).is_some_and(|modrm| modrm & 0xc7 == 0xc3),
         _ => false,
      }
   })
}

/// A little-endian `u32` at `at`.
#[must_use]
pub fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
   Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// A little-endian `i32` at `at`.
#[must_use]
pub fn i32_at(bytes: &[u8], at: usize) -> Option<i32> {
   Some(i32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// The library file, opened only when it is the file Phoenix mapped, with its program headers'
/// executable and read-only load segments.
pub struct Library {
   file:     File,
   /// `(file offset, address, size, executable)` of each `PT_LOAD`.
   segments: Vec<(u64, u64, u64, bool)>,
   /// `PT_GNU_EH_FRAME`'s file offset and address, for function bounds.
   eh_frame: Option<(u64, u64)>,
   /// Each `PT_NOTE`'s file offset and size, for the build id.
   notes:    Vec<(u64, u64)>,
}

/// How much is read at a time when searching, and how far reads overlap so no shape is split.
const CHUNK: u64 = 8 << 20;
const OVERLAP: u64 = 0x400;

impl Library {
   /// Opens `path`, which must be the file with `inode`.
   ///
   /// # Errors
   ///
   /// When it can't be read, isn't a 64-bit ELF file, or isn't the one mapped.
   pub fn open(path: &Path, inode: u64) -> Result<Self, String> {
      let file = File::open(path).map_err(|err| format!("{}: {err}", path.display()))?;
      let opened = file.metadata().map_err(|err| format!("{}: {err}", path.display()))?.ino();
      if opened != inode {
         return Err(format!("{} is not the library Phoenix loaded (replaced since?)", path.display()));
      }
      let mut header = [0_u8; 64];
      file.read_exact_at(&mut header, 0).map_err(|err| format!("no ELF header: {err}"))?;
      if &header[..4] != b"\x7fELF" || header[4] != 2 {
         return Err("not a 64-bit ELF file".to_owned());
      }
      let word = |bytes: &[u8], at: usize| bytes.get(at..at + 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes).unwrap_or(0);
      let half = |bytes: &[u8], at: usize| usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]));
      let (phoff, entsize, count) = (word(&header, 0x20), half(&header, 0x36), half(&header, 0x38));
      if entsize < 56 || count == 0 || count > 64 {
         return Err("unexpected program headers".to_owned());
      }
      let mut table = vec![0_u8; entsize * count];
      file.read_exact_at(&mut table, phoff).map_err(|err| format!("no program headers: {err}"))?;
      let segments = table
         .chunks(entsize)
         .filter(|entry| u32_at(entry, 0) == Some(1))
         .map(|entry| (word(entry, 8), word(entry, 16), word(entry, 32), u32_at(entry, 4).unwrap_or(0) & 1 != 0))
         .collect::<Vec<_>>();
      if !segments.iter().any(|segment| segment.3) {
         return Err("no executable segment".to_owned());
      }
      let eh_frame = table
         .chunks(entsize)
         .find(|entry| u32_at(entry, 0) == Some(0x6474_e550))
         .map(|entry| (word(entry, 8), word(entry, 16)));
      let notes = table
         .chunks(entsize)
         .filter(|entry| u32_at(entry, 0) == Some(4))
         .map(|entry| (word(entry, 8), word(entry, 32)))
         .collect();
      Ok(Self { file, segments, eh_frame, notes })
   }

   /// The library's GNU build id as hex, from its notes.
   #[must_use]
   pub fn build_id(&self) -> Option<String> {
      for &(offset, size) in &self.notes {
         let notes = self.read(offset, usize::try_from(size.min(0x1000)).ok()?).ok()?;
         let mut at = 0;
         while at + 12 <= notes.len() {
            let (name, desc, kind) = (u32_at(&notes, at)? as usize, u32_at(&notes, at + 4)? as usize, u32_at(&notes, at + 8)?);
            let name_end = at + 12 + name.next_multiple_of(4);
            if kind == 3 && notes.get(at + 12..at + 12 + name) == Some(b"GNU\0".as_slice()) {
               let id = notes.get(name_end..name_end + desc)?;
               return Some(id.iter().map(|byte| format!("{byte:02x}")).collect());
            }
            at = name_end + desc.next_multiple_of(4);
         }
      }
      None
   }

   /// Every function start (relative address), sorted, from `.eh_frame_hdr`'s search table.
   ///
   /// # Errors
   ///
   /// When the library has no table this crate reads.
   pub fn function_starts(&self) -> Result<Vec<u64>, String> {
      let (offset, addr) = self.eh_frame.ok_or("no .eh_frame_hdr")?;
      let header = self.read(offset, 12)?;
      // Version 1; udata4/sdata4 frame pointer; udata4 count; datarel sdata4 table.
      if header[0] != 1 || !matches!(header[1] & 0x0f, 0x03 | 0x0b) || header[2] != 0x03 || header[3] != 0x3b {
         return Err("an .eh_frame_hdr this crate doesn't read".to_owned());
      }
      let count = u32_at(&header, 8).ok_or("short header")? as usize;
      if count == 0 || count > 4_000_000 {
         return Err("an implausible .eh_frame_hdr".to_owned());
      }
      let table = self.read(offset + 12, count * 8)?;
      let mut starts = table
         .as_chunks::<8>().0.iter()
         .filter_map(|entry| addr.checked_add_signed(i64::from(i32_at(entry, 0)?)))
         .collect::<Vec<_>>();
      starts.sort_unstable();
      Ok(starts)
   }

   /// `len` bytes at file offset `offset`.
   ///
   /// # Errors
   ///
   /// When the file is shorter.
   pub fn read(&self, offset: u64, len: usize) -> Result<Vec<u8>, String> {
      let mut bytes = vec![0_u8; len];
      self.file.read_exact_at(&mut bytes, offset).map_err(|err| format!("read at {offset:#x}: {err}"))?;
      Ok(bytes)
   }

   /// The file offset of code or data at `addr` (relative to the library's load address).
   #[must_use]
   pub fn offset_of(&self, addr: u64) -> Option<u64> {
      self.segments.iter().find(|(_, start, size, _)| *start <= addr && addr < start + size).map(|(offset, start, ..)| offset + (addr - start))
   }

   /// The address (relative to the load address) of the byte at file offset `offset`.
   #[must_use]
   pub fn addr_of(&self, offset: u64) -> Option<u64> {
      self.segments.iter().find(|(start, _, size, _)| *start <= offset && offset < start + size).map(|(start, addr, ..)| addr + (offset - start))
   }

   /// File offsets of every match of `shape` in the executable segments.
   ///
   /// # Errors
   ///
   /// When a read fails.
   pub fn find(&self, shape: &[Pat]) -> Result<Vec<u64>, String> {
      let mut hits = Vec::new();
      for &(offset, _, size, exec) in &self.segments {
         if !exec {
            continue;
         }
         let mut at = 0_u64;
         while at < size {
            let want = (size - at).min(CHUNK + OVERLAP);
            let chunk = self.read(offset + at, usize::try_from(want).map_err(|_| "chunk too large")?)?;
            for found in find(&chunk, shape) {
               let absolute = offset + at + found as u64;
               if found as u64 + shape.len() as u64 <= want && !hits.contains(&absolute) {
                  hits.push(absolute);
               }
            }
            at += CHUNK;
         }
      }
      Ok(hits)
   }

   /// Rip-relative references to the address `slot` in the executable segments: `call`/`jmp
   /// [rip+...]` and `mov`/`lea reg, [rip+...]`. For checking a GOT slot has one user.
   ///
   /// # Errors
   ///
   /// When a read fails.
   pub fn references_to(&self, slot: u64) -> Result<Vec<u64>, String> {
      let mut refs = Vec::new();
      for &(offset, addr, size, exec) in &self.segments {
         if !exec {
            continue;
         }
         let mut at = 0_u64;
         while at < size {
            let want = (size - at).min(CHUNK + OVERLAP);
            let chunk = self.read(offset + at, usize::try_from(want).map_err(|_| "chunk too large")?)?;
            let limit = usize::try_from((size - at).min(CHUNK)).unwrap_or(0);
            for (here, window) in chunk.windows(7).enumerate().take(limit) {
               // call/jmp [rip + disp32] (6 bytes), or mov/lea r64, [rip + disp32] (7 bytes).
               let (disp_at, len) = match window {
                  [0xff, 0x15 | 0x25, ..] => (2, 6),
                  [0x48 | 0x4c, 0x8b | 0x8d, modrm, ..] if modrm & 0xc7 == 0x05 => (3, 7),
                  _ => continue,
               };
               let Some(disp) = i32_at(window, disp_at) else {
                  continue;
               };
               let next = addr + at + here as u64 + len;
               if next.checked_add_signed(i64::from(disp)) == Some(slot) {
                  refs.push(addr + at + here as u64);
               }
            }
            at += CHUNK;
         }
      }
      Ok(refs)
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn shapes_read_and_match_with_wildcards() {
      assert_eq!(pat("0f 43 .. c8"), vec![Some(0x0f), Some(0x43), None, Some(0xc8)]);
      let code = [0x90, 0x0f, 0x43, 0x11, 0xc8, 0x0f, 0x43, 0x22, 0xc9, 0x0f, 0x43, 0x33, 0xc8];
      assert_eq!(find(&code, &pat("0f 43 .. c8")), vec![1, 9]);
      assert!(find(&code, &pat(".. 43")).is_empty(), "a shape must start with a known byte");
      assert_eq!(u32_at(&[1, 0, 0, 0, 9], 0), Some(1));
      assert_eq!(i32_at(&[0xff, 0xff, 0xff, 0xff], 0), Some(-1));
      assert_eq!(i32_at(&[0xff], 0), None);
      assert_eq!(function_of(&[0x10, 0x20], 0x1f), Some(0x10));
      assert_eq!(function_of(&[0x10, 0x20], 0x0f), None);
      assert!(may_write_rbx(&[0x48, 0x89, 0xc3]));
      assert!(!may_write_rbx(&[0x48, 0x89, 0x5c, 0x24, 0x18]), "mov [rsp+0x18], rbx only reads it");
   }
}
