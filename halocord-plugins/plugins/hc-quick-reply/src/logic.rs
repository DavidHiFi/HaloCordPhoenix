//! Walking the messages in a channel, as Vencord's QuickReply does: from
//! the message being replied to, one step older or newer, wrapping to the
//! newest when there is no current one.

/// Phoenix uses fixed-width keys. A bounded range can use the primary key
/// index. Only the fields needed for navigation cross the plugin boundary.
pub const RECENT: &str = "SELECT k, CAST(json_extract(CAST(v AS TEXT), '$.author.id') AS TEXT), \
                          COALESCE(json_extract(CAST(v AS TEXT), '$.type'), 0), \
                          COALESCE(json_extract(CAST(v AS TEXT), '$.flags'), 0), \
                          COALESCE(json_extract(CAST(v AS TEXT), '$.deleted'), 0) FROM messages \
                          WHERE k > ? AND k < ? ORDER BY k DESC LIMIT 100";

#[must_use]
pub fn bounds(channel: u64) -> (String, String) {
   (format!("{channel:020}:"), format!("{channel:020};"))
}

#[must_use]
pub fn cached_id(key: &str, prefix: &str) -> Option<u64> {
   let id = key.strip_prefix(prefix)?;
   if id.len() != 20 || !id.bytes().all(|b| b.is_ascii_digit()) {
      return None;
   }
   id.parse().ok().filter(|n| *n != 0)
}

#[must_use]
pub fn permission_fresh(saved: Option<(u64, u64)>, channel: u64, now: u64) -> bool {
   saved.is_some_and(|(id, at)| id == channel && now.checked_sub(at).is_some_and(|age| age < 3000))
}

/// A removal event may still carry the previous relationship type.
#[must_use]
pub fn hidden_relationship(removed: bool, kind: Option<u64>) -> bool {
   !removed && matches!(kind, Some(2 | 5))
}

#[must_use]
pub fn eligible(kind: u64, flags: u64, deleted: bool) -> bool {
   !deleted && replyable(kind) && !ephemeral(flags)
}

/// Result of looking up a step in the oldest-to-newest message list.
#[derive(Debug, PartialEq, Eq)]
pub enum ReplyStep {
   Keep,
   Clear,
   Select { message: u64, author: u64 },
}

#[must_use]
pub fn next_reply(current: Option<u64>, messages: Option<&[(u64, u64)]>, up: bool) -> ReplyStep {
   let Some(messages) = messages.filter(|messages| !messages.is_empty()) else {
      return ReplyStep::Keep;
   };
   let found = current.and_then(|id| messages.iter().position(|(message, _)| *message == id));
   let target = match found {
      None => messages.last(),
      Some(at) if up => at.checked_sub(1).and_then(|at| messages.get(at)),
      Some(at) => messages.get(at + 1),
   };
   match target {
      Some(&(message, author)) => ReplyStep::Select { message, author },
      None => ReplyStep::Clear,
   }
}

/// Whether a message of this Discord type can be replied to: a normal
/// message or a reply.
#[must_use]
pub fn replyable(kind: u64) -> bool {
   matches!(kind, 0 | 19)
}

/// Whether a message carries the ephemeral flag (only you can see it).
#[must_use]
pub fn ephemeral(flags: u64) -> bool {
   flags & 64 != 0
}

/// Keys like `ctrl+up`, which need Ctrl or Alt so typing never sets them
/// off. The key is kept lower case, as GPUI names it.
#[derive(PartialEq, Eq, Debug)]
pub struct Keys {
   pub key:   String,
   pub ctrl:  bool,
   pub shift: bool,
   pub alt:   bool,
}

#[must_use]
pub fn shortcut(text: &str) -> Option<Keys> {
   let mut keys = Keys { key: String::new(), ctrl: false, shift: false, alt: false };
   for part in text.split('+').map(str::trim).filter(|part| !part.is_empty()) {
      match part.to_ascii_lowercase().as_str() {
         "ctrl" | "control" | "cmd" | "command" => keys.ctrl = true,
         "shift" => keys.shift = true,
         "alt" | "option" => keys.alt = true,
         _ if keys.key.is_empty() => keys.key = part.to_ascii_lowercase(),
         _ => return None,
      }
   }
   (!keys.key.is_empty() && (keys.ctrl || keys.alt)).then_some(keys)
}

