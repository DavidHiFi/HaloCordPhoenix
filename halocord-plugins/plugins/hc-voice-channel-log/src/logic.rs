//! Voice channel log entries: what happened, how each one reads, and how the
//! log keeps them.

use std::collections::{
   HashMap,
   HashSet,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
   Join,
   Leave,
   Move,
   Soundboard,
   ServerMute,
   ServerDeafen,
   SelfVideo,
   SelfStream,
   Activity,
   ActivityStop,
}

const JOIN_SVG: &str = concat!(
   r##"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18"><path d="m0 "##,
   r##"8h14.2l-3.6-3.6 1.4-1.4 6 6-6 6-1.4-1.4 3.6-3.6h-14.2" fill="#23a55a"/></svg>"##,
);
const LEAVE_SVG: &str = concat!(
   r##"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18"><path d="m3.8 8 "##,
   r##"3.6-3.6-1.4-1.4-6 6 6 6 1.4-1.4-3.6-3.6h14.2v-2" fill="#f23f43"/></svg>"##,
);
const MOVE_SVG: &str = concat!(
   r##"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18"><path d="m0 "##,
   r##"8h14.2l-3.6-3.6 1.4-1.4 6 6-6 6-1.4-1.4 3.6-3.6h-14.2" fill="#f0b232"/></svg>"##,
);
const SOUND_SVG: &str = concat!(
   r##"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 24 "##,
   r##"24" fill="none"><path d="M12 3v18M8 7v10M4 10v4M16 7v10M20 10v4" "##,
   r##"stroke="#5865f2" stroke-width="2" stroke-linecap="round"/></svg>"##,
);
const MUTE_SVG: &str = concat!(
   r##"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 24 "##,
   r##"24"><path d="M12 1a4 4 0 0 0-4 4v7a4 4 0 0 0 8 0V5a4 4 0 0 0-4-4z" "##,
   r##"fill="#f23f43"/><path d="M19 10v2a7 7 0 0 1-14 0v-2" stroke="#f23f43" "##,
   r##"stroke-width="2" fill="none"/><line x1="12" y1="19" x2="12" y2="23" "##,
   r##"stroke="#f23f43" stroke-width="2"/><line x1="3" y1="3" x2="21" y2="21" "##,
   r##"stroke="#f23f43" stroke-width="2" stroke-linecap="round"/></svg>"##,
);
const DEAFEN_SVG: &str = concat!(
   r##"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 24 "##,
   r##"24"><path d="M3 14h3a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H3v-7zM21 14h-3a2 2 0 0 0-2 "##,
   r##"2v3a2 2 0 0 0 2 2h3v-7z" fill="#f23f43"/><path d="M3 14v-2a9 9 0 0 1 18 0v2" "##,
   r##"stroke="#f23f43" stroke-width="2" fill="none"/><line x1="3" y1="3" x2="21" "##,
   r##"y2="21" stroke="#f23f43" stroke-width="2" stroke-linecap="round"/></svg>"##,
);
const VIDEO_SVG: &str = concat!(
   r##"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 24 "##,
   r##"24"><rect x="2" y="6" width="14" height="12" rx="2" fill="#23a55a"/><path "##,
   r##"d="M17 9.5l5-3v11l-5-3v-5z" fill="#23a55a"/></svg>"##,
);
const STREAM_SVG: &str = concat!(
   r##"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 24 "##,
   r##"24"><rect x="2" y="3" width="20" height="14" rx="2" fill="#5865f2"/><path d="M8 "##,
   r##"21h8M12 17v4" stroke="#5865f2" stroke-width="2"/></svg>"##,
);
const ACTIVITY_SVG: &str = concat!(
   r##"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 24 "##,
   r##"24"><rect x="2.5" y="2.5" width="7" height="7" rx="1" transform="rotate(15 6 "##,
   r##"6)" fill="#5865f2"/><path d="M17 3l2.5 4.5h-5z" fill="#5865f2"/><path d="M7 "##,
   r##"14.2l.9-1.9.7.5 1.2-.8 1 .8.7-.5.9 1.9-.9 1.3.3 1.5-1.2-.6-1.2.6.3-1.5z" "##,
   r##"fill="#5865f2"/><path d="M18.5 14c.2-.7.8-.7 1 0l.4 1.1 1.1.4c.7.2.7.8 0 "##,
   r##"1l-1.1.4-.4 1.1c-.2.7-.8.7-1 0l-.4-1.1-1.1-.4c-.7-.2-.7-.8 0-1l1.1-.4z" "##,
   r##"fill="#5865f2"/></svg>"##,
);

