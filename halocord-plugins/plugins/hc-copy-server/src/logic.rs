//! Writes out a server's info, layout and emoji as text, with no Sunbird calls, so it tests on
//! the host.

use std::fmt::Write as _;

/// Discord's first second, in milliseconds since 1970.
const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;

#[derive(Clone, Debug, Default)]
pub struct Role {
   pub name:     String,
   pub position: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Channel {
   pub id:       String,
   pub name:     String,
   pub kind:     i64,
   pub parent:   Option<String>,
   pub position: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Expression {
   pub name:     String,
   pub id:       String,
   pub animated: bool,
   /// A sticker's format: 1 png, 2 moving png, 3 Lottie, 4 gif. `None` for emoji.
   pub sticker:  Option<i64>,
}

#[derive(Clone, Debug, Default)]
pub struct Server {
   pub id:      String,
   pub name:    String,
   pub owner:   String,
   pub members: Option<u64>,
   pub online:  Option<u64>,
   pub boosts:  u64,
   pub tier:    u64,
}

const CATEGORY: i64 = 4;

fn is_voice(kind: i64) -> bool {
   matches!(kind, 2 | 13)
}

/// The date a Discord id was made, as `YYYY-MM-DD`.
#[must_use]
pub fn created(id: &str) -> Option<String> {
   let id: u64 = id.parse().ok()?;
   let days = i64::try_from(((id >> 22) + DISCORD_EPOCH_MS) / 86_400_000).ok()?;
   // Howard Hinnant's days-to-civil.
   let z = days + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z.rem_euclid(146_097);
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = doy - (153 * mp + 2) / 5 + 1;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = yoe + era * 400 + i64::from(month <= 2);
   Some(format!("{year:04}-{month:02}-{day:02}"))
}

/// The server's main facts, one per line.
#[must_use]
pub fn info(server: &Server, channels: &[Channel], roles: usize, emoji: &[Expression]) -> String {
   let stickers = emoji.iter().filter(|item| item.sticker.is_some()).count();
   let rooms = channels.iter().filter(|channel| channel.kind != CATEGORY).count();
   let mut out = format!("Name: {}\nServer id: {}\nOwner id: {}\n", server.name, server.id, server.owner);
   if let Some(made) = created(&server.id) {
      let _ = writeln!(out, "Created: {made}");
   }
   if let Some(members) = server.members {
      let _ = write!(out, "Members: {members}");
      if let Some(online) = server.online {
         let _ = write!(out, " ({online} online)");
      }
      out.push('\n');
   }
   let _ = writeln!(out, "Boosts: {} (level {})", server.boosts, server.tier);
   let _ = write!(
      out,
      "Channels: {rooms}\nRoles: {roles}\nEmoji: {}\nStickers: {stickers}",
      emoji.len() - stickers
   );
   out
}

/// Roles highest first, then each category with its channels, as an outline.
#[must_use]
pub fn layout(roles: &[Role], channels: &[Channel]) -> String {
   let mut roles: Vec<&Role> = roles.iter().filter(|role| role.name != "@everyone").collect();
   roles.sort_by_key(|role| std::cmp::Reverse(role.position));
   let mut out = String::from("Roles, highest first\n");
   for role in roles {
      let _ = writeln!(out, "  {}", role.name);
   }
   let order = |list: &mut Vec<&Channel>| {
      list.sort_by_key(|channel| (is_voice(channel.kind), channel.position, channel.id.len(), channel.id.clone()));
   };
   let line = |out: &mut String, channel: &Channel| {
      let mark = if is_voice(channel.kind) { "(voice) " } else { "#" };
      let _ = writeln!(out, "  {mark}{}", channel.name);
   };
   let mut loose: Vec<&Channel> =
      channels.iter().filter(|channel| channel.kind != CATEGORY && channel.parent.is_none()).collect();
   order(&mut loose);
   out.push_str("\nChannels\n");
   for channel in loose {
      line(&mut out, channel);
   }
   let mut categories: Vec<&Channel> = channels.iter().filter(|channel| channel.kind == CATEGORY).collect();
   categories.sort_by_key(|category| category.position);
   for category in categories {
      let _ = writeln!(out, "\n{}", category.name);
      let mut inside: Vec<&Channel> =
         channels.iter().filter(|channel| channel.parent.as_deref() == Some(&category.id)).collect();
      order(&mut inside);
      for channel in inside {
         line(&mut out, channel);
      }
   }
   out.trim_end().to_owned()
}

/// Where an emoji or sticker's picture lives.
#[must_use]
pub fn link(item: &Expression) -> String {
   match item.sticker {
      Some(format) => {
         let ending = match format {
            3 => "json",
            4 => "gif",
            _ => "png",
         };
         format!("https://media.discordapp.net/stickers/{}.{ending}", item.id)
      },
      None => {
         let ending = if item.animated { "gif" } else { "png" };
         format!("https://cdn.discordapp.com/emojis/{}.{ending}", item.id)
      },
   }
}

fn kind(item: &Expression) -> &'static str {
   match (item.sticker, item.animated) {
      (Some(_), _) => "sticker",
      (None, true) => "animated emoji",
      (None, false) => "emoji",
   }
}

/// One row per emoji or sticker: name, kind, id and link.
#[must_use]
pub fn table(items: &[Expression]) -> String {
   let mut out = String::from("Name | Kind | Id | Link");
   for item in items {
      let _ = write!(out, "\n{} | {} | {} | {}", item.name, kind(item), item.id, link(item));
   }
   out
}

/// `text` as a JSON string.
#[must_use]
pub fn quote(text: &str) -> String {
   let mut out = String::from("\"");
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         letter if u32::from(letter) < 0x20 => {
            let _ = write!(out, "\\u{:04x}", u32::from(letter));
         },
         letter => out.push(letter),
      }
   }
   out.push('"');
   out
}

