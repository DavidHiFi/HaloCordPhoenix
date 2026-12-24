use std::fmt::Write as _;

/// Discord's own system user, as the original spoofs it.
pub const SYSTEM_ID: u64 = 643_945_264_868_098_049;
/// Clyde, Discord's bot, as the original spoofs it.
pub const CLYDE_ID: u64 = 1_081_004_946_872_352_958;
const SYSTEM_AVATAR: &str = "f78426a064bc9dd24847519259bc42af";
const EMBED_AVATAR: &str = "https://cdn.discordapp.com/embed/avatars/0.png";

fn json_string(value: &str, out: &mut String) {
   for ch in value.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if c.is_control() => {
            let _ = write!(out, "\\u{:04x}", u32::from(c));
         },
         c => out.push(c),
      }
   }
}

fn quoted(value: &str) -> String {
   let mut out = String::from("\"");
   json_string(value, &mut out);
   out.push('"');
   out
}

/// Who a spoofed message pretends to be from.
pub struct Who {
   pub id:           u64,
   pub username:     String,
   pub avatar:       Option<String>,
   pub bot:          bool,
   pub public_flags: u64,
}

impl Who {
   #[must_use]
   pub fn system() -> Self {
      Self { id: SYSTEM_ID, username: "Discord".to_owned(), avatar: Some(SYSTEM_AVATAR.to_owned()), bot: false, public_flags: 1 << 17 }
   }

   #[must_use]
   pub fn clyde() -> Self {
      Self { id: CLYDE_ID, username: "Clyde".to_owned(), avatar: None, bot: true, public_flags: 1 << 16 }
   }

   #[must_use]
   pub fn person(id: u64, username: &str, avatar: Option<&str>) -> Self {
      Self { id, username: username.to_owned(), avatar: avatar.map(ToOwned::to_owned), bot: false, public_flags: 0 }
   }

   fn json(&self) -> String {
      let avatar = self.avatar.as_deref().map_or("null".to_owned(), quoted);
      format!(
         "{{\"id\":{},\"username\":{},\"avatar\":{},\"discriminator\":\"0000\",\"public_flags\":{},\"bot\":{},\"flags\":0}}",
         quoted(&self.id.to_string()),
         quoted(&self.username),
         avatar,
         self.public_flags,
         self.bot
      )
   }
}

/// A made-up message id from the clock, shaped like a snowflake.
#[must_use]
pub fn fake_id(now_ms: u64, counter: u64) -> String {
   ((now_ms << 22) | (counter & 0x3F_FFFF)).to_string()
}

/// ISO-8601 UTC text for a millisecond clock reading.
#[must_use]
pub fn iso8601(ms: u64) -> String {
   let secs = ms / 1_000;
   let days = (secs / 86_400) as i64;
   let within = secs % 86_400;
   // Civil-from-days (Howard Hinnant's algorithm).
   let z = days + 719_468;
   let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
   let doe = z - era * 146_097;
   let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
   let y = yoe + era * 400;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = doy - (153 * mp + 2) / 5 + 1;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = if month <= 2 { y + 1 } else { y };
   format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000Z", within / 3_600, (within % 3_600) / 60, within % 60)
}

/// One spoofed MESSAGE_CREATE payload, as JSON. `kind` is Discord's message
/// type: 0 plain, 3 call, 6 pinned, 7 join, 8 boost.
#[must_use]
#[expect(clippy::too_many_arguments, reason = "one argument per part of the spoofed message")]
pub fn message(kind: u64, who: &Who, content: &str, embeds: &str, components: &str, channel: u64, guild: Option<u64>, id: &str, at_ms: u64) -> String {
   let guild_json = guild.map_or_else(|| "null".to_owned(), |guild| guild.to_string());
   format!(
      "{{\"id\":{},\"type\":{kind},\"author\":{},\"content\":{},\"timestamp\":{},\"edited_timestamp\":null,\"tts\":false,\"mention_everyone\":false,\"mentions\":[],\"mention_roles\":[],\"attachments\":[],\"embeds\":[{}],\"reactions\":[],\"pinned\":false,\"webhook_id\":null,\"author_id\":null,\"application_id\":null,\"flags\":0,\"components\":{},\"channel_id\":{},\"guild_id\":{}}}",
      quoted(id),
      who.json(),
      quoted(content),
      quoted(&iso8601(at_ms)),
      embeds,
      components,
      channel,
      guild_json
   )
}

fn embed_wrap(fields: &[(&str, String)], head: &str) -> String {
   let mut parts: Vec<String> = vec![head.to_owned()];
   for (key, value) in fields {
      parts.push(format!("\"{key}\":{value}"));
   }
   format!("{{{}}}", parts.join(","))
}

fn field(name: &str, value: &str, inline: bool) -> String {
   format!("{{\"name\":{},\"value\":{},\"inline\":{inline}}}", quoted(name), quoted(value))
}

#[must_use]
pub fn boost_embed(tier: u64, booster: Option<u64>) -> String {
   let tier = tier.clamp(1, 3);
   let emoji = ["✨", "🌟", "💫"][(tier - 1) as usize];
   let who = booster.map_or_else(|| "Someone".to_owned(), |id| format!("<@{id}>"));
   let mut benefits = String::new();
   if tier >= 1 {
      benefits.push_str("✓ 50 Emoji Slots\n");
   }
   if tier >= 2 {
      benefits.push_str("✓ 100 Emoji Slots\n");
   }
   if tier >= 3 {
      benefits.push_str("✓ Animated Server Icon\n");
   }
   embed_wrap(
      &[
         ("type", quoted("rich")),
         ("title", quoted(&format!("{emoji} Server Boosted!"))),
         ("description", quoted(&format!("{who} just boosted the server!"))),
         ("color", 0xFF73FA_u32.to_string()),
         ("thumbnail", "{\"url\":\"https://cdn.discordapp.com/emojis/1159626882694783036.png\"}".to_owned()),
         ("fields", format!("[{},{}]", field("Server Level", &format!("Level {tier}"), true), field("Benefits Unlocked", &benefits, true))),
         ("footer", "{\"text\":\"Thank you for boosting!\"}".to_owned()),
      ],
      "",
   )
   .replace("{,", "{")
}

