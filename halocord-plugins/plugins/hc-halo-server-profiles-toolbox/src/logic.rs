//! A copied server profile and the requests that paste or reset one, with no Discord calls.

/// A server profile as Copy keeps it. Pictures are kept as their hashes in `guild`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Copied {
   pub guild:    u64,
   pub nick:     Option<String>,
   pub pronouns: Option<String>,
   pub bio:      Option<String>,
   pub avatar:   Option<String>,
   pub banner:   Option<String>,
}

/// What happens to a picture on paste: a new one as a `data:` URI, none (reset), or left alone
/// because the copied one couldn't be downloaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picture {
   Set(String),
   Clear,
   Keep,
}

fn filled(text: Option<&str>) -> Option<&str> {
   text.filter(|text| !text.trim().is_empty())
}

fn extension(hash: &str) -> &'static str {
   if hash.starts_with("a_") { "gif" } else { "png" }
}

/// The address of a server picture.
#[must_use]
pub fn avatar_url(guild: u64, user: u64, hash: &str) -> String {
   format!(
      "https://cdn.discordapp.com/guilds/{guild}/users/{user}/avatars/{hash}.{}?size=1024",
      extension(hash)
   )
}

/// The address of a server banner.
#[must_use]
pub fn banner_url(guild: u64, user: u64, hash: &str) -> String {
   format!(
      "https://cdn.discordapp.com/guilds/{guild}/users/{user}/banners/{hash}.{}?size=1024",
      extension(hash)
   )
}

