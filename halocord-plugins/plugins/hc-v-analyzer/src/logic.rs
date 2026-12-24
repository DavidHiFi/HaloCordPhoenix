//! Pure helpers for VAnalyzer: finding links, reading hosts, grading answers and hashing files.

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
   Good,
   Info,
   Unknown,
   Warn,
   Danger,
}

impl Verdict {
   pub fn word(self) -> &'static str {
      match self {
         Verdict::Good => "Looks fine",
         Verdict::Info => "For your info",
         Verdict::Unknown => "No answer",
         Verdict::Warn => "Be careful",
         Verdict::Danger => "Looks dangerous",
      }
   }
}

/// Characters a sentence or markdown tends to leave stuck to the end of a link.
const TRAIL: &[char] =
   &['.', ',', ')', ']', '>', '!', '?', ';', ':', '\'', '"', '*', '_', '~', '|'];

const BARE_INVITES: &[&str] = &["discord.gg/", "discord.com/invite/", "discordapp.com/invite/"];

/// The web links in `text`, in order, without repeats, at most `most`.
pub fn links(text: &str, most: usize) -> Vec<String> {
   let mut found: Vec<String> = Vec::new();
   for word in text.split(|c: char| c.is_whitespace() || c == '<' || c == '(') {
      if found.len() >= most {
         break;
      }
      let lower = word.to_ascii_lowercase();
      let link = match lower.find("https://").or_else(|| lower.find("http://")) {
         Some(at) => word[at..].to_owned(),
         None if BARE_INVITES.iter().any(|start| lower.starts_with(start)) => {
            format!("https://{word}")
         },
         None => continue,
      };
      let link = link.trim_end_matches(TRAIL).to_owned();
      if host(&link).is_some_and(|host| host.contains('.')) && !found.contains(&link) {
         found.push(link);
      }
   }
   found
}

/// The lower-case host of `url`, without a user, port or trailing dot.
pub fn host(url: &str) -> Option<String> {
   let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
   let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
   let authority = &rest[..end];
   let authority = authority.rsplit_once('@').map_or(authority, |(_, after)| after);
   let name = if let Some(inner) = authority.strip_prefix('[') {
      inner.split(']').next().unwrap_or_default()
   } else {
      authority.split(':').next().unwrap_or_default()
   };
   let name = name.trim_end_matches('.').to_ascii_lowercase();
   (!name.is_empty()).then_some(name)
}

/// The host and each parent domain above it, longest first, never a bare top-level domain.
pub fn parents(host: &str) -> Vec<String> {
   let labels: Vec<&str> = host.split('.').filter(|label| !label.is_empty()).collect();
   if labels.len() < 2 {
      return vec![host.to_owned()];
   }
   (0..labels.len() - 1).map(|from| labels[from..].join(".")).collect()
}

/// The invite code in a Discord invite link.
pub fn invite_code(url: &str) -> Option<String> {
   let host = host(url)?;
   let host = host.strip_prefix("www.").unwrap_or(&host);
   let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
   let path = rest.find('/').map_or("", |at| &rest[at + 1..]);
   let path = path.split(['?', '#']).next().unwrap_or_default();
   let mut parts = path.split('/').filter(|part| !part.is_empty());
   let code = match host {
      "discord.gg" => parts.next()?,
      "discord.com" | "discordapp.com" if parts.next()? == "invite" => parts.next()?,
      _ => return None,
   };
   let fine = code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
   (fine && !code.is_empty()).then(|| code.to_owned())
}

/// Base64 with the URL alphabet and no padding, as VirusTotal names a link.
pub fn base64url(bytes: &[u8]) -> String {
   const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
   let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
   for chunk in bytes.chunks(3) {
      let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
      let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
      for at in 0..=chunk.len() {
         out.push(ABC[(n >> (18 - 6 * at) & 63) as usize] as char);
      }
   }
   out
}

