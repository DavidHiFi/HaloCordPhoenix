//! The on/off maths of Silent Typing, as the original reads them: a global
//! switch, a "default hidden" mode with a list of places where typing shows
//! (or, with it off, a list of places where typing hides), and two ways a
//! place is let through anyway: the voice channel you sit in, and a few
//! seconds after you send a message.

/// Splits a locations setting into trimmed, nonempty ids, as the original's
/// `split(",").map(trim).filter(Boolean)` did.
#[must_use]
pub fn list(setting: &str) -> Vec<String> {
   setting.split(',').map(str::trim).filter(|id| !id.is_empty()).map(str::to_owned).collect()
}

/// Adds `id` to the list, or takes it off when it is already there, and gives
/// the setting text back joined with ", " like the original.
#[must_use]
pub fn toggle(setting: &str, id: &str) -> String {
   let mut ids = list(setting);
   if let Some(at) = ids.iter().position(|known| known == id) {
      ids.remove(at);
   } else {
      ids.push(id.to_owned());
   }
   ids.join(", ")
}

/// Whether the place's own setting says to hide typing there: never with the
/// global switch off; with default hidden, everywhere not on the list; without
/// it, only the places on the list.
#[must_use]
pub fn explicitly_disallowed(enabled_globally: bool, default_hidden: bool, list: &[String], guild: Option<&str>, channel: &str) -> bool {
   if !enabled_globally {
      return false;
   }
   let listed = guild.is_some_and(|guild| list.iter().any(|id| id == guild)) || list.iter().any(|id| id == channel);
   if default_hidden { !listed } else { listed }
}

/// Why typing shows here despite the list, as the original numbers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Implicit {
   /// Nothing lets it through.
   No,
   /// The voice channel you are connected to.
   Voice,
   /// You sent a message here a moment ago.
   Recent,
}

/// The original's `isImplicitlyAllowed`: the voice channel you are in when
/// that setting is on, else a message you sent less than `threshold_secs` ago.
#[must_use]
pub fn implicitly_allowed(always_in_voice: bool, in_this_voice: bool, threshold_secs: f64, last_sent_ms: Option<u64>, now_ms: u64) -> Implicit {
   if always_in_voice && in_this_voice {
      return Implicit::Voice;
   }
   if threshold_secs <= 0.0 {
      return Implicit::No;
   }
   match last_sent_ms {
      Some(sent) if (now_ms as f64) < sent as f64 + threshold_secs * 1000.0 => Implicit::Recent,
      _ => Implicit::No,
   }
}

/// The chat bar button's tooltip, word for word.
#[must_use]
pub fn tooltip(enabled_globally: bool, implicit: Implicit, disallowed: bool, location: &str) -> String {
   if !enabled_globally {
      return "Typing Visible (Global)".to_owned();
   }
   match implicit {
      Implicit::Voice => "Typing Always Visible In The Connected Voice Channel Chat".to_owned(),
      Implicit::Recent => "Typing Temporarily Visible In This Channel Due To A Recent Message".to_owned(),
      Implicit::No if disallowed => format!("Typing Hidden ({location})"),
      Implicit::No => format!("Typing Visible ({location})"),
   }
}

/// Which list entry decides the place: the guild, else the channel, else none.
#[must_use]
pub fn location(list: &[String], guild: Option<&str>, channel: &str) -> &'static str {
   if guild.is_some_and(|guild| list.iter().any(|id| id == guild)) {
      "Guild"
   } else if list.iter().any(|id| id == channel) {
      "Channel"
   } else {
      "Global"
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn ids(text: &str) -> Vec<String> {
      list(text)
   }

   #[test]
   fn lists_split_and_trim() {
      assert_eq!(ids(" 1, 2 ,,3 "), ["1", "2", "3"]);
      assert!(ids("").is_empty());
   }

   #[test]
   fn toggling_adds_then_removes() {
      assert_eq!(toggle("", "5"), "5");
      assert_eq!(toggle("4", "5"), "4, 5");
      assert_eq!(toggle("4, 5", "4"), "5");
   }

   #[test]
   fn default_hidden_hides_unlisted_places() {
      let list = ids("9");
      assert!(explicitly_disallowed(true, true, &list, Some("1"), "2"));
      assert!(!explicitly_disallowed(true, true, &list, Some("9"), "2"));
      assert!(!explicitly_disallowed(true, true, &list, None, "9"));
   }

   #[test]
   fn default_shown_hides_only_listed_places() {
      let list = ids("9");
      assert!(!explicitly_disallowed(true, false, &list, Some("1"), "2"));
      assert!(explicitly_disallowed(true, false, &list, Some("9"), "2"));
   }

   #[test]
   fn global_switch_off_never_hides() {
      assert!(!explicitly_disallowed(false, true, &[], None, "2"));
   }

   #[test]
   fn voice_and_recent_messages_let_typing_through() {
      assert_eq!(implicitly_allowed(true, true, 0.0, None, 0), Implicit::Voice);
      assert_eq!(implicitly_allowed(false, true, 0.0, Some(0), 1), Implicit::No);
      assert_eq!(implicitly_allowed(false, false, 5.0, Some(1_000), 5_999), Implicit::Recent);
      assert_eq!(implicitly_allowed(false, false, 5.0, Some(1_000), 6_000), Implicit::No);
      assert_eq!(implicitly_allowed(false, false, 5.0, None, 6_000), Implicit::No);
   }

   #[test]
   fn tooltips_match_the_original() {
      assert_eq!(tooltip(false, Implicit::Voice, true, "Guild"), "Typing Visible (Global)");
      assert_eq!(tooltip(true, Implicit::No, true, "Global"), "Typing Hidden (Global)");
      assert_eq!(tooltip(true, Implicit::No, false, "Channel"), "Typing Visible (Channel)");
      assert_eq!(tooltip(true, Implicit::Recent, true, "Global"), "Typing Temporarily Visible In This Channel Due To A Recent Message");
   }

   #[test]
   fn location_prefers_the_guild() {
      let list = ids("1, 2");
      assert_eq!(location(&list, Some("1"), "2"), "Guild");
      assert_eq!(location(&list, Some("3"), "2"), "Channel");
      assert_eq!(location(&list, None, "7"), "Global");
   }
}
