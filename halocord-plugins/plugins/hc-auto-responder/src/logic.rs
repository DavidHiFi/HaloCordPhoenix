//! AutoResponder's prompt building and reply maths, as in TestCord's plugin. The
//! original asked TestcordAI to chat; this port asks the service named in its own
//! settings (see the plugin page), with the same prompt and the same waits.

/// Whether an incoming message is answered, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
   /// A one-to-one DM.
   Direct,
   /// A server message that triggered a reply (`mention`, `reply` or `followup`).
   Server(&'static str),
   /// Leave it alone.
   Skip,
}

/// The original's trigger rules: DMs always, servers only when switched on and the
/// message mentions you, answers you, or continues a chat it is already in.
#[must_use]
pub fn gate(is_dm: bool, talk_in_servers: bool, mention: bool, replied_to_me: bool, followup_fresh: bool) -> Gate {
   if is_dm {
      return Gate::Direct;
   }
   if !talk_in_servers {
      return Gate::Skip;
   }
   if mention {
      Gate::Server("mention")
   } else if replied_to_me {
      Gate::Server("reply")
   } else if followup_fresh {
      Gate::Server("followup")
   } else {
      Gate::Skip
   }
}

/// User ids from a setting, split by commas. Anything not a number drops out.
#[must_use]
pub fn id_list(raw: &str) -> Vec<u64> {
   raw.split(',')
      .map(|part| part.trim())
      .filter_map(|part| part.parse().ok())
      .collect()
}

/// The chat history block for the prompt: one `WHO: text` line per message.
#[must_use]
pub fn format_history(lines: &[(String, String)]) -> String {
   lines
      .iter()
      .map(|(who, content)| format!("{who}: {content}"))
      .collect::<Vec<String>>()
      .join("\n")
}

/// The prompt the original sends, word for word apart from the filled-in parts.
#[must_use]
pub fn prompt(
   personal_info: &str,
   writing_style: &str,
   instructions: &str,
   blacklist: &str,
   history: &str,
   latest: &str,
   gate: Gate,
) -> String {
   let server_note = match gate {
      Gate::Server(_) => " This is a server channel, so only respond to FRIEND and ignore unrelated people.",
      _ => "",
   };
   let context = match gate {
      Gate::Direct => "Direct message.".to_owned(),
      Gate::Server(trigger) => format!("Server trigger: {trigger}. Always reply to this exact message."),
      Gate::Skip => String::new(),
   };
   format!(
      "You are the user (ME). Reply to the last message from FRIEND.{server_note}\n        \nMY PERSONAL INFO:\n{personal_info}\n\nMY WRITING STYLE:\n{writing_style}\n\nMY INSTRUCTIONS:\n{instructions}\n\nBLACKLIST:\n{blacklist}\n\nHISTORY:\n{history}\n\nLATEST MESSAGE : \"{latest}\"\n\nCONTEXT:\n{context}\n\nBEHAVIOR RULES (CRUCIAL):\n1. SHORT REPLIES: Keep responses concise (1 or 2 sentences max). Don't write long paragraphs.\n2. DISCREET INFO: Only use my personal info (e.g. Paris) if relevant. Don't bring everything back to Paris in every message.\n3. NATURAL WRITTEN STYLE: In text, you don't say \"uh...\" or \"wait\" when thinking. Just give the result or continue the sentence. Remove all traces of oral hesitation.\n4. HUMAN: Talk like a buddy on Discord (light SMS language allowed if my style permits it).\n\nMISSION:\nReply naturally. ONLY RETURN THE TEXT OF YOUR REPLY."
   )
}

/// The wait before the answer goes out, in milliseconds: a random whole second between
/// the two delay settings, plus two seconds for a long answer, as in the original.
#[must_use]
pub fn send_delay_ms(min_secs: f64, max_secs: f64, seed: u64, reply_len: usize) -> u64 {
   let lo = min_secs.max(0.0) as i64;
   let hi = (max_secs.max(0.0) as i64).max(lo);
   let base = lo + (seed % (hi - lo + 1) as u64) as i64;
   let extra = if reply_len > 100 { 2 } else { 0 };
   ((base + extra).max(0) * 1000) as u64
}

