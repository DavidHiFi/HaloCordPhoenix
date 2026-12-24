//! What Profile Copy changes on your profile, as the JSON bodies Discord takes,
//! with no Sunbird calls, so it tests on the host.

/// The parts of a profile this plugin copies, as `/users/{id}/profile` gives them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
   pub name:     Option<String>,
   /// The avatar's hash, not the picture.
   pub avatar:   Option<String>,
   /// The banner's hash, not the picture.
   pub banner:   Option<String>,
   pub bio:      Option<String>,
   pub pronouns: Option<String>,
   pub accent:   Option<i64>,
   pub theme:    Option<Vec<i64>>,
}

/// Which parts to copy, and whether a part they don't have clears yours.
#[derive(Clone, Copy, Debug)]
#[expect(clippy::struct_excessive_bools, reason = "one switch per setting")]
pub struct Pick {
   pub name:     bool,
   pub avatar:   bool,
   pub banner:   bool,
   pub bio:      bool,
   pub pronouns: bool,
   pub colors:   bool,
   pub clear:    bool,
}

impl Pick {
   /// Every part, clearing what is missing: what a backup needs to put a profile back exactly.
   pub const ALL: Self = Self {
      name:     true,
      avatar:   true,
      banner:   true,
      bio:      true,
      pronouns: true,
      colors:   true,
      clear:    true,
   };
}

/// The avatar and banner pictures as `data:` URIs, when they were fetched.
#[derive(Clone, Debug, Default)]
pub struct Images {
   pub avatar: Option<String>,
   pub banner: Option<String>,
}

/// One JSON field of a change: left alone, set, or cleared with `clear` (`null` or `""`).
fn field(on: bool, value: Option<String>, had: bool, pick: Pick, clear: &str) -> Option<String> {
   if !on {
      return None;
   }
   match value {
      Some(value) => Some(value),
      None if !had && pick.clear => Some(clear.to_owned()),
      None => None,
   }
}

fn object(fields: &[(&str, Option<String>)]) -> Option<String> {
   let set: Vec<String> = fields
      .iter()
      .filter_map(|(key, value)| value.as_ref().map(|value| format!("{}:{value}", quote(key))))
      .collect();
   (!set.is_empty()).then(|| format!("{{{}}}", set.join(",")))
}

/// The body for `PATCH /users/@me`, or `None` when nothing there changes. A picture that has a
/// hash but no fetched image is left alone, never cleared.
#[must_use]
pub fn user_patch(from: &Profile, pick: Pick, images: &Images) -> Option<String> {
   object(&[
      ("global_name", field(pick.name, from.name.as_deref().map(quote), from.name.is_some(), pick, "null")),
      ("avatar", field(pick.avatar, images.avatar.as_deref().map(quote), from.avatar.is_some(), pick, "null")),
   ])
}

/// The body for `PATCH /users/@me/profile`, or `None` when nothing there changes.
#[must_use]
pub fn profile_patch(from: &Profile, pick: Pick, images: &Images) -> Option<String> {
   let theme = from.theme.as_ref().map(|colors| {
      format!("[{}]", colors.iter().map(i64::to_string).collect::<Vec<_>>().join(","))
   });
   object(&[
      ("bio", field(pick.bio, from.bio.as_deref().map(quote), from.bio.is_some(), pick, "\"\"")),
      (
         "pronouns",
         field(pick.pronouns, from.pronouns.as_deref().map(quote), from.pronouns.is_some(), pick, "\"\""),
      ),
      ("accent_color", field(pick.colors, from.accent.map(|color| color.to_string()), from.accent.is_some(), pick, "null")),
      ("theme_colors", field(pick.colors, theme, from.theme.is_some(), pick, "null")),
      ("banner", field(pick.banner, images.banner.as_deref().map(quote), from.banner.is_some(), pick, "null")),
   ])
}

/// One game on a profile widget.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Game {
   pub id:      String,
   pub comment: Option<String>,
   pub tags:    Vec<String>,
}

/// One list of games on a profile, like the favourite game or the ones being played.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Widget {
   pub id:    String,
   pub kind:  String,
   pub games: Vec<Game>,
}

