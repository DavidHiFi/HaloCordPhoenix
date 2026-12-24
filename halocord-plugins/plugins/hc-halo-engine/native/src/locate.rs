//! Finds libopus's encoder entry points inside Phoenix's media library (`libdiscord_media_core.so`),
//! which is stripped and exports only `dme_get_interface`.
//!
//! Nothing here is a fixed address. The chain, each step checked:
//! 1. libopus is built with assertions, so `opus_encode_native` is the one function that loads the
//!    text of its `st->application != OPUS_APPLICATION_RESTRICTED_SILK` assertion.
//! 2. `opus_encode_float` is the one direct caller of it that passes `lsb_depth` 24
//!    (`mov r9d, 24` just before the call); `opus_encode` would pass 16.
//! 3. `opus_encoder_ctl` is what the Rust wrappers call through the GOT right after
//!    `mov esi, 4002` (`OPUS_SET_BITRATE_REQUEST`); every such site must agree, and the target must
//!    start a function with the variadic prologue (`test al, al`).
//! 4. The channel count's offset in `OpusEncoder` is read from `opus_encode_float` itself, which
//!    loads it into `r10d` and pushes it as `opus_encode_native`'s channels argument.
//!
//! Function starts come from the library's `.eh_frame_hdr` search table.

/// One mapped part of the library, at its address in the process.
pub struct Segment<'a> {
   pub addr:  usize,
   pub bytes: &'a [u8],
   pub exec:  bool,
}

/// The library as mapped: its read-only segments (never a writable one, which other threads may
/// write while it is scanned), its `.eh_frame_hdr`, and a way to read one pointer-sized word
/// anywhere in it (for GOT slots, which sit in the RELRO part of a writable segment).
pub struct Image<'a> {
   pub segments:  Vec<Segment<'a>>,
   pub eh_hdr:    usize,
   pub read_word: &'a dyn Fn(usize) -> Option<u64>,
}

/// What the locator found, as addresses in the process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
   pub encode_native:   usize,
   pub encode_float:    usize,
   pub encoder_ctl:     usize,
   /// Offset of `channels` in `OpusEncoder`, when `opus_encode_float` shows it.
   pub channels_offset: Option<u8>,
}

/// Why locating stopped.
#[derive(Debug, PartialEq, Eq)]
pub enum Miss {
   NoEhFrameHdr,
   AssertText,
   EncodeNative(usize),
   EncodeFloat(usize),
   EncoderCtl(usize),
   CtlDisagree,
   CtlPrologue,
}

const ASSERT_TEXT: &[u8] =
   b"assertion failed: st->application != OPUS_APPLICATION_RESTRICTED_SILK\0";

impl Image<'_> {
   fn read(&self, addr: usize, len: usize) -> Option<&[u8]> {
      self.segments.iter().find_map(|segment| {
         let start = addr.checked_sub(segment.addr)?;
         let end = start.checked_add(len)?;
         segment.bytes.get(start..end)
      })
   }

   fn read_u32(&self, addr: usize) -> Option<u32> {
      let bytes = self.read(addr, 4)?;
      Some(u32::from_le_bytes(bytes.try_into().ok()?))
   }

   fn in_exec(&self, addr: usize) -> bool {
      self
         .segments
         .iter()
         .any(|segment| segment.exec && addr >= segment.addr && addr - segment.addr < segment.bytes.len())
   }

   /// The `.eh_frame_hdr` search table as sorted function starts.
   fn function_starts(&self) -> Option<Vec<usize>> {
      let header = self.read(self.eh_hdr, 4)?;
      let (version, ptr_enc, count_enc, table_enc) = (header[0], header[1], header[2], header[3]);
      // udata4 or sdata4 for the frame pointer, udata4 count, datarel sdata4 table.
      if version != 1 || !matches!(ptr_enc & 0x0f, 0x03 | 0x0b) || count_enc != 0x03 || table_enc != 0x3b
      {
         return None;
      }
      let count = usize::try_from(self.read_u32(self.eh_hdr + 8)?).ok()?;
      let table = self.read(self.eh_hdr + 12, count.checked_mul(8)?)?;
      let mut starts = table
         .as_chunks::<8>()
         .0
         .iter()
         .filter_map(|entry| {
            let rel = i32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]]);
            self.eh_hdr.checked_add_signed(isize::try_from(rel).ok()?)
         })
         .collect::<Vec<_>>();
      starts.sort_unstable();
      Some(starts)
   }
}