impl Kind {
   pub const ALL: [Kind; 10] = [
      Kind::Join,
      Kind::Leave,
      Kind::Move,
      Kind::Soundboard,
      Kind::ServerMute,
      Kind::ServerDeafen,
      Kind::SelfVideo,
      Kind::SelfStream,
      Kind::Activity,
      Kind::ActivityStop,
   ];

   /// The `type` VoiceChannelLog stored.
   pub fn name(self) -> &'static str {
      match self {
         Kind::Join => "join",
         Kind::Leave => "leave",
         Kind::Move => "move",
         Kind::Soundboard => "soundboard",
         Kind::ServerMute => "server_mute",
         Kind::ServerDeafen => "server_deafen",
         Kind::SelfVideo => "self_video",
         Kind::SelfStream => "self_stream",
         Kind::Activity => "activity",
         Kind::ActivityStop => "activity_stop",
      }
   }

   pub fn from_name(name: &str) -> Option<Kind> {
      Kind::ALL.into_iter().find(|kind| kind.name() == name)
   }

   /// The original's icon, in its colour class's colour.
   pub fn svg(self) -> &'static str {
      match self {
         Kind::Join => JOIN_SVG,
         Kind::Leave => LEAVE_SVG,
         Kind::Move => MOVE_SVG,
         Kind::Soundboard => SOUND_SVG,
         Kind::ServerMute => MUTE_SVG,
         Kind::ServerDeafen => DEAFEN_SVG,
         Kind::SelfVideo => VIDEO_SVG,
         Kind::SelfStream => STREAM_SVG,
         Kind::Activity | Kind::ActivityStop => ACTIVITY_SVG,
      }
   }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Emoji {
   pub name:     String,
   pub id:       Option<u64>,
   pub animated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
   pub kind:     Kind,
   pub user:     u64,
   /// The name shown when it was logged, so the log still reads after a
   /// restart.
   pub name:     String,
   pub avatar:   Option<String>,
   pub channel:  u64,
   /// Milliseconds since the Unix epoch.
   pub at:       u64,
   pub old:      Option<u64>,
   pub new:      Option<u64>,
   pub sound:    Option<u64>,
   pub emoji:    Option<Emoji>,
   pub enabled:  bool,
   pub activity: Option<String>,
   pub app:      Option<u64>,
}

impl Entry {
   pub fn new(kind: Kind, user: u64, channel: u64, at: u64) -> Self {
      Self {
         kind,
         user,
         name: String::new(),
         avatar: None,
         channel,
         at,
         old: None,
         new: None,
         sound: None,
         emoji: None,
         enabled: false,
         activity: None,
         app: None,
      }
   }

   fn toggled(kind: Kind, user: u64, channel: u64, at: u64, enabled: bool) -> Self {
      Self {
         enabled,
         ..Self::new(kind, user, channel, at)
      }
   }

   /// The line VoiceChannelLog showed beside the name.
   pub fn description(&self) -> String {
      let on = |yes: &str, no: &str| if self.enabled { yes } else { no }.to_owned();
      let activity = || {
         self
            .activity
            .clone()
            .unwrap_or_else(|| "an activity".to_owned())
      };
      match self.kind {
         Kind::Join => "Joined the channel".to_owned(),
         Kind::Leave => "Left the channel".to_owned(),
         Kind::Move if self.new.is_some() && self.old == Some(self.channel) => {
            "Moved to another channel".to_owned()
         },
         Kind::Move => "Moved from another channel".to_owned(),
         Kind::Soundboard => "Played a soundboard sound".to_owned(),
         Kind::ServerMute => on("Server muted", "Server unmuted"),
         Kind::ServerDeafen => on("Server deafened", "Server undeafened"),
         Kind::SelfVideo => on("Turned on camera", "Turned off camera"),
         Kind::SelfStream => on("Started screensharing", "Stopped screensharing"),
         Kind::Activity => format!("Started {}", activity()),
         Kind::ActivityStop => format!("Stopped {}", activity()),
      }
   }
}

