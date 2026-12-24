//! Reading a message link into where to jump.

/// Where a jump goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
   pub guild:   Option<u64>,
   pub channel: u64,
   pub message: u64,
}

/// A Discord id: digits only, at most 20, and not zero.
fn id(text: &str) -> Option<u64> {
   if text.is_empty() || text.len() > 20 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
      return None;
   }
   text.parse().ok().filter(|&id| id != 0)
}

/// Reads a message link (`https://discord.com/channels/<server>/<channel>/<message>` on any
/// Discord host, or `discord://-/channels/...`), a `<channel>-<message>` pair, or a bare message id
/// which jumps in `here`. `@me` is a DM, which has no server.
pub fn target(text: &str, here: Option<u64>) -> Option<Target> {
   let text = text.trim();
   let path = text
      .strip_prefix("discord://-/channels/")
      .or_else(|| text.split_once("discord.com/channels/").map(|(_, rest)| rest))
      .or_else(|| text.split_once("discordapp.com/channels/").map(|(_, rest)| rest));
   if let Some(path) = path {
      let path = path.split(['?', '#']).next().unwrap_or(path);
      let parts: Vec<&str> = path.trim_end_matches('/').split('/').collect();
      if parts.len() < 3 {
         return None;
      }
      let channel = id(parts[1])?;
      let message = id(parts[2])?;
      let guild = if parts[0] == "@me" { None } else { Some(id(parts[0])?) };
      return Some(Target { guild, channel, message });
   }
   if let Some((channel, message)) = text.split_once('-')
      && let (Some(channel), Some(message)) = (id(channel), id(message))
   {
      return Some(Target { guild: None, channel, message });
   }
   Some(Target { guild: None, channel: here?, message: id(text)? })
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn a_server_link_keeps_its_server() {
      assert_eq!(
         target("https://discord.com/channels/123456789012345678/223456789012345678/323456789012345678", None),
         Some(Target { guild: Some(123456789012345678), channel: 223456789012345678, message: 323456789012345678 })
      );
   }

   #[test]
   fn a_dm_link_has_no_server() {
      assert_eq!(
         target("discord://-/channels/@me/223456789012345678/323456789012345678", None),
         Some(Target { guild: None, channel: 223456789012345678, message: 323456789012345678 })
      );
   }

   #[test]
   fn other_hosts_and_trailing_junk_work() {
      for text in [
         "https://canary.discord.com/channels/1/2/3",
         "https://ptb.discordapp.com/channels/1/2/3/",
         "  https://discord.com/channels/1/2/3?jump=1  ",
      ] {
         assert_eq!(target(text, None), Some(Target { guild: Some(1), channel: 2, message: 3 }), "{text}");
      }
   }

   #[test]
   fn a_channel_message_pair_works() {
      assert_eq!(target("223456789012345678-323456789012345678", None), Some(Target {
         guild:   None,
         channel: 223456789012345678,
         message: 323456789012345678,
      }));
   }

   #[test]
   fn a_bare_id_jumps_here() {
      assert_eq!(target("323456789012345678", Some(9)), Some(Target {
         guild:   None,
         channel: 9,
         message: 323456789012345678,
      }));
      assert_eq!(target("323456789012345678", None), None);
   }

   #[test]
   fn junk_is_refused() {
      for text in ["", "hello", "https://discord.com/channels/1/2", "0", "https://example.com/x/y/z", "1-2-3"] {
         assert_eq!(target(text, Some(9)), None, "{text}");
      }
   }
}
