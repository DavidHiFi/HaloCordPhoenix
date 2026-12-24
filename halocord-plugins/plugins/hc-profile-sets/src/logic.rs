//! Profile sets: what is saved, how it is stored, and the requests that put it back.

/// One saved profile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Set {
   pub label:        String,
   pub display_name: Option<String>,
   /// The avatar as a `data:` link, or none for Discord's default avatar.
   pub avatar:       Option<String>,
   /// The avatar's hash when saved, so loading skips an avatar that has not changed.
   pub avatar_hash:  Option<String>,
   pub banner:       Option<String>,
   pub banner_hash:  Option<String>,
   pub bio:          Option<String>,
   pub pronouns:     Option<String>,
   pub accent:       Option<u32>,
   pub theme:        Vec<u32>,
   pub status:       Option<Status>,
   pub saved_at:     u64,
}

/// A custom status.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
   pub text:       Option<String>,
   pub emoji_name: Option<String>,
   pub emoji_id:   Option<u64>,
}

/// Which parts of a set loading puts back.
#[derive(Clone, Copy, Debug)]
#[allow(clippy::struct_excessive_bools)]
pub struct Parts {
   pub display_name: bool,
   pub avatar:       bool,
   pub banner:       bool,
   pub bio:          bool,
   pub pronouns:     bool,
   pub colors:       bool,
   pub status:       bool,
}

/// The storage key for a set called `label`.
#[must_use]
pub fn key(label: &str) -> String {
   format!("set:{}", label.trim().to_lowercase())
}

/// A set name that is short and not empty.
pub fn label(text: &str) -> Result<String, String> {
   let text = text.trim();
   if text.is_empty() {
      return Err("give the set a name".to_owned());
   }
   if text.chars().count() > 40 {
      return Err("keep the name to 40 characters".to_owned());
   }
   Ok(text.to_owned())
}

/// The link to a user's avatar or banner image.
#[must_use]
pub fn image_url(kind: &str, user: u64, hash: &str) -> String {
   let format = if hash.starts_with("a_") { "gif" } else { "png" };
   format!("https://cdn.discordapp.com/{kind}/{user}/{hash}.{format}?size=1024")
}

/// `bytes` as a `data:` link of type `mime`.
#[must_use]
pub fn data_link(mime: &str, bytes: &[u8]) -> String {
   format!("data:{mime};base64,{}", base64(bytes))
}

#[must_use]
pub fn base64(bytes: &[u8]) -> String {
   const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
   let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
   for chunk in bytes.chunks(3) {
      let n = (u32::from(chunk[0]) << 16)
         | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
         | u32::from(*chunk.get(2).unwrap_or(&0));
      for at in 0..4 {
         if at <= chunk.len() {
            out.push(char::from(TABLE[(n >> (18 - 6 * at)) as usize & 63]));
         } else {
            out.push('=');
         }
      }
   }
   out
}

/// The body for `PATCH /users/@me`: display name, avatar and banner.
#[must_use]
pub fn user_body(
   set: &Set,
   parts: Parts,
   avatar_now: Option<&str>,
   banner_now: Option<&str>,
) -> String {
   let mut fields = Vec::new();
   if parts.display_name {
      fields.push(format!("\"global_name\":{}", text_or_null(set.display_name.as_deref())));
   }
   let avatar = image(set.avatar.as_deref(), set.avatar_hash.as_deref(), avatar_now);
   if parts.avatar && let Some(value) = avatar {
      fields.push(format!("\"avatar\":{value}"));
   }
   let banner = image(set.banner.as_deref(), set.banner_hash.as_deref(), banner_now);
   if parts.banner && let Some(value) = banner {
      fields.push(format!("\"banner\":{value}"));
   }
   object(&fields)
}

/// What to send for an image: nothing when it has not changed or was too big to keep, `null`
/// for no image, or the saved picture.
fn image(saved: Option<&str>, hash: Option<&str>, now: Option<&str>) -> Option<String> {
   if hash == now {
      return None;
   }
   match (saved, hash) {
      (Some(data), _) => Some(quote(data)),
      (None, None) => Some("null".to_owned()),
      (None, Some(_)) => None,
   }
}

