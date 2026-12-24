//! What Profile Copy changes on your profile, as the JSON bodies Discord takes,
//! with no Sunbird calls, so it tests on the host.

/// The parts of a profile this plugin copies, as `/users/{id}/profile` gives them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
   pub name: Option<String>,
   /// The avatar's hash, not the picture.
   pub avatar: Option<String>,
   /// The banner's hash, not the picture.
   pub banner: Option<String>,
   pub bio: Option<String>,
   pub pronouns: Option<String>,
   pub accent: Option<i64>,
   pub theme: Option<Vec<i64>>,
   /// The profile effect's shop id.
   pub effect: Option<String>,
   pub styles: Option<Styles>,
   /// The server whose tag they wear.
   pub tag: Option<u64>,
   /// The server the avatar or banner belongs to, when it is a server one.
   pub avatar_in: Option<u64>,
   pub banner_in: Option<u64>,
}

impl Profile {
   /// Whether `pick` finds anything here to copy.
   #[must_use]
   pub const fn has_any(&self, pick: Pick) -> bool {
      (pick.name && self.name.is_some())
         || (pick.avatar && self.avatar.is_some())
         || (pick.banner && self.banner.is_some())
         || (pick.bio && self.bio.is_some())
         || (pick.pronouns && self.pronouns.is_some())
         || (pick.colors && (self.accent.is_some() || self.theme.is_some()))
         || (pick.effects && (self.effect.is_some() || self.styles.is_some()))
   }
}

/// How a display name is drawn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Styles {
   pub font: Option<i64>,
   pub effect: Option<i64>,
   pub colors: Vec<i64>,
}

/// A profile's server version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Member {
   pub nick: Option<String>,
   pub avatar: Option<String>,
   pub banner: Option<String>,
   pub bio: Option<String>,
}

impl Member {
   /// Whether it differs from the global profile at all.
   #[must_use]
   pub const fn has_any(&self) -> bool {
      self.nick.is_some() || self.avatar.is_some() || self.banner.is_some() || self.bio.is_some()
   }

   /// `profile` as `server` shows it: the server's own parts, the global ones where it has none.
   #[must_use]
   pub fn over(self, mut profile: Profile, server: u64) -> Profile {
      if self.avatar.is_some() {
         profile.avatar = self.avatar;
         profile.avatar_in = Some(server);
      }
      if self.banner.is_some() {
         profile.banner = self.banner;
         profile.banner_in = Some(server);
      }
      profile.name = self.nick.or(profile.name);
      profile.bio = self.bio.or(profile.bio);
      profile
   }
}

/// A custom status.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
   pub text: Option<String>,
   pub emoji_name: Option<String>,
   pub emoji_id: Option<u64>,
}

/// The body for `PATCH /users/@me/settings`. A custom emoji needs Nitro, so without it only the
/// words are copied.
#[must_use]
pub fn status_body(status: &Status, nitro: bool) -> Option<String> {
   let emoji = status
      .emoji_name
      .as_deref()
      .filter(|_| nitro || status.emoji_id.is_none());
   if emoji.is_none() && status.text.is_none() {
      return None;
   }
   let or_null = |text: Option<&str>| text.map_or_else(|| "null".to_owned(), quote);
   let id = status
      .emoji_id
      .filter(|_| emoji.is_some())
      .map(|id| id.to_string());
   Some(format!(
      r#"{{"custom_status":{{"text":{},"emoji_name":{},"emoji_id":{},"expires_at":null}}}}"#,
      or_null(status.text.as_deref()),
      or_null(emoji),
      or_null(id.as_deref())
   ))
}

/// A custom emoji written in a bio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Emoji {
   pub animated: bool,
   pub name: String,
   pub id: u64,
}

impl Emoji {
   /// The emoji as a message or bio writes it, under `id`.
   #[must_use]
   pub fn written(&self, id: u64) -> String {
      format!(
         "<{}:{}:{id}>",
         if self.animated { "a" } else { "" },
         self.name
      )
   }

   #[must_use]
   pub fn url(&self) -> String {
      let ending = if self.animated { "gif" } else { "png" };
      format!("https://cdn.discordapp.com/emojis/{}.{ending}", self.id)
   }
}

