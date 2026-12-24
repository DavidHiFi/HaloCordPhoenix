//! HaloBridge's plain logic: who sits where in voice, and the JSON the helper is sent.

use std::collections::HashMap;

/// One person's place in voice, as the gateway's voice states give it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seat {
   /// 0 for a direct message call.
   pub guild:       u64,
   pub channel:     u64,
   pub self_mute:   bool,
   pub self_deaf:   bool,
   /// Muted or deafened by the server.
   pub server_mute: bool,
   pub server_deaf: bool,
   pub suppress:    bool,
   pub streaming:   bool,
   pub video:       bool,
   pub name:        Option<String>,
   pub avatar:      Option<String>,
}

/// Everyone in voice the client has heard of, by user id.
#[derive(Default, Debug)]
pub struct Voice {
   seats: HashMap<u64, Seat>,
}

impl Voice {
   /// Puts `user` in `seat`, or out of voice for `None`. Keeps a name and avatar already known
   /// when the new state carries none.
   pub fn set(&mut self, user: u64, seat: Option<Seat>) {
      match seat {
         Some(mut seat) => {
            if let Some(old) = self.seats.get(&user) {
               if seat.name.is_none() {
                  seat.name.clone_from(&old.name);
               }
               if seat.avatar.is_none() {
                  seat.avatar.clone_from(&old.avatar);
               }
            }
            self.seats.insert(user, seat);
         },
         None => {
            self.seats.remove(&user);
         },
      }
   }

   /// Takes everyone in `guild` out, before its full list comes again.
   pub fn clear_guild(&mut self, guild: u64) {
      self.seats.retain(|_, seat| seat.guild != guild);
   }

   /// Takes everyone in `channel` out, as a call that ended.
   pub fn clear_channel(&mut self, channel: u64) {
      self.seats.retain(|_, seat| seat.channel != channel);
   }

   #[must_use]
   pub fn seat(&self, user: u64) -> Option<&Seat> {
      self.seats.get(&user)
   }

   /// Everyone in `channel`, by user id, in id order.
   #[must_use]
   pub fn in_channel(&self, channel: u64) -> Vec<(u64, &Seat)> {
      let mut people: Vec<(u64, &Seat)> = self
         .seats
         .iter()
         .filter(|(_, seat)| seat.channel == channel)
         .map(|(user, seat)| (*user, seat))
         .collect();
      people.sort_by_key(|(user, _)| *user);
      people
   }

   /// The first person streaming in `channel` other than `me`, after `after` in id order and
   /// round to the start.
   #[must_use]
   pub fn next_stream(&self, channel: u64, me: u64, after: Option<u64>) -> Option<u64> {
      let live: Vec<u64> = self
         .in_channel(channel)
         .into_iter()
         .filter(|(user, seat)| *user != me && seat.streaming)
         .map(|(user, _)| user)
         .collect();
      let start = after
         .and_then(|after| live.iter().position(|user| *user == after))
         .map_or(0, |at| at + 1);
      live.get(start).or_else(|| live.first()).copied()
   }
}

/// The name shown for someone: their server nickname, else their display name, else their user
/// name.
#[must_use]
pub fn display_name(nick: Option<&str>, global: Option<&str>, username: Option<&str>) -> Option<String> {
   [nick, global, username]
      .into_iter()
      .flatten()
      .map(str::trim)
      .find(|name| !name.is_empty())
      .map(str::to_owned)
}

/// The avatar's address on Discord's CDN: the server one when they set one there.
#[must_use]
pub fn avatar_url(user: u64, guild: u64, member_hash: Option<&str>, user_hash: Option<&str>) -> Option<String> {
   let valid = |hash: &&str| !hash.is_empty() && hash.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
   if let Some(hash) = member_hash.filter(valid).filter(|_| guild != 0) {
      return Some(format!(
         "https://cdn.discordapp.com/guilds/{guild}/users/{user}/avatars/{hash}.png?size=64"
      ));
   }
   user_hash
      .filter(valid)
      .map(|hash| format!("https://cdn.discordapp.com/avatars/{user}/{hash}.png?size=64"))
}