/// The function starts in `image`'s `.eh_frame_hdr` search table, sorted.
#[must_use]
pub fn function_starts(image: &Image<'_>) -> Option<Vec<usize>> {
   image.function_starts()
}

/// Whether every byte where `file` and `live` (the same code, at `addr`) differ lies within
/// `entry` bytes after one of the sorted function `starts`: a hook rewrites only a function's
/// first bytes, so any other difference means the file is not the code that runs.
#[must_use]
pub fn differs_only_at_entries(addr: usize, file: &[u8], live: &[u8], starts: &[usize], entry: usize) -> bool {
   if file.len() != live.len() {
      return false;
   }
   file.iter().zip(live).enumerate().filter(|(_, (a, b))| a != b).all(|(at, _)| {
      let here = addr + at;
      function_of(starts, here).is_some_and(|start| here - start < entry)
   })
}

fn function_of(starts: &[usize], addr: usize) -> Option<usize> {
   let at = starts.partition_point(|&start| start <= addr);
   at.checked_sub(1).and_then(|index| starts.get(index).copied())
}

fn find_all(haystack: &[u8], needle: &[u8]) -> Vec<usize> {
   if needle.is_empty() || haystack.len() < needle.len() {
      return Vec::new();
   }
   let first = needle[0];
   let mut found = Vec::new();
   let mut index = 0;
   while index + needle.len() <= haystack.len() {
      match haystack[index..].iter().position(|&byte| byte == first) {
         Some(offset) => {
            let at = index + offset;
            if haystack.get(at..at + needle.len()) == Some(needle) {
               found.push(at);
            }
            index = at + 1;
         },
         None => break,
      }
   }
   found
}

fn rel32(bytes: &[u8], at: usize) -> Option<isize> {
   let raw = bytes.get(at..at + 4)?;
   isize::try_from(i32::from_le_bytes(raw.try_into().ok()?)).ok()
}

/// Addresses of instructions `lea r64, [rip + disp]` that load `target`.
fn lea_refs(image: &Image<'_>, target: usize) -> Vec<usize> {
   let mut refs = Vec::new();
   for segment in image.segments.iter().filter(|segment| segment.exec) {
      let bytes = segment.bytes;
      for at in 0..bytes.len().saturating_sub(7) {
         if (bytes[at] == 0x48 || bytes[at] == 0x4c) && bytes[at + 1] == 0x8d && bytes[at + 2] & 0xc7 == 0x05
         {
            let Some(disp) = rel32(bytes, at + 3) else {
               continue;
            };
            if (segment.addr + at + 7).checked_add_signed(disp) == Some(target) {
               refs.push(segment.addr + at);
            }
         }
      }
   }
   refs
}

/// Addresses of `call rel32` instructions to `target`.
fn calls_to(image: &Image<'_>, target: usize) -> Vec<usize> {
   let mut calls = Vec::new();
   for segment in image.segments.iter().filter(|segment| segment.exec) {
      let bytes = segment.bytes;
      for at in 0..bytes.len().saturating_sub(5) {
         if bytes[at] == 0xe8 {
            let Some(disp) = rel32(bytes, at + 1) else {
               continue;
            };
            if (segment.addr + at + 5).checked_add_signed(disp) == Some(target) {
               calls.push(segment.addr + at);
            }
         }
      }
   }
   calls
}

