//! Finding message links and writing their previews, kept apart from the host calls so it can be
//! tested.

/// A link to a message: its server (None for DMs), channel and id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Link {
   pub guild:   Option<u64>,
   pub channel: u64,
   pub message: u64,
}

/// What a linked message says, as far as the preview needs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preview {
   pub author:      String,
   pub content:     String,
   pub attachments: usize,
   pub embeds:      usize,
}

fn snowflake(text: &str) -> Option<u64> {
   (17..=20).contains(&text.len()).then(|| text.parse().ok()).flatten()
}

/// Every message link in `text`, in order and without repeats, at most `most`. Links wrapped in
/// `<...>`, which Discord shows without a preview, are skipped.
#[must_use]
pub fn links(text: &str, most: usize) -> Vec<Link> {
   let mut found: Vec<Link> = Vec::new();
   let mut rest = text;
   let mut offset = 0;
   while let Some(at) = rest.find("/channels/") {
      let start = offset + at;
      let head = &text[..start];
      // Past the whole separator character: a wide space is more than one byte.
      let word_start = head
         .rfind(|c: char| c.is_whitespace() || c == '<')
         .map_or(0, |i| i + head[i..].chars().next().map_or(1, char::len_utf8));
      let host = &text[word_start..start];
      let wrapped = head[..word_start].ends_with('<');
      let after = &text[start + "/channels/".len()..];
      let mut parts = after.splitn(4, '/');
      let (guild, channel, message) = (parts.next(), parts.next(), parts.next());
      if !wrapped
         && discord_host(host)
         && let (Some(guild), Some(channel), Some(message)) = (guild, channel, message)
      {
         let message: String = message.chars().take_while(char::is_ascii_digit).collect();
         if let (Some(channel), Some(message)) = (snowflake(channel), snowflake(&message)) {
            let guild = if guild == "@me" { None } else { snowflake(guild) };
            let link = Link {
               guild,
               channel,
               message,
            };
            if (guild.is_some() || after.starts_with("@me/")) && !found.contains(&link) {
               found.push(link);
               if found.len() >= most {
                  break;
               }
            }
         }
      }
      offset = start + "/channels/".len();
      rest = &text[offset..];
   }
   found
}

fn discord_host(host: &str) -> bool {
   let Some(host) = host.strip_prefix("https://").or_else(|| host.strip_prefix("http://")) else {
      return false;
   };
   let base = host.rsplitn(3, '.').take(2).collect::<Vec<_>>();
   matches!(base.as_slice(), ["com", "discord" | "discordapp"])
}

/// Whether a link may get a preview under the list rules: `allow_only` treats `ids` as the only
/// servers, channels or people shown, otherwise as the ones never shown.
#[must_use]
pub fn allowed(ids: &[u64], allow_only: bool, link: &Link, author: Option<u64>) -> bool {
   if ids.is_empty() {
      return true;
   }
   let listed =
      [link.guild, Some(link.channel), author].iter().flatten().any(|id| ids.contains(id));
   listed == allow_only
}

/// The ids in a comma or space separated list.
#[must_use]
pub fn ids(text: &str) -> Vec<u64> {
   text.split([',', ' ', '\n']).filter_map(|part| part.trim().parse().ok()).collect()
}

/// The preview as Discord markup: a quote with the author, the channel and the text cut to
/// `length` characters.
#[must_use]
pub fn markup(link: &Link, preview: &Preview, length: usize, show_channel: bool) -> String {
   let mut head = format!("**{}**", escape(&preview.author));
   if show_channel {
      head.push_str(&format!(" in <#{}>", link.channel));
   }
   let mut body = cut(preview.content.trim(), length);
   let mut extras = Vec::new();
   if preview.attachments > 0 {
      extras.push(count(preview.attachments, "attachment"));
   }
   if preview.embeds > 0 {
      extras.push(count(preview.embeds, "embed"));
   }
   if !extras.is_empty() {
      if !body.is_empty() {
         body.push('\n');
      }
      body.push_str(&format!("*{}*", extras.join(", ")));
   }
   let mut out = format!("> {head}");
   for line in body.lines() {
      out.push_str("\n> ");
      out.push_str(line);
   }
   out
}

/// The text when there is no preview to show.
#[must_use]
pub fn missing(link: &Link) -> String {
   format!("> *Linked message in <#{}> could not be loaded*", link.channel)
}