/// The key a stream goes by: `guild:<guild>:<channel>:<user>`, or `call:<channel>:<user>` in a
/// direct message call.
#[must_use]
pub fn stream_key(guild: u64, channel: u64, user: u64) -> String {
   if guild == 0 {
      format!("call:{channel}:{user}")
   } else {
      format!("guild:{guild}:{channel}:{user}")
   }
}

/// A stream key read back: (guild, channel, user), guild 0 for a direct message call.
#[must_use]
pub fn parse_stream_key(key: &str) -> Option<(u64, u64, u64)> {
   let parts: Vec<&str> = key.split(':').collect();
   match parts.as_slice() {
      ["guild", guild, channel, user] => Some((guild.parse().ok()?, channel.parse().ok()?, user.parse().ok()?)),
      ["call", channel, user] => Some((0, channel.parse().ok()?, user.parse().ok()?)),
      _ => None,
   }
}

/// The Go Live streams this client takes part in (its own, and those it watches), from the
/// gateway's `STREAM_CREATE`, `STREAM_UPDATE` and `STREAM_DELETE`, with who watches each.
#[derive(Default, Debug)]
pub struct Streams {
   viewers: HashMap<String, Vec<u64>>,
}

impl Streams {
   /// A stream created or updated: its viewers when the event lists them, else the ones known.
   /// Whether it was a stream key at all.
   pub fn set(&mut self, key: &str, viewers: Option<Vec<u64>>) -> bool {
      if parse_stream_key(key).is_none() {
         return false;
      }
      let entry = self.viewers.entry(key.to_owned()).or_default();
      if let Some(viewers) = viewers {
         *entry = viewers;
      }
      true
   }

   #[must_use]
   pub fn has(&self, key: &str) -> bool {
      self.viewers.contains_key(key)
   }

   /// A stream that ended, or that this client stopped watching. Whether it was known.
   pub fn remove(&mut self, key: &str) -> bool {
      self.viewers.remove(key).is_some()
   }

   pub fn clear(&mut self) {
      self.viewers.clear();
   }

   /// Who watches `me`'s own stream in `channel`, without `me`, in the order Discord lists them.
   #[must_use]
   pub fn viewers(&self, guild: u64, channel: u64, me: u64) -> Vec<u64> {
      let mut seen = Vec::new();
      for user in self.viewers.get(&stream_key(guild, channel, me)).into_iter().flatten() {
         if *user != me && !seen.contains(user) {
            seen.push(*user);
         }
      }
      seen
   }

   /// Whose streams in `channel` this client watches (not `me`'s own), in id order.
   #[must_use]
   pub fn watched(&self, channel: u64, me: u64) -> Vec<u64> {
      let mut users: Vec<u64> = self
         .viewers
         .keys()
         .filter_map(|key| parse_stream_key(key))
         .filter(|(_, at, user)| *at == channel && *user != me)
         .map(|(_, _, user)| user)
         .collect();
      users.sort_unstable();
      users.dedup();
      users
   }
}

/// Whether Sunbird's version names Halo's private build (`...-halo` or `...-halo<n>`, set by its
/// `build.sh`), whose command runner runs commands inside Discord's runtime (patch #12). As
/// hc-halo-call-prefs decides it.
#[must_use]
pub fn private_build(version: &str) -> bool {
   version.rsplit('-').next().is_some_and(|last| {
      last.strip_prefix("halo").is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_digit()))
   })
}

/// Phoenix commands that answered safely from plugins on stock Sunbird on Linux.
#[must_use]
pub fn safe_on_stock(name: &str) -> bool {
   matches!(name, "voice_state" | "voice_participants" | "get_local_presence" | "toggle_self_mute" | "toggle_self_deaf")
}

