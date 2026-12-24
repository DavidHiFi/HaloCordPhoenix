/// What to do with your status after a voice change.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
   /// Write this status, and remember `saved` to put back later.
   Set {
      status: String,
      saved:  String,
   },
   /// Put this status back and forget it.
   Restore(String),
   /// Forget the saved status without writing, when it already matches.
   Forget,
   Nothing,
}

/// The original's setStatus: in a call, swap to `target` and keep what you had;
/// out of one, put back what was kept.
pub fn step(
   in_voice: bool,
   current: &str,
   target: &str,
   saved: Option<&str>,
   restore: bool,
) -> Step {
   if in_voice {
      if current != target {
         // A second swap in the same call keeps the status from before the
         // first.
         let saved = saved.unwrap_or(current).to_owned();
         return Step::Set {
            status: target.to_owned(),
            saved,
         };
      }
      return Step::Nothing;
   }
   match saved {
      Some(saved) if restore && saved != current => Step::Restore(saved.to_owned()),
      Some(_) => Step::Forget,
      None => Step::Nothing,
   }
}

/// The statuses Discord's settings accept.
pub fn valid(status: &str) -> bool {
   matches!(status, "online" | "idle" | "dnd" | "invisible")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn swaps_in_a_call_and_back_after() {
      assert_eq!(step(true, "online", "dnd", None, true), Step::Set {
         status: "dnd".into(),
         saved:  "online".into(),
      });
      assert_eq!(
         step(false, "dnd", "dnd", Some("online"), true),
         Step::Restore("online".into())
      );
   }

   #[test]
   fn leaves_a_matching_status_alone() {
      assert_eq!(step(true, "dnd", "dnd", None, true), Step::Nothing);
      assert_eq!(step(false, "online", "dnd", None, true), Step::Nothing);
   }

   #[test]
   fn keeps_the_first_saved_status() {
      assert_eq!(step(true, "idle", "dnd", Some("online"), true), Step::Set {
         status: "dnd".into(),
         saved:  "online".into(),
      });
   }

   #[test]
   fn forgets_without_writing_when_asked_or_already_back() {
      assert_eq!(
         step(false, "dnd", "dnd", Some("online"), false),
         Step::Forget
      );
      assert_eq!(
         step(false, "online", "dnd", Some("online"), true),
         Step::Forget
      );
   }

   #[test]
   fn knows_the_statuses() {
      assert!(valid("dnd") && valid("invisible"));
      assert!(!valid("offline") && !valid(""));
   }
}