/// Reads `a:name:id` or `:name:id`, what stands between `<` and `>`.
fn emoji(inside: &str) -> Option<Emoji> {
   let mut parts = inside.split(':');
   let animated = match parts.next()? {
      "" => false,
      "a" => true,
      _ => return None,
   };
   let (name, id) = (parts.next()?, parts.next()?);
   let named = !name.is_empty()
      && name
         .chars()
         .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '~');
   if !named || parts.next().is_some() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
      return None;
   }
   Some(Emoji {
      animated,
      name: name.to_owned(),
      id: id.parse().ok()?,
   })
}

/// The custom emojis in `bio`, each once.
#[must_use]
pub fn emojis(bio: &str) -> Vec<Emoji> {
   let mut found: Vec<Emoji> = Vec::new();
   for part in bio.split('<').skip(1) {
      if let Some(new) = part.split_once('>').and_then(|(inside, _)| emoji(inside))
         && !found.iter().any(|old| old.id == new.id)
      {
         found.push(new);
      }
   }
   found
}

/// `bio` with each of `changes` under its new id, or taken out when it has none.
#[must_use]
pub fn swap_emojis(bio: &str, changes: &[(Emoji, Option<u64>)]) -> String {
   let mut out = bio.to_owned();
   for (emoji, new) in changes {
      let new = new.map_or_else(String::new, |id| emoji.written(id));
      out = out.replace(&emoji.written(emoji.id), &new);
   }
   let lines: Vec<&str> = out.split('\n').collect();
   let last = lines.len() - 1;
   let lines: Vec<&str> = lines
      .into_iter()
      .enumerate()
      .map(|(at, line)| {
         if at == last {
            line
         } else {
            line.trim_end_matches([' ', '\t'])
         }
      })
      .collect();
   lines.join("\n").trim().to_owned()
}

/// The body for `POST /guilds/{id}/emojis`.
#[must_use]
pub fn emoji_body(emoji: &Emoji, bytes: &[u8]) -> String {
   let picture = data_uri(emoji.animated, bytes);
   format!(
      r#"{{"name":{},"image":{},"roles":[]}}"#,
      quote(&emoji.name),
      quote(&picture)
   )
}

/// Whether `permissions` (Discord's number for one server) lets you add emojis there:
/// Administrator, Manage Expressions or Create Expressions.
#[must_use]
pub const fn can_add_emojis(owner: bool, permissions: u64) -> bool {
   owner || permissions & (1 << 3 | 1 << 30 | 1 << 43) != 0
}

