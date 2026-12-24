//! Which action a press on a message starts, and the text each one needs.

/// What a press does to the message under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
   None,
   Delete,
   CopyLink,
   CopyId,
   CopyContent,
   CopyUserId,
   Edit,
   Reply,
   React,
   OpenThread,
   OpenTab,
   Quote,
   Pin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
   None,
   Shift,
   Ctrl,
   Alt,
   Backspace,
   Delete,
}

/// The keys down when a press came.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held(u8);

impl Held {
   #[must_use]
   pub fn new(keys: &[(Key, bool)]) -> Self {
      Self(keys.iter().filter(|(_, down)| *down).fold(0, |all, (key, _)| all | 1 << *key as u8))
   }

   /// Whether `key` is held, where [`Key::None`] means no key at all.
   const fn has(self, key: Key) -> bool {
      match key {
         Key::None => self.0 == 0,
         _ => self.0 & 1 << key as u8 != 0,
      }
   }
}

/// The settings for the messages of whoever wrote the one pressed.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
   pub single:     (Action, Key),
   pub double:     (Action, Key),
   pub triple:     (Action, Key),
   /// Holds a double click back so a third press can replace it. Triple
   /// clicks do nothing without it.
   pub defer:      bool,
   pub timeout:    u32,
   /// The longest a double click's second press may last.
   pub quick:      u32,
   /// The longest any other press may last before it is a text selection.
   pub selection:  u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
   pub action: Action,
   /// The key that started it.
   pub key:    Key,
   /// Milliseconds to wait for another press to replace it, 0 for none.
   pub wait:   u32,
   /// A press held longer than this is dropped.
   pub hold:   u32,
}

/// What press `count` of a run of clicks starts with `held` down.
#[must_use]
pub fn plan(count: u32, held: Held, rules: &Rules) -> Option<Plan> {
   let (double, double_key) = rules.double;
   let (triple, triple_key) = rules.triple;
   let can_double = double != Action::None && (double_key == Key::None || held.has(double_key));
   let can_triple = rules.defer && triple != Action::None && held.has(triple_key);
   match count {
      1 => {
         let (action, key) = rules.single;
         (action != Action::None && held.has(key)).then(|| Plan {
            action,
            key,
            wait: if can_double && key == Key::None { rules.timeout } else { 0 },
            hold: rules.selection,
         })
      },
      2 => can_double.then(|| Plan {
         action: double,
         key:    double_key,
         wait:   if can_triple && double_key == triple_key { rules.timeout } else { 0 },
         hold:   rules.quick,
      }),
      3 => can_triple.then_some(Plan { action: triple, key: triple_key, wait: 0, hold: rules.selection }),
      _ => None,
   }
}

/// The most extra emojis one click adds.
pub const MOST_EXTRA: usize = 8;

/// `emoji` as Discord's reaction route takes it before encoding: `name:id` for
/// `<:name:id>`, `<a:name:id>`, `:name:id`, `name~1:id` and `name:id`.
#[must_use]
pub fn emoji(emoji: &str) -> Option<String> {
   let emoji = emoji.trim();
   if emoji.is_empty() {
      return None;
   }
   let inner = emoji.strip_prefix('<').unwrap_or(emoji);
   let inner = inner.strip_suffix('>').unwrap_or(inner);
   let inner = inner.strip_prefix("a:").or_else(|| inner.strip_prefix(':')).unwrap_or(inner);
   let Some((name, id)) = inner.split_once(':') else {
      return Some(emoji.to_owned());
   };
   let name = name.split_once('~').map_or(name, |(name, _)| name);
   let is_name = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
   if is_name && !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) {
      Some(format!("{name}:{id}"))
   } else {
      Some(emoji.to_owned())
   }
}

/// The first emoji and the extra ones, each once.
#[must_use]
pub fn emojis(first: &str, extra: Option<&str>) -> Vec<String> {
   let mut all: Vec<String> = emoji(first).into_iter().collect();
   let extra = extra.unwrap_or_default().split([',', '\n']).filter_map(emoji).take(MOST_EXTRA);
   for one in extra {
      if !all.contains(&one) {
         all.push(one);
      }
   }
   all
}

/// `text` percent-encoded for a URL path.
#[must_use]
pub fn encode(text: &str) -> String {
   let mut out = String::with_capacity(text.len() * 3);
   for byte in text.bytes() {
      if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
         out.push(char::from(byte));
      } else {
         out.push_str(&format!("%{byte:02X}"));
      }
   }
   out
}