#[must_use]
pub fn clyde_embed(text: &str) -> String {
   format!(
      "{{\"type\":\"rich\",\"description\":{},\"color\":3092794,\"author\":{{\"name\":\"Clyde\",\"icon_url\":{}}}}}",
      quoted(text),
      quoted(EMBED_AVATAR)
   )
}

#[must_use]
pub fn system_embed(title: &str, text: &str, kind: &str) -> String {
   let color = match kind {
      "warning" => 0xFEE75C_u32,
      "update" => 0x57F287,
      "maintenance" => 0xED4245,
      _ => 0x5865F2,
   };
   format!(
      "{{\"type\":\"rich\",\"title\":{},\"description\":{},\"color\":{color},\"author\":{{\"name\":\"Discord\",\"icon_url\":\"https://cdn.discordapp.com/emojis/1159627219011190824.png\"}},\"footer\":{{\"text\":\"System Message\"}}}}",
      quoted(title),
      quoted(text)
   )
}

#[must_use]
pub fn automod_embed(rule: &str, action_text: &str, user: Option<u64>) -> String {
   let description = user.map_or_else(|| "A message was blocked by AutoMod".to_owned(), |id| format!("<@{id}> triggered an AutoMod rule"));
   format!(
      "{{\"type\":\"rich\",\"title\":\"🚨 AutoMod Action\",\"description\":{},\"color\":15579933,\"fields\":[{},{{\"name\":\"Action Taken\",\"value\":{},\"inline\":true}}],\"footer\":{{\"text\":\"Discord AutoMod\"}}}}",
      quoted(&description),
      field("Rule Triggered", rule, true),
      quoted(action_text)
   )
}

#[must_use]
pub fn purchase_embed(item: &str, price: &str, user: Option<u64>) -> String {
   let description = user.map_or_else(|| "Thanks for your purchase!".to_owned(), |id| format!("<@{id}> purchased {item}"));
   format!(
      "{{\"type\":\"rich\",\"title\":\"🛒 Purchase Complete\",\"description\":{},\"color\":5763719,\"fields\":[{},{}],\"footer\":{{\"text\":\"Discord Shop\"}}}}",
      quoted(&description),
      field("Item", item, true),
      field("Amount", price, true)
   )
}

/// Clyde's Dismiss button row.
#[must_use]
pub fn clyde_components() -> &'static str {
   "[{\"type\":1,\"components\":[{\"type\":2,\"style\":2,\"label\":\"Dismiss message\",\"custom_id\":\"clyde_dismiss\",\"emoji\":{\"name\":\"👀\",\"id\":\"1159627544426946560\"}}]}]"
}

/// What AutoMod did, in the words the original shows.
#[must_use]
pub fn automod_action(action: &str) -> String {
   match action {
      "block" => "Message blocked".to_owned(),
      "alert" => "Alert sent to moderators".to_owned(),
      "timeout" => "User timed out".to_owned(),
      other => other.to_owned(),
   }
}

/// Short text answers get the original's word limits, or an error to show.
#[must_use]
pub fn check(text: &str, what: &str, max: usize) -> Option<String> {
   if text.trim().is_empty() {
      Some(format!("{what} can't be empty"))
   } else if text.chars().count() > max {
      Some(format!("{what} is too long (max {max} characters)"))
   } else {
      None
   }
}

#[cfg(test)]
mod tests {
   use super::{
      Who,
      automod_action,
      boost_embed,
      check,
      clyde_components,
      fake_id,
      iso8601,
      message,
   };

   #[test]
   fn ids_and_times() {
      assert_eq!(fake_id(1_000, 3), ((1_000_u64 << 22) | 3).to_string());
      assert_eq!(iso8601(0), "1970-01-01T00:00:00.000Z");
      assert_eq!(iso8601(1_797_120_000_000), "2026-12-13T00:00:00.000Z");
   }

   #[test]
   fn boost_names_someone_when_anonymous() {
      assert!(boost_embed(2, None).contains("Someone just boosted"));
      assert!(boost_embed(9, Some(5)).contains("Level 3"));
      assert!(boost_embed(1, Some(5)).contains("<@5> just boosted"));
   }

   #[test]
   fn message_shape() {
      let json = message(8, &Who::system(), "", &boost_embed(1, Some(5)), "[]", 9, Some(4), "77", 0);
      assert!(json.starts_with("{\"id\":\"77\",\"type\":8"), "{json}");
      assert!(json.contains("\"channel_id\":9"), "{json}");
      assert!(json.contains("\"guild_id\":4"), "{json}");
   }

   #[test]
   fn checks_and_actions() {
      assert_eq!(check("", "Rule", 100), Some("Rule can't be empty".to_owned()));
      assert_eq!(check("ok", "Rule", 100), None);
      assert_eq!(automod_action("timeout"), "User timed out");
      assert!(clyde_components().contains("clyde_dismiss"));
   }
}
