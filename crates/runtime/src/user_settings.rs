//! Discord's synced settings, the `PreloadedUserSettings` protobuf.
//!
//! Phoenix caches it (`user_settings_proto`, key `settings.preloaded`), and
//! Discord's own settings pages change it with a partial protobuf: a `PATCH`
//! of [`PATH`], which Discord merges into the saved settings and sends back
//! to every session of the account, this client's included.
//!
//! Fields used: `status` (11) `show_current_game` (3, a `BoolValue`),
//! `localization` (12) `locale` (1, a `StringValue`), and
//! `audio_context_settings` (16): `user` (1) and `stream` (2), each a map from
//! a user id (`fixed64`) to its audio (muted 1, volume 2 as a `float` in
//! percent, modified 3 as `fixed64` milliseconds, soundboard muted 4).

use base64::{
   Engine as _,
   engine::general_purpose::STANDARD,
};

/// The query reading the protobuf out of the cache.
pub const QUERY: &str = "SELECT v FROM user_settings_proto WHERE k = 'settings.preloaded'";
/// Where a partial protobuf goes, as JSON `{"settings": base64}`.
pub const PATH: &str = "/users/@me/settings-proto/1";

/// Someone's saved audio in one context.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Audio {
   pub muted:            bool,
   /// In percent, 100 as they come.
   pub volume:           f32,
   pub soundboard_muted: bool,
}

impl Audio {
   /// What Discord plays for someone with nothing saved.
   pub const DEFAULT: Self = Self {
      muted:            false,
      volume:           100.0,
      soundboard_muted: false,
   };
}

/// Which map of `audio_context_settings`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Context {
   /// Their voice.
   Voice = 1,
   /// Their Go Live stream's sound.
   Stream = 2,
}

enum Field<'a> {
   Varint(u64),
   Fixed64([u8; 8]),
   Fixed32([u8; 4]),
   Bytes(&'a [u8]),
}

/// Each field of `proto`, or `None` when any of it does not decode.
fn fields(mut proto: &[u8]) -> Option<Vec<(u64, Field<'_>)>> {
   let mut out = Vec::new();
   while !proto.is_empty() {
      let key = varint(&mut proto)?;
      let field = match key & 7 {
         0 => Field::Varint(varint(&mut proto)?),
         1 => {
            let (bytes, rest) = proto.split_first_chunk::<8>()?;
            proto = rest;
            Field::Fixed64(*bytes)
         },
         5 => {
            let (bytes, rest) = proto.split_first_chunk::<4>()?;
            proto = rest;
            Field::Fixed32(*bytes)
         },
         2 => {
            let len = usize::try_from(varint(&mut proto)?).ok()?;
            let (bytes, rest) = proto.split_at_checked(len)?;
            proto = rest;
            Field::Bytes(bytes)
         },
         _ => return None,
      };
      out.push((key >> 3, field));
   }
   Some(out)
}

fn varint(proto: &mut &[u8]) -> Option<u64> {
   let mut value = 0u64;
   for shift in (0..64).step_by(7) {
      let (&byte, rest) = proto.split_first()?;
      *proto = rest;
      value |= u64::from(byte & 0x7F) << shift;
      if byte < 0x80 {
         return Some(value);
      }
   }
   None
}

/// The last length-delimited field `number` of `proto`, the one a reader
/// keeps (protobuf merges repeats of a message, but these hold one value).
fn message(proto: &[u8], number: u64) -> Option<&[u8]> {
   fields(proto)?.into_iter().rev().find_map(|(at, field)| {
      match field {
         Field::Bytes(bytes) if at == number => Some(bytes),
         _ => None,
      }
   })
}

/// `person`'s saved audio in `context`, `Some(None)` when nothing is saved
/// for them (Discord plays them at [`Audio::DEFAULT`]), `None` when the
/// protobuf does not read.
#[must_use]
pub fn audio(proto: &[u8], context: Context, person: u64) -> Option<Option<Audio>> {
   let mut found = None;
   for (number, field) in fields(proto)? {
      let (16, Field::Bytes(contexts)) = (number, field) else {
         continue;
      };
      for (kind, entry) in fields(contexts)? {
         let Field::Bytes(entry) = entry else {
            continue;
         };
         if kind != context as u64 {
            continue;
         }
         let mut user = None;
         let mut value = None;
         for (number, field) in fields(entry)? {
            match (number, field) {
               (1, Field::Fixed64(bytes)) => user = Some(u64::from_le_bytes(bytes)),
               (1, Field::Varint(id)) => user = Some(id),
               (2, Field::Bytes(bytes)) => value = Some(bytes),
               _ => {},
            }
         }
         if user != Some(person) {
            continue;
         }
         // Protobuf leaves zero and false out: a saved entry without a
         // volume is silence.
         let mut audio = Audio {
            muted:            false,
            volume:           0.0,
            soundboard_muted: false,
         };
         for (number, field) in fields(value.unwrap_or_default())? {
            match (number, field) {
               (1, Field::Varint(on)) => audio.muted = on != 0,
               (2, Field::Fixed32(bytes)) => audio.volume = f32::from_le_bytes(bytes),
               (4, Field::Varint(on)) => audio.soundboard_muted = on != 0,
               _ => {},
            }
         }
         // A later entry for the same key replaces an earlier one.
         found = Some(audio);
      }
   }
   Some(found)
}

