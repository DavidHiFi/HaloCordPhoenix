/// What a failed forward was trying to send.
pub struct Source {
   pub channel:     u64,
   pub content:     String,
   pub attachments: Vec<(u64, String)>,
}

/// The parts picked for a forward.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parts {
   pub embeds:      Vec<u32>,
   pub attachments: Vec<u64>,
}

/// The most links put in one message, as Discord previews only five.
const LINKS: usize = 5;

/// The messages that stand in for a forward Discord refused.
#[must_use]
pub fn fallback(source: &Source, preface: &str, parts: Option<&Parts>) -> Vec<String> {
   let line = format!("\n{preface} ");
   let content = source.content.trim().replace('\n', &line);
   let head = format!("{line}*Forwarded from <#{}>*{line}{content}", source.channel);
   let links: Vec<&str> = source
      .attachments
      .iter()
      .filter(|(id, _)| parts.is_none_or(|parts| parts.attachments.contains(id)))
      .map(|(_, url)| url.as_str())
      .collect();
   if links.is_empty() {
      return vec![head];
   }
   links
      .chunks(LINKS)
      .enumerate()
      .map(|(at, group)| {
         let start = if at == 0 { format!("{head}{line}Attachments:{line}") } else { line.clone() };
         start + &group.join(&line)
      })
      .collect()
}

/// `body`, a forward as Discord sends it, limited to `parts`.
#[must_use]
pub fn limited(body: &str, parts: &Parts) -> Option<String> {
   const KEY: &str = "\"message_reference\":";
   if body.contains("\"forward_only\":") {
      return None;
   }
   let key = body.find(KEY)? + KEY.len();
   let open = key + body[key..].find(|letter: char| !letter.is_ascii_whitespace())?;
   if !body[open..].starts_with('{') {
      return None;
   }
   let (before, after) = body.split_at(open + 1);
   Some(format!("{before}{},{after}", only(parts)))
}

fn only(parts: &Parts) -> String {
   let mut embeds = parts.embeds.clone();
   embeds.sort_unstable();
   let embeds: Vec<String> = embeds.iter().map(u32::to_string).collect();
   let mut attachments: Vec<String> = parts.attachments.iter().map(|id| format!("\"{id}\"")).collect();
   // Discord refuses a choice of nothing, but takes a file that does not exist.
   if embeds.is_empty() && attachments.is_empty() {
      attachments.push("\"0\"".to_owned());
   }
   format!(
      "\"forward_only\":{{\"embed_indices\":[{}],\"attachment_ids\":[{}]}}",
      embeds.join(","),
      attachments.join(",")
   )
}

/// The body that forwards `message` of `channel`.
#[must_use]
pub fn forward(guild: Option<u64>, channel: u64, message: u64, nonce: u64) -> String {
   let guild = guild.map(|guild| format!("\"guild_id\":\"{guild}\",")).unwrap_or_default();
   format!(
      "{{\"content\":\"\",\"nonce\":\"{nonce}\",\"message_reference\":{{\"type\":1,{guild}\"channel_id\":\"{channel}\",\"message_id\":\"{message}\"}}}}"
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   fn source(files: u64) -> Source {
      Source {
         channel:     7,
         content:     " one\ntwo ".to_owned(),
         attachments: (0..files).map(|id| (id, format!("u{id}"))).collect(),
      }
   }

   #[test]
   fn text_is_quoted_line_by_line() {
      assert_eq!(fallback(&source(0), ">", None), ["\n> *Forwarded from <#7>*\n> one\n> two"]);
      assert_eq!(fallback(&source(0), "-#", None), ["\n-# *Forwarded from <#7>*\n-# one\n-# two"]);
   }

   #[test]
   fn files_go_five_to_a_message() {
      let sent = fallback(&source(6), ">", None);
      assert_eq!(sent.len(), 2);
      assert!(sent[0].ends_with("\n> Attachments:\n> u0\n> u1\n> u2\n> u3\n> u4"));
      assert_eq!(sent[1], "\n> u5");
   }

   #[test]
   fn only_picked_files_are_listed() {
      let parts = Parts { embeds: vec![], attachments: vec![1] };
      assert!(fallback(&source(3), ">", Some(&parts))[0].ends_with("Attachments:\n> u1"));
   }

   #[test]
   fn a_forward_is_limited_to_its_parts() {
      let parts = Parts { embeds: vec![2, 0], attachments: vec![9] };
      assert_eq!(
         limited(r#"{"message_reference":{"type":1}}"#, &parts).as_deref(),
         Some(r#"{"message_reference":{"forward_only":{"embed_indices":[0,2],"attachment_ids":["9"]},"type":1}}"#)
      );
      assert_eq!(limited(r#"{"message_reference":null}"#, &parts), None);
      assert_eq!(limited(r#"{"content":"hi"}"#, &parts), None);
   }

   #[test]
   fn picking_nothing_names_a_file_that_is_not_there() {
      let body = limited(r#"{"message_reference": {"type":1}}"#, &Parts::default());
      assert!(body.is_some_and(|body| body.contains(r#""embed_indices":[],"attachment_ids":["0"]"#)));
   }

   #[test]
   fn a_forward_names_its_server_only_when_it_has_one() {
      assert!(forward(Some(1), 2, 3, 4).contains(r#""guild_id":"1","channel_id":"2","message_id":"3""#));
      assert!(!forward(None, 2, 3, 4).contains("guild_id"));
   }
}
