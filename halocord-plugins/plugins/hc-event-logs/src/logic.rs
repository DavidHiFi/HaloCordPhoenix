//! The event log: what each entry holds, the viewer's filters and search, the
//! saved form and the text export. Plain std so it tests without Sunbird.

use std::{
   collections::VecDeque,
   fmt::Write as _,
};

/// Rows the viewer shows per page, like EventLogs.
pub const PAGE: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
   Ping,
   Edit,
   Delete,
   VoiceJoin,
   VoiceLeave,
   VoiceMove,
   VoiceMute,
   VoiceDeaf,
   VoiceStream,
   VoiceCamera,
   VoiceModMute,
   FriendAdd,
   FriendRemove,
   FriendRequest,
   RequestCancel,
   Block,
   Unblock,
   MemberJoin,
   MemberLeave,
   Ban,
   Unban,
   Timeout,
}

/// Every kind, in the order the saved names are read back.
pub const KINDS: [Kind; 22] = [
   Kind::Ping,
   Kind::Edit,
   Kind::Delete,
   Kind::VoiceJoin,
   Kind::VoiceLeave,
   Kind::VoiceMove,
   Kind::VoiceMute,
   Kind::VoiceDeaf,
   Kind::VoiceStream,
   Kind::VoiceCamera,
   Kind::VoiceModMute,
   Kind::FriendAdd,
   Kind::FriendRemove,
   Kind::FriendRequest,
   Kind::RequestCancel,
   Kind::Block,
   Kind::Unblock,
   Kind::MemberJoin,
   Kind::MemberLeave,
   Kind::Ban,
   Kind::Unban,
   Kind::Timeout,
];

impl Kind {
   /// The saved name, EventLogs' own where it had one.
   pub const fn name(self) -> &'static str {
      match self {
         Self::Ping => "ping",
         Self::Edit => "message_edit",
         Self::Delete => "message_delete",
         Self::VoiceJoin => "voice_join",
         Self::VoiceLeave => "voice_leave",
         Self::VoiceMove => "voice_move",
         Self::VoiceMute => "voice_mute",
         Self::VoiceDeaf => "voice_deaf",
         Self::VoiceStream => "voice_stream",
         Self::VoiceCamera => "voice_camera",
         Self::VoiceModMute => "voice_mute_mod",
         Self::FriendAdd => "friend_add",
         Self::FriendRemove => "friend_remove",
         Self::FriendRequest => "friend_request",
         Self::RequestCancel => "friend_request_cancel",
         Self::Block => "block",
         Self::Unblock => "unblock",
         Self::MemberJoin => "guild_member_add",
         Self::MemberLeave => "guild_member_remove",
         Self::Ban => "guild_ban",
         Self::Unban => "guild_unban",
         Self::Timeout => "guild_timeout",
      }
   }

   pub fn from_name(name: &str) -> Option<Self> {
      KINDS.into_iter().find(|kind| kind.name() == name)
   }

   /// The short label a row and the text export show.
   pub const fn label(self) -> &'static str {
      match self {
         Self::Ping => "Ping",
         Self::Edit => "Edited",
         Self::Delete => "Deleted",
         Self::VoiceJoin => "Joined voice",
         Self::VoiceLeave => "Left voice",
         Self::VoiceMove => "Moved",
         Self::VoiceMute => "Mic",
         Self::VoiceDeaf => "Headphones",
         Self::VoiceStream => "Stream",
         Self::VoiceCamera => "Camera",
         Self::VoiceModMute => "Server mute",
         Self::FriendAdd => "Friend added",
         Self::FriendRemove => "Friend removed",
         Self::FriendRequest => "Friend request",
         Self::RequestCancel => "Request cancelled",
         Self::Block => "Blocked",
         Self::Unblock => "Unblocked",
         Self::MemberJoin => "Joined server",
         Self::MemberLeave => "Left server",
         Self::Ban => "Banned",
         Self::Unban => "Unbanned",
         Self::Timeout => "Timed out",
      }
   }

   pub const fn voice(self) -> bool {
      matches!(
         self,
         Self::VoiceJoin
            | Self::VoiceLeave
            | Self::VoiceMove
            | Self::VoiceMute
            | Self::VoiceDeaf
            | Self::VoiceStream
            | Self::VoiceCamera
            | Self::VoiceModMute
      )
   }

   pub const fn friends(self) -> bool {
      matches!(
         self,
         Self::FriendAdd
            | Self::FriendRemove
            | Self::FriendRequest
            | Self::RequestCancel
            | Self::Block
            | Self::Unblock
      )
   }

   pub const fn server(self) -> bool {
      matches!(
         self,
         Self::MemberJoin | Self::MemberLeave | Self::Ban | Self::Unban | Self::Timeout
      )
   }

   /// Kinds that count toward the button's unread number, as in EventLogs.
   pub const fn notifies(self) -> bool {
      matches!(self, Self::Ping) || self.friends()
   }
}