/// `text` as a JSON string.
#[must_use]
pub fn json_string(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

fn json_or_null(text: Option<&str>) -> String {
   text.map_or_else(|| "null".to_owned(), json_string)
}

fn picture_field(key: &str, picture: &Picture) -> Option<String> {
   match picture {
      Picture::Set(uri) => Some(format!("\"{key}\":{}", json_string(uri))),
      Picture::Clear => Some(format!("\"{key}\":null")),
      Picture::Keep => None,
   }
}

/// The `PATCH /guilds/{id}/members/@me` body that pastes `copied`'s nickname and picture.
#[must_use]
pub fn member_body(copied: &Copied, avatar: &Picture) -> String {
   let mut fields = vec![format!("\"nick\":{}", json_or_null(filled(copied.nick.as_deref())))];
   fields.extend(picture_field("avatar", avatar));
   format!("{{{}}}", fields.join(","))
}

/// The `PATCH /guilds/{id}/profile/@me` body that pastes `copied`'s bio, pronouns and banner.
#[must_use]
pub fn profile_body(copied: &Copied, banner: &Picture) -> String {
   let mut fields = vec![
      format!("\"bio\":{}", json_string(filled(copied.bio.as_deref()).unwrap_or_default())),
      format!(
         "\"pronouns\":{}",
         json_string(filled(copied.pronouns.as_deref()).unwrap_or_default())
      ),
   ];
   fields.extend(picture_field("banner", banner));
   format!("{{{}}}", fields.join(","))
}

/// What Reset sends: an empty profile, which is what pasting an empty copy sends.
#[must_use]
pub fn reset_bodies() -> (String, String) {
   let empty = Copied::default();
   (member_body(&empty, &Picture::Clear), profile_body(&empty, &Picture::Clear))
}

/// Copy's clipboard text, the JSON HaloCord's plugin put there.
#[must_use]
pub fn clipboard(copied: &Copied) -> String {
   format!(
      "{{\"nick\":{},\"pronouns\":{},\"bio\":{}}}",
      json_or_null(filled(copied.nick.as_deref())),
      json_or_null(filled(copied.pronouns.as_deref())),
      json_or_null(filled(copied.bio.as_deref()))
   )
}

fn shown(text: Option<&str>, empty: &str) -> String {
   match filled(text) {
      Some(text) => {
         let one_line = text.replace(['\n', '\r'], " ");
         let mut short: String = one_line.chars().take(60).collect();
         if one_line.chars().count() > 60 {
            short.push('\u{2026}');
         }
         format!("\"{short}\"")
      },
      None => empty.to_owned(),
   }
}

/// The confirm box's text for pasting `copied` into `target`.
#[must_use]
pub fn paste_summary(copied: &Copied, target: &str) -> String {
   format!(
      "This changes your server profile in {target} for everyone there, right away.\n\
       Nickname: {}\nPronouns: {}\nBio: {}\nServer picture: {}\nServer banner: {}",
      shown(copied.nick.as_deref(), "none"),
      shown(copied.pronouns.as_deref(), "none"),
      shown(copied.bio.as_deref(), "none"),
      if filled(copied.avatar.as_deref()).is_some() { "the copied one" } else { "none" },
      if filled(copied.banner.as_deref()).is_some() { "the copied one" } else { "none" },
   )
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `bytes` in standard base64 with padding.
#[must_use]
pub fn base64(bytes: &[u8]) -> String {
   let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
   for chunk in bytes.chunks(3) {
      let b = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
      let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
      for (index, shift) in [18, 12, 6, 0].into_iter().enumerate() {
         if index <= chunk.len() {
            out.push(char::from(BASE64[((n >> shift) & 63) as usize]));
         } else {
            out.push('=');
         }
      }
   }
   out
}

/// The picture type of `bytes` by its first bytes, for its `data:` URI.
#[must_use]
pub fn image_type(bytes: &[u8]) -> Option<&'static str> {
   match bytes {
      [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
      [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
      [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
      [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
      _ => None,
   }
}

/// `bytes` as a `data:` URI Discord takes for a picture, or none when they aren't one.
#[must_use]
pub fn data_uri(bytes: &[u8]) -> Option<String> {
   image_type(bytes).map(|kind| format!("data:{kind};base64,{}", base64(bytes)))
}

#[cfg(test)]
mod tests {
   use super::*;

   fn copied() -> Copied {
      Copied {
         guild:    1,
         nick:     Some("Nick \"N\"".to_owned()),
         pronouns: Some("they/them".to_owned()),
         bio:      Some("line one\nline two".to_owned()),
         avatar:   Some("a_abc".to_owned()),
         banner:   None,
      }
   }

   #[test]
   fn member_body_sets_or_keeps_the_picture() {
      assert_eq!(
         member_body(&copied(), &Picture::Set("data:image/png;base64,AA==".to_owned())),
         "{\"nick\":\"Nick \\\"N\\\"\",\"avatar\":\"data:image/png;base64,AA==\"}"
      );
      assert_eq!(member_body(&copied(), &Picture::Keep), "{\"nick\":\"Nick \\\"N\\\"\"}");
      assert_eq!(member_body(&Copied::default(), &Picture::Clear), "{\"nick\":null,\"avatar\":null}");
   }

   #[test]
   fn profile_body_sends_empty_text_for_none() {
      assert_eq!(
         profile_body(&copied(), &Picture::Clear),
         "{\"bio\":\"line one\\nline two\",\"pronouns\":\"they/them\",\"banner\":null}"
      );
      assert_eq!(profile_body(&Copied::default(), &Picture::Keep), "{\"bio\":\"\",\"pronouns\":\"\"}");
   }

   #[test]
   fn reset_empties_everything() {
      let (member, profile) = reset_bodies();
      assert_eq!(member, "{\"nick\":null,\"avatar\":null}");
      assert_eq!(profile, "{\"bio\":\"\",\"pronouns\":\"\",\"banner\":null}");
   }

   #[test]
   fn blank_text_counts_as_none() {
      let blank = Copied {
         nick: Some("   ".to_owned()),
         ..Copied::default()
      };
      assert_eq!(member_body(&blank, &Picture::Keep), "{\"nick\":null}");
      assert_eq!(clipboard(&blank), "{\"nick\":null,\"pronouns\":null,\"bio\":null}");
   }

   #[test]
   fn clipboard_is_halocords_json() {
      assert_eq!(
         clipboard(&copied()),
         "{\"nick\":\"Nick \\\"N\\\"\",\"pronouns\":\"they/them\",\"bio\":\"line one\\nline two\"}"
      );
   }

   #[test]
   fn summary_names_each_field() {
      let text = paste_summary(&copied(), "Test Server");
      assert!(text.contains("in Test Server for everyone"));
      assert!(text.contains("Nickname: \"Nick \"N\"\""));
      assert!(text.contains("Bio: \"line one line two\""));
      assert!(text.contains("Server picture: the copied one"));
      assert!(text.contains("Server banner: none"));
      let long = Copied {
         bio: Some("x".repeat(100)),
         ..Copied::default()
      };
      assert!(paste_summary(&long, "S").contains(&format!("\"{}\u{2026}\"", "x".repeat(60))));
   }

   #[test]
   fn urls_follow_the_hash() {
      assert_eq!(
         avatar_url(1, 2, "a_abc"),
         "https://cdn.discordapp.com/guilds/1/users/2/avatars/a_abc.gif?size=1024"
      );
      assert_eq!(
         banner_url(1, 2, "abc"),
         "https://cdn.discordapp.com/guilds/1/users/2/banners/abc.png?size=1024"
      );
   }

   #[test]
   fn base64_matches_the_standard() {
      assert_eq!(base64(b""), "");
      assert_eq!(base64(b"f"), "Zg==");
      assert_eq!(base64(b"fo"), "Zm8=");
      assert_eq!(base64(b"foo"), "Zm9v");
      assert_eq!(base64(b"foobar"), "Zm9vYmFy");
      assert_eq!(base64(&[0xFF, 0xEE]), "/+4=");
   }

   #[test]
   fn data_uri_only_for_pictures() {
      assert_eq!(
         data_uri(&[0x89, b'P', b'N', b'G']).as_deref(),
         Some("data:image/png;base64,iVBORw==")
      );
      assert_eq!(image_type(b"GIF89a"), Some("image/gif"));
      assert_eq!(image_type(b"RIFF\0\0\0\0WEBPVP8"), Some("image/webp"));
      assert_eq!(data_uri(b"<html>"), None);
   }
}
