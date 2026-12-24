//! What BetterInvites reads from messages and invites, kept apart from Sunbird for host tests.

/// The most invites read from one message.
pub const MOST_PER_MESSAGE: usize = 3;

/// The invite codes in `text`, from discord.gg, discord.com/invite and discordapp.com/invite links,
/// without duplicates and at most `MOST_PER_MESSAGE`.
#[must_use]
pub fn codes(text: &str) -> Vec<String> {
   const STARTS: [&str; 5] = [
      "discord.gg/",
      "discord.com/invite/",
      "discordapp.com/invite/",
      "canary.discord.com/invite/",
      "ptb.discord.com/invite/",
   ];
   let mut out: Vec<String> = Vec::new();
   let lower = text.to_ascii_lowercase();
   let mut from = 0;
   while from < lower.len() && out.len() < MOST_PER_MESSAGE {
      let next = STARTS
         .iter()
         .filter_map(|start| lower[from..].find(start).map(|at| (from + at, start.len())))
         .min_by_key(|(at, _)| *at);
      let Some((at, len)) = next else {
         break;
      };
      let begin = at + len;
      let code: String = text[begin..]
         .chars()
         .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '-')
         .take(32)
         .collect();
      from = begin + code.len().max(1);
      // A link inside another word, like notdiscord.gg, is not an invite.
      let before = lower[..at].chars().next_back();
      if code.len() >= 2 && !before.is_some_and(|ch| ch.is_ascii_alphanumeric()) && !out.contains(&code) {
         out.push(code);
      }
   }
   out
}

/// What an invite says, read from `/invites/{code}`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Invite {
   pub code:         String,
   pub guild:        Option<u64>,
   pub guild_name:   Option<String>,
   pub inviter:      Option<u64>,
   /// When it runs out, in seconds since 1970, or none when it never does.
   pub expires:      Option<i64>,
   pub discoverable: bool,
}

/// Seconds since 1970 for an ISO 8601 time like `2026-12-18T10:00:00.123+00:00`.
#[must_use]
pub fn unix(text: &str) -> Option<i64> {
   let bytes = text.as_bytes();
   if bytes.len() < 19 || bytes[4] != b'-' || bytes[7] != b'-' || bytes[13] != b':' {
      return None;
   }
   let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
   let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
   let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
   if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
      return None;
   }
   // Days from civil, after Howard Hinnant.
   let y = if month <= 2 { year - 1 } else { year };
   let era = y.div_euclid(400);
   let yoe = y - era * 400;
   let mp = (month + 9) % 12;
   let doy = (153 * mp + 2) / 5 + day - 1;
   let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
   let days = era * 146_097 + doe - 719_468;
   let mut total = days * 86_400 + hour * 3600 + minute * 60 + second;
   // The zone after the seconds and any fraction: Z, +hh:mm or -hh:mm.
   let rest = &text[19..];
   let zone = rest.trim_start_matches(|ch: char| ch == '.' || ch.is_ascii_digit());
   if let Some(sign) = zone.chars().next().filter(|ch| *ch == '+' || *ch == '-') {
      let hours = zone.get(1..3)?.parse::<i64>().ok()?;
      let minutes = zone.get(4..6).and_then(|text| text.parse::<i64>().ok()).unwrap_or(0);
      let offset = hours * 3600 + minutes * 60;
      total += if sign == '+' { -offset } else { offset };
   }
   Some(total)
}

/// Which parts the line shows.
#[derive(Clone, Copy)]
pub struct Shown {
   pub inviter: bool,
   pub expiry:  bool,
   /// Discord's timestamp style letter, like `R`.
   pub style:   char,
}

/// Discord markup that leaves `text` as plain words.
#[must_use]
pub fn escape(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for ch in text.chars() {
      if matches!(ch, '\\' | '*' | '_' | '~' | '`' | '|' | '<' | '>' | '[' | ']' | '#' | '@') {
         out.push('\\');
      }
      out.push(ch);
   }
   out
}

/// The line under a message for `invite`, as Discord markup, or none when nothing is shown.
#[must_use]
pub fn line(invite: &Invite, me: Option<u64>, shown: Shown) -> Option<String> {
   let guild = invite
      .guild_name
      .as_deref()
      .map(str::trim)
      .filter(|name| !name.is_empty())
      .map_or_else(|| "a server".to_owned(), |name| format!("**{}**", escape(name)));
   let mut parts = Vec::new();
   if shown.inviter {
      match invite.inviter {
         Some(inviter) if Some(inviter) == me => parts.push(format!("You sent an invite to join {guild}")),
         Some(inviter) => parts.push(format!("<@{inviter}> invited you to {guild}")),
         None => {},
      }
   }
   if shown.expiry {
      parts.push(match invite.expires {
         Some(at) => format!("This invite will expire <t:{at}:{}>", shown.style),
         None => "This invite will not expire".to_owned(),
      });
   }
   (!parts.is_empty()).then(|| parts.join(" · "))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn finds_invite_codes() {
      assert_eq!(codes("join https://discord.gg/abc123 now"), vec!["abc123"]);
      assert_eq!(codes("discord.com/invite/Hello-World and discordapp.com/invite/xyz"), vec![
         "Hello-World",
         "xyz"
      ]);
      assert_eq!(codes("discord.gg/abc discord.gg/abc"), vec!["abc"]);
      assert!(codes("notdiscord.gg/abc").is_empty());
      assert!(codes("no links").is_empty());
      assert_eq!(codes("discord.gg/a1 discord.gg/b2 discord.gg/c3 discord.gg/d4").len(), MOST_PER_MESSAGE);
   }

   #[test]
   fn reads_times() {
      assert_eq!(unix("1970-01-01T00:00:00+00:00"), Some(0));
      assert_eq!(unix("2026-12-18T10:00:00.123456+00:00"), Some(1_797_588_000));
      assert_eq!(unix("2026-12-18T10:00:00Z"), Some(1_797_588_000));
      assert_eq!(unix("2026-12-18T12:00:00+02:00"), Some(1_797_588_000));
      assert_eq!(unix("garbage"), None);
   }

   #[test]
   fn builds_lines() {
      let shown = Shown { inviter: true, expiry: true, style: 'R' };
      let invite = Invite {
         code:         "abc".into(),
         guild:        Some(1),
         guild_name:   Some("Test *Server*".into()),
         inviter:      Some(42),
         expires:      Some(100),
         discoverable: false,
      };
      assert_eq!(
         line(&invite, Some(7), shown).unwrap(),
         "<@42> invited you to **Test \\*Server\\*** · This invite will expire <t:100:R>"
      );
      assert!(line(&invite, Some(42), shown).unwrap().starts_with("You sent an invite to join"));
      let forever = Invite { expires: None, inviter: None, ..invite };
      assert_eq!(line(&forever, None, shown).unwrap(), "This invite will not expire");
      assert_eq!(line(&forever, None, Shown { inviter: true, expiry: false, style: 'R' }), None);
   }
}
