//! Builds the line under a forwarded message. No host calls, so it tests on the host.

/// Where a forwarded message came from, read from its `message_reference`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Forward {
   pub guild:   Option<u64>,
   pub channel: u64,
   pub message: u64,
}

/// What to show, from the settings.
pub struct Shown {
   pub guild:   bool,
   pub channel: bool,
   pub time:    bool,
}

/// Discord's epoch, in ms since 1970.
const EPOCH: u64 = 1_420_070_400_000;

/// When a message was sent, in seconds since 1970, from its id.
#[must_use]
pub fn sent(id: u64) -> u64 {
   ((id >> 22) + EPOCH) / 1000
}

/// Discord markup for the line, or `None` when nothing is left to show.
#[must_use]
pub fn line(forward: Forward, guild_name: Option<&str>, shown: &Shown) -> Option<String> {
   let mut parts = Vec::new();
   if shown.guild
      && forward.guild.is_some()
      && let Some(name) = guild_name.map(str::trim).filter(|name| !name.is_empty())
   {
      parts.push(format!("**{}**", escape(name)));
   }
   if shown.channel {
      parts.push(format!("<#{}>", forward.channel));
   }
   if shown.time {
      parts.push(format!("<t:{}:f>", sent(forward.message)));
   }
   (!parts.is_empty()).then(|| parts.join(" · "))
}

/// Keeps a server name from turning into markup.
fn escape(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for ch in text.chars() {
      if matches!(ch, '\\' | '*' | '_' | '~' | '`' | '|' | '<' | '>' | '[' | ']' | '#' | '@' | ':') {
         out.push('\\');
      }
      out.push(ch);
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   const ALL: Shown = Shown { guild: true, channel: true, time: true };

   #[test]
   fn sent_time() {
      // 175928847299117063 is Discord's documented example: 2016-04-30 11:18:25.796 UTC.
      assert_eq!(sent(175_928_847_299_117_063), 1_462_015_105);
   }

   #[test]
   fn full_line() {
      let forward = Forward { guild: Some(1), channel: 2, message: 175_928_847_299_117_063 };
      assert_eq!(line(forward, Some("Cool *Server*"), &ALL).unwrap(), "**Cool \\*Server\\*** · <#2> · <t:1462015105:f>");
   }

   #[test]
   fn dm_and_off() {
      let forward = Forward { guild: None, channel: 5, message: 175_928_847_299_117_063 };
      assert_eq!(line(forward, None, &ALL).unwrap(), "<#5> · <t:1462015105:f>");
      let none = Shown { guild: false, channel: false, time: false };
      assert_eq!(line(forward, None, &none), None);
   }
}