/// The body for `PUT /users/@me/clan`.
#[must_use]
pub fn tag_body(server: Option<u64>) -> String {
   server.map_or_else(
      || r#"{"identity_guild_id":null,"identity_enabled":false}"#.to_owned(),
      |id| format!(r#"{{"identity_guild_id":"{id}","identity_enabled":true}}"#),
   )
}

/// `typed` as a user id.
#[must_use]
pub fn user_id(typed: &str) -> Option<u64> {
   ((17..=20).contains(&typed.len()) && typed.bytes().all(|byte| byte.is_ascii_digit()))
      .then(|| typed.parse().ok())
      .flatten()
}

/// Which parts to copy, and whether a part they don't have clears yours.
#[derive(Clone, Copy, Debug)]
#[expect(clippy::struct_excessive_bools, reason = "one switch per setting")]
pub struct Pick {
   pub name: bool,
   pub avatar: bool,
   pub banner: bool,
   pub bio: bool,
   pub pronouns: bool,
   pub colors: bool,
   /// The profile effect and the name's style.
   pub effects: bool,
   pub clear: bool,
   /// Clear your avatar when they have none. Only putting a backup back does.
   pub no_face: bool,
}

impl Pick {
   /// Every part, clearing what is missing: what a backup needs to put a profile back exactly.
   pub const ALL: Self = Self {
      name: true,
      avatar: true,
      banner: true,
      bio: true,
      pronouns: true,
      colors: true,
      effects: true,
      clear: true,
      no_face: true,
   };

   /// Only what an account without Nitro may set.
   #[must_use]
   pub const fn without_nitro(self) -> Self {
      Self {
         banner: false,
         colors: false,
         effects: false,
         ..self
      }
   }

   /// Only what a server profile has.
   #[must_use]
   pub const fn server_parts(self) -> Self {
      Self {
         pronouns: false,
         colors: false,
         effects: false,
         ..self
      }
   }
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
      .filter_map(|(key, value)| {
         value
            .as_ref()
            .map(|value| format!("{}:{value}", quote(key)))
      })
      .collect();
   (!set.is_empty()).then(|| format!("{{{}}}", set.join(",")))
}

/// The body for `PATCH /users/@me`, or `None` when nothing there changes. A picture that has a
/// hash but no fetched image is left alone, never cleared.
#[must_use]
pub fn user_patch(from: &Profile, pick: Pick, images: &Images) -> Option<String> {
   let face = Pick {
      clear: pick.no_face,
      ..pick
   };
   object(&[
      (
         "global_name",
         field(
            pick.name,
            from.name.as_deref().map(quote),
            from.name.is_some(),
            pick,
            "null",
         ),
      ),
      (
         "avatar",
         field(
            pick.avatar,
            images.avatar.as_deref().map(quote),
            from.avatar.is_some(),
            face,
            "null",
         ),
      ),
   ])
}

/// The profile effect's body for `PATCH /users/@me/profile`.
#[must_use]
pub fn effect_patch(from: &Profile, pick: Pick) -> Option<String> {
   let effect = from.effect.as_deref().map(quote);
   object(&[(
      "profile_effect_id",
      field(pick.effects, effect, from.effect.is_some(), pick, "null"),
   )])
}

/// The name style's body for `PATCH /users/@me`.
#[must_use]
pub fn styles_patch(from: &Profile, pick: Pick) -> Option<String> {
   if !pick.effects || (from.styles.is_none() && !pick.clear) {
      return None;
   }
   let number =
      |value: Option<i64>| Some(value.map_or_else(|| "null".to_owned(), |id| id.to_string()));
   let styles = from.styles.as_ref();
   object(&[
      (
         "display_name_font_id",
         number(styles.and_then(|styles| styles.font)),
      ),
      (
         "display_name_effect_id",
         number(styles.and_then(|styles| styles.effect)),
      ),
      (
         "display_name_colors",
         Some(styles.map_or_else(|| "null".to_owned(), |styles| list(&styles.colors))),
      ),
   ])
}

fn list(numbers: &[i64]) -> String {
   format!(
      "[{}]",
      numbers
         .iter()
         .map(i64::to_string)
         .collect::<Vec<_>>()
         .join(",")
   )
}

/// The body for `PATCH /users/@me/profile`, or `None` when nothing there changes.
#[must_use]
pub fn profile_patch(from: &Profile, pick: Pick, images: &Images) -> Option<String> {
   let theme = from.theme.as_deref().map(list);
   object(&[
      (
         "bio",
         field(
            pick.bio,
            from.bio.as_deref().map(quote),
            from.bio.is_some(),
            pick,
            "\"\"",
         ),
      ),
      (
         "pronouns",
         field(
            pick.pronouns,
            from.pronouns.as_deref().map(quote),
            from.pronouns.is_some(),
            pick,
            "\"\"",
         ),
      ),
      (
         "accent_color",
         field(
            pick.colors,
            from.accent.map(|color| color.to_string()),
            from.accent.is_some(),
            pick,
            "null",
         ),
      ),
      (
         "theme_colors",
         field(pick.colors, theme, from.theme.is_some(), pick, "null"),
      ),
      (
         "banner",
         field(
            pick.banner,
            images.banner.as_deref().map(quote),
            from.banner.is_some(),
            pick,
            "null",
         ),
      ),
   ])
}

/// One game on a profile widget.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Game {
   pub id: String,
   pub comment: Option<String>,
   pub tags: Vec<String>,
}

/// One list of games on a profile, like the favourite game or the ones being played.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Widget {
   pub id: String,
   pub kind: String,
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
               format!(
                  r#"{{"game_id":{},{comment}"tags":[{}]}}"#,
                  quote(&game.id),
                  tags.join(",")
               )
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

/// The stored backup: the bodies that put the profile back, by name.
#[must_use]
pub fn backup(bodies: &[(&str, Option<String>)], saved_at: u64) -> String {
   let mut fields = bodies.to_vec();
   fields.push(("savedAt", Some(saved_at.to_string())));
   object(&fields).unwrap_or_default()
}

/// Whether a picture moves and may stay moving.
#[must_use]
pub fn moves(hash: &str, nitro: bool) -> bool {
   nitro && hash.starts_with("a_")
}