/// The chat completions address for a service base like `https://example.com/v1`.
#[must_use]
pub fn endpoint(base: &str) -> String {
   let trimmed = base.trim().trim_end_matches('/');
   if trimmed.ends_with("/chat/completions") {
      trimmed.to_owned()
   } else {
      format!("{trimmed}/chat/completions")
   }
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

/// The JSON body for a chat request with the original's system line, temperature and cap.
#[must_use]
pub fn chat_body(model: &str, user_prompt: &str, temperature: f64, max_tokens: u32) -> String {
   format!(
      "{{\"model\":\"{}\",\"messages\":[{{\"role\":\"system\",\"content\":\"You are an ultra-customizable AutoResponder for Discord.\"}},{{\"role\":\"user\",\"content\":\"{}\"}}],\"temperature\":{},\"max_tokens\":{}}}",
      escaped(model),
      escaped(user_prompt),
      temperature,
      max_tokens
   )
}

/// Whether an AI answer is usable: the original sends nothing back when the chat helper
/// answered with an error line starting with ❌, and nothing when it sent no text.
#[must_use]
pub fn usable_reply(text: &str) -> bool {
   !text.trim().is_empty() && !text.starts_with('❌')
}

/// The JSON body for a plain answer post.
#[must_use]
pub fn plain_body(content: &str) -> String {
   format!("{{\"content\":\"{}\",\"tts\":false,\"flags\":0}}", escaped(content))
}

/// The JSON body for a server answer posted as a reply to `message_id`.
#[must_use]
pub fn reply_body(content: &str, message_id: u64, channel: u64, guild: Option<u64>) -> String {
   let guild_part = guild.map_or_else(String::new, |guild| format!(",\"guild_id\":\"{guild}\""));
   format!(
      "{{\"content\":\"{}\",\"tts\":false,\"flags\":0,\"message_reference\":{{\"message_id\":\"{message_id}\",\"channel_id\":\"{channel}\"{guild_part}}},\"allowed_mentions\":{{\"parse\":[\"users\"],\"replied_user\":true}}}}",
      escaped(content)
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn gates_follow_the_original() {
      assert_eq!(gate(true, false, false, false, false), Gate::Direct);
      assert_eq!(gate(false, false, true, false, false), Gate::Skip);
      assert_eq!(gate(false, true, true, false, false), Gate::Server("mention"));
      assert_eq!(gate(false, true, false, true, false), Gate::Server("reply"));
      assert_eq!(gate(false, true, false, false, true), Gate::Server("followup"));
      assert_eq!(gate(false, true, false, false, false), Gate::Skip);
   }

   #[test]
   fn prompt_carries_the_parts() {
      let text = prompt("Sam in Oslo", "no caps", "be brief", "work, politics", "FRIEND: hey", "you there?", Gate::Direct);
      assert!(text.contains("MY PERSONAL INFO:\nSam in Oslo"));
      assert!(text.contains("MY WRITING STYLE:\nno caps"));
      assert!(text.contains("BLACKLIST:\nwork, politics"));
      assert!(text.contains("HISTORY:\nFRIEND: hey"));
      assert!(text.contains("LATEST MESSAGE : \"you there?\""));
      assert!(text.contains("CONTEXT:\nDirect message."));
      assert!(text.contains("ONLY RETURN THE TEXT OF YOUR REPLY."));
      let server = prompt("", "", "", "", "", "hi", Gate::Server("mention"));
      assert!(server.contains("Server trigger: mention. Always reply to this exact message."));
      assert!(server.contains("only respond to FRIEND"));
   }

   #[test]
   fn history_formats() {
      assert_eq!(
         format_history(&[("ME".to_owned(), "hi".to_owned()), ("FRIEND".to_owned(), "yo".to_owned())]),
         "ME: hi\nFRIEND: yo"
      );
   }

   #[test]
   fn waits_and_replies() {
      assert_eq!(send_delay_ms(5.0, 12.0, 0, 10), 5000);
      assert_eq!(send_delay_ms(5.0, 12.0, 0, 101), 7000);
      let mid = send_delay_ms(5.0, 12.0, 3, 10);
      assert!((5000..=12000).contains(&mid), "{mid}");
      assert_eq!(send_delay_ms(12.0, 5.0, 9, 10), 12000);
      assert!(usable_reply("sounds good"));
      assert!(!usable_reply("❌ the key failed"));
      assert!(!usable_reply("  "));
   }

   #[test]
   fn endpoints_and_bodies() {
      assert_eq!(endpoint("https://example.com/v1/"), "https://example.com/v1/chat/completions");
      assert_eq!(endpoint("https://example.com/v1/chat/completions"), "https://example.com/v1/chat/completions");
      assert_eq!(
         chat_body("m1", "say \"hi\"", 0.7, 500),
         "{\"model\":\"m1\",\"messages\":[{\"role\":\"system\",\"content\":\"You are an ultra-customizable AutoResponder for Discord.\"},{\"role\":\"user\",\"content\":\"say \\\"hi\\\"\"}],\"temperature\":0.7,\"max_tokens\":500}"
      );
      assert_eq!(
         reply_body("yo", 11, 22, Some(33)),
         "{\"content\":\"yo\",\"tts\":false,\"flags\":0,\"message_reference\":{\"message_id\":\"11\",\"channel_id\":\"22\",\"guild_id\":\"33\"},\"allowed_mentions\":{\"parse\":[\"users\"],\"replied_user\":true}}"
      );
      assert_eq!(id_list("1, x,2"), [1, 2]);
   }
}
