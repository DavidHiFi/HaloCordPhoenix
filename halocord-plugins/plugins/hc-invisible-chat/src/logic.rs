//! StegCloak, the format Vencord's and Equicord's InvisibleChat use, rebuilt byte for byte so
//! hidden messages travel both ways between them and Sunbird.
//!
//! Hiding: the text gets a zero-width space on the end (the "right password" mark), is packed
//! with LZUTF8, has every bit flipped, and is encrypted with AES-256-CTR under a key PBKDF2
//! makes from the password and 8 salt bytes. The salt and the result become a stream of four
//! invisible characters, two bits each; the two pairs seen most often shrink to one character,
//! and the stream goes in front of a word of the cover text.

/// The invisible characters. The first four carry two bits each; the last two stand for a
/// doubled pair of the first four.
pub const ZWC: [char; 6] = ['\u{200c}', '\u{200d}', '\u{2061}', '\u{2062}', '\u{2063}', '\u{2064}'];
/// Added to the end of every secret, so a right password can be told from a wrong one.
pub const MARK: char = '\u{200b}';
const SALT: usize = 8;
const ROUNDS: u32 = 10_000;
/// Discord's longest message without Nitro.
pub const LIMIT: usize = 2000;

#[derive(Debug, PartialEq, Eq)]
pub enum HideError {
   /// The cover needs a space to put the stream at.
   OneWord,
   /// The secret is empty.
   Empty,
}

/// Whether `text` looks like it carries a hidden message, the test Vencord draws its lock with.
#[must_use]
pub fn looks_hidden(text: &str) -> bool {
   let chars: Vec<char> = text.chars().collect();
   chars.windows(2).any(|pair| {
      (pair[0] == ' ' && pair[1] == ZWC[0])
         || (pair[0] == ZWC[1] && pair[1] == ' ')
         || ('\u{2060}'..='\u{2064}').contains(&pair[0])
   }) && hidden_part(text).is_some()
}

/// Hides `secret` in `cover` under `password`. `salt` should differ every time; `spot` picks
/// which of the first half of the cover's words the stream goes before.
pub fn hide(
   secret: &str,
   password: &str,
   cover: &str,
   salt: [u8; SALT],
   spot: usize,
) -> Result<String, HideError> {
   if secret.is_empty() {
      return Err(HideError::Empty);
   }
   let words: Vec<&str> = cover.split(' ').collect();
   if words.len() < 2 {
      return Err(HideError::OneWord);
   }
   let mut marked = String::from(secret);
   marked.push(MARK);
   // Plain UTF-8 is valid LZUTF8, which every StegCloak reader unpacks as is.
   let mut data: Vec<u8> = marked.bytes().map(|byte| !byte).collect();
   let (iv, key) = keys(password, &salt);
   ctr(&key, &iv, &mut data);
   let mut payload = salt.to_vec();
   payload.extend_from_slice(&data);
   let stream = shrink(&to_stream(ZWC[1], &payload));
   let at = spot % (words.len() / 2).max(1);
   let mut out = String::new();
   for (index, word) in words.iter().enumerate() {
      if index > 0 {
         out.push(' ');
      }
      if index == at + 1 {
         out.push_str(&stream);
      }
      out.push_str(word);
   }
   Ok(out)
}

/// Opens the hidden part of `text` with `password`. A wrong password gives text without the
/// mark on the end; `None` means nothing readable was hidden there.
#[must_use]
pub fn reveal(text: &str, password: &str) -> Option<String> {
   let stream = expand(&hidden_part(text)?)?;
   let mut chars = stream.chars();
   let flag = chars.next()?;
   let mut bits = Vec::new();
   for ch in chars {
      let at = ZWC[..4].iter().position(|zwc| *zwc == ch)?;
      bits.push(at as u8);
   }
   let bytes: Vec<u8> = bits
      .chunks(4)
      .filter(|chunk| chunk.len() == 4)
      .map(|chunk| chunk.iter().fold(0, |acc, pair| (acc << 2) | pair))
      .collect();
   let mut data = if flag == ZWC[2] {
      bytes
   } else {
      // With an integrity check, 32 bytes of HMAC sit between the salt and the text.
      let skip = if flag == ZWC[0] { SALT + 32 } else { SALT };
      if bytes.len() < skip {
         return None;
      }
      let salt: [u8; SALT] = bytes[..SALT].try_into().ok()?;
      let (iv, key) = keys(password, &salt);
      let mut data = bytes[skip..].to_vec();
      ctr(&key, &iv, &mut data);
      data
   };
   for byte in &mut data {
      *byte = !*byte;
   }
   Some(String::from_utf8_lossy(&lz_unpack(&data)).into_owned())
}

