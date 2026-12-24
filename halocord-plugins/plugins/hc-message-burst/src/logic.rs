//! The parts of Message Burst that need no host: when a new message joins the last one, and
//! what the joined text is.

/// Discord's first second, in milliseconds since the Unix epoch.
pub const DISCORD_EPOCH: u64 = 1_420_070_400_000;

/// Discord's longest message for an account without Nitro.
pub const MAX_LENGTH: usize = 2000;

/// The longest join window the setting takes: an hour.
pub const MAX_WINDOW_S: u32 = 3600;

/// The newest message seen in a channel.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Last {
   pub id:          u64,
   pub mine:        bool,
   pub content:     String,
   pub attachments: bool,
   /// Discord's message type: 0 plain, 19 a reply.
   pub kind:        u64,
}

/// What is known about a message about to go out.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Outgoing {
   pub content:     String,
   /// A reply, a forward, files, stickers, a poll or text to speech: never joined.
   pub extras:      bool,
}

/// The join settings.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rules {
   pub window_s:         u32,
   pub with_attachments: bool,
   pub space:            bool,
}

/// When a message was sent, from its id.
#[must_use]
pub const fn sent_at(id: u64) -> u64 {
   (id >> 22) + DISCORD_EPOCH
}

/// The joined text when `next` should join `last`, else `None`.
#[must_use]
pub fn merge(last: &Last, next: &Outgoing, now: u64, rules: Rules) -> Option<String> {
   if !last.mine || next.extras || next.content.trim().is_empty() || last.content.is_empty() {
      return None;
   }
   if last.kind != 0 && last.kind != 19 {
      return None;
   }
   if last.attachments && !rules.with_attachments {
      return None;
   }
   let window = u64::from(rules.window_s.min(MAX_WINDOW_S)) * 1000;
   if window == 0 || now.saturating_sub(sent_at(last.id)) > window {
      return None;
   }
   let joined = format!("{}{}{}", last.content, if rules.space { " " } else { "\n" }, next.content);
   (joined.chars().count() <= MAX_LENGTH).then_some(joined)
}

/// Writes `text` as a JSON string, quotes included.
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

/// The body for the edit that joins the text.
#[must_use]
pub fn edit_body(content: &str) -> String {
   format!("{{\"content\":{}}}", quote(content))
}

/// The body for sending the text on its own when the join fails.
#[must_use]
pub fn send_body(content: &str, nonce: u64) -> String {
   format!("{{\"content\":{},\"nonce\":\"{nonce}\",\"tts\":false}}", quote(content))
}

/// A number setting as a whole count or milliseconds, kept between `min` and `max`.
#[must_use]
pub fn whole(value: f64, min: u32, max: u32) -> u32 {
   if value.is_nan() {
      return min;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
   let n = value.round().clamp(f64::from(min), f64::from(max)) as u32;
   n
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_whole_numbers() {
      assert_eq!(whole(2.6, 0, 10), 3);
      assert_eq!(whole(-5.0, 1, 10), 1);
      assert_eq!(whole(1e12, 0, 600), 600);
      assert_eq!(whole(f64::NAN, 4, 9), 4);
   }

   const RULES: Rules = Rules {
      window_s:         3,
      with_attachments: false,
      space:            false,
   };

   fn last_at(ms: u64) -> Last {
      Last {
         id:          (ms - DISCORD_EPOCH) << 22,
         mine:        true,
         content:     "hello".to_owned(),
         attachments: false,
         kind:        0,
      }
   }

   fn text(content: &str) -> Outgoing {
      Outgoing {
         content: content.to_owned(),
         extras:  false,
      }
   }

   const T: u64 = 1_700_000_000_000;

   #[test]
   fn reads_the_time() {
      assert_eq!(sent_at(last_at(T).id), T);
   }

   #[test]
   fn joins_inside_the_window() {
      assert_eq!(merge(&last_at(T), &text("there"), T + 2000, RULES), Some("hello\nthere".to_owned()));
      let spaced = Rules {
         space: true,
         ..RULES
      };
      assert_eq!(merge(&last_at(T), &text("there"), T + 3000, spaced), Some("hello there".to_owned()));
      assert_eq!(merge(&last_at(T), &text("there"), T + 3001, RULES), None);
   }

   #[test]
   fn leaves_others_alone() {
      let theirs = Last {
         mine: false,
         ..last_at(T)
      };
      assert_eq!(merge(&theirs, &text("x"), T, RULES), None);
      let reply = Outgoing {
         extras: true,
         ..text("x")
      };
      assert_eq!(merge(&last_at(T), &reply, T, RULES), None);
      let pinned_note = Last {
         kind: 6,
         ..last_at(T)
      };
      assert_eq!(merge(&pinned_note, &text("x"), T, RULES), None);
      assert_eq!(merge(&last_at(T), &text("  "), T, RULES), None);
      let off = Rules {
         window_s: 0,
         ..RULES
      };
      assert_eq!(merge(&last_at(T), &text("x"), T, off), None);
   }

   #[test]
   fn minds_files_and_length() {
      let with_file = Last {
         attachments: true,
         ..last_at(T)
      };
      assert_eq!(merge(&with_file, &text("x"), T, RULES), None);
      let allowed = Rules {
         with_attachments: true,
         ..RULES
      };
      assert!(merge(&with_file, &text("x"), T, allowed).is_some());
      assert_eq!(merge(&last_at(T), &text(&"a".repeat(1995)), T, RULES), None);
      assert!(merge(&last_at(T), &text(&"a".repeat(1994)), T, RULES).is_some());
   }

   #[test]
   fn writes_the_bodies() {
      assert_eq!(edit_body("a\nb"), "{\"content\":\"a\\nb\"}");
      assert_eq!(send_body("x", 5), "{\"content\":\"x\",\"nonce\":\"5\",\"tts\":false}");
   }
}
