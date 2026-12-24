//! The badge list and the edit that puts chosen badges into a profile body, with no Sunbird calls,
//! so it tests on the host.

/// One badge Discord draws on a profile: its id, the hover text, the icon hash on Discord's CDN and
/// where a click goes, empty for nowhere.
pub struct Badge {
   pub id:    &'static str,
   pub about: &'static str,
   pub icon:  &'static str,
   pub link:  &'static str,
}

pub const BADGES: [Badge; 19] = [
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
      id:    "early_supporter",
      about: "Early Supporter",
      icon:  "7060786766c9c840eb3019e725d2b358",
      link:  "https://discord.com/settings/premium",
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
      link:  "https://discord.com/settings/premium",
   },
   Badge {
      id:    "certified_moderator",
      about: "Moderator Programs Alumni",
      icon:  "fee1624003e2fee35cb398e125dc479b",
      link:  "https://discord.com/settings/premium",
   },
   Badge {
      id:    "bug_hunter_level_1",
      about: "Bug Hunter",
      icon:  "2717692c7dca7289b35297368a940dd0",
      link:  "https://discord.com/settings/premium",
   },
   Badge {
      id:    "bug_hunter_level_2",
      about: "Golden Bug Hunter",
      icon:  "848f79194d4be5ff5f81505cbd0ce1e6",
      link:  "https://discord.com/settings/premium",
   },
   Badge {
      id:    "hypesquad",
      about: "HypeSquad Events",
      icon:  "bf01d1073931f921909045f3a39fd264",
      link:  "https://support.discord.com/hc/en-us/articles/360035962891-Profile-Badges-101",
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
      id:    "quest_completed",
      about: "Discord Quests",
      icon:  "7d9ae358c8c5e118768335dbe68b4fb8",
      link:  "https://discord.com/discovery/quests",
   },
   Badge {
      id:    "premium",
      about: "Discord Nitro",
      icon:  "2ba85e8026a8614b640c2837bcdfe21b",
      link:  "https://discord.com/settings/premium",
   },
   Badge {
      id:    "guild_booster_lvl1",
      about: "Server Booster",
      icon:  "ec92202290b48d0879b7413d2dde3bab",
      link:  "https://discord.com/settings/premium",
   },
   Badge {
      id:    "bot_commands",
      about: "Supports Commands",
      icon:  "6f9e37f9029ff57aef81db857890005e",
      link:  "https://discord.com/blog/welcome-to-the-new-era-of-discord-apps",
   },
   Badge {
      id:    "application_guild_subscription",
      about: "Premium App",
      icon:  "d2010c413a8da2208b7e4f35bd8cd4ac",
      link:  "",
   },
   Badge {
      id:    "automod",
      about: "Uses AutoMod",
      icon:  "f2459b691ac7453ed6039bbcfaccbfcd",
      link:  "",
   },
   Badge {
      id:    "legacy_username",
      about: "Legacy Username",
      icon:  "6de6d34650760ba5551a79732e98ed60",
      link:  "",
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
         let link = if badge.link.is_empty() { String::new() } else { format!(",\"link\":{}", quoted(badge.link)) };
         format!(
            "{{\"id\":{},\"description\":{},\"icon\":{}{link}}}",
            quoted(badge.id),
            quoted(badge.about),
            quoted(badge.icon)
         )
      })
      .collect::<Vec<_>>()
      .join(",")
}

/// How far into `list`, the text after a `[`, its matching `]` is.
fn end_of(list: &str) -> Option<usize> {
   let mut depth = 0_u32;
   let mut inside = false;
   let mut escaped = false;
   for (at, letter) in list.char_indices() {
      if inside {
         match letter {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => inside = false,
            _ => {},
         }
         continue;
      }
      match letter {
         '"' => inside = true,
         '[' | '{' => depth += 1,
         ']' | '}' if depth == 0 => return Some(at),
         ']' | '}' => depth -= 1,
         _ => {},
      }
   }
   None
}

/// `body` with `extra` (JSON objects joined by commas) in its `badges` list, before the real ones
/// when `first` and after them otherwise. The list is made when the body has none. None when the
/// body is not a JSON object.
#[must_use]
pub fn add(body: &str, extra: &str, first: bool) -> Option<String> {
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
      if !after[open..].starts_with('[') {
         return None;
      }
      let start = at + "\"badges\"".len() + colon + 1 + open + 1;
      let end = start + end_of(&body[start..])?;
      let real = &body[start..end];
      let list = match (real.trim().is_empty(), first) {
         (true, _) => extra.to_owned(),
         (false, true) => format!("{extra},{real}"),
         (false, false) => format!("{real},{extra}"),
      };
      return Some(format!("{}{list}{}", &body[..start], &body[end..]));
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
      assert_eq!(add("{\"badges\":[]}", &extra, true), Some(format!("{{\"badges\":[{extra}]}}")));
      let full = add("{\"badges\": [{\"id\":\"x\"}],\"a\":1}", &extra, true).unwrap();
      assert!(full.starts_with("{\"badges\": [{\"id\":\"staff\""));
      assert!(full.contains("},{\"id\":\"x\"}]"));
   }

   #[test]
   fn goes_after_the_real_ones() {
      let body = "{\"badges\":[{\"id\":\"x\",\"description\":\"a ] \\\" b\",\"l\":[1]}],\"a\":[2]}";
      let full = add(body, "{}", false).unwrap();
      assert!(full.ends_with(",\"l\":[1]},{}],\"a\":[2]}"));
   }

   #[test]
   fn a_badge_with_no_link_has_none() {
      assert!(!entries(&["automod"], "").contains("link"));
      assert!(entries(&["premium"], "").contains("\"link\":\"https://"));
   }

   #[test]
   fn makes_a_list_when_missing() {
      assert_eq!(add("{\"a\":1}", "{}", true), Some("{\"badges\":[{}],\"a\":1}".to_owned()));
      assert_eq!(add("{}", "{}", false), Some("{\"badges\":[{}]}".to_owned()));
      assert_eq!(add("[1]", "{}", false), None);
   }

   #[test]
   fn skips_badges_already_there() {
      let body = "{\"badges\":[{\"id\":\"staff\"}]}";
      assert_eq!(entries(&["staff", "partner"], body).matches("\"id\"").count(), 1);
      assert_eq!(entries(&["nope"], body), "");
   }
}