/// What the log keeps from a voice state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
   pub channel: u64,
   pub mute:    bool,
   pub deaf:    bool,
   pub video:   bool,
   pub stream:  bool,
}

/// Which kinds of change the settings log.
#[derive(Clone, Copy, Debug)]
pub struct Wants {
   pub join_leave:  bool,
   pub mute_deafen: bool,
   pub video:       bool,
   pub stream:      bool,
}

/// The entries for someone else's voice state going from `old` to `new`, as
/// VoiceChannelLog logged them: only for your own channel `mine`, and no joins
/// while `quiet` after you join.
pub fn changes(
   user: u64,
   at: u64,
   old: Option<Seen>,
   new: Option<Seen>,
   mine: Option<u64>,
   quiet: bool,
   wants: Wants,
) -> Vec<Entry> {
   let mut out = Vec::new();
   let is_mine = |channel: u64| mine == Some(channel);
   let from = old.map(|seen| seen.channel);
   let to = new.map(|seen| seen.channel);
   if from != to && wants.join_leave {
      match (from, to) {
         (None, Some(to)) if !quiet && is_mine(to) => {
            out.push(Entry::new(Kind::Join, user, to, at))
         },
         (Some(from), None) if is_mine(from) => out.push(Entry::new(Kind::Leave, user, from, at)),
         (Some(from), Some(to)) => {
            for channel in [from, to].into_iter().filter(|&channel| is_mine(channel)) {
               out.push(Entry {
                  old: Some(from),
                  new: Some(to),
                  ..Entry::new(Kind::Move, user, channel, at)
               });
            }
         },
         _ => {},
      }
   }
   let (Some(old), Some(new)) = (old, new) else {
      return out;
   };
   if !is_mine(old.channel) && !is_mine(new.channel) {
      return out;
   }
   let channel = new.channel;
   if wants.mute_deafen && old.mute != new.mute {
      out.push(Entry::toggled(
         Kind::ServerMute,
         user,
         channel,
         at,
         new.mute,
      ));
   }
   if wants.mute_deafen && old.deaf != new.deaf {
      out.push(Entry::toggled(
         Kind::ServerDeafen,
         user,
         channel,
         at,
         new.deaf,
      ));
   }
   if wants.video && old.video != new.video {
      out.push(Entry::toggled(
         Kind::SelfVideo,
         user,
         channel,
         at,
         new.video,
      ));
   }
   if wants.stream && old.stream != new.stream {
      out.push(Entry::toggled(
         Kind::SelfStream,
         user,
         channel,
         at,
         new.stream,
      ));
   }
   out
}

/// Who is in which embedded activity, so each start and stop is logged once.
#[derive(Default)]
pub struct Activities {
   seen: HashSet<(u64, u64)>,
}

impl Activities {
   /// Reads `app`'s participant list and returns who started and who stopped
   /// it.
   pub fn update(&mut self, app: u64, people: &[u64]) -> (Vec<u64>, Vec<u64>) {
      let mut started = Vec::new();
      for &user in people {
         if self.seen.insert((user, app)) {
            started.push(user);
         }
      }
      let mut stopped: Vec<u64> = self
         .seen
         .iter()
         .filter(|(user, seen_app)| *seen_app == app && !people.contains(user))
         .map(|(user, _)| *user)
         .collect();
      stopped.sort_unstable();
      for user in &stopped {
         self.seen.remove(&(*user, app));
      }
      (started, stopped)
   }

   pub fn clear(&mut self) {
      self.seen.clear();
   }
}

