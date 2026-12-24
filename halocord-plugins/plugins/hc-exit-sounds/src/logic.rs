//! Exit Sounds rules, std only.

/// A Discord id typed into a setting: digits only, 17 to 20 of them.
pub fn id(text: &str) -> Option<u64> {
   let text = text.trim();
   if !(17..=20).contains(&text.len()) || !text.bytes().all(|b| b.is_ascii_digit()) {
      return None;
   }
   text.parse().ok()
}

/// The body of `POST /channels/{channel}/send-soundboard-sound`. A default sound has no server.
pub fn body(sound: u64, server: Option<u64>) -> String {
   match server {
      Some(server) => format!("{{\"sound_id\":\"{sound}\",\"source_guild_id\":\"{server}\"}}"),
      None => format!("{{\"sound_id\":\"{sound}\"}}"),
   }
}

/// Where you sit, as far as leaving cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Here {
   pub channel:  u64,
   pub deafened: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
   /// Not in voice: nothing to leave.
   Nowhere,
   /// Leave without a sound: deafened (the original stays quiet then) or no sound picked.
   Quiet { why: &'static str },
   /// Play `sound` in `channel`, then leave.
   Play { channel: u64, sound: u64, server: Option<u64> },
}

pub fn plan(here: Option<Here>, sound: &str, server: &str) -> Plan {
   let Some(here) = here else {
      return Plan::Nowhere;
   };
   if here.deafened {
      return Plan::Quiet { why: "deafened, so no exit sound" };
   }
   match id(sound) {
      Some(sound) => Plan::Play { channel: here.channel, sound, server: id(server) },
      None => Plan::Quiet { why: "no exit sound set" },
   }
}

pub fn ok(status: u16) -> bool {
   (200..300).contains(&status)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn ids() {
      assert_eq!(id(" 123456789012345678 "), Some(123_456_789_012_345_678));
      assert_eq!(id("12345"), None);
      assert_eq!(id("12345678901234567x"), None);
      assert_eq!(id(""), None);
   }

   #[test]
   fn bodies() {
      assert_eq!(body(1, Some(2)), "{\"sound_id\":\"1\",\"source_guild_id\":\"2\"}");
      assert_eq!(body(1, None), "{\"sound_id\":\"1\"}");
   }

   #[test]
   fn plans() {
      let sound = "123456789012345678";
      let here = Here { channel: 9, deafened: false };
      assert_eq!(plan(None, sound, ""), Plan::Nowhere);
      assert_eq!(plan(Some(Here { deafened: true, ..here }), sound, ""), Plan::Quiet { why: "deafened, so no exit sound" });
      assert_eq!(plan(Some(here), "", ""), Plan::Quiet { why: "no exit sound set" });
      assert_eq!(plan(Some(here), sound, "bad"), Plan::Play { channel: 9, sound: 123_456_789_012_345_678, server: None });
      assert!(ok(204) && !ok(400));
   }
}
