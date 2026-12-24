//! Plain pieces of XSOverlay: which messages earn a VR notification, how
//! long and tall it stands, and the exact JSON XSOverlay is handed.

use std::collections::HashMap;

/// The message switches, as the settings hold them.
#[derive(Clone, Copy)]
pub struct Switches {
   pub bots:    bool,
   pub servers: bool,
   pub dms:     bool,
   pub group_dms: bool,
}

/// Where a message arrived. Guild messages only earn a notification when
/// they ping the signed-in user, which is the part of Discord's own
/// notification decision this port can mirror from the message itself.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Place {
   Direct,
   GroupDirect,
   Guild,
}

/// The facts about one incoming message the decision needs.
#[derive(Clone, Copy)]
pub struct Facts {
   pub mine:              bool,
   pub bot:               bool,
   pub place:             Place,
   pub mentions_me:       bool,
   pub mention_everyone:  bool,
   pub mention_role_mine: bool,
}

/// Whether this message goes to XSOverlay.
#[must_use]
pub fn should_notify(facts: &Facts, switches: &Switches) -> bool {
   if facts.mine {
      return false;
   }
   if facts.bot && !switches.bots {
      return false;
   }
   match facts.place {
      Place::Direct => switches.dms,
      Place::GroupDirect => switches.group_dms,
      Place::Guild => {
         switches.servers && (facts.mentions_me || facts.mention_everyone || facts.mention_role_mine)
      },
   }
}

/// Notification seconds: by content length, or the fixed setting.
#[must_use]
pub fn timeout(content_len: usize, length_based: bool, fixed_secs: f64) -> u32 {
   if !length_based {
      if !fixed_secs.is_finite() || fixed_secs < 0.0 {
         return 0;
      }
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to u32 seconds")]
      let value = fixed_secs.min(3600.0) as u32;
      return value;
   }
   match content_len {
      0..=100 => 3,
      101..=200 => 4,
      201..=300 => 5,
      _ => 6,
   }
}

/// Notification height by content length.
#[must_use]
pub fn height(content_len: usize) -> u32 {
   match content_len {
      0..=100 => 100,
      101..=200 => 150,
      201..=300 => 200,
      _ => 250,
   }
}

/// A colour setting as XSOverlay colour codes want it: no leading `#`.
#[must_use]
pub fn colour_code(text: &str) -> String {
   text.trim().trim_start_matches('#').trim().to_owned()
}

/// Escapes a string for JSON.
#[must_use]
pub fn escape(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         ch if (ch as u32) < 0x20 => {
            out.push_str(&format!("\\u{:04x}", ch as u32));
         },
         ch => out.push(ch),
      }
   }
   out
}

/// Standard base64, for the avatar icon XSOverlay takes.
#[must_use]
pub fn base64(bytes: &[u8]) -> String {
   const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
   let mut out = String::new();
   for chunk in bytes.chunks(3) {
      let first = u32::from(chunk[0]);
      let second = u32::from(*chunk.get(1).unwrap_or(&0));
      let third = u32::from(*chunk.get(2).unwrap_or(&0));
      let triple = (first << 16) | (second << 8) | third;
      out.push(TABLE[(triple >> 18) as usize & 63] as char);
      out.push(TABLE[(triple >> 12) as usize & 63] as char);
      out.push(if chunk.len() > 1 { TABLE[(triple >> 6) as usize & 63] as char } else { '=' });
      out.push(if chunk.len() > 2 { TABLE[triple as usize & 63] as char } else { '=' });
   }
   out
}

/// Rewrites `<@id>` and `<@!id>` mentions to coloured names. Ids with no
/// known name become `@unknown-user`, as the original does.
#[must_use]
pub fn user_mentions(text: &str, colour: &str, names: &HashMap<u64, String>) -> String {
   mentions(text, "@", colour, names, true)
}

/// Rewrites `<@&id>` role mentions to bold coloured role names.
#[must_use]
pub fn role_mentions(text: &str, roles: &HashMap<u64, (String, String)>) -> String {
   rewrite_angle(text, |inside| {
      let body = inside.strip_prefix('@').unwrap_or(inside);
      let id = body.strip_prefix("&")?;
      let id: u64 = id.parse().ok()?;
      let (name, colour) = roles.get(&id)?;
      Some(format!("<b><color={colour}>@{name}</color></b>"))
   })
}

/// Rewrites `<#id>` channel mentions to bold coloured channel names.
#[must_use]
pub fn channel_mentions(text: &str, colour: &str, names: &HashMap<u64, String>) -> String {
   rewrite_angle(text, |inside| {
      let body = inside.strip_prefix('#').unwrap_or(inside);
      let id: u64 = body.parse().ok()?;
      let name = names.get(&id)?;
      Some(format!("<b><color=#{colour}>#{name}</color></b>"))
   })
}

fn mentions(text: &str, _mark: &str, colour: &str, names: &HashMap<u64, String>, _users: bool) -> String {
   rewrite_angle(text, |inside| {
      let body = inside.strip_prefix('@').unwrap_or(inside);
      let digits = body.strip_prefix('!').unwrap_or(body);
      if digits.starts_with('&') {
         return None;
      }
      let id: u64 = digits.parse().ok()?;
      let name = names.get(&id).map_or("unknown-user", String::as_str);
      Some(format!("<color=#{colour}><b>@{name}</color></b>"))
   })
}