/// "1h 5m into the call" as VoiceChannelLog wrote it, or none outside a call.
pub fn elapsed(start: Option<u64>, at: u64) -> Option<String> {
   let start = start?;
   if at < start {
      return None;
   }
   let minutes = (at - start) / 60_000;
   let (hours, minutes) = (minutes / 60, minutes % 60);
   Some(if hours > 0 {
      format!("{hours}h {minutes}m into the call")
   } else if minutes > 0 {
      format!("{minutes}m into the call")
   } else {
      "start of call".to_owned()
   })
}

struct Civil {
   year:    i64,
   month:   u32,
   day:     u32,
   weekday: usize,
   hour:    u32,
   minute:  u32,
}

fn civil(ms: u64, offset: i32) -> Civil {
   let seconds = (ms / 1000) as i64 + i64::from(offset);
   let days = seconds.div_euclid(86_400);
   let rest = seconds.rem_euclid(86_400);
   // Howard Hinnant's days-to-civil.
   let z = days + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z.rem_euclid(146_097);
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
   let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
   let year = yoe + era * 400 + i64::from(month <= 2);
   Civil {
      year,
      month,
      day,
      weekday: (days + 4).rem_euclid(7) as usize,
      hour: (rest / 3600) as u32,
      minute: (rest % 3600 / 60) as u32,
   }
}

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
   "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The day as JavaScript's `toDateString` writes it, like "Fri Dec 11 2026".
pub fn date_label(ms: u64, offset: i32) -> String {
   let day = civil(ms, offset);
   format!(
      "{} {} {:02} {}",
      WEEKDAYS[day.weekday],
      MONTHS[day.month as usize - 1],
      day.day,
      day.year
   )
}

/// The time of day, "6:05 PM" or "18:05".
pub fn clock(ms: u64, offset: i32, h24: bool) -> String {
   let time = civil(ms, offset);
   if h24 {
      return format!("{:02}:{:02}", time.hour, time.minute);
   }
   let half = if time.hour < 12 { "AM" } else { "PM" };
   let hour = match time.hour % 12 {
      0 => 12,
      hour => hour,
   };
   format!("{hour}:{:02} {half}", time.minute)
}

/// A shortcut written like "Ctrl+Shift+L": its key, then Ctrl, Shift and Alt.
pub fn shortcut(text: &str) -> Option<(String, bool, bool, bool)> {
   let (mut ctrl, mut shift, mut alt, mut key) = (false, false, false, None);
   for part in text
      .split('+')
      .map(str::trim)
      .filter(|part| !part.is_empty())
   {
      match part.to_ascii_lowercase().as_str() {
         "ctrl" | "control" => ctrl = true,
         "shift" => shift = true,
         "alt" => alt = true,
         _ if key.is_none() => key = Some(part.to_owned()),
         _ => return None,
      }
   }
   let key = key?;
   (ctrl || alt).then_some((key, ctrl, shift, alt))
}

/// Every channel's log, oldest entry first.
#[derive(Default)]
pub struct Logs {
   pub channels: HashMap<u64, Vec<Entry>>,
}

impl Logs {
   pub fn get(&self, channel: u64) -> &[Entry] {
      self
         .channels
         .get(&channel)
         .map(Vec::as_slice)
         .unwrap_or_default()
   }

   pub fn add(&mut self, entry: Entry, per_channel: usize, channels: usize) {
      self.channels.entry(entry.channel).or_default().push(entry);
      self.trim(per_channel, channels);
   }

   pub fn clear(&mut self, channel: u64) {
      self.channels.remove(&channel);
   }

   /// Keeps the newest `per_channel` entries of each log and the `channels`
   /// logs used last.
   pub fn trim(&mut self, per_channel: usize, channels: usize) {
      for entries in self.channels.values_mut() {
         let over = entries.len().saturating_sub(per_channel);
         entries.drain(..over);
      }
      self.channels.retain(|_, entries| !entries.is_empty());
      if self.channels.len() > channels {
         let mut by_age: Vec<(u64, u64)> = self
            .channels
            .iter()
            .map(|(channel, entries)| (entries.last().map_or(0, |entry| entry.at), *channel))
            .collect();
         by_age.sort_unstable();
         for (_, channel) in &by_age[..by_age.len() - channels] {
            self.channels.remove(channel);
         }
      }
   }

