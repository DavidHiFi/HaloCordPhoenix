//! Disguise's saved names and Fake connections' list, with no Sunbird calls, so they test on the
//! host.

use std::collections::BTreeMap;

/// Connection types Discord's profiles draw, so a made-up one never carries a type the client
/// doesn't know.
pub const SERVICES: [&str; 26] = [
   "battlenet",
   "bluesky",
   "bungie",
   "crunchyroll",
   "domain",
   "ebay",
   "epicgames",
   "facebook",
   "github",
   "instagram",
   "leagueoflegends",
   "mastodon",
   "paypal",
   "playstation",
   "reddit",
   "riotgames",
   "roblox",
   "skype",
   "spotify",
   "steam",
   "tiktok",
   "twitch",
   "twitter",
   "xbox",
   "youtube",
   "amazon-music",
];

/// One made-up connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fake {
   pub service: String,
   pub name:    String,
   pub link:    Option<String>,
}

/// Fake connections from Yapfast's format: `service|name|link` split by semicolons, the link
/// optional. Unknown services, empty names and links that aren't https are left out; `x` means
/// `twitter`, as Discord names it.
#[must_use]
pub fn parse_fakes(text: &str) -> Vec<Fake> {
   text.split([';', '\n'])
      .filter_map(|entry| {
         let mut parts = entry.split('|').map(str::trim);
         let service = parts.next()?.to_lowercase();
         let service = if service == "x" { "twitter".to_owned() } else { service };
         let name = parts.next()?.to_owned();
         let link = parts.next().filter(|link| link.starts_with("https://")).map(str::to_owned);
         (SERVICES.contains(&service.as_str()) && !name.is_empty()).then_some(Fake { service, name, link })
      })
      .take(20)
      .collect()
}

/// `text` as a JSON string, quotes included.
#[must_use]
pub fn json_string(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         ch if u32::from(ch) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(ch))),
         ch => out.push(ch),
      }
   }
   out.push('"');
   out
}

/// A made-up connection as the profile endpoint lists one.
#[must_use]
pub fn fake_json(fake: &Fake, index: usize) -> String {
   let mut json = format!(
      "{{\"type\":{},\"id\":{},\"name\":{},\"verified\":true,\"visibility\":1,\"show_activity\":false,\"friend_sync\":false,\"metadata_visibility\":0,\"revoked\":false,\"integrations\":[]",
      json_string(&fake.service),
      json_string(&format!("halo-fake-{index}")),
      json_string(&fake.name),
   );
   if let Some(link) = &fake.link {
      json.push_str(&format!(",\"metadata\":{{\"url\":{}}}", json_string(link)));
   }
   json.push('}');
   json
}

/// A JSON array of `items` (each already JSON) followed by `extra`.
#[must_use]
pub fn joined_array(items: &[String], extra: &[String]) -> String {
   let all: Vec<&str> = items.iter().chain(extra).map(String::as_str).collect();
   format!("[{}]", all.join(","))
}

/// Disguise names by user id, from storage's JSON object text. Bad entries are left out.
#[must_use]
pub fn parse_disguises(pairs: &[(String, String)]) -> BTreeMap<u64, String> {
   pairs
      .iter()
      .filter_map(|(id, name)| {
         let name = clean_name(name)?;
         Some((id.parse().ok()?, name))
      })
      .collect()
}

/// A disguise name as it is kept: trimmed, on one line, at most 32 characters (Discord's
/// display name limit), or none when empty.
#[must_use]
pub fn clean_name(name: &str) -> Option<String> {
   let line: String = name.split_whitespace().collect::<Vec<_>>().join(" ");
   let cut: String = line.chars().take(32).collect();
   (!cut.is_empty()).then_some(cut)
}

/// Disguises as a JSON object for storage.
#[must_use]
pub fn disguises_json(names: &BTreeMap<u64, String>) -> String {
   let pairs: Vec<String> = names.iter().map(|(id, name)| format!("{}:{}", json_string(&id.to_string()), json_string(name))).collect();
   format!("{{{}}}", pairs.join(","))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn fakes_from_yapfast_format() {
      let fakes = parse_fakes("github|DavidHiFi|https://github.com/DavidHiFi; twitch|david; nope|x; steam|; X|halo|http://bad");
      assert_eq!(fakes, vec![
         Fake { service: "github".into(), name: "DavidHiFi".into(), link: Some("https://github.com/DavidHiFi".into()) },
         Fake { service: "twitch".into(), name: "david".into(), link: None },
         Fake { service: "twitter".into(), name: "halo".into(), link: None },
      ]);
      assert!(parse_fakes("").is_empty());
   }

   #[test]
   fn json_strings_escape() {
      assert_eq!(json_string("a\"b\\c\n"), r#""a\"b\\c\n""#);
      assert_eq!(json_string("\u{1}"), r#""\u0001""#);
   }

   #[test]
   fn fake_entries_and_arrays() {
      let fake = Fake { service: "twitch".into(), name: "d".into(), link: None };
      let json = fake_json(&fake, 0);
      assert!(json.starts_with(r#"{"type":"twitch","id":"halo-fake-0","name":"d","verified":true"#));
      assert!(!json.contains("metadata\":{"));
      let linked = Fake { service: "github".into(), name: "n".into(), link: Some("https://github.com/n".into()) };
      assert!(fake_json(&linked, 1).ends_with(r#""metadata":{"url":"https://github.com/n"}}"#));
      assert_eq!(joined_array(&["1".into()], &["2".into(), "3".into()]), "[1,2,3]");
      assert_eq!(joined_array(&[], &[]), "[]");
   }

   #[test]
   fn disguise_names() {
      assert_eq!(clean_name("  Big \n Boss  ").as_deref(), Some("Big Boss"));
      assert_eq!(clean_name("   "), None);
      assert_eq!(clean_name(&"x".repeat(40)).map(|name| name.len()), Some(32));
      let names = parse_disguises(&[("12".into(), "Sam".into()), ("bad".into(), "X".into()), ("13".into(), " ".into())]);
      assert_eq!(names.len(), 1);
      assert_eq!(disguises_json(&names), r#"{"12":"Sam"}"#);
   }
}
