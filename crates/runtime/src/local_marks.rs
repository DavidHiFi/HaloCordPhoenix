//! Halo's private build: messages a plugin made on this device only (the
//! `halo.mark-local` import). Discord's own requests that would act on one are
//! dropped before they leave, whatever state the plugin that made it is in.

use std::{
   collections::BTreeMap,
   sync::{
      Mutex,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

/// The most marks one Discord process keeps.
pub const MOST: usize = 2000;

/// Marked message id to its channel.
static MARKS: Mutex<BTreeMap<u64, u64>> = Mutex::new(BTreeMap::new());
/// Whether any mark is held, so requests skip the lock when none is.
static ANY: AtomicBool = AtomicBool::new(false);

/// Marks message `id` in `channel`. False for id 0 or past [`MOST`] marks.
pub fn mark(channel: u64, id: u64) -> bool {
   if id == 0 {
      return false;
   }
   let mut marks = MARKS.lock().unwrap_or_else(PoisonError::into_inner);
   if marks.len() >= MOST && !marks.contains_key(&id) {
      return false;
   }
   marks.insert(id, channel);
   ANY.store(true, Ordering::Release);
   true
}

pub fn unmark(id: u64) {
   let mut marks = MARKS.lock().unwrap_or_else(PoisonError::into_inner);
   marks.remove(&id);
   ANY.store(!marks.is_empty(), Ordering::Release);
}

/// Whether a request other than a read names a marked message: in a path
/// segment or query value, or as a number or quoted number in its body.
#[must_use]
pub fn names_marked(method: &str, path: &str, body: &[u8]) -> bool {
   if method.eq_ignore_ascii_case("GET") || method.eq_ignore_ascii_case("HEAD") {
      return false;
   }
   if !ANY.load(Ordering::Acquire) {
      return false;
   }
   let marks = MARKS.lock().unwrap_or_else(PoisonError::into_inner);
   if path
      .split(['/', '?', '&', '=', '#'])
      .filter_map(|part| part.parse::<u64>().ok())
      .any(|number| marks.contains_key(&number))
   {
      return true;
   }
   // The whole body, attachments included: a reply's payload_json may sit after a large file.
   numbers(body).any(|number| marks.contains_key(&number))
}

/// Every run of ASCII digits in `bytes` that fits a `u64`.
fn numbers(bytes: &[u8]) -> impl Iterator<Item = u64> + '_ {
   bytes
      .split(|byte| !byte.is_ascii_digit())
      .filter(|run| !run.is_empty() && run.len() <= 20)
      .filter_map(|run| std::str::from_utf8(run).ok()?.parse::<u64>().ok())
}

#[cfg(test)]
mod tests {
   use super::*;

   // One test owns the global marks, so parallel tests never see each other's.
   #[test]
   fn marked_messages_stop_writes_only() {
      let (fake, channel) = (1_444_000_000_000_000_001, 22);
      assert!(!names_marked("POST", &format!("/channels/{channel}/messages/{fake}/ack"), b""));
      assert!(!mark(channel, 0));
      assert!(mark(channel, fake));
      // Reactions, edits, deletes and read marks name it in the path.
      assert!(names_marked("PUT", &format!("/channels/22/messages/{fake}/reactions/x/@me"), b""));
      assert!(names_marked("PATCH", &format!("/channels/22/messages/{fake}"), b"{}"));
      assert!(names_marked("DELETE", &format!("/channels/22/messages/{fake}"), b""));
      assert!(names_marked("POST", &format!("/channels/22/messages/{fake}/ack"), b"{}"));
      // A reply names it in its body, quoted or not.
      let reply = format!(r#"{{"content":"hi","message_reference":{{"message_id":"{fake}"}}}}"#);
      assert!(names_marked("POST", "/channels/22/messages", reply.as_bytes()));
      assert!(names_marked("POST", "/x", format!("[{fake}]").as_bytes()));
      // Also after a large attachment in a multipart body.
      let mut multipart = vec![0xAB_u8; 3 << 20];
      multipart.extend_from_slice(format!("\r\n{{\"message_reference\":{{\"message_id\":\"{fake}\"}}}}").as_bytes());
      assert!(names_marked("POST", "/channels/22/messages", &multipart));
      // Reads still go out, so history pages around it load.
      assert!(!names_marked("GET", &format!("/channels/22/messages?before={fake}"), b""));
      // Other ids, and longer numbers that merely contain it, pass.
      assert!(!names_marked("POST", "/channels/22/messages/1444000000000000002/ack", b""));
      assert!(!names_marked("POST", "/x", format!("{fake}9").as_bytes()));
      unmark(fake);
      assert!(!names_marked("DELETE", &format!("/channels/22/messages/{fake}"), b""));
      // The cap holds, and a mark already held may be renewed at the cap.
      for id in 1..=MOST as u64 {
         assert!(mark(1, id));
      }
      assert!(!mark(1, MOST as u64 + 1));
      assert!(mark(1, 5));
      for id in 1..=MOST as u64 {
         unmark(id);
      }
      assert!(!ANY.load(Ordering::Acquire));
   }
}
