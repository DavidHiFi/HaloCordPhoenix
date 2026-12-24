//! Finding Discord invite codes in message text.

/// Where an invite code starts, lower case. `discord.com/channels/...` is a message link, not an invite.
const HOSTS: [&str; 5] = ["discord.gg/", "discord.me/", "dsc.gg/", "discord.com/invite/", "discordapp.com/invite/"];

fn code_char(ch: char) -> bool {
   ch.is_ascii_alphanumeric() || ch == '-' || ch == '_'
}

/// Adds each invite code in `text` to `out`, once.
pub fn codes(text: &str, out: &mut Vec<String>) {
   let lower = text.to_ascii_lowercase();
   for host in HOSTS {
      let mut from = 0;
      while let Some(found) = lower[from..].find(host) {
         let start = from + found;
         from = start + host.len();
         let joined = lower[..start].chars().next_back().is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '-');
         if joined {
            continue;
         }
         let code: String = text[from..].chars().take_while(|ch| code_char(*ch)).collect();
         if code.len() >= 2 && !out.contains(&code) {
            out.push(code);
         }
      }
   }
}

/// The settings' list of invite codes or server ids that are never hidden.
pub fn listed(text: &str) -> Vec<String> {
   text.split([',', ' ', '\n']).map(str::trim).filter(|part| !part.is_empty()).map(str::to_owned).collect()
}

/// The JSON for a local MESSAGE_DELETE, so a message leaves the view without being deleted for anyone.
pub fn delete_json(id: &str, channel: &str, guild: Option<&str>) -> String {
   match guild {
      Some(guild) => format!(r#"{{"id":"{id}","channel_id":"{channel}","guild_id":"{guild}"}}"#),
      None => format!(r#"{{"id":"{id}","channel_id":"{channel}"}}"#),
   }
}

/// A list of JSON values as one JSON array.
pub fn array(items: &[String]) -> String {
   format!("[{}]", items.join(","))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn finds_codes() {
      let mut out = Vec::new();
      codes("join discord.gg/Abc-1 and https://discord.com/invite/xyZ_2 or DSC.GG/hey!", &mut out);
      assert_eq!(out.len(), 3);
      assert!(out.contains(&"Abc-1".to_owned()));
      assert!(out.contains(&"xyZ_2".to_owned()));
      assert!(out.contains(&"hey".to_owned()));
   }

   #[test]
   fn skips_non_invites() {
      let mut out = Vec::new();
      codes("https://discord.com/channels/1/2 notdiscord.gg/abc discord.gg/a", &mut out);
      assert!(out.is_empty());
      codes("discord.gg/abc discord.gg/abc", &mut out);
      assert_eq!(out, vec!["abc".to_owned()]);
   }

   #[test]
   fn helpers() {
      assert_eq!(listed("abc, 123\nxyz"), vec!["abc", "123", "xyz"]);
      assert_eq!(delete_json("1", "2", None), r#"{"id":"1","channel_id":"2"}"#);
      assert_eq!(delete_json("1", "2", Some("3")), r#"{"id":"1","channel_id":"2","guild_id":"3"}"#);
      assert_eq!(array(&["1".to_owned(), "{}".to_owned()]), "[1,{}]");
   }
}
