//! AutoReply's choices, as in TestCord's plugin: which messages it may answer, which of
//! your lines it picks, and the JSON it posts. Randomness arrives as a seed the caller
//! mixes from the clock, so this file stays testable.

/// How the reply text is picked from your list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
   Random,
   Sequential,
   First,
}

/// Your reply lines, split by `|` with the ends trimmed. Empty lines drop out.
#[must_use]
pub fn messages(raw: &str) -> Vec<String> {
   raw.split('|')
      .map(|line| line.trim().to_owned())
      .filter(|line| !line.is_empty())
      .collect()
}

/// User or channel ids from a setting, split by commas. Anything that is not a number drops out.
#[must_use]
pub fn ids(raw: &str) -> Vec<u64> {
   raw.split(',')
      .map(|part| part.trim())
      .filter_map(|part| part.parse().ok())
      .collect()
}

/// Picks the next reply line and hands back the new sequential position.
#[must_use]
pub fn pick(list: &[String], mode: Pick, sequential: usize, seed: u64) -> Option<(String, usize)> {
   let first = list.first()?;
   Some(match mode {
      Pick::First => (first.clone(), sequential),
      Pick::Sequential => {
         let at = sequential % list.len();
         (list[at].clone(), sequential + 1)
      },
      Pick::Random => {
         let at = (seed % list.len() as u64) as usize;
         (list[at].clone(), sequential)
      },
   })
}

/// Whether a message gets an answer, before any waiting. `channel_type` is Discord's
/// number for the channel (1 is a one-to-one DM; group DMs are 3).
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn should_answer(
   active: bool,
   from_me: bool,
   from_bot: bool,
   ignore_bots: bool,
   channel_type: u64,
   is_reply: bool,
   author: u64,
   channel: u64,
   allowed_users: &[u64],
   allowed_channels: &[u64],
   cooldown_secs: f64,
   last_sent_ms: Option<u64>,
   now_ms: u64,
) -> bool {
   if !active || from_me || is_reply {
      return false;
   }
   if ignore_bots && from_bot {
      return false;
   }
   if channel_type != 1 {
      return false;
   }
   if !allowed_users.is_empty() && !allowed_users.contains(&author) {
      return false;
   }
   if !allowed_channels.is_empty() && !allowed_channels.contains(&channel) {
      return false;
   }
   if cooldown_secs > 0.0
      && let Some(last) = last_sent_ms
      && now_ms.saturating_sub(last) < (cooldown_secs * 1000.0) as u64
   {
      return false;
   }
   true
}

/// A wait between the two delay settings, picked by `seed`. A backwards pair reads as one value.
#[must_use]
pub fn delay_ms(min: f64, max: f64, seed: u64) -> u64 {
   let lo = min.max(0.0) as u64;
   let hi = (max.max(0.0) as u64).max(lo);
   lo + seed % (hi - lo + 1)
}

fn escaped(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
         c => out.push(c),
      }
   }
   out
}

/// The JSON body for the reply post, quoting the original when `quote` is set.
#[must_use]
pub fn body(content: &str, quote: Option<(u64, u64, Option<u64>)>, ping_replied: bool) -> String {
   let mut out = format!(
      "{{\"content\":\"{}\",\"tts\":false,\"flags\":0",
      escaped(content)
   );
   if let Some((message, channel, guild)) = quote {
      out.push_str(&format!(
         ",\"message_reference\":{{\"message_id\":\"{message}\",\"channel_id\":\"{channel}\""
      ));
      if let Some(guild) = guild {
         out.push_str(&format!(",\"guild_id\":\"{guild}\""));
      }
      out.push_str(&format!(
         "}},\"allowed_mentions\":{{\"parse\":[\"users\",\"roles\"],\"replied_user\":{ping_replied}}}"
      ));
   }
   out.push('}');
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn lines_split_and_trim() {
      assert_eq!(messages(" Hi! | |Away|"), ["Hi!".to_owned(), "Away".to_owned()]);
      assert!(messages("").is_empty());
   }

   #[test]
   fn ids_parse() {
      assert_eq!(ids("1, 2,x,3"), [1, 2, 3]);
      assert!(ids("").is_empty());
   }

   #[test]
   fn picking_modes() {
      let list = messages("a|b|c");
      assert_eq!(pick(&list, Pick::First, 0, 9), Some(("a".to_owned(), 0)));
      assert_eq!(pick(&list, Pick::Sequential, 2, 0), Some(("c".to_owned(), 3)));
      assert_eq!(pick(&list, Pick::Sequential, 3, 0), Some(("a".to_owned(), 4)));
      assert_eq!(pick(&list, Pick::Random, 0, 4), Some(("b".to_owned(), 0)));
      assert_eq!(pick(&[], Pick::Random, 0, 0), None);
   }

   #[test]
   fn answering_rules() {
      let users = [7];
      let base = |active: bool, bot: bool, kind: u64, reply: bool, last: Option<u64>| {
         should_answer(active, false, bot, true, kind, reply, 7, 5, &users, &[], 30.0, last, 100_000)
      };
      assert!(base(true, false, 1, false, None));
      assert!(!base(false, false, 1, false, None));
      assert!(!base(true, true, 1, false, None));
      assert!(!base(true, false, 3, false, None));
      assert!(!base(true, false, 0, false, None));
      assert!(!base(true, false, 1, true, None));
      assert!(!base(true, false, 1, false, Some(90_000)));
      assert!(base(true, false, 1, false, Some(60_000)));
   }

   #[test]
   fn delays_stay_in_the_pair() {
      assert_eq!(delay_ms(1000.0, 3000.0, 0), 1000);
      assert_eq!(delay_ms(1000.0, 3000.0, 5000), 1000 + 5000 % 2001);
      assert_eq!(delay_ms(3000.0, 1000.0, 77), 3000);
   }

   #[test]
   fn body_shapes() {
      assert_eq!(
         body("hi \"you\"", None, false),
         "{\"content\":\"hi \\\"you\\\"\",\"tts\":false,\"flags\":0}"
      );
      assert_eq!(
         body("back soon", Some((11, 22, Some(33))), true),
         "{\"content\":\"back soon\",\"tts\":false,\"flags\":0,\"message_reference\":{\"message_id\":\"11\",\"channel_id\":\"22\",\"guild_id\":\"33\"},\"allowed_mentions\":{\"parse\":[\"users\",\"roles\"],\"replied_user\":true}}"
      );
      assert_eq!(
         body("x", Some((11, 22, None)), false),
         "{\"content\":\"x\",\"tts\":false,\"flags\":0,\"message_reference\":{\"message_id\":\"11\",\"channel_id\":\"22\"},\"allowed_mentions\":{\"parse\":[\"users\",\"roles\"],\"replied_user\":false}}"
      );
   }
}