#[must_use]
pub fn link(guild: Option<u64>, channel: u64, message: u64) -> String {
   let guild = guild.map_or_else(|| "@me".to_owned(), |guild| guild.to_string());
   format!("https://discord.com/channels/{guild}/{channel}/{message}")
}

#[must_use]
pub fn quote(content: &str) -> String {
   let lines: Vec<String> = content.split('\n').map(|line| format!("> {line}")).collect();
   lines.join("\n") + "\n"
}

/// Whether Discord lets message type `kind` with `flags` be replied to: plain
/// messages, replies and command answers, when others can see them.
#[must_use]
pub const fn replyable(kind: u64, flags: u64) -> bool {
   const EPHEMERAL: u64 = 1 << 6;
   matches!(kind, 0 | 19 | 20 | 23) && flags & EPHEMERAL == 0
}

/// Discord's `set_pending_reply` arguments.
#[must_use]
pub fn reply_args(channel: u64, message: u64, author: u64, mention: bool, toggle: bool) -> String {
   format!(
      "{{\"channel_id\":\"{channel}\",\"reply\":{{\"message_id\":\"{message}\",\"author_id\":\"{author}\",\"should_mention\":{mention},\"show_mention_toggle\":{toggle},\"swiped\":false}}}}"
   )
}

/// A thread name from the message it starts at, as Discord suggests one.
#[must_use]
pub fn thread_name(typed: &str, content: &str) -> String {
   let pick = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
   let mut name = pick(typed);
   if name.is_empty() {
      name = pick(content);
   }
   if name.is_empty() {
      return "New Thread".to_owned();
   }
   name.chars().take(100).collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   const RULES: Rules = Rules {
      single:    (Action::Delete, Key::Backspace),
      double:    (Action::Edit, Key::None),
      triple:    (Action::React, Key::None),
      defer:     false,
      timeout:   300,
      quick:     150,
      selection: 300,
   };

   #[test]
   fn a_plain_click_does_nothing_and_backspace_deletes() {
      assert_eq!(plan(1, Held::default(), &RULES), None);
      let held = Held::new(&[(Key::Backspace, true), (Key::Shift, false)]);
      assert_eq!(
         plan(1, held, &RULES),
         Some(Plan { action: Action::Delete, key: Key::Backspace, wait: 0, hold: 300 })
      );
   }

   #[test]
   fn a_double_click_waits_for_a_third_only_when_asked_to() {
      let quick = plan(2, Held::default(), &RULES).unwrap();
      assert_eq!((quick.action, quick.wait, quick.hold), (Action::Edit, 0, 150));
      assert_eq!(plan(3, Held::default(), &RULES), None);

      let rules = Rules { defer: true, ..RULES };
      assert_eq!(plan(2, Held::default(), &rules).unwrap().wait, 300);
      assert_eq!(plan(3, Held::default(), &rules).unwrap().action, Action::React);
      assert_eq!(plan(4, Held::default(), &rules), None);
   }

   #[test]
   fn keys() {
      let shift = Held::new(&[(Key::Shift, true)]);
      // A double click with no key set runs whatever is held.
      assert!(plan(2, shift, &RULES).is_some());
      let rules = Rules { double: (Action::Reply, Key::Ctrl), ..RULES };
      assert_eq!(plan(2, shift, &rules), None);
      let rules = Rules { single: (Action::CopyId, Key::None), ..RULES };
      assert_eq!(plan(1, shift, &rules), None);
      assert_eq!(plan(1, Held::default(), &rules).unwrap().wait, 300);
   }

   #[test]
   fn emoji_forms() {
      for form in ["<:cat:12>", "<a:cat:12>", ":cat:12", "cat~1:12", " cat:12 "] {
         assert_eq!(emoji(form).as_deref(), Some("cat:12"), "{form}");
      }
      assert_eq!(emoji("💀").as_deref(), Some("💀"));
      assert_eq!(emoji("  "), None);
      assert_eq!(emojis("💀", Some("💀, 👍\n,<:cat:12>")), ["💀", "👍", "cat:12"]);
      assert_eq!(emojis("💀", None), ["💀"]);
      assert_eq!(encode("cat:12"), "cat%3A12");
   }

   #[test]
   fn texts() {
      assert_eq!(quote("a\nb"), "> a\n> b\n");
      assert_eq!(link(None, 1, 2), "https://discord.com/channels/@me/1/2");
      assert_eq!(link(Some(3), 1, 2), "https://discord.com/channels/3/1/2");
      assert!(replyable(0, 0) && !replyable(7, 0) && !replyable(0, 64));
      assert_eq!(thread_name("", "some\nwords"), "some words");
      assert_eq!(thread_name(" ", ""), "New Thread");
   }
}