/// Finds the encoder's entry points.
pub fn locate(image: &Image<'_>) -> Result<Found, Miss> {
   let starts = image.function_starts().ok_or(Miss::NoEhFrameHdr)?;

   let texts = image
      .segments
      .iter()
      .filter(|segment| !segment.exec)
      .flat_map(|segment| {
         find_all(segment.bytes, ASSERT_TEXT)
            .into_iter()
            .map(move |at| segment.addr + at)
      })
      .collect::<Vec<_>>();
   let [text] = texts[..] else {
      return Err(Miss::AssertText);
   };

   let mut natives = lea_refs(image, text)
      .into_iter()
      .filter_map(|at| function_of(&starts, at))
      .collect::<Vec<_>>();
   natives.dedup();
   let [encode_native] = natives[..] else {
      return Err(Miss::EncodeNative(natives.len()));
   };

   // mov r9d, 24
   const LSB_DEPTH_24: &[u8] = &[0x41, 0xb9, 0x18, 0x00, 0x00, 0x00];
   let mut floats = calls_to(image, encode_native)
      .into_iter()
      .filter(|&call| {
         image
            .read(call.saturating_sub(32), 32)
            .is_some_and(|before| !find_all(before, LSB_DEPTH_24).is_empty())
      })
      .filter_map(|call| function_of(&starts, call).map(|start| (start, call)))
      .collect::<Vec<_>>();
   floats.dedup_by_key(|(start, _)| *start);
   let [(encode_float, float_call)] = floats[..] else {
      return Err(Miss::EncodeFloat(floats.len()));
   };

   // `mov r10d, [rdi + disp8]` then `push r10` before the call: the channels argument.
   let channels_offset = image
      .read(encode_float, float_call.saturating_sub(encode_float))
      .and_then(|body| {
         let load = find_all(body, &[0x44, 0x8b, 0x57]).into_iter().next_back()?;
         let disp = *body.get(load + 3)?;
         find_all(body.get(load + 4..)?, &[0x41, 0x52]).first()?;
         (disp & 3 == 0).then_some(disp)
      });

   // mov esi, 4002 ; then call [rip + disp] within the next few instructions.
   const SET_BITRATE: &[u8] = &[0xbe, 0xa2, 0x0f, 0x00, 0x00];
   let mut ctls = Vec::new();
   for segment in image.segments.iter().filter(|segment| segment.exec) {
      for at in find_all(segment.bytes, SET_BITRATE) {
         let window = segment.bytes.get(at + 5..(at + 5 + 16).min(segment.bytes.len()));
         let Some(window) = window else {
            continue;
         };
         let Some(call) = find_all(window, &[0xff, 0x15]).first().copied() else {
            continue;
         };
         let insn = at + 5 + call;
         let Some(disp) = rel32(segment.bytes, insn + 2) else {
            continue;
         };
         let Some(slot) = (segment.addr + insn + 6).checked_add_signed(disp) else {
            continue;
         };
         if let Some(target) = (image.read_word)(slot).and_then(|target| usize::try_from(target).ok()) {
            ctls.push(target);
         }
      }
   }
   ctls.sort_unstable();
   ctls.dedup();
   let [encoder_ctl] = ctls[..] else {
      return Err(if ctls.is_empty() {
         Miss::EncoderCtl(0)
      } else {
         Miss::CtlDisagree
      });
   };
   if !image.in_exec(encoder_ctl) || function_of(&starts, encoder_ctl) != Some(encoder_ctl) {
      return Err(Miss::EncoderCtl(1));
   }
   // Variadic prologue: `test al, al` before the vector registers are saved.
   let prologue = image.read(encoder_ctl, 0x30).ok_or(Miss::CtlPrologue)?;
   if find_all(prologue, &[0x84, 0xc0]).is_empty() {
      return Err(Miss::CtlPrologue);
   }

   Ok(Found {
      encode_native,
      encode_float,
      encoder_ctl,
      channels_offset,
   })
}

/// What the decoder locator found, as addresses in the process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoundDecoder {
   /// `opus_decode`, the 16-bit decoder each remote voice goes through.
   pub decode:          usize,
   pub decode_native:   usize,
   /// Offset of `channels` in `OpusDecoder`, as `opus_decode` itself reads it.
   pub channels_offset: u8,
}

/// Why locating the decoder stopped.
#[derive(Debug, PartialEq, Eq)]
pub enum DecoderMiss {
   NoEhFrameHdr,
   /// The `push 1; push 0; push 0; call` site wasn't there exactly once.
   Site(usize),
   /// Its target isn't a function start that `opus_decode_float`'s shape also calls.
   DecodeNative,
   Channels,
}