/// Where Discord's CDN keeps a picture, moving ones as GIFs. `server` is set for a server one.
#[must_use]
pub fn cdn(kind: &str, user: u64, server: Option<u64>, hash: &str, moving: bool) -> String {
   let ending = if moving { "gif" } else { "png" };
   let size = if kind == "avatars" { 512 } else { 1024 };
   let place = server.map_or_else(
      || format!("{kind}/{user}"),
      |server| format!("guilds/{server}/users/{user}/{kind}"),
   );
   format!("https://cdn.discordapp.com/{place}/{hash}.{ending}?size={size}")
}

/// `bytes` as a `data:` URI Discord takes for a picture.
#[must_use]
pub fn data_uri(moving: bool, bytes: &[u8]) -> String {
   let kind = if moving { "gif" } else { "png" };
   format!("data:image/{kind};base64,{}", base64(bytes))
}

/// Standard base64 with padding.
#[must_use]
pub fn base64(bytes: &[u8]) -> String {
   const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
   let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
   for chunk in bytes.chunks(3) {
      let b = [
         chunk[0],
         *chunk.get(1).unwrap_or(&0),
         *chunk.get(2).unwrap_or(&0),
      ];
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
         name: Some("Sam \"S\"".to_owned()),
         avatar: Some("abc".to_owned()),
         banner: None,
         bio: Some("hi\nthere".to_owned()),
         pronouns: None,
         accent: Some(255),
         theme: Some(vec![1, 2]),
         ..Profile::default()
      }
   }

   fn images() -> Images {
      Images {
         avatar: Some("data:image/png;base64,AA==".to_owned()),
         banner: None,
      }
   }

   #[test]
   fn copies_everything_and_clears_missing() {
      assert_eq!(
         user_patch(&sam(), Pick::ALL, &images()).as_deref(),
         Some(r#"{"global_name":"Sam \"S\"","avatar":"data:image/png;base64,AA=="}"#)
      );
      assert_eq!(
         profile_patch(&sam(), Pick::ALL, &images()).as_deref(),
         Some(
            r#"{"bio":"hi\nthere","pronouns":"","accent_color":255,"theme_colors":[1,2],"banner":null}"#
         )
      );
   }

   #[test]
   fn keeps_missing_parts_without_clear() {
      let pick = Pick {
         clear: false,
         ..Pick::ALL
      };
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
         name: false,
         avatar: false,
         banner: false,
         bio: false,
         pronouns: false,
         colors: false,
         ..Pick::ALL
      };
      assert_eq!(user_patch(&sam(), pick, &images()), None);
      assert_eq!(profile_patch(&sam(), pick, &images()), None);
   }

   #[test]
   fn backup_holds_both_bodies() {
      let bodies = [("user", Some("{\"a\":1}".to_owned())), ("profile", None)];
      assert_eq!(backup(&bodies, 5), r#"{"user":{"a":1},"savedAt":5}"#);
   }

   #[test]
   fn widgets_nest_their_games() {
      assert_eq!(widgets_body(&[]), r#"{"widgets":[]}"#);
      let game = Game {
         id: "7".to_owned(),
         comment: None,
         tags: vec!["a".to_owned()],
      };
      let loved = Game {
         comment: Some("so \"good\"".to_owned()),
         tags: Vec::new(),
         ..game.clone()
      };
      let widget = Widget {
         id: "1".to_owned(),
         kind: "played_games".to_owned(),
         games: vec![game, loved],
      };
      assert_eq!(
         widgets_body(&[widget]),
         r#"{"widgets":[{"id":"1","type":"played_games","data":{"type":"played_games","games":[{"game_id":"7","tags":["a"]},{"game_id":"7","comment":"so \"good\"","tags":[]}]}}]}"#
      );
   }

   #[test]
   fn cdn_and_data_uri_pick_the_format() {
      let avatar = cdn("avatars", 1, None, "a_x", moves("a_x", true));
      assert_eq!(
         avatar,
         "https://cdn.discordapp.com/avatars/1/a_x.gif?size=512"
      );
      let still = cdn("banners", 1, Some(2), "a_x", moves("a_x", false));
      assert_eq!(
         still,
         "https://cdn.discordapp.com/guilds/2/users/1/banners/a_x.png?size=1024"
      );
      assert_eq!(data_uri(true, b"hi"), "data:image/gif;base64,aGk=");
   }

   #[test]
   fn a_server_profile_falls_back_to_the_global_one() {
      let member = Member {
         nick: Some("Sammy".to_owned()),
         avatar: Some("srv".to_owned()),
         ..Member::default()
      };
      assert!(member.has_any() && !Member::default().has_any());
      let shown = member.over(sam(), 9);
      assert_eq!(shown.name.as_deref(), Some("Sammy"));
      assert_eq!(
         (shown.avatar.as_deref(), shown.avatar_in),
         (Some("srv"), Some(9))
      );
      assert_eq!((shown.bio, shown.banner_in), (sam().bio, None));
   }

   #[test]
   fn a_missing_avatar_only_clears_from_a_backup() {
      let bare = Profile::default();
      let pick = Pick {
         no_face: false,
         ..Pick::ALL
      };
      assert_eq!(
         user_patch(&bare, pick, &Images::default()).as_deref(),
         Some(r#"{"global_name":null}"#)
      );
      assert_eq!(
         user_patch(&bare, Pick::ALL, &Images::default()).as_deref(),
         Some(r#"{"global_name":null,"avatar":null}"#)
      );
   }

   #[test]
   fn without_nitro_leaves_nitro_parts_alone() {
      let pick = Pick::ALL.without_nitro();
      assert_eq!(
         profile_patch(&sam(), pick, &images()).as_deref(),
         Some(r#"{"bio":"hi\nthere","pronouns":""}"#)
      );
      assert_eq!(
         (effect_patch(&sam(), pick), styles_patch(&sam(), pick)),
         (None, None)
      );
   }

   #[test]
   fn effects_and_styles() {
      let mut from = sam();
      assert_eq!(
         effect_patch(&from, Pick::ALL).as_deref(),
         Some(r#"{"profile_effect_id":null}"#)
      );
      from.effect = Some("5".to_owned());
      from.styles = Some(Styles {
         font: Some(3),
         effect: None,
         colors: vec![1, 2],
      });
      assert_eq!(
         effect_patch(&from, Pick::ALL).as_deref(),
         Some(r#"{"profile_effect_id":"5"}"#)
      );
      assert_eq!(
         styles_patch(&from, Pick::ALL).as_deref(),
         Some(
            r#"{"display_name_font_id":3,"display_name_effect_id":null,"display_name_colors":[1,2]}"#
         )
      );
   }

   #[test]
   fn bio_emojis_are_found_swapped_and_taken_out() {
      let bio = "hi <:a_b:12> \n<a:wow:34><:a_b:12> <notone> 1 < 2 <:bad name:5>";
      let found = emojis(bio);
      assert_eq!(
         found.iter().map(|emoji| emoji.id).collect::<Vec<_>>(),
         [12, 34]
      );
      assert!(found[1].url().ends_with("/34.gif"));
      let changes = vec![(found[0].clone(), None), (found[1].clone(), Some(99))];
      assert_eq!(
         swap_emojis(bio, &changes),
         "hi\n<a:wow:99> <notone> 1 < 2 <:bad name:5>"
      );
      assert_eq!(
         emoji_body(&found[0], b"f"),
         r#"{"name":"a_b","image":"data:image/png;base64,Zg==","roles":[]}"#
      );
   }

   #[test]
   fn a_status_drops_custom_emojis_without_nitro() {
      let status = Status {
         text: Some("yo".to_owned()),
         emoji_name: Some("cat".to_owned()),
         emoji_id: Some(4),
      };
      assert_eq!(
         status_body(&status, true).as_deref(),
         Some(
            r#"{"custom_status":{"text":"yo","emoji_name":"cat","emoji_id":"4","expires_at":null}}"#
         )
      );
      assert_eq!(
         status_body(&status, false).as_deref(),
         Some(
            r#"{"custom_status":{"text":"yo","emoji_name":null,"emoji_id":null,"expires_at":null}}"#
         )
      );
      assert_eq!(
         status_body(
            &Status {
               text: None,
               ..status
            },
            false
         ),
         None
      );
   }

   #[test]
   fn who_may_add_emojis() {
      assert!(can_add_emojis(true, 0) && can_add_emojis(false, 1 << 43));
      assert!(!can_add_emojis(false, 1 << 11));
   }

   #[test]
   fn typed_ids() {
      assert_eq!(user_id("106938608123456789"), Some(106_938_608_123_456_789));
      assert_eq!((user_id("1234"), user_id("sam")), (None, None));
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
