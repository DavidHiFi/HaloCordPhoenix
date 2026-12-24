//! Comparing two pictures of a server's structure, kept free of the host so it tests alone.

use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
   Server,
   Channel,
   Role,
   Emoji,
   Sticker,
}

impl Kind {
   pub const ALL: [Self; 5] = [Self::Server, Self::Channel, Self::Role, Self::Emoji, Self::Sticker];

   pub fn code(self) -> &'static str {
      match self {
         Self::Server => "server",
         Self::Channel => "channel",
         Self::Role => "role",
         Self::Emoji => "emoji",
         Self::Sticker => "sticker",
      }
   }

   pub fn from_code(code: &str) -> Option<Self> {
      Self::ALL.into_iter().find(|kind| kind.code() == code)
   }

   fn word(self) -> &'static str {
      match self {
         Self::Server => "Server setting",
         Self::Channel => "Channel",
         Self::Role => "Role",
         Self::Emoji => "Emoji",
         Self::Sticker => "Sticker",
      }
   }
}

/// One thing in a server, with the fields worth watching as text.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Item {
   pub kind:   Kind,
   pub id:     String,
   pub name:   String,
   pub fields: BTreeMap<String, String>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Severity {
   Info,
   Warn,
   Danger,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Change {
   pub severity: Severity,
   pub line:     String,
}

/// Permission bits with plain names, for showing what a role or overwrite gained or lost.
const PERMISSIONS: [(u32, &str); 41] = [
   (0, "Create Invite"),
   (1, "Kick Members"),
   (2, "Ban Members"),
   (3, "Administrator"),
   (4, "Manage Channels"),
   (5, "Manage Server"),
   (6, "Add Reactions"),
   (7, "View Audit Log"),
   (8, "Priority Speaker"),
   (9, "Video"),
   (10, "View Channels"),
   (11, "Send Messages"),
   (12, "Send TTS Messages"),
   (13, "Manage Messages"),
   (14, "Embed Links"),
   (15, "Attach Files"),
   (16, "Read Message History"),
   (17, "Mention Everyone"),
   (18, "Use External Emojis"),
   (19, "View Server Insights"),
   (20, "Connect"),
   (21, "Speak"),
   (22, "Mute Members"),
   (23, "Deafen Members"),
   (24, "Move Members"),
   (25, "Use Voice Activity"),
   (26, "Change Nickname"),
   (27, "Manage Nicknames"),
   (28, "Manage Roles"),
   (29, "Manage Webhooks"),
   (30, "Manage Expressions"),
   (31, "Use Application Commands"),
   (32, "Request to Speak"),
   (33, "Manage Events"),
   (34, "Manage Threads"),
   (35, "Create Public Threads"),
   (36, "Create Private Threads"),
   (37, "Use External Stickers"),
   (38, "Send Messages in Threads"),
   (40, "Moderate Members"),
   (46, "Send Voice Messages"),
];

/// Fields whose change is a warning on its own, beyond any permission change.
const WARN_FIELDS: [&str; 8] = [
   "name",
   "owner_id",
   "verification_level",
   "explicit_content_filter",
   "mfa_level",
   "vanity_url_code",
   "nsfw",
   "parent_id",
];

fn names(bits: u64) -> Vec<&'static str> {
   PERMISSIONS
      .iter()
      .filter(|(bit, _)| bits & (1_u64 << bit) != 0)
      .map(|(_, name)| *name)
      .collect()
}

/// What a permission number gained and lost, as "+Name" and "-Name" in bit order.
pub fn permission_change(from: &str, to: &str) -> Option<String> {
   let (from, to) = (from.parse::<u64>().ok()?, to.parse::<u64>().ok()?);
   let mut parts = Vec::new();
   parts.extend(names(to & !from).into_iter().map(|name| format!("+{name}")));
   parts.extend(names(from & !to).into_iter().map(|name| format!("-{name}")));
   let unnamed = (from ^ to) & !PERMISSIONS.iter().fold(0, |all, (bit, _)| all | (1 << bit));
   if unnamed != 0 {
      parts.push("other bits".to_owned());
   }
   (!parts.is_empty()).then(|| parts.join(", "))
}