/// The viewer's filter tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
   All,
   Deleted,
   Edited,
   Voice,
   MyVoice,
   Friends,
   Servers,
   Ping,
}

pub const FILTERS: [Filter; 8] = [
   Filter::All,
   Filter::Deleted,
   Filter::Edited,
   Filter::Voice,
   Filter::MyVoice,
   Filter::Friends,
   Filter::Servers,
   Filter::Ping,
];

impl Filter {
   pub const fn value(self) -> &'static str {
      match self {
         Self::All => "all",
         Self::Deleted => "delete",
         Self::Edited => "edit",
         Self::Voice => "voice",
         Self::MyVoice => "myvoice",
         Self::Friends => "friends",
         Self::Servers => "guild",
         Self::Ping => "ping",
      }
   }

   pub const fn label(self) -> &'static str {
      match self {
         Self::All => "All",
         Self::Deleted => "Deleted",
         Self::Edited => "Edited",
         Self::Voice => "Voice",
         Self::MyVoice => "My voice",
         Self::Friends => "Friends",
         Self::Servers => "Servers",
         Self::Ping => "Pings",
      }
   }

   pub fn from_value(value: &str) -> Option<Self> {
      FILTERS.into_iter().find(|filter| filter.value() == value)
   }

   pub fn matches(self, entry: &Entry) -> bool {
      match self {
         Self::All => true,
         Self::Deleted => entry.kind == Kind::Delete,
         Self::Edited => entry.kind == Kind::Edit,
         Self::Voice => entry.kind.voice(),
         Self::MyVoice => entry.mine,
         Self::Friends => entry.kind.friends(),
         Self::Servers => entry.kind.server(),
         Self::Ping => entry.kind == Kind::Ping,
      }
   }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
   pub kind:    Kind,
   /// Unix milliseconds.
   pub at:      u64,
   pub user:    u64,
   pub name:    String,
   pub channel: Option<u64>,
   pub room:    String,
   pub guild:   Option<u64>,
   pub server:  String,
   pub message: Option<u64>,
   /// What happened, in words: a ping's text, "Mic muted", "General → Music".
   pub text:    String,
   /// In the voice channel you were in, or your own voice change.
   pub mine:    bool,
   pub unread:  bool,
}

impl Entry {
   pub fn new(kind: Kind, at: u64, user: u64) -> Self {
      Self {
         kind,
         at,
         user,
         name: String::new(),
         channel: None,
         room: String::new(),
         guild: None,
         server: String::new(),
         message: None,
         text: String::new(),
         mine: false,
         unread: kind.notifies(),
      }
   }

   /// Search over the text, the name, the channel and the ids, case ignored.
   pub fn found(&self, query: &str) -> bool {
      let query = query.trim();
      if query.is_empty() {
         return true;
      }
      let lower = query.to_lowercase();
      let has = |field: &str| field.to_lowercase().contains(&lower);
      has(&self.text)
         || has(&self.name)
         || has(&self.room)
         || has(&self.server)
         || self.user.to_string().contains(query)
         || self
            .message
            .is_some_and(|message| message.to_string().contains(query))
   }

   /// One line of the text export, in EventLogs' layout.
   pub fn line(&self, offset: i32) -> String {
      let mut line = format!("[{} {}] [{}] ", date(self.at, offset), clock(self.at, offset, true), self.kind.label());
      line.push_str(if self.name.is_empty() { "Unknown" } else { &self.name });
      if self.user != 0 {
         let _ = write!(line, " ({})", self.user);
      }
      if !self.room.is_empty() {
         let _ = write!(line, " #{}", self.room);
      }
      if !self.server.is_empty() {
         let _ = write!(line, " [{}]", self.server);
      }
      if let Some(message) = self.message {
         let _ = write!(line, " [ID:{message}]");
      }
      let _ = write!(line, ": {}", self.text.replace('\n', " "));
      line
   }
}