/// The pending-reply command's argument JSON for plain ids:
/// the reply to set, or a reply of none to clear it.
#[must_use]
pub fn reply_args(channel: u64, reply: Option<(u64, u64)>, mention: bool, toggle: bool) -> String {
   match reply {
      Some((message, author)) => format!(
         "{{\"channel_id\":\"{channel}\",\"reply\":{{\"message_id\":\"{message}\",\"author_id\":\"{author}\",\"should_mention\":{mention},\"show_mention_toggle\":{toggle},\"swiped\":false}}}}"
      ),
      None => format!("{{\"channel_id\":\"{channel}\",\"reply\":null}}"),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn strict_channel_bounds_and_keys() {
      let (begin, end) = bounds(42);
      let key = format!("{begin}{:020}", u64::MAX);
      assert!(begin < key && key < end);
      assert_eq!(cached_id(&key, &begin), Some(u64::MAX));
      assert_eq!(cached_id(&key, &bounds(43).0), None);
      assert_eq!(cached_id(&format!("{begin}0"), &begin), None);
      assert_eq!(cached_id(&format!("{begin}{:020}", 0), &begin), None);
      assert_eq!(cached_id(&format!("{key}x"), &begin), None);
   }

   #[test]
   fn permissions_expire_and_do_not_cross_channels() {
      let stamp = Some((4, 5000));
      assert!(permission_fresh(stamp, 4, 7999));
      assert!(!permission_fresh(stamp, 4, 8000));
      assert!(!permission_fresh(stamp, 5, 5001));
      assert!(!permission_fresh(stamp, 4, 4999));
      assert!(!permission_fresh(None, 4, 5001));
      assert!(RECENT.contains("LIMIT 100"));
   }

   #[test]
   fn walking() {
      let messages = Some([(10, 1), (20, 2), (30, 3)].as_slice());
      let newest = ReplyStep::Select {
         message: 30,
         author:  3,
      };
      assert_eq!(next_reply(None, messages, true), newest);
      assert_eq!(next_reply(None, messages, false), newest);
      assert_eq!(next_reply(Some(99), messages, true), newest);
      assert_eq!(next_reply(Some(30), messages, true), ReplyStep::Select {
         message: 20,
         author:  2,
      });
      assert_eq!(next_reply(Some(20), messages, false), newest);
      assert_eq!(next_reply(Some(10), messages, true), ReplyStep::Clear);
      assert_eq!(next_reply(Some(30), messages, false), ReplyStep::Clear);
   }

   #[test]
   fn keeps_pending_reply_when_history_fails_or_has_no_eligible_messages() {
      assert_eq!(next_reply(Some(30), None, true), ReplyStep::Keep);
      assert_eq!(next_reply(Some(30), Some(&[]), true), ReplyStep::Keep);
      assert_eq!(next_reply(None, Some(&[]), false), ReplyStep::Keep);
   }

   #[test]
   fn removals_never_restore_a_block() {
      for kind in [Some(2), Some(5)] {
         assert!(hidden_relationship(false, kind));
         assert!(!hidden_relationship(true, kind));
      }
      assert!(!hidden_relationship(false, Some(1)));
      assert!(!hidden_relationship(true, None));
   }

   #[test]
   fn skip_deleted_and_ephemeral_replies() {
      for kind in [0, 19] {
         assert!(eligible(kind, 0, false));
         assert!(!eligible(kind, 0, true));
         assert!(!eligible(kind, 65, false));
      }
      assert!(!eligible(18, 0, false));
   }

   #[test]
   fn kinds() {
      assert!(replyable(0));
      assert!(replyable(19));
      assert!(!replyable(18));
      assert!(ephemeral(64));
      assert!(!ephemeral(0));
   }

   #[test]
   fn keys() {
      assert_eq!(shortcut("ctrl+up").map(|keys| keys.key), Some("up".to_owned()));
      assert_eq!(shortcut("ctrl+shift+Down").map(|keys| keys.key), Some("down".to_owned()));
      assert_eq!(shortcut("up"), None);
      assert_eq!(shortcut(""), None);
      assert_eq!(shortcut("ctrl+up+down"), None);
   }

   #[test]
   fn args() {
      assert_eq!(
         reply_args(5, Some((7, 9)), true, false),
         "{\"channel_id\":\"5\",\"reply\":{\"message_id\":\"7\",\"author_id\":\"9\",\"should_mention\":true,\"show_mention_toggle\":false,\"swiped\":false}}"
      );
      assert_eq!(reply_args(5, None, true, true), "{\"channel_id\":\"5\",\"reply\":null}");
   }
}