/// Finds libopus's `opus_decode` (the 16-bit entry Phoenix's jitter buffer decodes each remote
/// voice with, one decoder per voice):
/// 1. In the float build, `opus_decode` decodes into floats through `opus_decode_native` with
///    `soft_clip` 1, pushed as `push 1; push 0; push 0` right before the call. That sequence
///    calling one function must occur exactly once; `opus_decode_float` and friends push 0s.
/// 2. Its target must start a function and also be called after `push 0; push 0; push 0`, so it
///    is `opus_decode_native`.
/// 3. The channel count's offset comes from `opus_decode`'s own check
///    `mov eax, [reg + disp8]; lea ecx, [rax - 1]; cmp ecx, 2` (`celt_assert(channels == 1 ||
///    channels == 2)`).
pub fn locate_decoder(image: &Image<'_>) -> Result<FoundDecoder, DecoderMiss> {
   const SOFT_CLIP: &[u8] = &[0x6a, 0x01, 0x6a, 0x00, 0x6a, 0x00, 0xe8];
   const NO_SOFT_CLIP: &[u8] = &[0x6a, 0x00, 0x6a, 0x00, 0x6a, 0x00, 0xe8];
   const CHANNEL_CHECK: &[u8] = &[0x8d, 0x48, 0xff, 0x83, 0xf9, 0x02];
   let starts = image.function_starts().ok_or(DecoderMiss::NoEhFrameHdr)?;

   let calls = |pattern: &[u8]| {
      let mut found = Vec::new();
      for segment in image.segments.iter().filter(|segment| segment.exec) {
         for at in find_all(segment.bytes, pattern) {
            let call = at + pattern.len() - 1;
            if let Some(disp) = rel32(segment.bytes, call + 1)
               && let Some(target) = (segment.addr + call + 5).checked_add_signed(disp)
            {
               found.push((segment.addr + at, target));
            }
         }
      }
      found
   };
   let sites = calls(SOFT_CLIP);
   let [(site, decode_native)] = sites[..] else {
      return Err(DecoderMiss::Site(sites.len()));
   };
   if !image.in_exec(decode_native)
      || function_of(&starts, decode_native) != Some(decode_native)
      || !calls(NO_SOFT_CLIP).iter().any(|(_, target)| *target == decode_native)
   {
      return Err(DecoderMiss::DecodeNative);
   }
   let decode = function_of(&starts, site).ok_or(DecoderMiss::Site(0))?;
   let body = image.read(decode, site.saturating_sub(decode)).ok_or(DecoderMiss::Channels)?;
   let channels_offset = find_all(body, CHANNEL_CHECK)
      .into_iter()
      .find_map(|at| {
         // `8b /r` with mod 01 and reg eax: modrm 0x40..=0x47 then disp8; REX.B or not before it.
         let opcode = *body.get(at.checked_sub(3)?)?;
         let modrm = *body.get(at.checked_sub(2)?)?;
         let disp = *body.get(at.checked_sub(1)?)?;
         (opcode == 0x8b && (0x40..=0x47).contains(&modrm) && modrm != 0x44 && disp & 3 == 0 && disp < 0x40)
            .then_some(disp)
      })
      .ok_or(DecoderMiss::Channels)?;
   Ok(FoundDecoder {
      decode,
      decode_native,
      channels_offset,
   })
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn only_entry_rewrites_are_allowed() {
      let starts = [0x100, 0x200];
      let file = vec![0x90_u8; 0x200];
      let mut live = file.clone();
      // A hook's jump over the first bytes of the function at 0x200 (code copied from 0x100).
      live[0x100..0x10e].copy_from_slice(&[0xff; 14]);
      assert!(differs_only_at_entries(0x100, &file, &live, &starts, 32));
      // One byte changed inside a function body: not the same code.
      let mut body = file.clone();
      body[0x150] = 0x91;
      assert!(!differs_only_at_entries(0x100, &file, &body, &starts, 32));
      // Before the first known function start.
      assert!(!differs_only_at_entries(0x80, &file[..0x100], &[0_u8; 0x100], &starts, 32));
      assert!(!differs_only_at_entries(0x100, &file, &file[..10], &starts, 32));
   }

   #[test]
   fn finds_all_occurrences() {
      assert_eq!(find_all(b"abcabcab", b"ab"), vec![0, 3, 6]);
      assert!(find_all(b"ab", b"abc").is_empty());
   }

   #[test]
   fn function_of_picks_the_start_before() {
      let starts = [0x10, 0x20, 0x30];
      assert_eq!(function_of(&starts, 0x25), Some(0x20));
      assert_eq!(function_of(&starts, 0x05), None);
   }
}
