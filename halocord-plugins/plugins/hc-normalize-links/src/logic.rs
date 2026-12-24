//! Discord link cleanup, with no Sunbird calls, so it tests on the host.

use std::borrow::Cow;

const HOSTS: [&str; 6] = [
   "canary.discord.com",
   "ptb.discord.com",
   "canary.discordapp.com",
   "ptb.discordapp.com",
   "discordapp.com",
   "www.discord.com",
];

/// What to rewrite.
#[derive(Clone, Copy)]
pub struct Rules {
   /// Only `/channels/` message links, or every link to those hosts.
   pub only_messages: bool,
   /// Also turn `discordapp.com` into `discord.com`.
   pub old_domain:    bool,
}

/// `text` with every matching Discord link pointed at `discord.com`.
#[must_use]
pub fn normalize(text: &str, rules: Rules) -> Cow<'_, str> {
   let mut out = None;
   let mut copied = 0;
   let mut url_end = 0;
   for (separator, _) in text.match_indices("://") {
      if separator < url_end {
         continue;
      }
      let before = text[..separator]
         .trim_end_matches(|c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
      let scheme = &text[before.len()..separator];
      if scheme.is_empty() || !before.chars().next_back().is_none_or(link_boundary) {
         continue;
      }

      let host_start = separator + "://".len();
      let after = &text[host_start..];
      let url = &after[..url_length(after)];
      // A URL can contain another URL in its path or query.
      url_end = host_start + url.len();
      if !scheme.eq_ignore_ascii_case("https") {
         continue;
      }

      let (host, suffix) = match url.find(['/', '?', '#']) {
         Some(at) => url.split_at(at),
         None => (url.trim_end_matches(['.', ',', '!', ';', '*', '~', '|', '\'']), ""),
      };
      if (rules.only_messages && !suffix.starts_with("/channels/")) || !matches(host, rules) {
         continue;
      }

      let output = out.get_or_insert_with(|| String::with_capacity(text.len()));
      output.push_str(&text[copied..host_start]);
      output.push_str("discord.com");
      copied = host_start + host.len();
   }
   let Some(mut out) = out else {
      return Cow::Borrowed(text);
   };
   out.push_str(&text[copied..]);
   Cow::Owned(out)
}

fn link_boundary(c: char) -> bool {
   c.is_whitespace() || matches!(c, '<' | '(' | '"' | '\'' | '*' | '~' | '|')
}

fn url_length(text: &str) -> usize {
   let mut parentheses = 0;
   let mut brackets = 0;
   for (at, c) in text.char_indices() {
      match c {
         '(' => parentheses += 1,
         '[' => brackets += 1,
         ')' if parentheses > 0 => parentheses -= 1,
         ']' if brackets > 0 => brackets -= 1,
         ')' | ']' | '<' | '>' | '"' | '`' => return at,
         c if c.is_whitespace() => return at,
         _ => {},
      }
   }
   text.len()
}

fn matches(host: &str, rules: Rules) -> bool {
   HOSTS.iter().any(|candidate| {
      host.eq_ignore_ascii_case(candidate)
         && (rules.old_domain || !candidate.ends_with("discordapp.com"))
   })
}

/// Create the stable Discord link for a guild message or direct message.
#[must_use]
pub fn message_link(guild: Option<u64>, channel: u64, message: u64) -> String {
   let guild = guild.map_or_else(|| "@me".to_owned(), |id| id.to_string());
   format!("https://discord.com/channels/{guild}/{channel}/{message}")
}

#[cfg(test)]
mod tests {
   use super::*;

   const MESSAGES: Rules = Rules {
      only_messages: true,
      old_domain:    true,
   };
   const ALL: Rules = Rules {
      only_messages: false,
      old_domain:    false,
   };

   #[test]
   fn copies_stable_links_for_guilds_and_direct_messages() {
      assert_eq!(message_link(Some(1), 2, 3), "https://discord.com/channels/1/2/3");
      assert_eq!(message_link(None, 2, 3), "https://discord.com/channels/@me/2/3");
   }