/// The emoji and stickers as a JSON list.
#[must_use]
pub fn json(items: &[Expression]) -> String {
   let rows: Vec<String> = items
      .iter()
      .map(|item| {
         format!(
            "  {{\"name\": {}, \"kind\": {}, \"id\": {}, \"url\": {}}}",
            quote(&item.name),
            quote(kind(item)),
            quote(&item.id),
            quote(&link(item))
         )
      })
      .collect();
   if rows.is_empty() { "[]".to_owned() } else { format!("[\n{}\n]", rows.join(",\n")) }
}

/// Just the links, one per line.
#[must_use]
pub fn links(items: &[Expression]) -> String {
   items.iter().map(link).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
   use super::*;

   fn channel(id: &str, name: &str, kind: i64, parent: Option<&str>, position: i64) -> Channel {
      Channel {
         id: id.into(),
         name: name.into(),
         kind,
         parent: parent.map(Into::into),
         position,
      }
   }

   #[test]
   fn created_reads_the_id() {
      // Discord's own example id, made 2016-04-30.
      assert_eq!(created("175928847299117063").as_deref(), Some("2016-04-30"));
      assert_eq!(created("x"), None);
   }

   #[test]
   fn layout_outlines_roles_and_channels() {
      let roles = [
         Role {
            name:     "@everyone".into(),
            position: 0,
         },
         Role {
            name:     "Mods".into(),
            position: 2,
         },
         Role {
            name:     "Fans".into(),
            position: 1,
         },
      ];
      let channels = [
         channel("1", "Talk", CATEGORY, None, 0),
         channel("2", "lounge", 2, Some("1"), 0),
         channel("3", "general", 0, Some("1"), 1),
         channel("4", "rules", 0, None, 0),
      ];
      assert_eq!(
         layout(&roles, &channels),
         "Roles, highest first\n  Mods\n  Fans\n\nChannels\n  #rules\n\nTalk\n  #general\n  (voice) lounge"
      );
   }

   #[test]
   fn emoji_lists() {
      let items = [
         Expression {
            name:     "wave".into(),
            id:       "9".into(),
            animated: true,
            sticker:  None,
         },
         Expression {
            name:     "hi \"there\"".into(),
            id:       "8".into(),
            animated: false,
            sticker:  Some(3),
         },
      ];
      assert_eq!(
         links(&items),
         "https://cdn.discordapp.com/emojis/9.gif\nhttps://media.discordapp.net/stickers/8.json"
      );
      assert!(table(&items).contains("wave | animated emoji | 9 |"));
      assert!(json(&items).contains("\"name\": \"hi \\\"there\\\"\", \"kind\": \"sticker\""));
      assert_eq!(json(&[]), "[]");
   }

   #[test]
   fn info_counts() {
      let server = Server {
         id: "175928847299117063".into(),
         name: "Home".into(),
         owner: "1".into(),
         members: Some(10),
         online: Some(3),
         boosts: 2,
         tier: 1,
      };
      let channels = [channel("1", "Talk", CATEGORY, None, 0), channel("2", "a", 0, Some("1"), 0)];
      let text = info(&server, &channels, 4, &[]);
      assert!(text.contains("Created: 2016-04-30\nMembers: 10 (3 online)\nBoosts: 2 (level 1)"));
      assert!(text.ends_with("Channels: 1\nRoles: 4\nEmoji: 0\nStickers: 0"));
   }
}