/// The body for `PATCH /users/@me/profile`: about me, pronouns and colours.
#[must_use]
pub fn profile_body(set: &Set, parts: Parts) -> String {
   let mut fields = Vec::new();
   if parts.bio {
      fields.push(format!("\"bio\":{}", quote(set.bio.as_deref().unwrap_or_default())));
   }
   if parts.pronouns {
      fields.push(format!("\"pronouns\":{}", quote(set.pronouns.as_deref().unwrap_or_default())));
   }
   if parts.colors {
      let accent = set.accent.map_or("null".to_owned(), |c| c.to_string());
      fields.push(format!("\"accent_color\":{accent}"));
      if set.theme.len() == 2 {
         fields.push(format!("\"theme_colors\":[{},{}]", set.theme[0], set.theme[1]));
      } else {
         fields.push("\"theme_colors\":null".to_owned());
      }
   }
   object(&fields)
}

/// The body for `PATCH /users/@me/settings`: the custom status.
#[must_use]
pub fn status_body(status: Option<&Status>) -> String {
   let Some(status) = status.filter(|status| status.text.is_some() || status.emoji_name.is_some())
   else {
      return "{\"custom_status\":null}".to_owned();
   };
   let emoji_id = status.emoji_id.map_or("null".to_owned(), |id| format!("\"{id}\""));
   format!(
      "{{\"custom_status\":{{\"text\":{},\"emoji_name\":{},\"emoji_id\":{emoji_id},\
       \"expires_at\":null}}}}",
      text_or_null(status.text.as_deref()),
      text_or_null(status.emoji_name.as_deref())
   )
}

/// The set as JSON, for storage.
#[must_use]
pub fn encode(set: &Set) -> String {
   let status = set.status.as_ref().map_or("null".to_owned(), |status| {
      format!(
         "{{\"text\":{},\"emoji_name\":{},\"emoji_id\":{}}}",
         text_or_null(status.text.as_deref()),
         text_or_null(status.emoji_name.as_deref()),
         status.emoji_id.map_or("null".to_owned(), |id| format!("\"{id}\""))
      )
   });
   let theme: Vec<String> = set.theme.iter().map(u32::to_string).collect();
   object(&[
      format!("\"label\":{}", quote(&set.label)),
      format!("\"display_name\":{}", text_or_null(set.display_name.as_deref())),
      format!("\"avatar\":{}", text_or_null(set.avatar.as_deref())),
      format!("\"avatar_hash\":{}", text_or_null(set.avatar_hash.as_deref())),
      format!("\"banner\":{}", text_or_null(set.banner.as_deref())),
      format!("\"banner_hash\":{}", text_or_null(set.banner_hash.as_deref())),
      format!("\"bio\":{}", text_or_null(set.bio.as_deref())),
      format!("\"pronouns\":{}", text_or_null(set.pronouns.as_deref())),
      format!("\"accent\":{}", set.accent.map_or("null".to_owned(), |c| c.to_string())),
      format!("\"theme\":[{}]", theme.join(",")),
      format!("\"status\":{status}"),
      format!("\"saved_at\":{}", set.saved_at),
   ])
}

/// What a set holds, for the list command.
#[must_use]
pub fn summary(set: &Set) -> String {
   let mut parts = Vec::new();
   if let Some(name) = &set.display_name {
      parts.push(format!("name \"{name}\""));
   }
   for (has, what) in [
      (set.avatar.is_some(), "avatar"),
      (set.banner.is_some(), "banner"),
      (set.bio.as_deref().is_some_and(|bio| !bio.is_empty()), "about me"),
      (set.pronouns.as_deref().is_some_and(|text| !text.is_empty()), "pronouns"),
      (set.accent.is_some() || !set.theme.is_empty(), "colours"),
      (set.status.is_some(), "status"),
   ] {
      if has {
         parts.push(what.to_owned());
      }
   }
   let what = if parts.is_empty() { "nothing set".to_owned() } else { parts.join(", ") };
   format!("**{}**: {what}, saved <t:{}:R>", set.label, set.saved_at / 1000)
}