/// Tries each password and returns the secret, without its mark, for the first that fits.
#[must_use]
pub fn open<'a>(text: &str, passwords: impl IntoIterator<Item = &'a str>) -> Option<String> {
   passwords.into_iter().find_map(|password| {
      let secret = reveal(text, password)?;
      secret.strip_suffix(MARK).map(str::to_owned)
   })
}

/// Whether Discord takes `text` as one message; it counts UTF-16 units.
#[must_use]
pub fn fits(text: &str) -> bool {
   text.encode_utf16().count() <= LIMIT
}

/// Hides with no cover words, as Vencord's "Don't use a cover" does: only a space and the
/// invisible stream.
pub fn hide_bare(secret: &str, password: &str, salt: [u8; SALT]) -> Result<String, HideError> {
   hide(secret, password, "d d", salt, 0).map(|text| text.replace('d', ""))
}

/// The saved passwords setting, split on commas the way Vencord does.
#[must_use]
pub fn passwords(setting: &str) -> Vec<String> {
   setting.split(',').map(str::trim).filter(|password| !password.is_empty()).map(str::to_owned).collect()
}

/// The run of invisible characters at the start of the last word that holds any, as StegCloak
/// finds it.
fn hidden_part(text: &str) -> Option<String> {
   let mut found = None;
   for word in text.split(' ') {
      if word.chars().any(|ch| ZWC.contains(&ch)) {
         let part: String = word.chars().take_while(|ch| ZWC.contains(ch)).collect();
         found = Some(part);
      }
   }
   found.filter(|part| !part.is_empty())
}

fn to_stream(flag: char, bytes: &[u8]) -> String {
   let mut out = String::with_capacity(bytes.len() * 12 + 3);
   out.push(flag);
   for byte in bytes {
      for shift in [6, 4, 2, 0] {
         out.push(ZWC[usize::from((byte >> shift) & 3)]);
      }
   }
   out
}

/// The pair of first-four characters each flag character stands for.
const PAIRS: [(usize, usize); 6] = [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)];

fn shrink(stream: &str) -> String {
   let chars: Vec<char> = stream.chars().collect();
   let mut doubles = [0usize; 4];
   let mut at = 0;
   while at < chars.len() {
      let mut run = 1;
      while at + run < chars.len() && chars[at + run] == chars[at] {
         run += 1;
      }
      if let Some(index) = ZWC[..4].iter().position(|zwc| *zwc == chars[at]) {
         doubles[index] += run / 2;
      }
      at += run;
   }
   let mut order = [0, 1, 2, 3];
   order.sort_by(|a, b| doubles[*b].cmp(&doubles[*a]).then(a.cmp(b)));
   let (first, second) = (order[0].min(order[1]), order[0].max(order[1]));
   let flag = PAIRS.iter().position(|pair| *pair == (first, second)).unwrap_or(0);
   let double = |index: usize| format!("{0}{0}", ZWC[index]);
   let mut out = String::new();
   out.push(ZWC[flag]);
   out.push_str(&stream.replace(&double(second), &ZWC[5].to_string()).replace(&double(first), &ZWC[4].to_string()));
   out
}

fn expand(stream: &str) -> Option<String> {
   let mut chars = stream.chars();
   let flag = chars.next()?;
   let (first, second) = PAIRS[ZWC.iter().position(|zwc| *zwc == flag)?];
   let mut out = String::new();
   for ch in chars {
      if ch == ZWC[4] {
         out.push(ZWC[first]);
         out.push(ZWC[first]);
      } else if ch == ZWC[5] {
         out.push(ZWC[second]);
         out.push(ZWC[second]);
      } else {
         out.push(ch);
      }
   }
   Some(out)
}