   #[test]
   fn message_links() {
      assert_eq!(
         normalize("see https://canary.discord.com/channels/1/2/3 and https://ptb.discord.com/channels/@me/4", MESSAGES),
         "see https://discord.com/channels/1/2/3 and https://discord.com/channels/@me/4"
      );
      assert_eq!(
         normalize("https://discordapp.com/channels/1/2/3", MESSAGES),
         "https://discord.com/channels/1/2/3"
      );
   }

   #[test]
   fn leaves_others() {
      let text = "https://canary.discord.com/download https://example.com/canary.discord.com/channels/1 https://canary.discord.community/channels/1";
      assert_eq!(normalize(text, MESSAGES), text);
      assert_eq!(normalize("no links here", MESSAGES), "no links here");
   }

   #[test]
   fn every_link_when_asked() {
      for url in ["https://ptb.discordapp.com/channels/1", "https://canary.discordapp.com/channels/2"] {
         assert_eq!(normalize(url, ALL), url);
      }
      assert_eq!(
         normalize("https://ptb.discord.com/download", ALL),
         "https://discord.com/download"
      );
      assert_eq!(
         normalize("https://discordapp.com/channels/1/2", ALL),
         "https://discordapp.com/channels/1/2"
      );
   }

   #[test]
   fn old_domain_switch_applies_to_all_legacy_hosts() {
      for host in ["discordapp.com", "PTB.DiscordApp.com", "canary.discordapp.com"] {
         let text = format!("https://{host}?tab=1#top");
         assert!(matches!(normalize(&text, ALL), Cow::Borrowed(_)));
         assert_eq!(
            normalize(&text, Rules { old_domain: true, ..ALL }),
            "https://discord.com?tab=1#top"
         );
      }
      assert!(matches!(normalize("ordinary chat 🎧", ALL), Cow::Borrowed(_)));
      assert!(matches!(normalize("https://discord.com/channels/1/2/3", ALL), Cow::Borrowed(_)));
   }

   #[test]
   fn preserves_message_text_and_url_suffixes() {
      assert_eq!(
         normalize(
            "🎧 [read](HTTPS://PTB.Discord.com/channels/@me/2/3?q=A%20B#note)\n\
             <https://canary.discord.com/channels/1/2/3>, thanks!",
            MESSAGES,
         ),
         "🎧 [read](HTTPS://discord.com/channels/@me/2/3?q=A%20B#note)\n\
          <https://discord.com/channels/1/2/3>, thanks!"
      );
   }

   #[test]
   fn normalizes_bare_hosts_in_prose_and_with_query_or_fragment() {
      let text = "<https://ptb.discord.com> https://canary.discord.com?x=1 \
                  https://www.discord.com#home and https://ptb.discord.com.";
      assert_eq!(
         normalize(text, ALL),
         "<https://discord.com> https://discord.com?x=1 \
          https://discord.com#home and https://discord.com."
      );
      assert_eq!(normalize(text, MESSAGES), text);
   }

   #[test]
   fn preserves_unrelated_link_targets_and_non_links() {
      for text in [
         "https://example.com/?next=https://ptb.discord.com/channels/1/2/3",
         "[search](https://example.com/(https://ptb.discord.com/channels/1/2/3))",
         "http://example.com/path/https://ptb.discord.com/channels/1/2/3",
         "abchttps://ptb.discord.com/channels/1/2/3",
         "https://ptb.discord.com.example/channels/1/2/3",
         "https://ptb.discord.com@example.com/channels/1/2/3",
         "https://ptb.discord.com:8443/channels/1/2/3",
         "https://ptb.discord.com/channels-other/1/2/3",
      ] {
         assert_eq!(normalize(text, MESSAGES), text);
      }
      assert_eq!(
         normalize(
            "[search](https://example.com/(x))[jump](https://ptb.discord.com/channels/1/2/3)",
            MESSAGES,
         ),
         "[search](https://example.com/(x))[jump](https://discord.com/channels/1/2/3)"
      );
   }
}