const K: [u32; 64] = [
   0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
   0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
   0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
   0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
   0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
   0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
   0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
   0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// SHA-256 of `bytes` as lower-case hex, so a file is looked up by its hash, never uploaded.
pub fn sha256(bytes: &[u8]) -> String {
   let mut h: [u32; 8] = [
      0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
      0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
   ];
   let mut data = bytes.to_vec();
   data.push(0x80);
   while data.len() % 64 != 56 {
      data.push(0);
   }
   data.extend_from_slice(&((bytes.len() as u64) * 8).to_be_bytes());
   for block in data.chunks(64) {
      let mut w = [0u32; 64];
      for (at, word) in block.chunks(4).enumerate() {
         w[at] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
      }
      for at in 16..64 {
         let s0 = w[at - 15].rotate_right(7) ^ w[at - 15].rotate_right(18) ^ (w[at - 15] >> 3);
         let s1 = w[at - 2].rotate_right(17) ^ w[at - 2].rotate_right(19) ^ (w[at - 2] >> 10);
         w[at] = w[at - 16].wrapping_add(s0).wrapping_add(w[at - 7]).wrapping_add(s1);
      }
      let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
      for at in 0..64 {
         let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
         let choose = (e & f) ^ (!e & g);
         let t1 = hh.wrapping_add(s1).wrapping_add(choose).wrapping_add(K[at]).wrapping_add(w[at]);
         let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
         let major = (a & b) ^ (a & c) ^ (b & c);
         let t2 = s0.wrapping_add(major);
         hh = g;
         g = f;
         f = e;
         e = d.wrapping_add(t1);
         d = c;
         c = b;
         b = a;
         a = t1.wrapping_add(t2);
      }
      for (slot, add) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
         *slot = slot.wrapping_add(add);
      }
   }
   h.iter().map(|word| format!("{word:08x}")).collect()
}

/// Days since 1970-01-01 for a calendar day.
pub fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
   let year = if month <= 2 { year - 1 } else { year };
   let era = year.div_euclid(400);
   let of_era = year - era * 400;
   let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
   let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
   era * 146_097 + of_cycle - 719_468
}

/// The day number of a date that starts `YYYY-MM-DD` or `YYYYMMDD`.
pub fn day_of(text: &str) -> Option<i64> {
   let digits: String = text.chars().filter(char::is_ascii_digit).take(8).collect();
   if digits.len() < 8 {
      return None;
   }
   let year = digits[..4].parse().ok()?;
   let month = digits[4..6].parse().ok()?;
   let day = digits[6..8].parse().ok()?;
   ((1..=12).contains(&month) && (1..=31).contains(&day)).then(|| days_from_civil(year, month, day))
}

/// Today's day number from a time in milliseconds.
pub fn today(now_ms: u64) -> i64 {
   (now_ms / 86_400_000) as i64
}

