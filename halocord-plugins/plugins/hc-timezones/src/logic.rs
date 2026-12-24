//! The parts of Timezones that need no host: names, picks and text.

/// Where a time shows, which changes how it reads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
   Message,
   Profile,
}

/// Zones whose `en-US` short name is the zone's own abbreviation rather than a
/// GMT offset.
const NAMED: [&str; 12] = [
   "EST", "EDT", "CST", "CDT", "MST", "MDT", "PST", "PDT", "AKST", "AKDT", "HST", "HDT",
];

const UTC_NAMES: [&str; 8] = [
   "UTC",
   "Etc/UTC",
   "Etc/UCT",
   "Etc/Universal",
   "Etc/Zulu",
   "UCT",
   "Universal",
   "Zulu",
];

/// "GMT", "GMT+11", "GMT-3" or "GMT+5:30", the way `Intl` writes an offset.
#[must_use]
pub fn gmt(offset: i32) -> String {
   if offset == 0 {
      return "GMT".to_owned();
   }
   let sign = if offset < 0 { '-' } else { '+' };
   let minutes = offset.unsigned_abs() / 60;
   let (hours, rest) = (minutes / 60, minutes % 60);
   if rest == 0 {
      format!("GMT{sign}{hours}")
   } else {
      format!("GMT{sign}{hours}:{rest:02}")
   }
}

/// What `Intl.DateTimeFormat("en-US", { timeZoneName: "short" })` shows for
/// `zone`.
#[must_use]
pub fn short_name(zone: &str, abbreviation: &str, offset: i32) -> String {
   if UTC_NAMES.contains(&zone) {
      return "UTC".to_owned();
   }
   let american = ["America/", "US/", "Pacific/Honolulu"];
   if american.iter().any(|prefix| zone.starts_with(prefix)) && NAMED.contains(&abbreviation) {
      return abbreviation.to_owned();
   }
   gmt(offset)
}

/// The original's choice between the zone saved here and the one from the
/// database.
#[must_use]
pub fn resolve<'a>(
   local: Option<&'a str>,
   database: Option<&'a str>,
   use_database: bool,
   prefer_database: bool,
) -> Option<&'a str> {
   if use_database && (prefer_database || local.is_none()) {
      return database.or(local);
   }
   local
}

/// Whose time a message shows: its author's, or in a DM the other person's on
/// your own messages when that setting is on. `None` hides it.
#[must_use]
pub fn whose(
   author: u64,
   me: Option<u64>,
   recipient: Option<u64>,
   recipient_in_dms: bool,
   show_own: bool,
) -> Option<u64> {
   if me != Some(author) {
      return Some(author);
   }
   match recipient {
      Some(other) if recipient_in_dms => Some(other),
      _ if show_own => Some(author),
      _ => None,
   }
}

/// The text the original draws: the short time, then the zone, or "local" for
/// your own zone.
#[must_use]
pub fn display(short: &str, zone: &str, info: bool, local: bool, kind: Kind) -> String {
   let shown = if !info {
      short.to_owned()
   } else if local {
      "local".to_owned()
   } else {
      format!("{short} {zone}")
   };
   match kind {
      Kind::Message => format!("({shown})"),
      Kind::Profile => shown,
   }
}

/// Milliseconds until a second past the next minute, as the original waits.
#[must_use]
pub fn next_minute(now_ms: u64) -> u32 {
   let seconds = (now_ms / 1000 % 60) as u32;
   let millis = (now_ms % 1000) as u32;
   (60 - seconds) * 1000 + 1000 - millis
}

/// Whether `zone` matches the search box, ignoring case, by name or by its
/// label.
#[must_use]
pub fn matches(label: &str, query: &str) -> bool {
   let query = query.trim();
   query.is_empty() || label.to_lowercase().contains(&query.to_lowercase())
}

/// A form value, escaped the way `URLSearchParams` does.
#[must_use]
pub fn form(value: &str) -> String {
   let mut out = String::with_capacity(value.len());
   for byte in value.bytes() {
      match byte {
         b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
            out.push(char::from(byte));
         },
         b' ' => out.push('+'),
         _ => out.push_str(&format!("%{byte:02X}")),
      }
   }
   out
}

