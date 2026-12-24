//! Plain pieces of VC Narrator: cleaning names for speech, filling the
//! message templates, and telling joins from leaves and moves.

/// What happened to one person's voice seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
   Join,
   Leave,
   Move,
   Nothing,
}

impl Kind {
   /// The settings key that holds this kind's message template.
   #[must_use]
   pub const fn key(self) -> &'static str {
      match self {
         Kind::Join => "joinMessage",
         Kind::Leave => "leaveMessage",
         Kind::Move => "moveMessage",
         Kind::Nothing => "",
      }
   }
}

/// Works out what one voice-state change means. `previous` is where the
/// person was last seen, `channel` where they are now, both None when out.
/// For the signed-in user the client sometimes reports the same channel on a
/// move, so `my_last` (where we last saw ourselves) stands in as `previous`
/// when the event's own previous does not differ.
#[must_use]
pub fn classify(
   is_me: bool,
   channel: Option<u64>,
   previous: Option<u64>,
   my_last: Option<u64>,
) -> (Kind, Option<u64>) {
   let previous = if is_me && channel != my_last { my_last } else { previous };
   match (previous, channel) {
      (None, Some(now)) => (Kind::Join, Some(now)),
      (Some(was), None) => (Kind::Leave, Some(was)),
      (Some(was), Some(now)) if was != now => (Kind::Move, Some(now)),
      _ => (Kind::Nothing, None),
   }
}

fn speakable(ch: char, latin_only: bool) -> bool {
   if ch == ' ' {
      return true;
   }
   if latin_only {
      // Latin letters (basic and extended), digits and ASCII punctuation.
      // Non-Latin scripts are stripped, as the original does.
      return ch.is_ascii_alphanumeric()
         || ch.is_ascii_punctuation()
         || (('\u{00C0}'..='\u{024F}').contains(&ch) && ch.is_alphabetic());
   }
   ch.is_alphanumeric() || ch.is_ascii_punctuation()
}

/// Makes `text` safe to say: drops anything that is not a letter, number,
/// punctuation or space, and collapses runs of underscores. The original
/// also Unicode-normalises first; without a normaliser here, decomposed
/// accents keep their base letter and lose the combining mark, which still
/// speaks the same.
#[must_use]
pub fn clean(text: &str, latin_only: bool) -> String {
   let mut out = String::new();
   let mut last_underscore = false;
   for ch in text.chars() {
      if !speakable(ch, latin_only) {
         continue;
      }
      if ch == '_' {
         if last_underscore {
            continue;
         }
         last_underscore = true;
      } else {
         last_underscore = false;
      }
      out.push(ch);
   }
   out.trim().to_owned()
}

fn cleaned(value: &str, latin_only: bool, empty: &str) -> String {
   let value = clean(value, latin_only);
   if value.is_empty() {
      empty.to_owned()
   } else {
      value
   }
}

/// Fills one message template. `{{USER}}` is the username (nothing for
/// yourself unless that setting is on), `{{DISPLAY_NAME}}` the display name,
/// `{{NICKNAME}}` the server nickname and `{{CHANNEL}}` the channel name.
#[must_use]
pub fn format_text(
   template: &str,
   user: &str,
   channel: &str,
   display_name: &str,
   nickname: &str,
   latin_only: bool,
) -> String {
   template
      .replace("{{USER}}", &cleaned(user, latin_only, if user.is_empty() { "" } else { "Someone" }))
      .replace("{{CHANNEL}}", &cleaned(channel, latin_only, "channel"))
      .replace(
         "{{DISPLAY_NAME}}",
         &cleaned(display_name, latin_only, if display_name.is_empty() { "" } else { "Someone" }),
      )
      .replace(
         "{{NICKNAME}}",
         &cleaned(nickname, latin_only, if nickname.is_empty() { "" } else { "Someone" }),
      )
}

/// The narrator volume setting (0 to 1) as a percent, and the rate setting
/// clamped to what speech voices take.
#[must_use]
pub fn percent(volume: f64) -> u8 {
   if !volume.is_finite() || volume <= 0.0 {
      return 0;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0..=100")]
   let value = (volume.min(1.0) * 100.0).round() as u8;
   value.min(100)
}

/// The rate setting clamped to 0.1 to 10.
#[must_use]
pub fn rate(value: f64) -> f32 {
   if !value.is_finite() {
      return 1.0;
   }
   #[expect(clippy::cast_possible_truncation, reason = "clamped to 0.1..=10")]
   let value = value.clamp(0.1, 10.0) as f32;
   value
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn classifies_seat_changes() {
      assert_eq!(classify(false, Some(2), None, None), (Kind::Join, Some(2)));
      assert_eq!(classify(false, None, Some(2), None), (Kind::Leave, Some(2)));
      assert_eq!(classify(false, Some(3), Some(2), None), (Kind::Move, Some(3)));
      assert_eq!(classify(false, Some(2), Some(2), None), (Kind::Nothing, None));
      // Ourselves: the event repeats our channel on a move, our remembered
      // last channel is the previous one.
      assert_eq!(classify(true, Some(3), Some(3), Some(2)), (Kind::Move, Some(3)));
      assert_eq!(classify(true, Some(2), Some(2), Some(2)), (Kind::Nothing, None));
   }

   #[test]
   fn templates_fill_and_clean() {
      assert_eq!(
         format_text("{{USER}} joined {{CHANNEL}}", "Ada 🎉_Lovelace", "general!", "Ada L", "", false),
         "Ada _Lovelace joined general!"
      );
      assert_eq!(format_text("{{USER}} left", "", "general", "", "", false), " left");
      assert_eq!(format_text("{{NICKNAME}} moved", "", "", "", "", false), " moved");
      assert_eq!(format_text("{{CHANNEL}}", "", "", "", "", false), "channel");
      assert_eq!(
         clean("naïve_façade__x", true),
         "naïve_façade_x"
      );
      assert_eq!(clean("привет world", true), "world");
      assert_eq!(clean("привет world", false), "привет world");
   }

   #[test]
   fn settings_clamp() {
      assert_eq!(percent(1.0), 100);
      assert_eq!(percent(0.25), 25);
      assert_eq!(percent(2.0), 100);
      assert_eq!(percent(f64::NAN), 0);
      assert_eq!(rate(1.0), 1.0);
      assert_eq!(rate(0.0), 0.1);
      assert_eq!(rate(99.0), 10.0);
      assert_eq!(Kind::Join.key(), "joinMessage");
      assert_eq!(Kind::Move.key(), "moveMessage");
   }
}