/// LZUTF8 unpacking. A byte `110xxxxx` or `111xxxxx` followed by a byte under 128 copies
/// `xxxxx` bytes from one or two bytes of distance back; anything else is itself.
#[must_use]
pub fn lz_unpack(input: &[u8]) -> Vec<u8> {
   let mut out: Vec<u8> = Vec::with_capacity(input.len() * 2);
   let mut at = 0;
   while at < input.len() {
      let byte = input[at];
      let long = byte >> 5 == 7;
      let room = if long { 2 } else { 1 };
      if byte >> 6 != 3 || at + room >= input.len() || input[at + 1] >> 7 == 1 {
         out.push(byte);
         at += 1;
         continue;
      }
      let length = usize::from(byte & 31);
      let distance = if long {
         (usize::from(input[at + 1]) << 8) | usize::from(input[at + 2])
      } else {
         usize::from(input[at + 1])
      };
      at += 1 + room;
      let Some(start) = out.len().checked_sub(distance) else {
         continue;
      };
      for offset in 0..length {
         out.push(out[start + offset]);
      }
   }
   out
}

/// PBKDF2-SHA512 with 10000 rounds and 48 bytes out: the first 16 are the counter, the rest
/// the key.
fn keys(password: &str, salt: &[u8]) -> ([u8; 16], [u8; 32]) {
   let mut first = salt.to_vec();
   first.extend_from_slice(&1u32.to_be_bytes());
   let mac = Hmac::new(password.as_bytes());
   let mut block = mac.sign(&first);
   let mut total = block;
   for _ in 1..ROUNDS {
      block = mac.sign(&block);
      for (sum, byte) in total.iter_mut().zip(block) {
         *sum ^= byte;
      }
   }
   let mut iv = [0; 16];
   let mut key = [0; 32];
   iv.copy_from_slice(&total[..16]);
   key.copy_from_slice(&total[16..48]);
   (iv, key)
}

struct Hmac {
   inner: [u8; 128],
   outer: [u8; 128],
}

impl Hmac {
   fn new(key: &[u8]) -> Self {
      let mut block = [0u8; 128];
      if key.len() > 128 {
         block[..64].copy_from_slice(&sha512(key));
      } else {
         block[..key.len()].copy_from_slice(key);
      }
      Self {
         inner: block.map(|byte| byte ^ 0x36),
         outer: block.map(|byte| byte ^ 0x5c),
      }
   }

   fn sign(&self, data: &[u8]) -> [u8; 64] {
      let mut inner = self.inner.to_vec();
      inner.extend_from_slice(data);
      let mut outer = self.outer.to_vec();
      outer.extend_from_slice(&sha512(&inner));
      sha512(&outer)
   }
}

const K512: [u64; 80] = [
   0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc, 0x3956c25bf348b538,
   0x59f111f1b605d019, 0x923f82a4af194f9b, 0xab1c5ed5da6d8118, 0xd807aa98a3030242, 0x12835b0145706fbe,
   0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2, 0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235,
   0xc19bf174cf692694, 0xe49b69c19ef14ad2, 0xefbe4786384f25e3, 0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65,
   0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5, 0x983e5152ee66dfab,
   0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4, 0xc6e00bf33da88fc2, 0xd5a79147930aa725,
   0x06ca6351e003826f, 0x142929670a0e6e70, 0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed,
   0x53380d139d95b3df, 0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b,
   0xa2bfe8a14cf10364, 0xa81a664bbc423001, 0xc24b8b70d0f89791, 0xc76c51a30654be30, 0xd192e819d6ef5218,
   0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8, 0x19a4c116b8d2d0c8, 0x1e376c085141ab53,
   0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8, 0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb, 0x5b9cca4f7763e373,
   0x682e6ff3d6b2b8a3, 0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec,
   0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b, 0xca273eceea26619c,
   0xd186b8c721c0c207, 0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178, 0x06f067aa72176fba, 0x0a637dc5a2c898a6,
   0x113f9804bef90dae, 0x1b710b35131c471b, 0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc,
   0x431d67c49c100d4c, 0x4cc5d4becb3e42b6, 0x597f299cfc657e2a, 0x5fcb6fab3ad6faec, 0x6c44198c4a475817,
];