   /// `{"channel":[entry, ...]}` with VoiceChannelLog's field names.
   pub fn to_json(&self) -> String {
      let mut channels: Vec<&u64> = self.channels.keys().collect();
      channels.sort_unstable();
      let logs: Vec<String> = channels
         .into_iter()
         .map(|channel| {
            let entries: Vec<String> = self.channels[channel].iter().map(entry_json).collect();
            format!("\"{channel}\":[{}]", entries.join(","))
         })
         .collect();
      format!("{{{}}}", logs.join(","))
   }
}

fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

fn entry_json(entry: &Entry) -> String {
   let mut fields = vec![
      format!("\"type\":{}", quote(entry.kind.name())),
      format!("\"userId\":\"{}\"", entry.user),
      format!("\"name\":{}", quote(&entry.name)),
      format!("\"channelId\":\"{}\"", entry.channel),
      format!("\"timestamp\":{}", entry.at),
   ];
   let mut id = |key: &str, value: Option<u64>| {
      if let Some(value) = value {
         fields.push(format!("\"{key}\":\"{value}\""));
      }
   };
   id("oldChannelId", entry.old);
   id("newChannelId", entry.new);
   id("soundId", entry.sound);
   id("applicationId", entry.app);
   if let Some(avatar) = &entry.avatar {
      fields.push(format!("\"avatar\":{}", quote(avatar)));
   }
   if let Some(emoji) = &entry.emoji {
      let id = emoji.id.map_or("null".to_owned(), |id| format!("\"{id}\""));
      fields.push(format!(
         "\"emoji\":{{\"name\":{},\"id\":{id},\"animated\":{}}}",
         quote(&emoji.name),
         emoji.animated
      ));
   }
   if matches!(
      entry.kind,
      Kind::ServerMute | Kind::ServerDeafen | Kind::SelfVideo | Kind::SelfStream
   ) {
      fields.push(format!("\"enabled\":{}", entry.enabled));
   }
   if let Some(activity) = &entry.activity {
      fields.push(format!("\"activityName\":{}", quote(activity)));
   }
   format!("{{{}}}", fields.join(","))
}

/// A volume from 0 to 1 as the percentage the sound call takes.
#[must_use]
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
pub fn percent(volume: f64) -> u8 {
   if volume.is_nan() { 50 } else { (volume.clamp(0.0, 1.0) * 100.0).round() as u8 }
}

#[cfg(test)]
mod tests {
   use super::*;

   const ALL: Wants = Wants {
      join_leave:  true,
      mute_deafen: true,
      video:       true,
      stream:      true,
   };

   fn seen(channel: u64) -> Seen {
      Seen {
         channel,
         mute: false,
         deaf: false,
         video: false,
         stream: false,
      }
   }

   #[test]
   fn logs_only_your_channel() {
      let join = changes(7, 1, None, Some(seen(10)), Some(10), false, ALL);
      assert_eq!(join.len(), 1);
      assert_eq!(join[0].description(), "Joined the channel");
      assert!(changes(7, 1, None, Some(seen(11)), Some(10), false, ALL).is_empty());
      assert!(changes(7, 1, None, Some(seen(10)), Some(10), true, ALL).is_empty());
      let left = changes(7, 1, Some(seen(10)), None, Some(10), false, ALL);
      assert_eq!(left[0].kind, Kind::Leave);
      let away = changes(7, 1, Some(seen(10)), Some(seen(11)), Some(10), false, ALL);
      assert_eq!(away[0].description(), "Moved to another channel");
      assert_eq!(away[0].channel, 10);
      let here = changes(7, 1, Some(seen(11)), Some(seen(10)), Some(10), false, ALL);
      assert_eq!(here[0].description(), "Moved from another channel");
   }

