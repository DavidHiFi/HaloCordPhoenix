//! DetectBlock's plain parts: reading Discord's profile answer and how long a guess holds.

/// What a profile answer says about whether someone blocked you.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
   /// Discord sent their account but left out the profile, which it does for people who
   /// blocked you.
   Blocked,
   Clear,
   /// No answer worth reading: an error, a missing account or a busy Discord.
   Unknown,
}

impl Verdict {
   /// How long the guess holds before it is worth asking again, in milliseconds.
   pub const fn lasts_ms(self) -> u64 {
      match self {
         Self::Blocked => 300_000,
         Self::Clear => 120_000,
         Self::Unknown => 30_000,
      }
   }
}

/// The profile path that asks the least of Discord.
pub fn profile_path(user: u64) -> String {
   format!("/users/{user}/profile?with_mutual_guilds=false&with_mutual_friends_count=false")
}

/// The text right after the top-level `key`'s colon, if the object has that key.
fn value_after<'a>(body: &'a str, key: &str) -> Option<&'a str> {
   let quoted = format!("\"{key}\"");
   let bytes = body.as_bytes();
   let mut depth = 0usize;
   let mut in_text = false;
   let mut escaped = false;
   for (at, &byte) in bytes.iter().enumerate() {
      if in_text {
         if escaped {
            escaped = false;
         } else if byte == b'\\' {
            escaped = true;
         } else if byte == b'"' {
            in_text = false;
         }
         continue;
      }
      match byte {
         b'{' | b'[' => depth += 1,
         b'}' | b']' => depth = depth.saturating_sub(1),
         b'"' => {
            if depth == 1 && body[at..].starts_with(&quoted) {
               let rest = body[at + quoted.len()..].trim_start();
               if let Some(rest) = rest.strip_prefix(':') {
                  return Some(rest.trim_start());
               }
            }
            in_text = true;
         }
         _ => {}
      }
   }
   None
}

/// Reads a profile answer.
pub fn verdict(status: u16, body: &str) -> Verdict {
   if status != 200 || value_after(body, "user").is_none_or(|user| user.starts_with("null")) {
      return Verdict::Unknown;
   }
   match value_after(body, "user_profile") {
      Some(profile) if profile.starts_with("null") => Verdict::Blocked,
      Some(_) => Verdict::Clear,
      None => Verdict::Unknown,
   }
}

/// Whether a guess made at `checked` still holds at `now`.
pub const fn fresh(checked: u64, verdict: Verdict, now: u64) -> bool {
   now.saturating_sub(checked) < verdict.lasts_ms()
}

/// Which of the three warnings a dialog shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warning {
   VoiceJoin,
   VoiceLeave,
   Group,
}

/// A warning's words and buttons, the same as the original's.
pub struct Recipe {
   pub title: &'static str,
   pub subtitle: &'static str,
   /// The quiet button, then the main one.
   pub buttons: [&'static str; 2],
   pub hearing: &'static str,
}

impl Warning {
   pub const fn recipe(self) -> Recipe {
      match self {
         Self::VoiceJoin => Recipe {
            title: "Join voice?",
            subtitle: "Someone who has blocked you is here. If you join, they will still be blocked.",
            buttons: ["Join", "Don't join"],
            hearing: "You will be able to hear each other",
         },
         Self::VoiceLeave => Recipe {
            title: "Leave voice?",
            subtitle: "Someone who has blocked you has joined. If you leave, they will still be blocked.",
            buttons: ["Stay here", "Leave"],
            hearing: "You can both hear each other",
         },
         Self::Group => Recipe {
            title: "Leave group?",
            subtitle: "Someone who has blocked you is in this group DM.",
            buttons: ["Stay here", "Leave"],
            hearing: "You can still see each other in this chat",
         },
      }
   }
}

/// "Ann is here", "Ann and Bo are here" or "Ann, Bo, and Cy are here".
pub fn who_is_here(names: &[String]) -> String {
   match names {
      [] => "Unknown user is here".to_owned(),
      [one] => format!("{one} is here"),
      [one, two] => format!("{one} and {two} are here"),
      [first @ .., last] => format!("{}, and {last} are here", first.join(", ")),
   }
}

/// Who was in your voice channel at the last look, and who the last warning named.
#[derive(Debug, Default)]
pub struct Seen {
   people: Option<Vec<u64>>,
   warned: Option<Vec<u64>>,
}

impl Seen {
   pub fn has(&self, user: u64) -> bool {
      self
         .people
         .as_ref()
         .is_some_and(|people| people.contains(&user))
   }

