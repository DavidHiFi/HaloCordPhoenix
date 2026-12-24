//! PetPet's logic: the frame sizes, the hand pictures' addresses, avatar links and the
//! message JSON. The picture work itself is in `making.rs`.

/// How many hand pictures the pat runs through.
pub const FRAMES: usize = 10;
/// The frame delay used when none is asked for, in milliseconds.
pub const DEFAULT_DELAY_MS: i64 = 20;
/// The GIF size used when none is asked for, in pixels.
pub const DEFAULT_SIZE: i64 = 128;
/// The smallest GIF `/petpet` will make, in pixels.
pub const SMALLEST: i64 = 16;
/// The largest GIF `/petpet` will make, in pixels. Bigger makes a heavy file and works
/// the plugin hard, so it stops there.
pub const LARGEST: i64 = 512;

/// Where one hand picture lives: VenPlugs' petpet frames, the same pictures the
/// original loads.
#[must_use]
pub fn hand_url(at: usize) -> String {
   format!("https://raw.githubusercontent.com/VenPlugs/petpet/main/frames/pet{at}.gif")
}

/// The delay to use, in milliseconds: at least 20 (shorter does not show), rounded to
/// the nearest ten the way GIF delays are stored.
#[must_use]
pub fn delay_ms(asked: Option<i64>) -> u32 {
   let asked = asked.unwrap_or(DEFAULT_DELAY_MS);
   let rounded = (asked / 10) * 10 + if asked.rem_euclid(10) >= 5 { 10 } else { 0 };
   u32::try_from(rounded.max(DEFAULT_DELAY_MS)).unwrap_or(u32::MAX)
}

/// The GIF size to make, in pixels, kept between [`SMALLEST`] and [`LARGEST`].
#[must_use]
pub fn size(asked: Option<i64>) -> u32 {
   u32::try_from(asked.unwrap_or(DEFAULT_SIZE).clamp(SMALLEST, LARGEST)).unwrap_or(128)
}

/// Where the patted picture sits in frame `at` of a `size` by `size` GIF, as
/// (x, y, width, height): it squashes down as the hand comes down, then rises again.
/// The same shape the original draws.
#[must_use]
pub fn frame_box(at: usize, size: u32) -> (u32, u32, u32, u32) {
   let half = FRAMES / 2;
   let step = if at < half { at } else { FRAMES - at };
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "within the GIF")]
   let (x, y) = (
      (((1.0 - (0.8 + step as f64 * 0.02)) * 0.5 + 0.1) * f64::from(size)) as u32,
      ((1.0 - (0.8 - step as f64 * 0.05) - 0.08) * f64::from(size)) as u32,
   );
   let x = x.min(size.saturating_sub(1));
   let y = y.min(size.saturating_sub(1));
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "within the GIF")]
   let (width, height) = (
      ((0.8 + step as f64 * 0.02) * f64::from(size)).round() as u32,
      ((0.8 - step as f64 * 0.05) * f64::from(size)).round() as u32,
   );
   // The original lets the canvas clip the picture; here the box stays inside.
   (x, y, width.max(1).min(size - x), height.max(1).min(size - y))
}

/// The file ending an avatar hash is served as: animated avatars (hash starting `a_`)
/// are GIFs, the rest PNGs.
#[must_use]
pub fn avatar_ending(hash: &str) -> &'static str {
   if hash.starts_with("a_") { "gif" } else { "png" }
}

/// A person's normal avatar at `size` pixels.
#[must_use]
pub fn avatar_url(user: u64, hash: &str, size: u32) -> String {
   format!(
      "https://cdn.discordapp.com/avatars/{user}/{hash}.{}?size={size}",
      avatar_ending(hash)
   )
}

/// A person's server avatar at `size` pixels.
#[must_use]
pub fn guild_avatar_url(guild: u64, user: u64, hash: &str, size: u32) -> String {
   format!(
      "https://cdn.discordapp.com/guilds/{guild}/users/{user}/avatars/{hash}.{}?size={size}",
      avatar_ending(hash)
   )
}

/// `text` as a JSON string, quotes included.
#[must_use]
pub fn quoted(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         letter if (letter as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", letter as u32)),
         letter => out.push(letter),
      }
   }
   out.push('"');
   out
}

/// The body of the message that sends `filename`, the one attachment `send-multipart`
/// numbers 0.
#[must_use]
pub fn payload(filename: &str, nonce: u64) -> String {
   format!(
      "{{\"content\":\"\",\"nonce\":\"{nonce}\",\"attachments\":[{{\"id\":0,\"filename\":{}}}]}}",
      quoted(filename)
   )
}

/// `bytes` as a size people read.
#[must_use]
pub fn size_text(bytes: usize) -> String {
   if bytes >= 1 << 20 {
      #[expect(clippy::cast_precision_loss, reason = "shown to one decimal")]
      let megabytes = bytes as f64 / f64::from(1u32 << 20);
      format!("{megabytes:.1} MB")
   } else {
      format!("{} KB", bytes.div_ceil(1024))
   }
}

/// The question shown before sending.
#[must_use]
pub fn question(width: u32, height: u32, bytes: usize) -> String {
   format!("Send a petpet GIF of {width} by {height} ({}) here?", size_text(bytes))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn hand_addresses_count() {
      assert!(hand_url(0).ends_with("pet0.gif"));
      assert!(hand_url(FRAMES - 1).ends_with("pet9.gif"));
   }

   #[test]
   fn delays_round_and_floor() {
      assert_eq!(delay_ms(None), 20);
      assert_eq!(delay_ms(Some(1)), 20);
      assert_eq!(delay_ms(Some(24)), 20);
      assert_eq!(delay_ms(Some(26)), 30);
      assert_eq!(delay_ms(Some(100)), 100);
   }

   #[test]
   fn sizes_clamp() {
      assert_eq!(size(None), 128);
      assert_eq!(size(Some(4)), 16);
      assert_eq!(size(Some(9999)), 512);
      assert_eq!(size(Some(200)), 200);
   }

   #[test]
   fn frames_squash_mid_pat() {
      let first = frame_box(0, 128);
      let middle = frame_box(5, 128);
      let last = frame_box(9, 128);
      // The picture is shortest at the pat's bottom and back up towards the ends.
      assert!(middle.3 < last.3 && last.3 < first.3);
      // Everything stays inside the GIF.
      for (x, y, w, h) in [first, middle, last] {
         assert!(x + w <= 128 && y + h <= 128, "{x} {y} {w} {h}");
      }
   }

   #[test]
   fn avatar_links() {
      assert_eq!(avatar_ending("a_abc"), "gif");
      assert_eq!(avatar_ending("abc"), "png");
      assert_eq!(
         avatar_url(7, "hash", 2048),
         "https://cdn.discordapp.com/avatars/7/hash.png?size=2048"
      );
      assert_eq!(
         guild_avatar_url(3, 7, "a_hash", 2048),
         "https://cdn.discordapp.com/guilds/3/users/7/avatars/a_hash.gif?size=2048"
      );
   }

   #[test]
   fn builds_the_payload() {
      assert_eq!(
         payload("petpet.gif", 9),
         "{\"content\":\"\",\"nonce\":\"9\",\"attachments\":[{\"id\":0,\"filename\":\"petpet.gif\"}]}"
      );
      assert_eq!(size_text(2048), "2 KB");
      assert!(question(128, 128, 2048).contains("petpet GIF of 128 by 128 (2 KB)"));
   }
}