/// The key Phoenix's cache files a row under: the id with 20 digits.
#[must_use]
pub fn cache_key(id: u64) -> String {
   format!("{id:020}")
}

/// The status Discord counts as the person's, from the sessions list: the `all` session's when
/// there is one, else the first that has one.
#[must_use]
pub fn presence_of(sessions: &[(String, String)]) -> Option<String> {
   sessions
      .iter()
      .find(|(id, _)| id == "all")
      .or_else(|| sessions.first())
      .map(|(_, status)| status.clone())
      .filter(|status| !status.is_empty())
}

/// 32 hex digits mixed from `parts`: the same parts give the same digits.
#[must_use]
pub fn mix(parts: &[&str]) -> String {
   use std::hash::{
      Hash,
      Hasher,
   };
   let half = |domain: u8| {
      let mut hasher = std::hash::DefaultHasher::new();
      domain.hash(&mut hasher);
      for part in parts {
         part.hash(&mut hasher);
      }
      hasher.finish()
   };
   format!("{:016x}{:016x}", half(1), half(2))
}

/// `text` as a JSON string, quotes included.
#[must_use]
pub fn json_text(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

fn opt_text(text: Option<&str>) -> String {
   text.map_or_else(|| "null".to_owned(), json_text)
}

/// Someone in the call, as the helper is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
   pub id:          u64,
   pub name:        String,
   pub avatar:      Option<String>,
   pub mute:        bool,
   pub deaf:        bool,
   pub server_mute: bool,
   pub streaming:   bool,
   pub video:       bool,
   pub speaking:    bool,
   pub me:          bool,
}

impl Member {
   /// `user` in `seat`, named `fallback` when the seat has no name.
   #[must_use]
   pub fn of(user: u64, seat: &Seat, me: u64, fallback: &str) -> Self {
      Self {
         id:          user,
         name:        seat.name.clone().unwrap_or_else(|| fallback.to_owned()),
         avatar:      seat.avatar.clone(),
         mute:        seat.self_mute || seat.server_mute,
         deaf:        seat.self_deaf || seat.server_deaf,
         server_mute: seat.server_mute || seat.server_deaf || seat.suppress,
         streaming:   seat.streaming,
         video:       seat.video,
         speaking:    false,
         me:          user == me,
      }
   }

   fn json(&self) -> String {
      format!(
         "{{\"id\":\"{}\",\"name\":{},\"avatar\":{},\"mute\":{},\"deaf\":{},\"serverMute\":{},\"streaming\":{},\"video\":{},\"speaking\":{},\"self\":{}}}",
         self.id,
         json_text(&self.name),
         opt_text(self.avatar.as_deref()),
         self.mute,
         self.deaf,
         self.server_mute,
         self.streaming,
         self.video,
         self.speaking,
         self.me,
      )
   }
}

/// Someone named: a viewer of this account's stream, or a person whose stream it watches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
   pub id:     u64,
   pub name:   String,
   pub avatar: Option<String>,
}

impl Person {
   fn json(&self) -> String {
      format!(
         "{{\"id\":\"{}\",\"name\":{},\"avatar\":{}}}",
         self.id,
         json_text(&self.name),
         opt_text(self.avatar.as_deref()),
      )
   }
}

/// What the plugin tells the helper: the call, this account's voice, and its presence.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
   pub version:   String,
   pub ready:     bool,
   pub me:        Option<u64>,
   pub in_call:   bool,
   pub guild_id:  u64,
   pub channel_id: u64,
   pub channel:   Option<String>,
   pub guild:     Option<String>,
   pub mute:      bool,
   pub deaf:      bool,
   pub streaming: bool,
   pub video:     bool,
   pub presence:  Option<String>,
   pub members:   Vec<Member>,
   /// Who watches this account's stream (from the gateway's stream events).
   pub viewers:   Vec<Person>,
   /// Whose streams this account watches in the call.
   pub watching:  Vec<Person>,
   /// Whether this Discord build sends the stream events at all.
   pub stream_events: bool,
   /// Actions that failed, with why.
   pub support:   Vec<(String, String)>,
}