fn object(fields: &[String]) -> String {
   format!("{{{}}}", fields.join(","))
}

fn text_or_null(text: Option<&str>) -> String {
   text.map_or("null".to_owned(), quote)
}

/// `text` as a JSON string.
#[must_use]
pub fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
         ch => out.push(ch),
      }
   }
   out.push('"');
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   const ALL: Parts = Parts {
      display_name: true,
      avatar:       true,
      banner:       true,
      bio:          true,
      pronouns:     true,
      colors:       true,
      status:       true,
   };

   fn sample() -> Set {
      Set {
         label: "Work".into(),
         display_name: Some("Sam".into()),
         avatar: Some("data:image/png;base64,AA==".into()),
         avatar_hash: Some("abc".into()),
         bio: Some("line\n\"two\"".into()),
         accent: Some(255),
         theme: vec![1, 2],
         status: Some(Status { text: Some("busy".into()), emoji_name: None, emoji_id: Some(5) }),
         saved_at: 3000,
         ..Set::default()
      }
   }

   #[test]
   fn encodes_base64() {
      assert_eq!(base64(b""), "");
      assert_eq!(base64(b"f"), "Zg==");
      assert_eq!(base64(b"fo"), "Zm8=");
      assert_eq!(base64(b"foo"), "Zm9v");
      assert_eq!(base64(b"foobar"), "Zm9vYmFy");
      assert_eq!(data_link("image/png", b"hi"), "data:image/png;base64,aGk=");
   }

   #[test]
   fn builds_image_links() {
      let gif = image_url("avatars", 7, "a_x");
      assert_eq!(gif, "https://cdn.discordapp.com/avatars/7/a_x.gif?size=1024");
      let png = image_url("banners", 7, "y");
      assert_eq!(png, "https://cdn.discordapp.com/banners/7/y.png?size=1024");
   }

   #[test]
   fn skips_an_unchanged_avatar() {
      let set = sample();
      assert_eq!(
         user_body(&set, ALL, Some("abc"), None),
         r#"{"global_name":"Sam"}"#
      );
      assert_eq!(
         user_body(&set, ALL, Some("old"), Some("b")),
         concat!(
            r#"{"global_name":"Sam","#,
            r#""avatar":"data:image/png;base64,AA==","banner":null}"#
         )
      );
      let big = Set { avatar: None, ..sample() };
      assert_eq!(user_body(&big, ALL, Some("old"), None), r#"{"global_name":"Sam"}"#);
      let none = Parts { display_name: false, avatar: false, banner: false, ..ALL };
      assert_eq!(user_body(&set, none, None, None), "{}");
   }

   #[test]
   fn builds_profile_and_status_bodies() {
      let set = sample();
      assert_eq!(
         profile_body(&set, ALL),
         concat!(
            r#"{"bio":"line\n\"two\"","pronouns":"","#,
            r#""accent_color":255,"theme_colors":[1,2]}"#
         )
      );
      assert_eq!(
         status_body(set.status.as_ref()),
         concat!(
            r#"{"custom_status":{"text":"busy","emoji_name":null,"#,
            r#""emoji_id":"5","expires_at":null}}"#
         )
      );
      assert_eq!(status_body(None), r#"{"custom_status":null}"#);
   }

   #[test]
   fn encodes_and_sums_up() {
      let out = encode(&sample());
      assert!(out.starts_with(r#"{"label":"Work","display_name":"Sam","#));
      assert!(out.contains(r#""theme":[1,2],"status":{"text":"busy","emoji_name":null,"#));
      let sum = summary(&sample());
      assert_eq!(sum, "**Work**: name \"Sam\", avatar, about me, colours, status, saved <t:3:R>");
      assert_eq!(key(" Work "), "set:work");
      assert!(label("").is_err());
   }
}