#[must_use]
pub fn sha512(data: &[u8]) -> [u8; 64] {
   let mut state: [u64; 8] = [
      0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1,
      0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179,
   ];
   let mut message = data.to_vec();
   message.push(0x80);
   while message.len() % 128 != 112 {
      message.push(0);
   }
   message.extend_from_slice(&(data.len() as u128 * 8).to_be_bytes());
   for block in message.chunks(128) {
      let mut w = [0u64; 80];
      for (index, word) in block.chunks(8).enumerate() {
         w[index] = u64::from_be_bytes(word.try_into().unwrap_or([0; 8]));
      }
      for index in 16..80 {
         let s0 = w[index - 15].rotate_right(1) ^ w[index - 15].rotate_right(8) ^ (w[index - 15] >> 7);
         let s1 = w[index - 2].rotate_right(19) ^ w[index - 2].rotate_right(61) ^ (w[index - 2] >> 6);
         w[index] = w[index - 16].wrapping_add(s0).wrapping_add(w[index - 7]).wrapping_add(s1);
      }
      let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
      for index in 0..80 {
         let s1 = e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41);
         let choice = (e & f) ^ (!e & g);
         let t1 = h.wrapping_add(s1).wrapping_add(choice).wrapping_add(K512[index]).wrapping_add(w[index]);
         let s0 = a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39);
         let major = (a & b) ^ (a & c) ^ (b & c);
         let t2 = s0.wrapping_add(major);
         h = g;
         g = f;
         f = e;
         e = d.wrapping_add(t1);
         d = c;
         c = b;
         b = a;
         a = t1.wrapping_add(t2);
      }
      for (slot, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
         *slot = slot.wrapping_add(value);
      }
   }
   let mut out = [0u8; 64];
   for (chunk, value) in out.chunks_mut(8).zip(state) {
      chunk.copy_from_slice(&value.to_be_bytes());
   }
   out
}

const SBOX: [u8; 256] = [
   0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7, 0xab, 0x76,
   0xca, 0x82, 0xc9, 0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf, 0x9c, 0xa4, 0x72, 0xc0,
   0xb7, 0xfd, 0x93, 0x26, 0x36, 0x3f, 0xf7, 0xcc, 0x34, 0xa5, 0xe5, 0xf1, 0x71, 0xd8, 0x31, 0x15,
   0x04, 0xc7, 0x23, 0xc3, 0x18, 0x96, 0x05, 0x9a, 0x07, 0x12, 0x80, 0xe2, 0xeb, 0x27, 0xb2, 0x75,
   0x09, 0x83, 0x2c, 0x1a, 0x1b, 0x6e, 0x5a, 0xa0, 0x52, 0x3b, 0xd6, 0xb3, 0x29, 0xe3, 0x2f, 0x84,
   0x53, 0xd1, 0x00, 0xed, 0x20, 0xfc, 0xb1, 0x5b, 0x6a, 0xcb, 0xbe, 0x39, 0x4a, 0x4c, 0x58, 0xcf,
   0xd0, 0xef, 0xaa, 0xfb, 0x43, 0x4d, 0x33, 0x85, 0x45, 0xf9, 0x02, 0x7f, 0x50, 0x3c, 0x9f, 0xa8,
   0x51, 0xa3, 0x40, 0x8f, 0x92, 0x9d, 0x38, 0xf5, 0xbc, 0xb6, 0xda, 0x21, 0x10, 0xff, 0xf3, 0xd2,
   0xcd, 0x0c, 0x13, 0xec, 0x5f, 0x97, 0x44, 0x17, 0xc4, 0xa7, 0x7e, 0x3d, 0x64, 0x5d, 0x19, 0x73,
   0x60, 0x81, 0x4f, 0xdc, 0x22, 0x2a, 0x90, 0x88, 0x46, 0xee, 0xb8, 0x14, 0xde, 0x5e, 0x0b, 0xdb,
   0xe0, 0x32, 0x3a, 0x0a, 0x49, 0x06, 0x24, 0x5c, 0xc2, 0xd3, 0xac, 0x62, 0x91, 0x95, 0xe4, 0x79,
   0xe7, 0xc8, 0x37, 0x6d, 0x8d, 0xd5, 0x4e, 0xa9, 0x6c, 0x56, 0xf4, 0xea, 0x65, 0x7a, 0xae, 0x08,
   0xba, 0x78, 0x25, 0x2e, 0x1c, 0xa6, 0xb4, 0xc6, 0xe8, 0xdd, 0x74, 0x1f, 0x4b, 0xbd, 0x8b, 0x8a,
   0x70, 0x3e, 0xb5, 0x66, 0x48, 0x03, 0xf6, 0x0e, 0x61, 0x35, 0x57, 0xb9, 0x86, 0xc1, 0x1d, 0x9e,
   0xe1, 0xf8, 0x98, 0x11, 0x69, 0xd9, 0x8e, 0x94, 0x9b, 0x1e, 0x87, 0xe9, 0xce, 0x55, 0x28, 0xdf,
   0x8c, 0xa1, 0x89, 0x0d, 0xbf, 0xe6, 0x42, 0x68, 0x41, 0x99, 0x2d, 0x0f, 0xb0, 0x54, 0xbb, 0x16,
];