/// The body for `PUT /users/@me/widgets`, which replaces every widget at once. Discord wants the
/// games inside `data`, unlike the shape a profile reads back.
#[must_use]
pub fn widgets_body(widgets: &[Widget]) -> String {
   let widgets: Vec<String> = widgets
      .iter()
      .map(|widget| {
         let games: Vec<String> = widget
            .games
            .iter()
            .map(|game| {
               let tags: Vec<String> = game.tags.iter().map(|tag| quote(tag)).collect();
               let comment = game
                  .comment
                  .as_deref()
                  .map(|comment| format!(r#""comment":{},"#, quote(comment)))
                  .unwrap_or_default();
               format!(r#"{{"game_id":{},{comment}"tags":[{}]}}"#, quote(&game.id), tags.join(","))
            })
            .collect();
         let kind = quote(&widget.kind);
         format!(
            r#"{{"id":{},"type":{kind},"data":{{"type":{kind},"games":[{}]}}}}"#,
            quote(&widget.id),
            games.join(",")
         )
      })
      .collect();
   format!(r#"{{"widgets":[{}]}}"#, widgets.join(","))
}

/// The stored backup: both bodies that put the profile back, under `user` and `profile`.
#[must_use]
pub fn backup(user: Option<&str>, profile: Option<&str>, saved_at: u64) -> String {
   format!(
      r#"{{"user":{},"profile":{},"savedAt":{saved_at}}}"#,
      user.unwrap_or("null"),
      profile.unwrap_or("null")
   )
}

/// Where Discord's CDN keeps a picture, animated ones as GIFs.
#[must_use]
pub fn cdn(kind: &str, user: u64, hash: &str) -> String {
   let ending = if hash.starts_with("a_") { "gif" } else { "png" };
   format!("https://cdn.discordapp.com/{kind}/{user}/{hash}.{ending}?size=1024")
}

/// `bytes` as a `data:` URI Discord takes for an avatar or banner.
#[must_use]
pub fn data_uri(hash: &str, bytes: &[u8]) -> String {
   let kind = if hash.starts_with("a_") { "gif" } else { "png" };
   format!("data:image/{kind};base64,{}", base64(bytes))
}

/// Standard base64 with padding.
#[must_use]
pub fn base64(bytes: &[u8]) -> String {
   const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
   let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
   for chunk in bytes.chunks(3) {
      let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
      let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
      for (index, shift) in [18, 12, 6, 0].into_iter().enumerate() {
         if index <= chunk.len() {
            out.push(char::from(TABLE[((n >> shift) & 63) as usize]));
         } else {
            out.push('=');
         }
      }
   }
   out
}

/// `text` as a JSON string.
#[must_use]
pub fn quote(text: &str) -> String {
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

#[cfg(test)]
mod tests {
   use super::*;

   fn sam() -> Profile {
      Profile {
         name:     Some("Sam \"S\"".to_owned()),
         avatar:   Some("abc".to_owned()),
         banner:   None,
         bio:      Some("hi\nthere".to_owned()),
         pronouns: None,
         accent:   Some(255),
         theme:    Some(vec![1, 2]),
      }
   }

   fn images() -> Images {
      Images { avatar: Some("data:image/png;base64,AA==".to_owned()), banner: None }
   }

   #[test]
   fn copies_everything_and_clears_missing() {
      assert_eq!(
         user_patch(&sam(), Pick::ALL, &images()).as_deref(),
         Some(r#"{"global_name":"Sam \"S\"","avatar":"data:image/png;base64,AA=="}"#)
      );
      assert_eq!(
         profile_patch(&sam(), Pick::ALL, &images()).as_deref(),
         Some(r#"{"bio":"hi\nthere","pronouns":"","accent_color":255,"theme_colors":[1,2],"banner":null}"#)
      );
   }

   #[test]
   fn keeps_missing_parts_without_clear() {
      let pick = Pick { clear: false, ..Pick::ALL };
      assert_eq!(
         profile_patch(&sam(), pick, &images()).as_deref(),
         Some(r#"{"bio":"hi\nthere","accent_color":255,"theme_colors":[1,2]}"#)
      );
   }

   #[test]
   fn never_clears_a_picture_that_failed_to_load() {
      let patch = user_patch(&sam(), Pick::ALL, &Images::default());
      assert_eq!(patch.as_deref(), Some(r#"{"global_name":"Sam \"S\""}"#));
   }

   #[test]
   fn nothing_picked_is_none() {
      let pick = Pick {
         name:     false,
         avatar:   false,
         banner:   false,
         bio:      false,
         pronouns: false,
         colors:   false,
         clear:    true,
      };
      assert_eq!(user_patch(&sam(), pick, &images()), None);
      assert_eq!(profile_patch(&sam(), pick, &images()), None);
   }

   #[test]
   fn backup_holds_both_bodies() {
      assert_eq!(backup(Some("{\"a\":1}"), None, 5), r#"{"user":{"a":1},"profile":null,"savedAt":5}"#);
   }

   #[test]
   fn widgets_nest_their_games() {
      assert_eq!(widgets_body(&[]), r#"{"widgets":[]}"#);
      let game = Game { id: "7".to_owned(), comment: None, tags: vec!["a".to_owned()] };
      let loved = Game { comment: Some("so \"good\"".to_owned()), tags: Vec::new(), ..game.clone() };
      let widget = Widget { id: "1".to_owned(), kind: "played_games".to_owned(), games: vec![game, loved] };
      assert_eq!(
         widgets_body(&[widget]),
         r#"{"widgets":[{"id":"1","type":"played_games","data":{"type":"played_games","games":[{"game_id":"7","tags":["a"]},{"game_id":"7","comment":"so \"good\"","tags":[]}]}}]}"#
      );
   }

   #[test]
   fn cdn_and_data_uri_pick_the_format() {
      assert_eq!(cdn("avatars", 1, "a_x"), "https://cdn.discordapp.com/avatars/1/a_x.gif?size=1024");
      assert_eq!(cdn("banners", 1, "x"), "https://cdn.discordapp.com/banners/1/x.png?size=1024");
      assert_eq!(data_uri("a_x", b"hi"), "data:image/gif;base64,aGk=");
   }

   #[test]
   fn base64_matches_the_standard() {
      assert_eq!(base64(b""), "");
      assert_eq!(base64(b"f"), "Zg==");
      assert_eq!(base64(b"fo"), "Zm8=");
      assert_eq!(base64(b"foo"), "Zm9v");
      assert_eq!(base64(b"foobar"), "Zm9vYmFy");
      assert_eq!(base64(&[0xff, 0xfe, 0x00]), "//4A");
   }

   #[test]
   fn quote_escapes() {
      assert_eq!(quote("a\"b\\c\u{1}"), r#""a\"b\\c\u0001""#);
   }
}