fn dangerous(bits: &str) -> bool {
   const RISKY: [u32; 6] = [1, 2, 3, 4, 5, 28];
   bits.parse::<u64>().is_ok_and(|bits| RISKY.iter().any(|bit| bits & (1 << bit) != 0))
}

fn short(value: &str, max: usize) -> String {
   let value = if value.is_empty() { "nothing" } else { value };
   if value.chars().count() <= max {
      return value.to_owned();
   }
   let cut: String = value.chars().take(max.saturating_sub(1)).collect();
   format!("{cut}…")
}

/// One field's change as text, naming permission gains and losses where it can.
fn field_line(key: &str, from: &str, to: &str) -> String {
   let is_bits = key == "permissions" || key.starts_with("overwrite ");
   if is_bits && let Some(diff) = bits_line(from, to) {
      return format!("{key}: {diff}");
   }
   format!("{key} {} to {}", short(from, 60), short(to, 60))
}

/// Overwrites are stored as "allow/deny", so a change names both halves.
fn bits_line(from: &str, to: &str) -> Option<String> {
   if !from.contains('/') && !to.contains('/') {
      return permission_change(from, to);
   }
   let split = |value: &str| -> (String, String) {
      let (allow, deny) = value.split_once('/').unwrap_or(("0", "0"));
      (allow.to_owned(), deny.to_owned())
   };
   let ((from_allow, from_deny), (to_allow, to_deny)) = (split(from), split(to));
   let mut parts = Vec::new();
   if let Some(allow) = permission_change(&from_allow, &to_allow) {
      parts.push(format!("allow {allow}"));
   }
   if let Some(deny) = permission_change(&from_deny, &to_deny) {
      parts.push(format!("deny {deny}"));
   }
   (!parts.is_empty()).then(|| parts.join("; "))
}

fn label(item: &Item) -> String {
   match item.kind {
      Kind::Server => item.kind.word().to_owned(),
      Kind::Channel => format!("Channel #{}", item.name),
      Kind::Role => format!("Role @{}", item.name),
      Kind::Emoji => format!("Emoji :{}:", item.name),
      Kind::Sticker => format!("Sticker {}", item.name),
   }
}

fn changed(old: &Item, new: &Item, ignore: &[&str]) -> Option<Change> {
   let mut keys: Vec<&String> = old.fields.keys().chain(new.fields.keys()).collect();
   keys.sort();
   keys.dedup();
   let empty = String::new();
   let mut severity = Severity::Info;
   let mut parts = Vec::new();
   if old.name != new.name {
      severity = Severity::Warn;
      parts.push(format!("name {} to {}", short(&old.name, 60), short(&new.name, 60)));
   }
   for key in keys {
      if ignore.contains(&key.as_str()) {
         continue;
      }
      let from = old.fields.get(key).unwrap_or(&empty);
      let to = new.fields.get(key).unwrap_or(&empty);
      if from == to {
         continue;
      }
      let is_bits = key == "permissions" || key.starts_with("overwrite ");
      let level = if is_bits && (dangerous(to) || dangerous(from)) {
         Severity::Danger
      } else if is_bits || WARN_FIELDS.contains(&key.as_str()) {
         Severity::Warn
      } else {
         Severity::Info
      };
      severity = severity.max(level);
      parts.push(field_line(key, from, to));
   }
   if parts.is_empty() {
      return None;
   }
   let title = if old.name == new.name { label(new) } else { label(old) };
   Some(Change { severity, line: format!("{title} changed: {}", parts.join("; ")) })
}

/// Everything that differs between two pictures of one server, most serious first.
/// `ignore` names fields not to report, like positions that shift whenever one item moves.
pub fn diff(old: &[Item], new: &[Item], ignore: &[&str]) -> Vec<Change> {
   let key = |item: &Item| (item.kind, item.id.clone());
   let old_map: BTreeMap<_, _> = old.iter().map(|item| (key(item), item)).collect();
   let new_map: BTreeMap<_, _> = new.iter().map(|item| (key(item), item)).collect();
   let mut changes = Vec::new();
   for (id, item) in &old_map {
      if !new_map.contains_key(id) {
         let severity = match item.kind {
            Kind::Channel | Kind::Role => Severity::Danger,
            _ => Severity::Warn,
         };
         changes.push(Change { severity, line: format!("{} removed", label(item)) });
      }
   }
   for (id, item) in &new_map {
      match old_map.get(id) {
         None => {
            let risky = item.fields.get("permissions").is_some_and(|bits| dangerous(bits));
            let severity = if risky { Severity::Danger } else { Severity::Info };
            changes.push(Change { severity, line: format!("{} added", label(item)) });
         },
         Some(old) => changes.extend(changed(old, item, ignore)),
      }
   }
   changes.sort_by_key(|change| std::cmp::Reverse(change.severity));
   changes
}