/// The 15 round keys of AES-256.
fn expand_key(key: &[u8; 32]) -> [[u8; 16]; 15] {
   let mut words = [[0u8; 4]; 60];
   for (index, word) in words.iter_mut().take(8).enumerate() {
      word.copy_from_slice(&key[index * 4..index * 4 + 4]);
   }
   let mut rcon = 1u8;
   for index in 8..60 {
      let mut temp = words[index - 1];
      if index % 8 == 0 {
         temp = [SBOX[usize::from(temp[1])] ^ rcon, SBOX[usize::from(temp[2])], SBOX[usize::from(temp[3])], SBOX[usize::from(temp[0])]];
         rcon = double(rcon);
      } else if index % 8 == 4 {
         temp = temp.map(|byte| SBOX[usize::from(byte)]);
      }
      let old = words[index - 8];
      words[index] = core::array::from_fn(|at| old[at] ^ temp[at]);
   }
   let mut keys = [[0u8; 16]; 15];
   for (round, key) in keys.iter_mut().enumerate() {
      for column in 0..4 {
         key[column * 4..column * 4 + 4].copy_from_slice(&words[round * 4 + column]);
      }
   }
   keys
}

const fn double(byte: u8) -> u8 {
   (byte << 1) ^ if byte & 0x80 == 0 { 0 } else { 0x1b }
}

fn encrypt_block(keys: &[[u8; 16]; 15], block: &mut [u8; 16]) {
   let add = |block: &mut [u8; 16], key: &[u8; 16]| {
      for (byte, part) in block.iter_mut().zip(key) {
         *byte ^= part;
      }
   };
   add(block, &keys[0]);
   for (round, key) in keys.iter().enumerate().skip(1) {
      let mut next = [0u8; 16];
      for column in 0..4 {
         for row in 0..4 {
            next[column * 4 + row] = SBOX[usize::from(block[((column + row) % 4) * 4 + row])];
         }
      }
      if round < 14 {
         for column in next.chunks_mut(4) {
            let [a, b, c, d] = [column[0], column[1], column[2], column[3]];
            let all = a ^ b ^ c ^ d;
            column[0] = a ^ all ^ double(a ^ b);
            column[1] = b ^ all ^ double(b ^ c);
            column[2] = c ^ all ^ double(c ^ d);
            column[3] = d ^ all ^ double(d ^ a);
         }
      }
      *block = next;
      add(block, key);
   }
}

/// AES-256 in counter mode, the counter counting up as one 128-bit big-endian number.
fn ctr(key: &[u8; 32], iv: &[u8; 16], data: &mut [u8]) {
   let keys = expand_key(key);
   let mut counter = u128::from_be_bytes(*iv);
   for chunk in data.chunks_mut(16) {
      let mut block = counter.to_be_bytes();
      encrypt_block(&keys, &mut block);
      for (byte, pad) in chunk.iter_mut().zip(block) {
         *byte ^= pad;
      }
      counter = counter.wrapping_add(1);
   }
}

