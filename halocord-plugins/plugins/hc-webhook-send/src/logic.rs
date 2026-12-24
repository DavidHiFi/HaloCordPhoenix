//! Webhook Send's checks and payload building, kept apart from the host so they test natively.

const HOSTS: [&str; 4] = ["discord.com", "canary.discord.com", "ptb.discord.com", "discordapp.com"];

/// What the page holds for one message.
#[derive(Clone, Default)]
pub struct Draft {
   pub content:     String,
   pub username:    String,
   pub avatar:      String,
   pub tts:         bool,
   pub thread_name: String,
   pub title:       String,
   pub description: String,
   pub link:        String,
   pub color:       String,
   pub image:       String,
   pub footer:      String,
}

/// The webhook's id and token from a webhook link on one of Discord's hosts.
pub fn parts(url: &str) -> Option<(&str, &str)> {
   let rest = url.trim().strip_prefix("https://")?;
   let (host, path) = rest.split_once('/')?;
   if !HOSTS.contains(&host) {
      return None;
   }
   let path = path.split(['?', '#']).next()?;
   let path = path.strip_prefix("api/")?;
   let path = match path.split_once('/') {
      Some((version, rest)) if version.starts_with('v') && version[1..].parse::<u8>().is_ok() => {
         rest
      },
      _ => path,
   };
   let mut pieces = path.strip_prefix("webhooks/")?.split('/');
   let id = pieces.next().filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))?;
   let token = pieces.next().filter(|token| !token.is_empty())?;
   pieces.next().is_none().then_some((id, token))
}

/// The link to post to: the clean webhook link, waiting for the message, in a thread if given.
pub fn send_url(url: &str, thread: &str) -> Option<String> {
   let (id, token) = parts(url)?;
   let mut out = format!("https://discord.com/api/webhooks/{id}/{token}?wait=true");
   let thread = thread.trim();
   if !thread.is_empty() {
      if !thread.bytes().all(|b| b.is_ascii_digit()) {
         return None;
      }
      out.push_str("&thread_id=");
      out.push_str(thread);
   }
   Some(out)
}

/// A short name for a saved webhook that never shows its token.
pub fn label(url: &str, name: &str) -> String {
   if !name.trim().is_empty() {
      return name.trim().to_owned();
   }
   match parts(url) {
      Some((id, _)) => format!("Webhook {}", &id[id.len().saturating_sub(4)..]),
      None => "Webhook".to_owned(),
   }
}

/// A colour typed as `#rrggbb`, `0xrrggbb` or a plain number.
pub fn parse_color(text: &str) -> Option<u32> {
   let text = text.trim();
   let hex = text.strip_prefix('#').or_else(|| text.strip_prefix("0x"));
   let value = match hex {
      Some(hex) => u32::from_str_radix(hex, 16).ok()?,
      None => text.parse().ok()?,
   };
   (value <= 0x00ff_ffff).then_some(value)
}

/// `text` as a JSON string.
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
         c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

fn field(out: &mut Vec<String>, key: &str, value: &str) {
   let value = value.trim();
   if !value.is_empty() {
      out.push(format!("{}:{}", quote(key), quote(value)));
   }
}

fn media(out: &mut Vec<String>, key: &str, url: &str) {
   let url = url.trim();
   if !url.is_empty() {
      out.push(format!("{}:{{\"url\":{}}}", quote(key), quote(url)));
   }
}

/// The embed as JSON, or `None` when it has nothing to show.
fn embed(draft: &Draft) -> Result<Option<String>, String> {
   let mut parts = Vec::new();
   field(&mut parts, "title", &draft.title);
   field(&mut parts, "description", &draft.description);
   field(&mut parts, "url", &draft.link);
   media(&mut parts, "image", &draft.image);
   if !draft.footer.trim().is_empty() {
      parts.push(format!("\"footer\":{{\"text\":{}}}", quote(draft.footer.trim())));
   }
   let shows = !parts.is_empty();
   if !draft.color.trim().is_empty() {
      let color = parse_color(&draft.color)
         .ok_or("The colour must look like #5865f2, 0x5865f2 or a number")?;
      parts.push(format!("\"color\":{color}"));
   }
   Ok(shows.then(|| format!("{{{}}}", parts.join(","))))
}