/// Puts new lines at the front of the feed and keeps it to `max`.
pub fn push_feed(feed: &[String], lines: &[String], max: usize) -> Vec<String> {
   lines.iter().chain(feed).take(max.max(1)).cloned().collect()
}

/// How long ago `then` was, in plain words.
pub fn ago(now: u64, then: u64) -> String {
   let seconds = now.saturating_sub(then) / 1000;
   match seconds {
      0..60 => "just now".to_owned(),
      60..3600 => format!("{} min ago", seconds / 60),
      3600..86_400 => format!("{} h ago", seconds / 3600),
      _ => format!("{} days ago", seconds / 86_400),
   }
}

/// A JSON string holding `text`.
pub fn quote(text: &str) -> String {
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

#[cfg(test)]
mod tests {
   use super::*;

   fn item(kind: Kind, id: &str, name: &str, fields: &[(&str, &str)]) -> Item {
      Item {
         kind,
         id: id.to_owned(),
         name: name.to_owned(),
         fields: fields.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
      }
   }

   #[test]
   fn permissions() {
      assert_eq!(permission_change("0", "8").as_deref(), Some("+Administrator"));
      assert_eq!(permission_change("2048", "0").as_deref(), Some("-Send Messages"));
      assert_eq!(permission_change("5", "5"), None);
      assert_eq!(permission_change("0", "4294967296").as_deref(), Some("+Request to Speak"));
      assert_eq!(permission_change("0", "x"), None);
   }

   #[test]
   fn adds_and_removes() {
      let old = [item(Kind::Channel, "11", "general", &[("topic", "hi")])];
      let new = [item(Kind::Role, "22", "Mods", &[("permissions", "8")])];
      let changes = diff(&old, &new, &[]);
      assert_eq!(changes.len(), 2);
      assert!(changes.iter().all(|change| change.severity == Severity::Danger));
      assert!(changes.iter().any(|change| change.line == "Channel #general removed"));
      assert!(changes.iter().any(|change| change.line == "Role @Mods added"));
   }

   #[test]
   fn field_changes() {
      let old = [item(Kind::Role, "22", "Mods", &[("permissions", "2048"), ("color", "0")])];
      let new = [item(Kind::Role, "22", "Helpers", &[("permissions", "2056"), ("color", "0")])];
      let changes = diff(&old, &new, &[]);
      assert_eq!(changes.len(), 1);
      assert_eq!(changes[0].severity, Severity::Danger);
      assert_eq!(
         changes[0].line,
         "Role @Mods changed: name Mods to Helpers; permissions: +Administrator"
      );
      let old = [item(Kind::Channel, "11", "a", &[("overwrite role 5", "0/0"), ("position", "1")])];
      let fields = [("overwrite role 5", "0/2048"), ("position", "2")];
      let new = [item(Kind::Channel, "11", "a", &fields)];
      let changes = diff(&old, &new, &["position"]);
      assert_eq!(changes[0].line, "Channel #a changed: overwrite role 5: deny +Send Messages");
      assert_eq!(changes[0].severity, Severity::Warn);
      assert!(diff(&old, &old, &[]).is_empty());
   }

   #[test]
   fn feed_and_time() {
      let feed = vec!["b".to_owned(), "c".to_owned()];
      assert_eq!(push_feed(&feed, &["a".to_owned()], 2), ["a", "b"]);
      assert_eq!(ago(120_000, 0), "2 min ago");
      assert_eq!(ago(1000, 0), "just now");
      assert_eq!(Kind::from_code("role"), Some(Kind::Role));
      assert_eq!(quote("a\"b"), "\"a\\\"b\"");
      assert_eq!(short(&"x".repeat(70), 60).chars().count(), 60);
   }
}