/// 8 salt bytes from a seed, since plugins have no random source of their own.
#[must_use]
pub fn salt(seed: &[u8]) -> [u8; SALT] {
   let hash = sha512(seed);
   let mut out = [0; SALT];
   out.copy_from_slice(&hash[..SALT]);
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   fn hex(bytes: &[u8]) -> String {
      bytes.iter().map(|byte| format!("{byte:02x}")).collect()
   }

   #[test]
   fn sha512_matches_the_standard() {
      assert_eq!(
         hex(&sha512(b"abc")),
         "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
          2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
      );
   }

   #[test]
   fn aes_matches_the_standard() {
      // FIPS-197 appendix C.3.
      let key: [u8; 32] = core::array::from_fn(|index| index as u8);
      let mut block: [u8; 16] = core::array::from_fn(|index| (index as u8) * 0x11);
      encrypt_block(&expand_key(&key), &mut block);
      assert_eq!(hex(&block), "8ea2b7ca516745bfeafc49904b496089");
   }

   #[test]
   fn lzutf8_unpacks_its_own_output() {
      let packed = [
         97, 98, 99, 100, 204, 4, 32, 104, 101, 108, 108, 111, 211, 6, 195, 169, 202, 2,
      ];
      let text = "abcdabcdabcdabcd hello hello hello hello \u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}";
      assert_eq!(String::from_utf8(lz_unpack(&packed)).unwrap(), text);
      assert_eq!(lz_unpack("caf\u{e9}".as_bytes()), "caf\u{e9}".as_bytes());
   }

   #[test]
   fn reads_what_vencord_hid() {
      assert_eq!(open(HIDDEN_0, ["nope", "password"]).as_deref(), Some("meet at the usual place"));
      assert_eq!(
         open(HIDDEN_1, ["hunter2"]).as_deref(),
         Some("abcabcabcabcabcabcabcabcabcabc repeat repeat repeat")
      );
      assert_eq!(open(HIDDEN_2, ["Password"]).as_deref(), Some("caf\u{e9} \u{2603} snow"));
      assert_eq!(open(HIDDEN_0, ["Password"]), None);
      assert_eq!(reveal(PLAIN, "").as_deref(), Some("no crypt here"));
      assert!(looks_hidden(HIDDEN_0));
      assert!(!looks_hidden("just a normal message"));
   }

   #[test]
   fn hides_and_reads_back() {
      let hidden = hide("the cake is real", "pw", "a quite ordinary line", salt(b"seed"), 1).unwrap();
      assert!(hidden.starts_with("a quite "));
      assert!(hidden.ends_with("ordinary line"));
      assert!(looks_hidden(&hidden));
      assert_eq!(open(&hidden, ["x", "pw"]).as_deref(), Some("the cake is real"));
      assert_eq!(open(&hidden, ["x"]), None);
      assert_eq!(hide("s", "pw", "oneword", [0; 8], 0), Err(HideError::OneWord));
      assert_eq!(hide("", "pw", "two words", [0; 8], 0), Err(HideError::Empty));
      let short = hide("s", "pw", "two words", [1; 8], 7).unwrap();
      assert!(short.starts_with("two ") && short.ends_with("words"));
   }

   #[test]
   fn hides_without_a_cover() {
      let bare = hide_bare("quiet", "pw", salt(b"bare")).unwrap();
      assert!(bare.starts_with(' ') && bare.chars().skip(1).all(|ch| ZWC.contains(&ch)));
      assert_eq!(open(&bare, ["pw"]).as_deref(), Some("quiet"));
      assert!(fits(&bare));
      assert!(!fits(&"x".repeat(LIMIT + 1)));
   }

   #[test]
   fn splits_saved_passwords() {
      assert_eq!(passwords("password, Password ,, x"), ["password", "Password", "x"]);
      assert!(passwords(" , ").is_empty());
   }

   const HIDDEN_0: &str = "nothing to \u{200d}\u{200d}\u{200c}\u{2061}\u{200c}\u{2061}\u{200d}\
      \u{2063}\u{200d}\u{2062}\u{200c}\u{200d}\u{200c}\u{200d}\u{2062}\u{2061}\
      \u{200d}\u{2062}\u{200d}\u{2061}\u{2062}\u{2061}\u{2062}\u{2062}\u{2062}\
      \u{200c}\u{2061}\u{2063}\u{200d}\u{2061}\u{200d}\u{2062}\u{200c}\u{200d}\
      \u{200d}\u{2064}\u{200d}\u{200c}\u{2062}\u{200d}\u{200d}\u{200d}\u{2064}\
      \u{200d}\u{2062}\u{200d}\u{2061}\u{2062}\u{2062}\u{2064}\u{2062}\u{2062}\
      \u{200d}\u{2061}\u{200d}\u{2061}\u{200d}\u{2062}\u{200c}\u{2064}\u{200c}\
      \u{200d}\u{2063}\u{2062}\u{200d}\u{200d}\u{200d}\u{2062}\u{2061}\u{200d}\
      \u{200d}\u{200c}\u{2062}\u{2062}\u{200d}\u{200c}\u{2061}\u{2062}\u{2062}\
      \u{200d}\u{200d}\u{200d}\u{2062}\u{200d}\u{2064}\u{2062}\u{200c}\u{2064}\
      \u{200d}\u{200d}\u{2062}\u{2061}\u{2063}\u{2063}\u{200d}\u{200c}\u{2062}\
      \u{2063}\u{2061}\u{200d}\u{2061}\u{200c}\u{200d}\u{200c}\u{2062}\u{200d}\
      \u{2062}\u{2062}\u{2064}\u{2062}\u{200c}\u{2062}\u{200c}\u{2064}\u{2062}\
      \u{2061}\u{2062}\u{200d}\u{2062}\u{200d}\u{2062}\u{2061}\u{200c}\u{2062}\
      see here at all";
   const HIDDEN_1: &str = "just \u{2061}\u{200d}\u{200c}\u{2061}\u{200d}\u{200d}\u{2063}\u{2062}\
      \u{200d}\u{2061}\u{200d}\u{200c}\u{2061}\u{200d}\u{2061}\u{200c}\u{2062}\
      \u{200d}\u{200c}\u{2062}\u{200d}\u{200d}\u{2064}\u{2061}\u{2061}\u{2062}\
      \u{200d}\u{2061}\u{2062}\u{2061}\u{200d}\u{200d}\u{2063}\u{200c}\u{200d}\
      \u{200c}\u{2064}\u{2062}\u{200c}\u{2064}\u{2063}\u{2064}\u{2061}\u{200d}\
      \u{200d}\u{200c}\u{2062}\u{200d}\u{200c}\u{2064}\u{2063}\u{2061}\u{200d}\
      \u{200c}\u{2061}\u{2064}\u{2064}\u{2061}\u{200d}\u{200c}\u{200d}\u{2061}\
      \u{200d}\u{200c}\u{200d}\u{200c}\u{200d}\u{2062}\u{200d}\u{200c}\u{2061}\
      \u{200c}\u{2064}\u{200d}\u{200c}\u{2062}\u{200d}\u{2063}\u{200d}\u{2062}\
      \u{2063}\u{2061}\u{2062}\u{2061}\u{2061}\u{2062}\u{200d}\u{200d}a normal \
      message ok";
   const HIDDEN_2: &str = "two \u{2063}\u{200d}\u{2061}\u{200d}\u{2062}\u{2061}\u{2061}\u{2062}\
      \u{200c}\u{2061}\u{200d}\u{2061}\u{200d}\u{2062}\u{2061}\u{2064}\u{2062}\
      \u{200c}\u{2062}\u{2063}\u{2064}\u{200c}\u{200c}\u{200c}\u{200c}\u{2062}\
      \u{200c}\u{2061}\u{2061}\u{2062}\u{2061}\u{2062}\u{200d}\u{2062}\u{200c}\
      \u{2062}\u{200c}\u{2064}\u{200d}\u{2061}\u{200d}\u{200c}\u{200c}\u{2061}\
      \u{200c}\u{2062}\u{200c}\u{200d}\u{200c}\u{2061}\u{2062}\u{2061}\u{2061}\
      \u{2061}\u{2062}\u{200c}\u{2062}\u{200c}\u{2063}\u{200d}\u{200c}\u{2061}\
      \u{2062}\u{2063}\u{200c}\u{200d}\u{200c}\u{2061}\u{200c}\u{2064}\u{2061}\
      \u{2062}\u{200d}\u{2064}\u{200c}\u{200d}\u{200c}\u{2061}\u{2063}\u{2061}\
      \u{2064}\u{2062}\u{200c}\u{2061}\u{200c}\u{200d}\u{2061}\u{2062}\u{200d}\
      \u{2062}\u{2063}words";
   const PLAIN: &str = "cover \u{2064}\u{2063}\u{200d}\u{200c}\u{200d}\u{2061}\u{200d}\u{200c}\
      \u{200c}\u{2062}\u{200d}\u{2064}\u{2061}\u{200d}\u{2062}\u{200c}\u{2061}\
      \u{200c}\u{2062}\u{200d}\u{2061}\u{200c}\u{200d}\u{2063}\u{200c}\u{2064}\
      \u{2061}\u{200c}\u{2061}\u{2064}\u{200d}\u{2064}\u{2061}\u{200d}\u{200d}\
      \u{2062}\u{2061}\u{200d}\u{2063}\u{2061}\u{200c}\u{2062}\u{200d}\u{2061}\
      \u{200d}\u{2063}text words";
}
