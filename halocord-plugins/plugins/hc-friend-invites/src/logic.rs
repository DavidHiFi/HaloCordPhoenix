//! Friend invite routes and how each invite is written back to you.

/// Create, list and revoke all go to the same place.
pub const ROUTE: &str = "/users/@me/invites";
/// Most invites listed in one reply, so a reply always fits in a message.
pub const MOST_LISTED: usize = 25;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
   pub code:     String,
   /// Seconds since 1970, or `None` when it never expires.
   pub expires:  Option<i64>,
   pub uses:     u64,
   pub max_uses: u64,
}

/// Days from 1970-01-01 to a calendar date, for any year in the common era.
fn days(year: i64, month: i64, day: i64) -> i64 {
   let year = if month <= 2 { year - 1 } else { year };
   let era = year.div_euclid(400);
   let of_era = year - era * 400;
   let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
   let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
   era * 146_097 + of_cycle - 719_468
}

/// Seconds since 1970 from an ISO 8601 time like `2026-12-18T10:00:00.123+00:00` or `...Z`.
pub fn unix(text: &str) -> Option<i64> {
   let text = text.trim();
   let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
   let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
   let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
   if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
      return None;
   }
   let rest = text.get(19..)?;
   let zone = rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
   let offset = match zone {
      "" | "Z" | "z" => 0,
      _ => {
         let sign = match zone.as_bytes()[0] {
            b'+' => 1,
            b'-' => -1,
            _ => return None,
         };
         let hours: i64 = zone.get(1..3)?.parse().ok()?;
         let minutes: i64 = zone.get(4..6).or_else(|| zone.get(3..5)).unwrap_or("0").parse().ok()?;
         sign * (hours * 3600 + minutes * 60)
      },
   };
   Some(days(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset)
}

fn expiry(invite: &Invite) -> String {
   match invite.expires {
      Some(when) => format!("Expires: <t:{when}:R>"),
      None => "Never expires".to_owned(),
   }
}

/// The reply after making one, as the original words it.
pub fn created(invite: &Invite) -> String {
   format!("discord.gg/{} · {} · Max uses: `{}`", invite.code, expiry(invite), invite.max_uses)
}

/// The reply listing every open invite, as the original words it.
pub fn listed(invites: &[Invite]) -> String {
   if invites.is_empty() {
      return "You have no active friend invites!".to_owned();
   }
   let mut lines: Vec<String> = invites
      .iter()
      .take(MOST_LISTED)
      .map(|invite| format!("_discord.gg/{}_ · {} · Times used: `{}/{}`", invite.code, expiry(invite), invite.uses, invite.max_uses))
      .collect();
   if invites.len() > MOST_LISTED {
      lines.push(format!("and {} more", invites.len() - MOST_LISTED));
   }
   lines.join("\n")
}

/// Why Discord said no, in words.
pub fn refusal(status: u16) -> String {
   match status {
      401 | 403 => "Discord refused it".to_owned(),
      429 => "Discord asked to slow down, try again in a moment".to_owned(),
      0 => "no answer from Discord".to_owned(),
      other => format!("Discord answered {other}"),
   }
}

/// A command name Discord accepts: lower case letters, digits, `-` and `_`, 1 to 32 long.
pub fn command_name(typed: &str, fallback: &str) -> String {
   let name: String = typed
      .trim()
      .trim_start_matches('/')
      .to_lowercase()
      .chars()
      .map(|c| if c.is_whitespace() { '-' } else { c })
      .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
      .take(32)
      .collect();
   if name.is_empty() { fallback.to_owned() } else { name }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn invite(code: &str, expires: Option<i64>) -> Invite {
      Invite { code: code.to_owned(), expires, uses: 1, max_uses: 5 }
   }

   #[test]
   fn reads_iso_times() {
      assert_eq!(unix("1970-01-01T00:00:00Z"), Some(0));
      assert_eq!(unix("2000-03-01T00:00:00+00:00"), Some(951_868_800));
      assert_eq!(unix("2026-12-18T10:00:00.123456+00:00"), Some(1_797_588_000));
      assert_eq!(unix("2026-12-18T12:00:00+02:00"), Some(1_797_588_000));
      assert_eq!(unix("2026-13-18T12:00:00Z"), None);
      assert_eq!(unix("soon"), None);
   }

   #[test]
   fn words_replies_like_the_original() {
      assert_eq!(created(&invite("abc", Some(10))), "discord.gg/abc · Expires: <t:10:R> · Max uses: `5`");
      assert_eq!(listed(&[]), "You have no active friend invites!");
      assert_eq!(listed(&[invite("abc", None)]), "_discord.gg/abc_ · Never expires · Times used: `1/5`");
   }

   #[test]
   fn caps_the_list_and_names() {
      let many: Vec<Invite> = (0..30).map(|n| invite(&n.to_string(), Some(1))).collect();
      let text = listed(&many);
      assert_eq!(text.lines().count(), MOST_LISTED + 1);
      assert!(text.ends_with("and 5 more"));
      assert_eq!(command_name(" /View Friend Invites ", "x"), "view-friend-invites");
      assert_eq!(command_name("!!", "fallback"), "fallback");
   }
}