/// The `name=value` part of each `Set-Cookie` header, joined for a `Cookie`
/// header.
#[must_use]
pub fn cookies<'a>(headers: impl IntoIterator<Item = (&'a str, &'a str)>) -> Option<String> {
   let jar: Vec<&str> = headers
      .into_iter()
      .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
      .filter_map(|(_, value)| value.split(';').next())
      .map(str::trim)
      .filter(|pair| pair.contains('='))
      .collect();
   (!jar.is_empty()).then(|| jar.join("; "))
}

/// The database address without a trailing slash, or the original's default
/// when blank.
#[must_use]
pub fn domain(url: &str) -> String {
   let url = url.trim().trim_end_matches('/');
   if url.is_empty() {
      "https://timezone.creations.works".to_owned()
   } else {
      url.to_owned()
   }
}

/// A cache key, ids padded to 20 digits like the client's own cache.
#[must_use]
pub fn padded(id: u64) -> String {
   format!("{id:020}")
}

/// When a message was sent, from its id.
#[must_use]
pub fn sent_at(message: u64) -> i64 {
   ((message >> 22) + 1_420_070_400_000) as i64
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn names_zones_like_intl() {
      assert_eq!(gmt(0), "GMT");
      assert_eq!(gmt(11 * 3600), "GMT+11");
      assert_eq!(gmt(-3 * 3600), "GMT-3");
      assert_eq!(gmt(5 * 3600 + 1800), "GMT+5:30");
      assert_eq!(gmt(-(9 * 3600 + 1800)), "GMT-9:30");
      assert_eq!(short_name("America/New_York", "EST", -5 * 3600), "EST");
      assert_eq!(short_name("America/Sao_Paulo", "-03", -3 * 3600), "GMT-3");
      assert_eq!(short_name("Australia/Sydney", "AEDT", 11 * 3600), "GMT+11");
      assert_eq!(short_name("Etc/UTC", "UTC", 0), "UTC");
      assert_eq!(short_name("Europe/London", "BST", 3600), "GMT+1");
   }

   #[test]
   fn resolves_like_the_original() {
      assert_eq!(resolve(Some("a"), Some("b"), true, true), Some("b"));
      assert_eq!(resolve(Some("a"), None, true, true), Some("a"));
      assert_eq!(resolve(Some("a"), Some("b"), true, false), Some("a"));
      assert_eq!(resolve(None, Some("b"), true, false), Some("b"));
      assert_eq!(resolve(Some("a"), Some("b"), false, true), Some("a"));
      assert_eq!(resolve(None, Some("b"), false, true), None);
   }

   #[test]
   fn picks_whose_time() {
      assert_eq!(whose(2, Some(1), None, false, true), Some(2));
      assert_eq!(whose(1, Some(1), Some(3), true, false), Some(3));
      assert_eq!(whose(1, Some(1), Some(3), false, true), Some(1));
      assert_eq!(whose(1, Some(1), Some(3), false, false), None);
      assert_eq!(whose(1, Some(1), None, true, false), None);
   }

   #[test]
   fn draws_text() {
      assert_eq!(
         display("6:05 PM", "GMT+11", true, false, Kind::Message),
         "(6:05 PM GMT+11)"
      );
      assert_eq!(
         display("6:05 PM", "GMT+11", true, true, Kind::Profile),
         "local"
      );
      assert_eq!(
         display("18:05", "GMT+11", false, true, Kind::Profile),
         "18:05"
      );
   }

   #[test]
   fn small_helpers() {
      assert_eq!(next_minute(59_999), 1_001);
      assert_eq!(next_minute(60_000), 61_000);
      assert!(matches("Australia/Sydney (GMT+11)", "sydney"));
      assert!(!matches("Europe/Paris (GMT+1)", "sydney"));
      assert_eq!(form("America/Port-au-Prince"), "America%2FPort-au-Prince");
      assert_eq!(form("Etc/GMT+5"), "Etc%2FGMT%2B5");
      let headers = [
         ("Set-Cookie", "session=abc; Path=/; HttpOnly"),
         ("X", "y"),
         ("set-cookie", "b=2"),
      ];
      assert_eq!(cookies(headers).as_deref(), Some("session=abc; b=2"));
      assert_eq!(cookies([("X", "y")]), None);
      assert_eq!(domain(" https://x.example/ "), "https://x.example");
      assert_eq!(domain(""), "https://timezone.creations.works");
      assert_eq!(padded(42).len(), 20);
      assert_eq!(sent_at(0), 1_420_070_400_000);
   }
}