/// The log, oldest first, capped at the size the settings allow.
#[derive(Default)]
pub struct Log {
   pub entries: VecDeque<Entry>,
}

impl Log {
   /// Adds `entry`, dropping the oldest past `max`. 0 keeps everything.
   pub fn push(&mut self, entry: Entry, max: usize) {
      self.entries.push_back(entry);
      self.trim(max);
   }

   pub fn trim(&mut self, max: usize) {
      if max == 0 {
         return;
      }
      while self.entries.len() > max {
         self.entries.pop_front();
      }
   }

   /// The entries the viewer shows, newest first.
   pub fn view(&self, filter: Filter, guild: Option<u64>, query: &str) -> Vec<&Entry> {
      self
         .entries
         .iter()
         .rev()
         .filter(|entry| shown(entry, filter, guild, query))
         .collect()
   }

   /// Clears what the viewer shows, as EventLogs' Clear did.
   pub fn clear(&mut self, filter: Filter, guild: Option<u64>) -> usize {
      let before = self.entries.len();
      self
         .entries
         .retain(|entry| !shown(entry, filter, guild, ""));
      before - self.entries.len()
   }

   pub fn unread(&self) -> usize {
      self.entries.iter().filter(|entry| entry.unread).count()
   }

   /// Marks as read what the viewer shows. True when something changed.
   pub fn read(&mut self, filter: Filter, guild: Option<u64>) -> bool {
      let mut changed = false;
      for entry in &mut self.entries {
         if entry.unread && shown(entry, filter, guild, "") {
            entry.unread = false;
            changed = true;
         }
      }
      changed
   }

   /// Marks a channel's pings read once you open it.
   pub fn read_channel(&mut self, channel: u64) -> bool {
      let mut changed = false;
      for entry in &mut self.entries {
         if entry.unread && entry.channel == Some(channel) {
            entry.unread = false;
            changed = true;
         }
      }
      changed
   }

   /// The servers the log holds, for the server picker, by name.
   pub fn servers(&self) -> Vec<(u64, String)> {
      let mut out: Vec<(u64, String)> = Vec::new();
      for entry in &self.entries {
         if let Some(guild) = entry.guild {
            match out.iter_mut().find(|(id, _)| *id == guild) {
               Some(seen) if seen.1.is_empty() => seen.1.clone_from(&entry.server),
               Some(_) => {},
               None => out.push((guild, entry.server.clone())),
            }
         }
      }
      out.sort_by_key(|(id, name)| (name.to_lowercase(), *id));
      out
   }

   pub fn to_json(&self) -> String {
      let mut out = String::from("[");
      for (index, entry) in self.entries.iter().enumerate() {
         if index > 0 {
            out.push(',');
         }
         let _ = write!(
            out,
            "{{\"type\":{},\"at\":{},\"user\":\"{}\",\"name\":{},\"text\":{},\"mine\":{},\"unread\":{}",
            quote(entry.kind.name()),
            entry.at,
            entry.user,
            quote(&entry.name),
            quote(&entry.text),
            entry.mine,
            entry.unread
         );
         for (key, value) in [
            ("channel", entry.channel),
            ("guild", entry.guild),
            ("message", entry.message),
         ] {
            if let Some(value) = value {
               let _ = write!(out, ",\"{key}\":\"{value}\"");
            }
         }
         for (key, value) in [("room", &entry.room), ("server", &entry.server)] {
            if !value.is_empty() {
               let _ = write!(out, ",\"{key}\":{}", quote(value));
            }
         }
         out.push('}');
      }
      out.push(']');
      out
   }
}

fn shown(entry: &Entry, filter: Filter, guild: Option<u64>, query: &str) -> bool {
   filter.matches(entry) && guild.is_none_or(|guild| entry.guild == Some(guild)) && entry.found(query)
}

/// Pages for `count` rows, at least one.
pub fn pages(count: usize) -> usize {
   count.div_ceil(PAGE).max(1)
}

/// A JSON string.
pub fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         ch if u32::from(ch) < 0x20 => {
            let _ = write!(out, "\\u{:04x}", u32::from(ch));
         },
         ch => out.push(ch),
      }
   }
   out.push('"');
   out
}

/// Cuts `text` to `max` characters with an ellipsis.
pub fn short(text: &str, max: usize) -> String {
   let text = text.trim();
   if text.chars().count() <= max {
      return text.to_owned();
   }
   let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
   out.push('…');
   out
}