/// A span of days in rough words.
pub fn span(days: i64) -> String {
   let (count, unit) = match days {
      ..=0 => return "today".to_owned(),
      1..=59 => (days, "day"),
      60..=729 => (days / 30, "month"),
      _ => (days / 365, "year"),
   };
   format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

/// Grades a site by its certificates: (oldest start day, latest end day).
pub fn grade_certs(oldest: Option<i64>, latest_end: Option<i64>, today: i64) -> (Verdict, String) {
   let Some(oldest) = oldest else {
      return (Verdict::Warn, "No certificates on record for this site".to_owned());
   };
   if latest_end.is_some_and(|end| end < today) {
      return (Verdict::Warn, "Every certificate on record has run out".to_owned());
   }
   let age = today - oldest;
   let line = format!("First certificate {} ago", span(age));
   match age {
      ..30 => (Verdict::Danger, format!("{line}. Brand new sites are a common phishing trick")),
      30..180 => (Verdict::Warn, format!("{line}. Still a young site")),
      _ => (Verdict::Good, line),
   }
}

const MONTHS: [&str; 12] =
   ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// `20190102123456` as `2 Jan 2019`.
pub fn archive_date(stamp: &str) -> Option<String> {
   if stamp.len() < 8 || !stamp.is_char_boundary(8) {
      return None;
   }
   day_of(stamp)?;
   let month: usize = stamp[4..6].parse().ok()?;
   let day: u32 = stamp[6..8].parse().ok()?;
   Some(format!("{day} {} {}", MONTHS[month - 1], &stamp[..4]))
}

/// Grades a site by its oldest Wayback Machine copy.
pub fn grade_archive(stamp: Option<&str>, today: i64) -> (Verdict, String) {
   let Some((stamp, first)) = stamp.and_then(|stamp| Some((stamp, day_of(stamp)?))) else {
      return (Verdict::Unknown, "Never saved by the Wayback Machine".to_owned());
   };
   let when = archive_date(stamp).unwrap_or_else(|| stamp.to_owned());
   let line = format!("First saved {when}, {} ago", span(today - first));
   if today - first < 30 { (Verdict::Warn, line) } else { (Verdict::Good, line) }
}

/// Sucuri's letter grades: A and B fine, C so-so, D to F bad.
pub fn grade_letter(letter: &str) -> Verdict {
   match letter.chars().next().map(|c| c.to_ascii_uppercase()) {
      Some('A' | 'B') => Verdict::Good,
      Some('C') => Verdict::Warn,
      Some('D'..='F') => Verdict::Danger,
      _ => Verdict::Unknown,
   }
}

/// VirusTotal's tally, as a verdict and a line.
pub fn grade_scanners(malicious: u64, suspicious: u64, total: u64) -> (Verdict, String) {
   let line = match (malicious, suspicious) {
      (0, 0) => format!("None of {total} scanners flag it"),
      (bad, 0) => format!("{bad} of {total} scanners call it harmful"),
      (0, odd) => format!("{odd} of {total} scanners call it suspicious"),
      (bad, odd) => format!("{bad} of {total} call it harmful, {odd} suspicious"),
   };
   let verdict = match (malicious, suspicious) {
      (0, 0) => Verdict::Good,
      (0, _) | (1, _) => Verdict::Warn,
      _ => Verdict::Danger,
   };
   (verdict, line)
}

/// Whether `host` or a domain above it is on the phishing list.
pub fn listed(host: &str, mut contains: impl FnMut(&str) -> bool) -> Option<String> {
   parents(host).into_iter().find(|domain| contains(domain))
}

/// `1234567` as `1,234,567`.
pub fn thousands(n: u64) -> String {
   let digits = n.to_string();
   let mut out = String::new();
   for (at, c) in digits.chars().enumerate() {
      if at > 0 && (digits.len() - at) % 3 == 0 {
         out.push(',');
      }
      out.push(c);
   }
   out
}

/// Cuts `text` to `most` characters with an ellipsis.
pub fn short(text: &str, most: usize) -> String {
   if text.chars().count() <= most {
      return text.to_owned();
   }
   let cut: String = text.chars().take(most.saturating_sub(1)).collect();
   format!("{cut}\u{2026}")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn finds_links() {
      let text = "see https://example.com/a?b=1, and (https://Docs.Example.org/x). \
                  join discord.gg/abc-123 or http://example.com/a?b=1 again \
                  [here](https://example.net/path) http://localhost";
      assert_eq!(links(text, 10), vec![
         "https://example.com/a?b=1",
         "https://Docs.Example.org/x",
         "https://discord.gg/abc-123",
         "http://example.com/a?b=1",
         "https://example.net/path",
      ]);
      assert_eq!(links(text, 2).len(), 2);
      assert!(links("no links here", 5).is_empty());
   }

   #[test]
   fn hosts_and_parents() {
      let odd = "https://user:pw@Sub.Example.COM.:8080/x";
      assert_eq!(host(odd).as_deref(), Some("sub.example.com"));
      assert_eq!(host("http://[::1]:80/").as_deref(), Some("::1"));
      assert_eq!(host("https:///nothing"), None);
      let all = vec!["a.b.example.com", "b.example.com", "example.com"];
      assert_eq!(parents("a.b.example.com"), all);
      assert_eq!(parents("example.com"), vec!["example.com"]);
      let list = ["example.com"];
      let hit = listed("login.example.com", |d| list.contains(&d));
      assert_eq!(hit.as_deref(), Some("example.com"));
      assert_eq!(listed("example.org", |d| list.contains(&d)), None);
   }

   #[test]
   fn invites() {
      assert_eq!(invite_code("https://discord.gg/abc-123?x=1").as_deref(), Some("abc-123"));
      assert_eq!(invite_code("https://www.discord.com/invite/Zz9/").as_deref(), Some("Zz9"));
      assert_eq!(invite_code("https://discord.com/channels/1/2"), None);
      assert_eq!(invite_code("https://example.com/invite/abc"), None);
      assert_eq!(invite_code("https://discord.gg/bad!code"), None);
   }

   #[test]
   fn encodings() {
      assert_eq!(base64url(b"https://example.com/"), "aHR0cHM6Ly9leGFtcGxlLmNvbS8");
      assert_eq!(base64url(b"f"), "Zg");
      assert_eq!(base64url(b"fo"), "Zm8");
      assert_eq!(base64url(b"foo"), "Zm9v");
      assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
      assert_eq!(
         sha256(b""),
         "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
      );
      assert_eq!(
         sha256(b"abc"),
         "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
      );
      let long = vec![b'a'; 1000];
      assert_eq!(
         sha256(&long),
         "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3"
      );
   }

   #[test]
   fn dates_and_grades() {
      assert_eq!(days_from_civil(1970, 1, 1), 0);
      assert_eq!(days_from_civil(2000, 3, 1), 11_017);
      assert_eq!(day_of("2024-02-29T10:00:00"), Some(days_from_civil(2024, 2, 29)));
      assert_eq!(day_of("2024-13-01"), None);
      assert_eq!(today(86_400_000 * 3 + 5), 3);
      assert_eq!(span(1), "1 day");
      assert_eq!(span(90), "3 months");
      assert_eq!(span(800), "2 years");
      let now = days_from_civil(2026, 6, 1);
      assert_eq!(grade_certs(None, None, now).0, Verdict::Warn);
      assert_eq!(grade_certs(Some(now - 10), Some(now + 80), now).0, Verdict::Danger);
      assert_eq!(grade_certs(Some(now - 100), Some(now + 80), now).0, Verdict::Warn);
      assert_eq!(grade_certs(Some(now - 1000), Some(now + 80), now).0, Verdict::Good);
      assert_eq!(grade_certs(Some(now - 1000), Some(now - 5), now).0, Verdict::Warn);
      assert_eq!(archive_date("20190102123456").as_deref(), Some("2 Jan 2019"));
      assert_eq!(archive_date("2019"), None);
      assert_eq!(grade_archive(None, now).0, Verdict::Unknown);
      assert_eq!(grade_archive(Some("20100105000000"), now).0, Verdict::Good);
      assert_eq!(grade_archive(Some("20260525000000"), now).0, Verdict::Warn);
      assert_eq!(grade_letter("a"), Verdict::Good);
      assert_eq!(grade_letter("C"), Verdict::Warn);
      assert_eq!(grade_letter("F"), Verdict::Danger);
      assert_eq!(grade_letter(""), Verdict::Unknown);
      let clean = (Verdict::Good, "None of 90 scanners flag it".to_owned());
      assert_eq!(grade_scanners(0, 0, 90), clean);
      assert_eq!(grade_scanners(1, 0, 90).0, Verdict::Warn);
      assert_eq!(grade_scanners(0, 2, 90).0, Verdict::Warn);
      assert_eq!(grade_scanners(5, 1, 90).0, Verdict::Danger);
      assert!(Verdict::Danger > Verdict::Warn && Verdict::Warn > Verdict::Unknown);
      assert!(Verdict::Unknown > Verdict::Info && Verdict::Info > Verdict::Good);
   }

   #[test]
   fn words() {
      assert_eq!(thousands(0), "0");
      assert_eq!(thousands(1234), "1,234");
      assert_eq!(thousands(1_234_567), "1,234,567");
      assert_eq!(short("abcdef", 4), "abc\u{2026}");
      assert_eq!(short("abc", 4), "abc");
   }
}
