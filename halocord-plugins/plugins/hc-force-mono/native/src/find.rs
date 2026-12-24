//! Finds the voice engine's functions by the bytes they start with, so a Discord update either
//! still matches or leaves the library off. Never a fixed address.

/// The i16 Opus decode wrapper. Its float twin starts with the same bytes; the function each one
/// calls tells them apart.
const DECODE: &str = "41 57 41 56 56 57 53 48 83 EC 30 4C 89 CB 4D 89 C6 48 89 D7 48 89 CE 4D 85 C0 74 2F 48 81 FB FF FF FF 7F 76 2B";
/// Where the wrapper calls the decoder itself, and how the i16 decoder starts.
const DECODE_CALL: usize = 0x92;
const DECODE_INNER: &str = "55 41 54 41 55 41 56 41 57 48 83 EC 70";
/// Puts one packet in a stream's jitter buffer.
const INSERT: &str = "41 57 41 56 41 54 56 57 53 B8 C8 10 00 00 E8 ?? ?? ?? ?? 48 29 C4 48 89 CE 48 8B 41 28 0F B6 88 83 01 00 00";
/// Takes one audio packet for a user.
const RECEIVE: &str = "41 57 41 56 41 55 41 54 56 57 55 53 48 81 EC 58 01 00 00 66 44 0F 7F 84 24 40 01 00 00";

/// Offsets into the code the functions were looked for in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
   pub decode:  usize,
   pub insert:  usize,
   pub receive: usize,
}

fn pattern(text: &str) -> Vec<Option<u8>> {
   text.split(' ').map(|byte| u8::from_str_radix(byte, 16).ok()).collect()
}

fn starts(code: &[u8], at: usize, pattern: &[Option<u8>]) -> bool {
   code
      .get(at..at + pattern.len())
      .is_some_and(|bytes| bytes.iter().zip(pattern).all(|(byte, want)| want.is_none_or(|want| want == *byte)))
}

/// Whether the wrapper at `at` calls the i16 decoder.
fn calls_i16(code: &[u8], at: usize, inner: &[Option<u8>]) -> bool {
   let call = at + DECODE_CALL;
   let Some(&[0xE8, a, b, c, d]) = code.get(call..call + 5) else {
      return false;
   };
   let Ok(step) = isize::try_from(i32::from_le_bytes([a, b, c, d])) else {
      return false;
   };
   (call + 5).checked_add_signed(step).is_some_and(|target| starts(code, target, inner))
}

fn only(name: &str, hits: &[usize]) -> Result<usize, String> {
   match hits {
      [one] => Ok(*one),
      _ => Err(format!("{name} matches {} places in the voice engine, not one", hits.len())),
   }
}

/// Looks for all three in `code`.
pub fn find(code: &[u8]) -> Result<Found, String> {
   let [decode, inner, insert, receive] = [DECODE, DECODE_INNER, INSERT, RECEIVE].map(pattern);
   let (mut decodes, mut inserts, mut receives) = (Vec::new(), Vec::new(), Vec::new());
   // Functions start on 16 byte boundaries, and all three start `41 57`.
   for at in (0..code.len().saturating_sub(64)).step_by(16) {
      if code[at] != 0x41 || code[at + 1] != 0x57 {
         continue;
      }
      if starts(code, at, &decode) && calls_i16(code, at, &inner) {
         decodes.push(at);
      } else if starts(code, at, &insert) {
         inserts.push(at);
      } else if starts(code, at, &receive) {
         receives.push(at);
      }
   }
   Ok(Found {
      decode:  only("decode", &decodes)?,
      insert:  only("insert", &inserts)?,
      receive: only("receive", &receives)?,
   })
}

#[cfg(test)]
mod tests {
   use super::*;

   fn put(code: &mut [u8], at: usize, text: &str) {
      for (index, byte) in pattern(text).into_iter().enumerate() {
         code[at + index] = byte.unwrap_or(0x11);
      }
   }

   fn call(code: &mut [u8], at: usize, target: usize) {
      let from = at + DECODE_CALL;
      code[from] = 0xE8;
      let step = i32::try_from(target as isize - (from + 5) as isize).unwrap();
      code[from + 1..from + 5].copy_from_slice(&step.to_le_bytes());
   }

   fn sample() -> Vec<u8> {
      let mut code = vec![0xCC; 0x2000];
      put(&mut code, 0x100, DECODE);
      put(&mut code, 0x300, DECODE);
      put(&mut code, 0x600, INSERT);
      put(&mut code, 0x700, RECEIVE);
      put(&mut code, 0x800, DECODE_INNER);
      call(&mut code, 0x100, 0x900);
      call(&mut code, 0x300, 0x800);
      code
   }

   #[test]
   fn picks_the_i16_twin() {
      assert_eq!(find(&sample()), Ok(Found { decode: 0x300, insert: 0x600, receive: 0x700 }));
   }

   #[test]
   fn a_second_match_or_none_is_refused() {
      let mut code = sample();
      put(&mut code, 0xA00, INSERT);
      assert!(find(&code).unwrap_err().contains("insert matches 2"));
      code[0x700] = 0;
      code[0xA00] = 0;
      assert!(find(&code).unwrap_err().contains("receive matches 0"));
   }

   /// `HC_MEDIA_CORE=<discord_media_core.dll> cargo test -- --ignored` checks a real build.
   #[test]
   #[ignore = "needs Discord's voice engine"]
   fn matches_the_real_voice_engine() {
      let file = std::fs::read(std::env::var("HC_MEDIA_CORE").unwrap()).unwrap();
      let word = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
      let half = |at: usize| usize::from(u16::from_le_bytes(file[at..at + 2].try_into().unwrap()));
      let pe = word(0x3C);
      let table = pe + 24 + half(pe + 20);
      let text = (0..half(pe + 6)).map(|index| table + index * 40).find(|at| &file[*at..at + 6] == b".text\0").unwrap();
      let (rva, size, raw) = (word(text + 12), word(text + 16), word(text + 20));
      let started = std::time::Instant::now();
      let found = find(&file[raw..raw + size]).unwrap();
      println!(
         "decode {:#x} insert {:#x} receive {:#x} in {:?}",
         found.decode + rva,
         found.insert + rva,
         found.receive + rva,
         started.elapsed()
      );
   }
}