struct Civil {
   year:   i64,
   month:  u32,
   day:    u32,
   hour:   u32,
   minute: u32,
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
   Civil {
      year: yoe + era * 400 + i64::from(month <= 2),
      month,
      day,
      hour: (rest / 3600) as u32,
      minute: (rest % 3600 / 60) as u32,
   }
}

/// "2026-12-18".
pub fn date(ms: u64, offset: i32) -> String {
   let day = civil(ms, offset);
   format!("{}-{:02}-{:02}", day.year, day.month, day.day)
}

/// "6:05 PM" or "18:05".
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

#[cfg(test)]
mod tests {
   use super::*;

   fn entry(kind: Kind, user: u64, guild: Option<u64>) -> Entry {
      Entry {
         guild,
         name: format!("user{user}"),
         ..Entry::new(kind, 1_766_000_000_000, user)
      }
   }

   #[test]
   fn caps_and_keeps_newest() {
      let mut log = Log::default();
      for user in 1..=5 {
         log.push(entry(Kind::VoiceJoin, user, None), 3);
      }
      let users: Vec<u64> = log.entries.iter().map(|entry| entry.user).collect();
      assert_eq!(users, [3, 4, 5]);
      log.push(entry(Kind::VoiceJoin, 6, None), 0);
      assert_eq!(log.entries.len(), 4);
   }

   #[test]
   fn filters_servers_and_search() {
      let mut log = Log::default();
      log.push(entry(Kind::Ping, 1, Some(10)), 0);
      log.push(entry(Kind::Delete, 2, Some(20)), 0);
      log.push(entry(Kind::FriendAdd, 3, None), 0);
      log.push(Entry { mine: true, ..entry(Kind::VoiceMute, 4, Some(10)) }, 0);
      assert_eq!(log.view(Filter::All, None, "").len(), 4);
      assert_eq!(log.view(Filter::All, Some(10), "").len(), 2);
      assert_eq!(log.view(Filter::Friends, None, "").len(), 1);
      assert_eq!(log.view(Filter::MyVoice, None, "").len(), 1);
      assert_eq!(log.view(Filter::All, None, "USER2")[0].user, 2);
      assert_eq!(log.view(Filter::All, None, "")[0].user, 4, "newest first");
      assert_eq!(log.clear(Filter::All, Some(10)), 2);
      assert_eq!(log.entries.len(), 2);
   }

   #[test]
   fn unread_counts_pings_and_friends() {
      let mut log = Log::default();
      log.push(Entry { channel: Some(7), ..entry(Kind::Ping, 1, Some(10)) }, 0);
      log.push(entry(Kind::FriendRequest, 2, None), 0);
      log.push(entry(Kind::VoiceJoin, 3, None), 0);
      assert_eq!(log.unread(), 2);
      assert!(log.read_channel(7));
      assert_eq!(log.unread(), 1);
      assert!(log.read(Filter::Friends, None));
      assert_eq!(log.unread(), 0);
      assert!(!log.read(Filter::All, None));
   }

   #[test]
   fn saved_json_and_names() {
      let mut log = Log::default();
      log.push(
         Entry {
            text: "say \"hi\"\n".to_owned(),
            room: "general".to_owned(),
            message: Some(99),
            ..entry(Kind::Ping, 1, Some(10))
         },
         0,
      );
      let json = log.to_json();
      assert!(json.starts_with("[{\"type\":\"ping\""));
      assert!(json.contains("\"text\":\"say \\\"hi\\\"\\n\""));
      assert!(json.contains("\"message\":\"99\""));
      assert!(json.contains("\"room\":\"general\""));
      assert!(!json.contains("\"server\""));
      for kind in KINDS {
         assert_eq!(Kind::from_name(kind.name()), Some(kind));
      }
      for filter in FILTERS {
         assert_eq!(Filter::from_value(filter.value()), Some(filter));
      }
   }

   #[test]
   fn text_line_and_time() {
      let line = Entry {
         room: "general".to_owned(),
         server: "Home".to_owned(),
         text: "hi\nthere".to_owned(),
         ..entry(Kind::Ping, 5, Some(1))
      }
      .line(0);
      assert_eq!(line, "[2025-12-17 19:33] [Ping] user5 (5) #general [Home]: hi there");
      assert_eq!(clock(0, 0, false), "12:00 AM");
      assert_eq!(pages(0), 1);
      assert_eq!(pages(41), 2);
      assert_eq!(short("abcdef", 4), "abc…");
   }
}
