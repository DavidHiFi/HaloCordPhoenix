//! The badge list and the edit that puts chosen badges into a profile body, with no Sunbird calls,
//! so it tests on the host.

/// One badge Discord draws on a profile: its id, the hover text, the icon hash on Discord's CDN and
/// where a click goes.
pub struct Badge {
   pub id:    &'static str,
   pub about: &'static str,
   pub icon:  &'static str,
   pub link:  &'static str,
}

pub const BADGES: [Badge; 13] = [
   Badge {
      id:    "staff",
      about: "Discord Staff",
      icon:  "5e74e9b61934fc1f67c65515d1f7e60d",
      link:  "https://discord.com/company",
   },
   Badge {
      id:    "partner",
      about: "Partnered Server Owner",
      icon:  "3f9748e53446a137a052f3454e2de41e",
      link:  "https://discord.com/partners",
   },
   Badge {
      id:    "certified_moderator",
      about: "Moderator Programs Alumni",
      icon:  "fee1624003e2fee35cb398e125dc479b",
      link:  "https://discord.com/safety",
   },
   Badge {
      id:    "hypesquad",
      about: "HypeSquad Events",
      icon:  "bf01d1073931f921909045f3a39fd264",
      link:  "https://support.discord.com/hc/en-us/articles/360035962891",
   },
   Badge {
      id:    "hypesquad_house_1",
      about: "HypeSquad Bravery",
      icon:  "8a88d63823d8a71cd5e390baa45efa02",
      link:  "https://discord.com/settings/hypesquad-online",
   },
   Badge {
      id:    "hypesquad_house_2",
      about: "HypeSquad Brilliance",
      icon:  "011940fd013da3f7fb926e4a1cd2e618",
      link:  "https://discord.com/settings/hypesquad-online",
   },
   Badge {
      id:    "hypesquad_house_3",
      about: "HypeSquad Balance",
      icon:  "3aa41de486fa12454c3761e8e223442e",
      link:  "https://discord.com/settings/hypesquad-online",
   },
   Badge {
      id:    "bug_hunter_level_1",
      about: "Discord Bug Hunter",
      icon:  "2717692c7dca7289b35297368a940dd0",
      link:  "https://support.discord.com/hc/en-us/articles/360046057772",
   },
   Badge {
      id:    "bug_hunter_level_2",
      about: "Discord Bug Hunter (gold)",
      icon:  "848f79194d4be5ff5f81505cbd0ce1e6",
      link:  "https://support.discord.com/hc/en-us/articles/360046057772",
   },
   Badge {
      id:    "active_developer",
      about: "Active Developer",
      icon:  "6bdc42827a38498929a4920da12695d9",
      link:  "https://support-dev.discord.com/hc/en-us/articles/10113997751447",
   },
   Badge {
      id:    "verified_developer",
      about: "Early Verified Bot Developer",
      icon:  "6df5892e0f35b051f8b61eace34f4967",
      link:  "https://discord.com/developers",
   },
   Badge {
      id:    "early_supporter",
      about: "Early Supporter",
      icon:  "7060786766c9c840eb3019e725d2b358",
      link:  "https://discord.com/settings/premium",
   },
   Badge {
      id:    "premium",
      about: "Subscriber",
      icon:  "2ba85e8026a8614b640c2837bcdfe21b",
      link:  "https://discord.com/settings/premium",
   },
];

fn quoted(text: &str) -> String {
   let mut out = String::from("\"");
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         _ => out.push(letter),
      }
   }
   out.push('"');
   out
}

/// The JSON for the badges whose ids are in `chosen`, skipping any `body` already has.
#[must_use]
pub fn entries(chosen: &[&str], body: &str) -> String {
   BADGES
      .iter()
      .filter(|badge| chosen.contains(&badge.id))
      .filter(|badge| !body.contains(&format!("\"id\":{}", quoted(badge.id))))
      .map(|badge| {
         format!(
            "{{\"id\":{},\"description\":{},\"icon\":{},\"link\":{}}}",
            quoted(badge.id),
            quoted(badge.about),
            quoted(badge.icon),
            quoted(badge.link)
         )
      })
      .collect::<Vec<_>>()
      .join(",")
}

/// `body` with `extra` (JSON objects joined by commas) at the front of its top-level `badges`
/// list, added when the body has none. None when the body is not a JSON object.
#[must_use]
pub fn add(body: &str, extra: &str) -> Option<String> {
   let trimmed = body.trim_start();
   if !trimmed.starts_with('{') {
      return None;
   }
   if extra.is_empty() {
      return Some(body.to_owned());
   }
   if let Some(at) = body.find("\"badges\"") {
      let rest = &body[at + "\"badges\"".len()..];
      let colon = rest.find(':')?;
      let after = &rest[colon + 1..];
      let open = after.len() - after.trim_start().len();
      if after[open..].starts_with('[') {
         let split = at + "\"badges\"".len() + colon + 1 + open + 1;
         let empty = body[split..].trim_start().starts_with(']');
         let joiner = if empty { "" } else { "," };
         return Some(format!("{}{extra}{joiner}{}", &body[..split], &body[split..]));
      }
      return None;
   }
   let split = body.len() - trimmed.len() + 1;
   let empty = body[split..].trim_start().starts_with('}');
   let joiner = if empty { "" } else { "," };
   Some(format!("{}\"badges\":[{extra}]{joiner}{}", &body[..split], &body[split..]))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn adds_to_a_list() {
      let extra = entries(&["staff"], "");
      assert_eq!(add("{\"badges\":[]}", &extra), Some(format!("{{\"badges\":[{extra}]}}")));
      let full = add("{\"badges\": [{\"id\":\"x\"}],\"a\":1}", &extra).unwrap();
      assert!(full.starts_with("{\"badges\": [{\"id\":\"staff\""));
      assert!(full.contains("},{\"id\":\"x\"}]"));
   }

   #[test]
   fn makes_a_list_when_missing() {
      assert_eq!(add("{\"a\":1}", "{}"), Some("{\"badges\":[{}],\"a\":1}".to_owned()));
      assert_eq!(add("{}", "{}"), Some("{\"badges\":[{}]}".to_owned()));
      assert_eq!(add("[1]", "{}"), None);
   }

   #[test]
   fn skips_badges_already_there() {
      let body = "{\"badges\":[{\"id\":\"staff\"}]}";
      assert_eq!(entries(&["staff", "partner"], body).matches("\"id\"").count(), 1);
      assert_eq!(entries(&["nope"], body), "");
   }
}