/// `localization.locale`, like `en-US`.
#[must_use]
pub fn locale(proto: &[u8]) -> Option<String> {
   let value = message(message(message(proto, 12)?, 1)?, 1)?;
   String::from_utf8(value.to_vec()).ok()
}

/// `status.show_current_game`, which Discord takes as on when unset.
#[must_use]
pub fn shows_current_game(proto: &[u8]) -> Option<bool> {
   let Some(status) = message(proto, 11) else {
      return Some(true);
   };
   let Some(value) = message(status, 3) else {
      return Some(true);
   };
   Some(
      fields(value)?
         .into_iter()
         .any(|(number, field)| number == 1 && matches!(field, Field::Varint(on) if on != 0)),
   )
}

fn put_varint(out: &mut Vec<u8>, mut value: u64) {
   loop {
      let byte = (value & 0x7F) as u8;
      value >>= 7;
      if value == 0 {
         out.push(byte);
         return;
      }
      out.push(byte | 0x80);
   }
}

fn put_bytes(out: &mut Vec<u8>, number: u64, bytes: &[u8]) {
   put_varint(out, number << 3 | 2);
   put_varint(out, bytes.len() as u64);
   out.extend_from_slice(bytes);
}

/// The JSON body of a `PATCH` to [`PATH`] carrying `proto`.
fn body(proto: &[u8]) -> String {
   serde_json::json!({ "settings": STANDARD.encode(proto) }).to_string()
}

/// The body that saves `audio` for `person` in `context`, stamped
/// `modified_ms`. A map entry replaces the one with its key, so every field
/// of the person's audio goes, not only the changed one.
#[must_use]
pub fn audio_patch(context: Context, person: u64, audio: Audio, modified_ms: u64) -> String {
   let mut value = Vec::new();
   if audio.muted {
      put_varint(&mut value, 1 << 3);
      put_varint(&mut value, 1);
   }
   put_varint(&mut value, 2 << 3 | 5);
   value.extend_from_slice(&audio.volume.to_le_bytes());
   put_varint(&mut value, 3 << 3 | 1);
   value.extend_from_slice(&modified_ms.to_le_bytes());
   if audio.soundboard_muted {
      put_varint(&mut value, 4 << 3);
      put_varint(&mut value, 1);
   }
   let mut entry = Vec::new();
   put_varint(&mut entry, 1 << 3 | 1);
   entry.extend_from_slice(&person.to_le_bytes());
   put_bytes(&mut entry, 2, &value);
   let mut contexts = Vec::new();
   put_bytes(&mut contexts, context as u64, &entry);
   let mut proto = Vec::new();
   put_bytes(&mut proto, 16, &contexts);
   body(&proto)
}

/// The body that sets `status.show_current_game` to `on`.
#[must_use]
pub fn show_current_game_patch(on: bool) -> String {
   let mut value = Vec::new();
   if on {
      put_varint(&mut value, 1 << 3);
      put_varint(&mut value, 1);
   }
   let mut status = Vec::new();
   put_bytes(&mut status, 3, &value);
   let mut proto = Vec::new();
   put_bytes(&mut proto, 11, &status);
   body(&proto)
}

#[cfg(test)]
mod tests {
   use super::*;

   fn decoded(body: &str) -> Vec<u8> {
      let json = serde_json::from_str::<serde_json::Value>(body).unwrap();
      STANDARD.decode(json["settings"].as_str().unwrap()).unwrap()
   }

   #[test]
   fn audio_written_reads_back() {
      let (person, other) = (900_000_000_000_000_401, 900_000_000_000_000_402);
      let saved = Audio {
         muted:            true,
         volume:           35.0,
         soundboard_muted: false,
      };
      let proto = decoded(&audio_patch(Context::Voice, person, saved, 1_700_000_000_000));
      assert_eq!(audio(&proto, Context::Voice, person), Some(Some(saved)));
      assert_eq!(audio(&proto, Context::Stream, person), Some(None));
      assert_eq!(audio(&proto, Context::Voice, other), Some(None));
      assert_eq!(audio(&[0xff], Context::Voice, person), None);
   }

   #[test]
   fn the_last_entry_for_a_person_counts() {
      let person = 900_000_000_000_000_403;
      let mut proto = decoded(&audio_patch(Context::Stream, person, Audio::DEFAULT, 1));
      let later = Audio {
         volume: 150.0,
         ..Audio::DEFAULT
      };
      proto.extend(decoded(&audio_patch(Context::Stream, person, later, 2)));
      assert_eq!(audio(&proto, Context::Stream, person), Some(Some(later)));
   }

   #[test]
   fn game_activity_and_locale() {
      let on = decoded(&show_current_game_patch(true));
      let off = decoded(&show_current_game_patch(false));
      assert_eq!(shows_current_game(&on), Some(true));
      assert_eq!(shows_current_game(&off), Some(false));
      assert_eq!(shows_current_game(&[]), Some(true));
      let mut inner = Vec::new();
      put_bytes(&mut inner, 1, b"en-GB");
      let mut localization = Vec::new();
      put_bytes(&mut localization, 1, &inner);
      let mut proto = Vec::new();
      put_bytes(&mut proto, 12, &localization);
      assert_eq!(locale(&proto).as_deref(), Some("en-GB"));
      assert_eq!(locale(&on), None);
   }
}