   /// Whether `people`, sorted, has someone new. Someone leaving makes the next warning about
   /// the same people count as new.
   pub fn someone_new(&mut self, people: &[u64]) -> bool {
      if people.is_empty() {
         *self = Self::default();
         return false;
      }
      let Some(before) = &self.people else {
         return true;
      };
      if people.iter().any(|user| !before.contains(user)) {
         return true;
      }
      if before.len() != people.len() {
         self.people = Some(people.to_vec());
         self.warned = None;
      }
      false
   }

   /// Notes the look at `people` that found `blocked`, and says whether to warn about them.
   pub fn settle(&mut self, people: Vec<u64>, blocked: &[u64]) -> bool {
      self.people = Some(people);
      if blocked.is_empty() {
         self.warned = None;
         return false;
      }
      if self.warned.as_deref() == Some(blocked) {
         return false;
      }
      self.warned = Some(blocked.to_vec());
      true
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_the_answer() {
      assert_eq!(
         verdict(
            200,
            r#"{"user":{"id":"1"},"user_profile":null,"badges":[]}"#
         ),
         Verdict::Blocked
      );
      assert_eq!(
         verdict(200, r#"{"user":{"id":"1"}, "user_profile" : {"bio":""}}"#),
         Verdict::Clear
      );
      assert_eq!(
         verdict(
            200,
            r#"{"user":{"id":"1","user_profile":null},"user_profile":{}}"#
         ),
         Verdict::Clear
      );
      assert_eq!(
         verdict(200, r#"{"user":{"bio":"\"user_profile\":null"}}"#),
         Verdict::Unknown
      );
      assert_eq!(
         verdict(404, r#"{"user":{},"user_profile":null}"#),
         Verdict::Unknown
      );
      assert_eq!(
         verdict(200, r#"{"user":null,"user_profile":null}"#),
         Verdict::Unknown
      );
   }

   #[test]
   fn guesses_expire() {
      assert!(fresh(1_000, Verdict::Unknown, 30_999));
      assert!(!fresh(1_000, Verdict::Unknown, 31_000));
      assert!(fresh(0, Verdict::Blocked, 299_999));
      assert!(!fresh(0, Verdict::Clear, 120_000));
   }

   #[test]
   fn asks_for_little() {
      assert_eq!(
         profile_path(5),
         "/users/5/profile?with_mutual_guilds=false&with_mutual_friends_count=false"
      );
   }

   #[test]
   fn names_people_like_the_original() {
      let names = |list: &[&str]| {
         list
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>()
      };
      assert_eq!(who_is_here(&names(&["Ann"])), "Ann is here");
      assert_eq!(who_is_here(&names(&["Ann", "Bo"])), "Ann and Bo are here");
      assert_eq!(
         who_is_here(&names(&["Ann", "Bo", "Cy"])),
         "Ann, Bo, and Cy are here"
      );
   }

   #[test]
   fn warns_once_until_people_change() {
      let mut seen = Seen::default();
      assert!(seen.someone_new(&[1, 2]));
      assert!(seen.settle(vec![1, 2], &[2]));
      assert!(!seen.someone_new(&[1, 2]));
      assert!(seen.someone_new(&[1, 2, 3]));
      assert!(!seen.settle(vec![1, 2, 3], &[2]));
      assert!(!seen.someone_new(&[1, 3]));
      assert!(seen.someone_new(&[1, 2, 3]));
      assert!(seen.settle(vec![1, 2, 3], &[2]));
      assert!(!seen.someone_new(&[]));
      assert!(seen.someone_new(&[2]));
   }

   #[test]
   fn the_main_button_is_the_safe_one() {
      assert_eq!(Warning::VoiceJoin.recipe().buttons, ["Join", "Don't join"]);
      assert_eq!(Warning::VoiceLeave.recipe().buttons[1], "Leave");
      assert_eq!(Warning::Group.recipe().title, "Leave group?");
   }
}