impl Facts {
   #[must_use]
   pub fn json(&self) -> String {
      let members: Vec<String> = self.members.iter().map(Member::json).collect();
      let viewers: Vec<String> = self.viewers.iter().map(Person::json).collect();
      let watching: Vec<String> = self.watching.iter().map(Person::json).collect();
      let support: Vec<String> = self
         .support
         .iter()
         .map(|(action, why)| format!("{}:{}", json_text(action), json_text(why)))
         .collect();
      let id = |id: u64| if id == 0 { "null".to_owned() } else { format!("\"{id}\"") };
      format!(
         "{{\"version\":{},\"ready\":{},\"me\":{},\"inCall\":{},\"guildId\":{},\"channelId\":{},\"channel\":{},\"guild\":{},\"mute\":{},\"deaf\":{},\"streaming\":{},\"video\":{},\"presence\":{},\"members\":[{}],\"viewers\":[{}],\"watching\":[{}],\"streamEvents\":{},\"support\":{{{}}}}}",
         json_text(&self.version),
         self.ready,
         id(self.me.unwrap_or(0)),
         self.in_call,
         id(self.guild_id),
         id(self.channel_id),
         opt_text(self.channel.as_deref()),
         opt_text(self.guild.as_deref()),
         self.mute,
         self.deaf,
         self.streaming,
         self.video,
         opt_text(self.presence.as_deref()),
         members.join(","),
         viewers.join(","),
         watching.join(","),
         self.stream_events,
         support.join(","),
      )
   }
}

/// A whole number of milliseconds from a setting, kept between `low` and `high`.
#[must_use]
pub fn millis(value: f64, low: u32, high: u32) -> u32 {
   if !value.is_finite() {
      return low;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
   let whole = value.clamp(f64::from(low), f64::from(high)) as u32;
   whole
}

/// The helper's port from a setting, or the default when it isn't one.
#[must_use]
pub fn port(value: f64) -> u16 {
   if value.is_finite() && (1024.0..=65535.0).contains(&value) {
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "in range")]
      let port = value as u16;
      port
   } else {
      47836
   }
}

/// The longest pause between tries of a helper that is not running, unless `retry` is longer.
const RETRY_MAX_MS: u32 = 15_000;