/// The JSON body for the webhook, or what is missing.
pub fn payload(draft: &Draft) -> Result<String, String> {
   let embed = embed(draft)?;
   if draft.content.trim().is_empty() && embed.is_none() {
      return Err("Add a message or an embed title, text or picture".to_owned());
   }
   if draft.content.chars().count() > 2000 {
      return Err("The message is over 2000 characters".to_owned());
   }
   let mut parts = Vec::new();
   field(&mut parts, "content", &draft.content);
   field(&mut parts, "username", &draft.username);
   field(&mut parts, "avatar_url", &draft.avatar);
   field(&mut parts, "thread_name", &draft.thread_name);
   if draft.tts {
      parts.push("\"tts\":true".to_owned());
   }
   if let Some(embed) = embed {
      parts.push(format!("\"embeds\":[{embed}]"));
   }
   Ok(format!("{{{}}}", parts.join(",")))
}

/// One saved webhook: its link and the name it had when last used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
   pub url:  String,
   pub name: String,
}

/// `list` with `url` moved to the front, keeping at most `max`.
pub fn remember(list: &[Saved], url: &str, name: &str, max: usize) -> Vec<Saved> {
   let url = url.trim();
   let old = list.iter().find(|saved| saved.url == url);
   let name = if name.trim().is_empty() {
      old.map(|saved| saved.name.clone()).unwrap_or_default()
   } else {
      name.trim().to_owned()
   };
   let mut out = vec![Saved { url: url.to_owned(), name }];
   out.extend(list.iter().filter(|saved| saved.url != url).cloned());
   out.truncate(max.max(1));
   out
}

/// The saved list as JSON for storage.
pub fn saved_json(list: &[Saved]) -> String {
   let items: Vec<String> = list
      .iter()
      .map(|saved| format!("{{\"url\":{},\"name\":{}}}", quote(&saved.url), quote(&saved.name)))
      .collect();
   format!("[{}]", items.join(","))
}

#[cfg(test)]
mod tests {
   use super::*;

   const URL: &str = "https://discord.com/api/webhooks/123456789/abc-DEF_1";

   #[test]
   fn links() {
      assert_eq!(parts(URL), Some(("123456789", "abc-DEF_1")));
      assert_eq!(parts("https://ptb.discord.com/api/v10/webhooks/1/t?x=1"), Some(("1", "t")));
      assert_eq!(parts("http://discord.com/api/webhooks/1/t"), None);
      assert_eq!(parts("https://evil.example/api/webhooks/1/t"), None);
      assert_eq!(parts("https://discord.com/api/webhooks/1"), None);
      assert_eq!(parts("https://discord.com/api/webhooks/x/t"), None);
      assert_eq!(
         send_url(URL, " 42 ").as_deref(),
         Some("https://discord.com/api/webhooks/123456789/abc-DEF_1?wait=true&thread_id=42")
      );
      assert_eq!(send_url(URL, "4a"), None);
      assert_eq!(label(URL, ""), "Webhook 6789");
      assert_eq!(label(URL, " Bot "), "Bot");
   }

   #[test]
   fn bodies() {
      assert_eq!(parse_color("#5865F2"), Some(0x58_65f2));
      assert_eq!(parse_color("0xff"), Some(255));
      assert_eq!(parse_color("100"), Some(100));
      assert_eq!(parse_color("#1000000"), None);
      assert_eq!(parse_color("blue"), None);
      let mut draft = Draft::default();
      assert!(payload(&draft).is_err());
      draft.content = "hi \"there\"\n".to_owned();
      draft.tts = true;
      assert_eq!(payload(&draft).unwrap(), "{\"content\":\"hi \\\"there\\\"\",\"tts\":true}");
      draft.content.clear();
      draft.color = "#ff0000".to_owned();
      assert!(payload(&draft).is_err(), "a colour alone is not an embed");
      draft.title = "T".to_owned();
      draft.image = "https://x.test/a.png".to_owned();
      assert_eq!(
         payload(&draft).unwrap(),
         "{\"tts\":true,\"embeds\":[{\"title\":\"T\",\"image\":{\"url\":\"https://x.test/a.png\"},\
          \"color\":16711680}]}"
      );
      draft.color = "red".to_owned();
      assert!(payload(&draft).is_err());
   }

   #[test]
   fn saved() {
      let a = Saved { url: "a".to_owned(), name: "A".to_owned() };
      let b = Saved { url: "b".to_owned(), name: String::new() };
      let list = remember(&[a.clone(), b.clone()], "b", "", 5);
      assert_eq!(list, vec![b.clone(), a.clone()]);
      let list = remember(&list, "a", "New", 1);
      assert_eq!(list, vec![Saved { url: "a".to_owned(), name: "New".to_owned() }]);
      assert_eq!(saved_json(&[a]), "[{\"url\":\"a\",\"name\":\"A\"}]");
   }
}
