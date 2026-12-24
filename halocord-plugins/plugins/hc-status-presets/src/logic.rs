//! The parts of StatusPresets that need no host: Discord's settings bytes and
//! clear times.

/// When a preset's status clears, as Discord's custom status dialog offers it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClearAfter {
   Never,
   Today,
   After(u64),
}

/// The lengths Discord's dialog offers, in ms.
const LENGTHS: [u64; 3] = [30 * 60_000, 60 * 60_000, 4 * 60 * 60_000];

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Status {
   pub text:       String,
   pub emoji_id:   u64,
   pub emoji_name: String,
   pub expires_at: u64,
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(bytes: &[u8]) -> String {
   let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
   for chunk in bytes.chunks(3) {
      let word = chunk.iter().enumerate().fold(0u32, |word, (at, byte)| {
         word | u32::from(*byte) << (16 - 8 * at)
      });
      for at in 0..4 {
         if at <= chunk.len() {
            out.push(char::from(ALPHABET[(word >> (18 - 6 * at)) as usize & 63]));
         } else {
            out.push('=');
         }
      }
   }
   out
}

pub fn unbase64(text: &str) -> Option<Vec<u8>> {
   let mut out = Vec::with_capacity(text.len() / 4 * 3);
   let mut word = 0u32;
   let mut bits = 0;
   for byte in text
      .bytes()
      .filter(|byte| !byte.is_ascii_whitespace() && *byte != b'=')
   {
      let value = ALPHABET.iter().position(|letter| *letter == byte)?;
      word = word << 6 | u32::try_from(value).ok()?;
      bits += 6;
      if bits >= 8 {
         bits -= 8;
         out.push(u8::try_from(word >> bits & 0xFF).ok()?);
      }
   }
   Some(out)
}

fn varint(out: &mut Vec<u8>, mut value: u64) {
   while value >= 0x80 {
      out.push(u8::try_from(value & 0x7F).unwrap_or_default() | 0x80);
      value >>= 7;
   }
   out.push(u8::try_from(value).unwrap_or_default());
}

fn bytes_field(out: &mut Vec<u8>, field: u64, bytes: &[u8]) {
   varint(out, field << 3 | 2);
   varint(out, bytes.len() as u64);
   out.extend_from_slice(bytes);
}

fn fixed_field(out: &mut Vec<u8>, field: u64, value: u64) {
   varint(out, field << 3 | 1);
   out.extend_from_slice(&value.to_le_bytes());
}

/// Discord's settings with only the custom status in them, every field written
/// even when empty so the merge on Discord's side replaces the old status
/// whole.
pub fn encode(status: &Status, created_at: u64) -> Vec<u8> {
   let mut custom = Vec::new();
   bytes_field(&mut custom, 1, status.text.as_bytes());
   fixed_field(&mut custom, 2, status.emoji_id);
   bytes_field(&mut custom, 3, status.emoji_name.as_bytes());
   fixed_field(&mut custom, 4, status.expires_at);
   fixed_field(&mut custom, 5, created_at);
   let mut settings = Vec::new();
   bytes_field(&mut settings, 2, &custom);
   let mut out = Vec::new();
   bytes_field(&mut out, 11, &settings);
   out
}

fn read_varint(bytes: &[u8], at: &mut usize) -> Option<u64> {
   let mut value = 0u64;
   for shift in (0..64).step_by(7) {
      let byte = *bytes.get(*at)?;
      *at += 1;
      value |= u64::from(byte & 0x7F) << shift;
      if byte < 0x80 {
         return Some(value);
      }
   }
   None
}

/// Each field number with its bytes, for length-delimited and fixed fields.
fn fields(bytes: &[u8]) -> Option<Vec<(u64, &[u8])>> {
   let mut out = Vec::new();
   let mut at = 0;
   while at < bytes.len() {
      let key = read_varint(bytes, &mut at)?;
      let size = match key & 7 {
         0 => {
            read_varint(bytes, &mut at)?;
            continue;
         },
         1 => 8,
         2 => usize::try_from(read_varint(bytes, &mut at)?).ok()?,
         5 => 4,
         _ => return None,
      };
      out.push((key >> 3, bytes.get(at..at.checked_add(size)?)?));
      at += size;
   }
   Some(out)
}

fn field(bytes: &[u8], number: u64) -> Option<&[u8]> {
   fields(bytes)?
      .into_iter()
      .rev()
      .find(|(each, _)| *each == number)
      .map(|(_, value)| value)
}

fn fixed(bytes: &[u8]) -> u64 {
   bytes.try_into().map(u64::from_le_bytes).unwrap_or_default()
}

/// The custom status in Discord's settings, if one is set.
pub fn decode(bytes: &[u8]) -> Option<Status> {
   let custom = field(field(bytes, 11)?, 2)?;
   let text = |number| String::from_utf8_lossy(field(custom, number).unwrap_or_default());
   Some(Status {
      text:       text(1).into_owned(),
      emoji_id:   field(custom, 2).map(fixed).unwrap_or_default(),
      emoji_name: text(3).into_owned(),
      expires_at: field(custom, 4).map(fixed).unwrap_or_default(),
   })
}

/// When a status set at `now` clears; `midnight` is the start of tomorrow on
/// this device.
pub fn expires_at(clear: ClearAfter, now: u64, midnight: u64) -> u64 {
   match clear {
      ClearAfter::Never => 0,
      ClearAfter::Today => midnight,
      ClearAfter::After(ms) => now.saturating_add(ms),
   }
}

/// The dialog's choice a status ending at `expires_at` most likely came from,
/// for keeping the status that is set now.
pub fn clear_after(expires_at: u64, now: u64, midnight: u64) -> ClearAfter {
   if expires_at == 0 {
      return ClearAfter::Never;
   }
   if expires_at == midnight {
      return ClearAfter::Today;
   }
   let left = expires_at.saturating_sub(now);
   LENGTHS
      .iter()
      .find(|length| left <= **length)
      .map_or(ClearAfter::Today, |length| ClearAfter::After(*length))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn base64_round_trips() {
      for sample in [&b""[..], b"f", b"fo", b"foo", b"foob", b"fooba", b"foobar"] {
         assert_eq!(unbase64(&base64(sample)).as_deref(), Some(sample));
      }
      assert_eq!(base64(b"foobar"), "Zm9vYmFy");
      assert_eq!(base64(b"fo"), "Zm8=");
      assert_eq!(unbase64("Zm8="), Some(b"fo".to_vec()));
      assert_eq!(unbase64("Zm*="), None);
   }

   #[test]
   fn settings_round_trip() {
      let status = Status {
         text:       "gaming".to_owned(),
         emoji_id:   0,
         emoji_name: "🎮".to_owned(),
         expires_at: 1_765_400_000_000,
      };
      let bytes = encode(&status, 1_765_300_000_000);
      assert_eq!(decode(&bytes), Some(status));
      assert_eq!(bytes[0], 11 << 3 | 2);
      assert_eq!(decode(&[]), None);
      assert_eq!(decode(&[0xFF]), None);
   }

   #[test]
   fn skips_other_settings() {
      let mut bytes = vec![8, 150, 1];
      bytes_field(&mut bytes, 5, b"voice");
      bytes.extend(encode(
         &Status {
            text: "hi".to_owned(),
            ..Status::default()
         },
         0,
      ));
      assert_eq!(
         decode(&bytes).map(|status| status.text).as_deref(),
         Some("hi")
      );
   }

   #[test]
   fn clears_like_the_dialog() {
      let now = 1_000_000;
      let midnight = 50_000_000;
      assert_eq!(expires_at(ClearAfter::Never, now, midnight), 0);
      assert_eq!(expires_at(ClearAfter::Today, now, midnight), midnight);
      assert_eq!(
         expires_at(ClearAfter::After(1_800_000), now, midnight),
         2_800_000
      );
      assert_eq!(clear_after(0, now, midnight), ClearAfter::Never);
      assert_eq!(clear_after(midnight, now, midnight), ClearAfter::Today);
      assert_eq!(
         clear_after(now + 1_000_000, now, midnight),
         ClearAfter::After(1_800_000)
      );
      assert_eq!(
         clear_after(now + 3_000_000, now, midnight),
         ClearAfter::After(3_600_000)
      );
      assert_eq!(
         clear_after(now + 20_000_000, now, midnight),
         ClearAfter::Today
      );
   }
}