   #[test]
   fn logs_toggles() {
      let on = Seen {
         mute: true,
         video: true,
         ..seen(10)
      };
      let logged = changes(7, 1, Some(seen(10)), Some(on), Some(10), false, ALL);
      let lines: Vec<String> = logged.iter().map(Entry::description).collect();
      assert_eq!(lines, ["Server muted", "Turned on camera"]);
      let quiet = Wants {
         video: false,
         ..ALL
      };
      assert_eq!(
         changes(7, 1, Some(seen(10)), Some(on), Some(10), false, quiet).len(),
         1
      );
      assert!(
         changes(
            7,
            1,
            Some(seen(11)),
            Some(Seen {
               mute: true,
               ..seen(11)
            }),
            Some(10),
            false,
            ALL
         )
         .is_empty()
      );
   }

   #[test]
   fn activities_start_and_stop_once() {
      let mut activities = Activities::default();
      assert_eq!(activities.update(5, &[1, 2]), (vec![1, 2], vec![]));
      assert_eq!(activities.update(5, &[1, 2]), (vec![], vec![]));
      assert_eq!(activities.update(5, &[2]), (vec![], vec![1]));
      assert_eq!(activities.update(6, &[3]), (vec![3], vec![]));
      assert_eq!(activities.update(5, &[]), (vec![], vec![2]));
   }

   #[test]
   fn reads_times_like_the_original() {
      assert_eq!(elapsed(None, 5), None);
      assert_eq!(elapsed(Some(0), 59_999).as_deref(), Some("start of call"));
      assert_eq!(
         elapsed(Some(0), 5 * 60_000).as_deref(),
         Some("5m into the call")
      );
      assert_eq!(
         elapsed(Some(0), 65 * 60_000).as_deref(),
         Some("1h 5m into the call")
      );
      // 2026-12-11 06:05 UTC, a Friday.
      let at = 1_796_969_100_000;
      assert_eq!(date_label(at, 0), "Fri Dec 11 2026");
      assert_eq!(clock(at, 0, false), "6:05 AM");
      assert_eq!(clock(at, 36_000, true), "16:05");
      assert_eq!(clock(at, 36_000 * 2, false), "2:05 AM");
      assert_eq!(date_label(at, 36_000 * 2), "Sat Dec 12 2026");
      assert_eq!(date_label(0, 0), "Thu Jan 01 1970");
   }

   #[test]
   fn parses_shortcuts() {
      assert_eq!(
         shortcut("Ctrl+Shift+L"),
         Some(("L".to_owned(), true, true, false))
      );
      assert_eq!(
         shortcut("alt + 9"),
         Some(("9".to_owned(), false, false, true))
      );
      assert_eq!(shortcut("Shift+L"), None);
      assert_eq!(shortcut(""), None);
      assert_eq!(shortcut("Ctrl+A+B"), None);
   }

   #[test]
   fn caps_and_saves() {
      let mut logs = Logs::default();
      for at in 0..5 {
         logs.add(Entry::new(Kind::Join, 1, 10, at), 3, 2);
      }
      assert_eq!(logs.get(10).len(), 3);
      assert_eq!(logs.get(10)[0].at, 2);
      logs.add(Entry::new(Kind::Join, 1, 11, 9), 3, 2);
      logs.add(Entry::new(Kind::Join, 1, 12, 10), 3, 2);
      assert!(logs.get(10).is_empty());
      assert_eq!(logs.channels.len(), 2);
      logs.clear(11);
      let mut entry = Entry::new(Kind::Soundboard, 1, 12, 11);
      entry.name = "A \"b\"".to_owned();
      entry.sound = Some(4);
      entry.emoji = Some(Emoji {
         name:     "x".to_owned(),
         id:       None,
         animated: false,
      });
      logs.channels.get_mut(&12).unwrap().clear();
      logs.channels.get_mut(&12).unwrap().push(entry);
      assert_eq!(
         logs.to_json(),
         concat!(
            r#"{"12":[{"type":"soundboard","userId":"1","name":"A \"b\"","channelId":"12","#,
            r#""timestamp":11,"soundId":"4","emoji":{"name":"x","id":null,"animated":false}}]}"#,
         )
      );
   }

   #[test]
   fn volume_becomes_a_percentage() {
      assert_eq!(percent(0.5), 50);
      assert_eq!(percent(-1.0), 0);
      assert_eq!(percent(3.0), 100);
      assert_eq!(percent(f64::NAN), 50);
   }
}