fn count(n: usize, what: &str) -> String {
   if n == 1 { format!("1 {what}") } else { format!("{n} {what}s") }
}

fn escape(text: &str) -> String {
   text.replace('*', "\\*").replace('_', "\\_").replace('`', "\\`")
}

/// `text` cut to `length` characters at most, ending in an ellipsis when cut.
#[must_use]
pub fn cut(text: &str, length: usize) -> String {
   if text.chars().count() <= length {
      return text.to_owned();
   }
   let mut out: String = text.chars().take(length.saturating_sub(1)).collect();
   out = out.trim_end().to_owned();
   out.push('…');
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   const SERVER: u64 = 100_000_000_000_000_001;
   const CHANNEL: u64 = 100_000_000_000_000_002;
   const MESSAGE: u64 = 100_000_000_000_000_003;

   #[test]
   fn finds_links() {
      let text = format!(
         "look https://discord.com/channels/{SERVER}/{CHANNEL}/{MESSAGE} and \
          https://ptb.discordapp.com/channels/@me/{CHANNEL}/{SERVER}?x=1"
      );
      let found = links(&text, 5);
      assert_eq!(found.len(), 2);
      assert_eq!(found[0], Link {
         guild:   Some(SERVER),
         channel: CHANNEL,
         message: MESSAGE,
      });
      assert_eq!(found[1].guild, None);
      assert_eq!(found[1].message, SERVER);
   }

   #[test]
   fn skips_others() {
      let wrapped = format!("<https://discord.com/channels/{SERVER}/{CHANNEL}/{MESSAGE}>");
      assert!(links(&wrapped, 5).is_empty());
      let fake = format!("https://notdiscord.org/channels/{SERVER}/{CHANNEL}/{MESSAGE}");
      assert!(links(&fake, 5).is_empty());
      let channel_only = format!("https://discord.com/channels/{SERVER}/{CHANNEL}");
      assert!(links(&channel_only, 5).is_empty());
      let twice = format!("https://discord.com/channels/{SERVER}/{CHANNEL}/{MESSAGE} ").repeat(3);
      assert_eq!(links(&twice, 5).len(), 1);
   }

   #[test]
   fn wide_spaces() {
      // A word after a wide space (more than one byte) starts past the whole
      // character, so the link after it is still found.
      for space in ["\u{a0}", "\u{3000}", "\u{202f}"] {
         let text =
            format!("see{space}https://discord.com/channels/{SERVER}/{CHANNEL}/{MESSAGE}");
         assert_eq!(links(&text, 5), vec![Link {
            guild:   Some(SERVER),
            channel: CHANNEL,
            message: MESSAGE,
         }]);
      }
   }

   #[test]
   fn any_text_is_safe() {
      // A fixed pseudo-random sweep of link-ish text with wide spaces and
      // emoji: looking for links in any of it must never panic.
      let alphabet: Vec<char> =
         "https:/channels@me0123456789 \u{a0}\u{3000}\u{1f600}<>".chars().collect();
      let mut seed = 123_456_789_u64;
      for _ in 0..2000 {
         let mut text = String::new();
         for _ in 0..seed % 64 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            text.push(alphabet[(seed >> 33) as usize % alphabet.len()]);
         }
         let _ = links(&text, 5);
      }
   }

   #[test]
   fn lists() {
      let link = Link {
         guild:   Some(SERVER),
         channel: CHANNEL,
         message: MESSAGE,
      };
      assert!(allowed(&[], false, &link, None));
      assert!(!allowed(&[SERVER], false, &link, None));
      assert!(allowed(&[CHANNEL], true, &link, None));
      assert!(!allowed(&[7], true, &link, Some(8)));
      assert_eq!(ids("1, 2 3,,x"), vec![1, 2, 3]);
   }

   #[test]
   fn writes_markup() {
      let link = Link {
         guild:   None,
         channel: CHANNEL,
         message: MESSAGE,
      };
      let preview = Preview {
         author:      "a_b".into(),
         content:     "hi\nthere".into(),
         attachments: 2,
         embeds:      0,
      };
      let text = markup(&link, &preview, 100, true);
      assert_eq!(text, format!("> **a\\_b** in <#{CHANNEL}>\n> hi\n> there\n> *2 attachments*"));
      assert_eq!(cut("abcdef", 4), "abc…");
   }
}