/// Runs `replace` over every `<...>` span whose inside is all digits with an
/// optional `!` or `&` lead; spans it declines stay as they were.
fn rewrite_angle(text: &str, replace: impl Fn(&str) -> Option<String>) -> String {
   let mut out = String::with_capacity(text.len());
   let mut rest = text;
   while let Some(open) = rest.find('<') {
      out.push_str(&rest[..open]);
      let after = &rest[open + 1..];
      let Some(close) = after.find('>') else {
         out.push_str(&rest[open..]);
         return out;
      };
      let inside = &after[..close];
      match replace(inside) {
         Some(done) => out.push_str(&done),
         None => {
            out.push('<');
            out.push_str(inside);
            out.push('>');
         },
      }
      rest = &after[close + 1..];
   }
   out.push_str(rest);
   out
}

/// Turns custom-emoji markup (`<:name:id>`, `<a:name:id>`) into `:name:`.
#[must_use]
pub fn emotes(text: &str) -> String {
   rewrite_angle(text, |inside| {
      let body = inside
         .strip_prefix(':')
         .or_else(|| inside.strip_prefix("a:"))?;
      let (name, id) = body.rsplit_once(':')?;
      if name.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
         return None;
      }
      Some(format!(":{name}:"))
   })
}

/// Builds the ApiObject XSOverlay reads, with `inner` as its JSON payload.
#[must_use]
pub fn api_object(inner: &str) -> String {
   format!(
      "{{\"sender\":\"Vencord\",\"target\":\"xsoverlay\",\"command\":\"SendNotification\",\"jsonData\":\"{}\",\"rawData\":null}}",
      escape(inner)
   )
}

/// Builds one notification's JSON, in the shape XSOverlay takes.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn notification(
   title: &str,
   content: &str,
   icon: Option<&str>,
   timeout_secs: u32,
   height_px: u32,
   opacity: f64,
   volume: f64,
   audio_path: &str,
) -> String {
   let opacity = if opacity.is_finite() { opacity.clamp(0.0, 1.0) } else { 1.0 };
   let volume = if volume.is_finite() { volume.clamp(0.0, 1.0) } else { 0.0 };
   let (use_b64, icon_text) = match icon {
      Some(icon) => (true, icon),
      None => (false, "default"),
   };
   format!(
      "{{\"type\":1,\"timeout\":{timeout_secs},\"height\":{height_px},\"opacity\":{opacity},\"volume\":{volume},\"audioPath\":\"{}\",\"title\":\"{}\",\"content\":\"{}\",\"useBase64Icon\":{use_b64},\"icon\":\"{}\",\"sourceApp\":\"HaloCord\"}}",
      escape(audio_path),
      escape(title),
      escape(content),
      escape(icon_text),
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   fn facts(place: Place) -> Facts {
      Facts {
         mine: false,
         bot: false,
         place,
         mentions_me: false,
         mention_everyone: false,
         mention_role_mine: false,
      }
   }

   #[test]
   fn gate_mirrors_the_switches() {
      let on = Switches {
         bots: false,
         servers: true,
         dms: true,
         group_dms: true,
      };
      assert!(should_notify(&facts(Place::Direct), &on));
      assert!(!should_notify(&facts(Place::Guild), &on));
      let mut pinged = facts(Place::Guild);
      pinged.mentions_me = true;
      assert!(should_notify(&pinged, &on));
      pinged.mentions_me = false;
      pinged.mention_role_mine = true;
      assert!(should_notify(&pinged, &on));
      let mut mine = facts(Place::Direct);
      mine.mine = true;
      assert!(!should_notify(&mine, &on));
      let mut bot = facts(Place::Direct);
      bot.bot = true;
      assert!(!should_notify(&bot, &on));
   }

   #[test]
   fn sizes_by_length() {
      assert_eq!(timeout(100, true, 9.0), 3);
      assert_eq!(timeout(101, true, 9.0), 4);
      assert_eq!(timeout(10_000, true, 9.0), 6);
      assert_eq!(timeout(10, false, 9.0), 9);
      assert_eq!(height(100), 100);
      assert_eq!(height(250), 200);
      assert_eq!(height(251), 200);
      assert_eq!(height(301), 250);
   }

   #[test]
   fn rewrites_mentions_and_emotes() {
      let names = HashMap::from([(42u64, "Ada".to_owned())]);
      assert_eq!(
         user_mentions("hi <@42> and <@!99> and <@&7>", "7289da", &names),
         "hi <color=#7289da><b>@Ada</color></b> and <color=#7289da><b>@unknown-user</color></b> and <@&7>"
      );
      let roles = HashMap::from([(7u64, ("Mods".to_owned(), "#FF0000".to_owned()))]);
      assert_eq!(role_mentions("<@&7>", &roles), "<b><color=#FF0000>@Mods</color></b>");
      let channels = HashMap::from([(5u64, "general".to_owned())]);
      assert_eq!(channel_mentions("see <#5>", "8a2be2", &channels), "see <b><color=#8a2be2>#general</color></b>");
      assert_eq!(emotes("wow <:wave:12> <a:spin:34>"), "wow :wave: :spin:");
   }

   #[test]
   fn builds_json_and_base64() {
      assert_eq!(base64(b"hello"), "aGVsbG8=");
      assert_eq!(base64(b""), "");
      assert_eq!(base64(&[0xFF, 0xEE]), "/+4=");
      let inner = notification("T \"x\"", "body", None, 3, 100, 1.0, 0.2, "default");
      assert!(inner.contains("\"title\":\"T \\\"x\\\"\""));
      assert!(inner.contains("\"useBase64Icon\":false"));
      let outer = api_object(&inner);
      assert!(outer.contains("\"target\":\"xsoverlay\""));
      assert!(outer.contains("\\\"SendNotification\\\"") || outer.contains("SendNotification"));
      assert_eq!(colour_code(" #7289DA "), "7289DA");
   }
}