/// The pause before the next try after `fails` failed ones in a row: `retry`, doubling.
pub fn retry_wait(retry: u32, fails: u32) -> u32 {
   retry.saturating_mul(1 << fails.min(5)).min(retry.max(RETRY_MAX_MS))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn retries_slow_down() {
      assert_eq!(retry_wait(3000, 0), 3000);
      assert_eq!(retry_wait(3000, 1), 6000);
      assert_eq!(retry_wait(3000, 2), 12_000);
      assert_eq!(retry_wait(3000, 900), 15_000);
      assert_eq!(retry_wait(60_000, 4), 60_000);
   }

   fn seat(channel: u64) -> Seat {
      Seat { guild: 5, channel, ..Seat::default() }
   }

   #[test]
   fn seats_move_and_keep_names() {
      let mut voice = Voice::default();
      voice.set(1, Some(Seat { name: Some("Ann".into()), ..seat(10) }));
      voice.set(1, Some(seat(11)));
      assert_eq!(voice.seat(1).unwrap().channel, 11);
      assert_eq!(voice.seat(1).unwrap().name.as_deref(), Some("Ann"));
      voice.set(1, None);
      assert!(voice.seat(1).is_none());
   }

   #[test]
   fn channel_lists_and_clears() {
      let mut voice = Voice::default();
      voice.set(3, Some(seat(10)));
      voice.set(1, Some(seat(10)));
      voice.set(2, Some(Seat { guild: 6, ..seat(20) }));
      let ids: Vec<u64> = voice.in_channel(10).iter().map(|(user, _)| *user).collect();
      assert_eq!(ids, [1, 3]);
      voice.clear_guild(5);
      assert!(voice.in_channel(10).is_empty());
      assert_eq!(voice.in_channel(20).len(), 1);
      voice.clear_channel(20);
      assert!(voice.in_channel(20).is_empty());
   }

   #[test]
   fn next_stream_goes_round_and_skips_me() {
      let mut voice = Voice::default();
      for user in [1, 2, 3, 4] {
         voice.set(user, Some(Seat { streaming: user != 3, ..seat(10) }));
      }
      assert_eq!(voice.next_stream(10, 1, None), Some(2));
      assert_eq!(voice.next_stream(10, 1, Some(2)), Some(4));
      assert_eq!(voice.next_stream(10, 1, Some(4)), Some(2));
      assert_eq!(voice.next_stream(11, 1, None), None);
   }

   #[test]
   fn names_and_avatars() {
      assert_eq!(display_name(Some(" "), Some("Bee"), Some("bee1")).as_deref(), Some("Bee"));
      assert_eq!(display_name(None, None, None), None);
      assert_eq!(
         avatar_url(7, 5, Some("abc"), Some("def")).as_deref(),
         Some("https://cdn.discordapp.com/guilds/5/users/7/avatars/abc.png?size=64")
      );
      assert_eq!(
         avatar_url(7, 0, Some("abc"), Some("a_def")).as_deref(),
         Some("https://cdn.discordapp.com/avatars/7/a_def.png?size=64")
      );
      assert_eq!(avatar_url(7, 5, None, Some("../x")), None);
   }

   #[test]
   fn keys() {
      assert_eq!(stream_key(0, 9, 7), "call:9:7");
      assert_eq!(stream_key(5, 9, 7), "guild:5:9:7");
      assert_eq!(cache_key(42), "00000000000000000042");
   }

   #[test]
   fn presence_prefers_all() {
      let sessions = vec![("abc".to_owned(), "idle".to_owned()), ("all".to_owned(), "dnd".to_owned())];
      assert_eq!(presence_of(&sessions).as_deref(), Some("dnd"));
      assert_eq!(presence_of(&sessions[..1]).as_deref(), Some("idle"));
      assert_eq!(presence_of(&[]), None);
   }

   #[test]
   fn mix_is_stable_and_spread() {
      assert_eq!(mix(&["a", "b"]), mix(&["a", "b"]));
      assert_ne!(mix(&["a", "b"]), mix(&["ab"]));
      assert_ne!(mix(&["a", "b"]), mix(&["a", "c"]));
      assert_eq!(mix(&[]).len(), 32);
   }

   #[test]
   fn json_text_escapes() {
      assert_eq!(json_text("a\"b\\c\nd\u{1}"), "\"a\\\"b\\\\c\\nd\\u0001\"");
   }

   #[test]
   fn facts_json() {
      let member = Member::of(
         7,
         &Seat { self_mute: true, suppress: true, name: Some("Q\"".into()), ..seat(10) },
         7,
         "?",
      );
      let facts = Facts {
         version: "0.1.0".into(),
         ready: true,
         me: Some(7),
         in_call: true,
         guild_id: 5,
         channel_id: 10,
         channel: Some("Room".into()),
         members: vec![member],
         support: vec![("mute".into(), "no".into())],
         ..Facts::default()
      };
      assert_eq!(
         facts.json(),
         "{\"version\":\"0.1.0\",\"ready\":true,\"me\":\"7\",\"inCall\":true,\"guildId\":\"5\",\"channelId\":\"10\",\"channel\":\"Room\",\"guild\":null,\"mute\":false,\"deaf\":false,\"streaming\":false,\"video\":false,\"presence\":null,\"members\":[{\"id\":\"7\",\"name\":\"Q\\\"\",\"avatar\":null,\"mute\":true,\"deaf\":false,\"serverMute\":true,\"streaming\":false,\"video\":false,\"speaking\":false,\"self\":true}],\"viewers\":[],\"watching\":[],\"streamEvents\":false,\"support\":{\"mute\":\"no\"}}"
      );
      let facts = Facts {
         viewers: vec![Person { id: 8, name: "Vi".into(), avatar: Some("https://x/a.png".into()) }],
         watching: vec![Person { id: 9, name: "Wa".into(), avatar: None }],
         stream_events: true,
         ..Facts::default()
      };
      assert!(facts.json().contains(
         "\"viewers\":[{\"id\":\"8\",\"name\":\"Vi\",\"avatar\":\"https://x/a.png\"}],\"watching\":[{\"id\":\"9\",\"name\":\"Wa\",\"avatar\":null}],\"streamEvents\":true"
      ));
   }

   #[test]
   fn private_build_only_for_halo_versions() {
      assert!(private_build("2026.12.10.1147-771cf46b-halo"));
      assert!(private_build("2026.12.10.0000-halo1"));
      assert!(!private_build("2026.12.10.1147-771cf46b9"));
      assert!(!private_build("2026.12.10.1147-771cf46b-pre.12"));
      assert!(!private_build("2026.12.10.1147-halon"));
      assert!(!private_build(""));
      assert!(safe_on_stock("toggle_self_mute"));
      assert!(!safe_on_stock("leave_voice"));
   }

   #[test]
   fn stream_keys_read_back() {
      assert_eq!(parse_stream_key("guild:5:9:7"), Some((5, 9, 7)));
      assert_eq!(parse_stream_key("call:9:7"), Some((0, 9, 7)));
      assert_eq!(parse_stream_key(&stream_key(5, 9, 7)), Some((5, 9, 7)));
      assert_eq!(parse_stream_key("guild:5:9"), None);
      assert_eq!(parse_stream_key("call:x:7"), None);
      assert_eq!(parse_stream_key(""), None);
   }

   #[test]
   fn streams_follow_viewers_and_watched() {
      let mut streams = Streams::default();
      // Own stream in a server channel, then a direct call stream watched.
      assert!(streams.set("guild:5:9:7", Some(vec![])));
      assert!(streams.set("guild:5:9:7", Some(vec![7, 3, 2, 3])));
      assert_eq!(streams.viewers(5, 9, 7), [3, 2]);
      // An update without viewer_ids keeps the list.
      assert!(streams.set("guild:5:9:7", None));
      assert_eq!(streams.viewers(5, 9, 7), [3, 2]);
      assert!(streams.set("guild:5:9:4", Some(vec![7])));
      assert!(streams.set("guild:5:9:1", None));
      assert!(streams.set("guild:5:8:6", Some(vec![7])));
      assert_eq!(streams.watched(9, 7), [1, 4]);
      assert_eq!(streams.watched(8, 7), [6]);
      assert!(!streams.set("nonsense", Some(vec![1])));
      assert!(streams.remove("guild:5:9:4"));
      assert!(!streams.remove("guild:5:9:4"));
      assert_eq!(streams.watched(9, 7), [1]);
      assert_eq!(streams.viewers(5, 8, 7), Vec::<u64>::new());
      assert!(streams.set("call:20:7", Some(vec![11])));
      assert_eq!(streams.viewers(0, 20, 7), [11]);
      streams.clear();
      assert!(streams.watched(9, 7).is_empty());
      assert!(streams.viewers(5, 9, 7).is_empty());
   }

   #[test]
   fn settings_numbers() {
      assert_eq!(millis(f64::NAN, 100, 200), 100);
      assert_eq!(millis(5000.0, 100, 200), 200);
      assert_eq!(millis(150.7, 100, 200), 150);
      assert_eq!(port(47836.0), 47836);
      assert_eq!(port(80.0), 47836);
      assert_eq!(port(f64::INFINITY), 47836);
   }
}
