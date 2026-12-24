//! The plain parts of the mic test and Off the radar buttons.

/// The statuses Discord takes in its settings.
pub const STATUSES: [&str; 4] = ["online", "idle", "dnd", "invisible"];

/// `wanted` when Discord knows it, else `idle`.
#[must_use]
pub fn status(wanted: &str) -> &'static str {
   let wanted = wanted.trim().to_ascii_lowercase();
   let wanted = match wanted.as_str() {
      "away" => "idle",
      "busy" | "do not disturb" => "dnd",
      "offline" | "hidden" => "invisible",
      other => other,
   };
   STATUSES
      .into_iter()
      .find(|known| *known == wanted)
      .unwrap_or("idle")
}

/// What Off the radar changed, kept so turning it off puts things back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Saved {
   pub status:    Option<String>,
   pub show_game: Option<bool>,
}

/// The settings body Off the radar sends: the chosen status, and the game
/// hidden when asked.
#[must_use]
pub fn radar_body(status: &str, hide_game: bool) -> String {
   let status = self::status(status);
   if hide_game {
      format!(r#"{{"status":"{status}","show_current_game":false}}"#)
   } else {
      format!(r#"{{"status":"{status}"}}"#)
   }
}

/// The settings body that puts back what Off the radar changed, or none when
/// nothing was saved.
#[must_use]
pub fn restore_body(saved: &Saved) -> Option<String> {
   let mut fields = Vec::new();
   if let Some(status) = saved.status.as_deref() {
      fields.push(format!(r#""status":"{}""#, self::status(status)));
   }
   if let Some(show) = saved.show_game {
      fields.push(format!(r#""show_current_game":{show}"#));
   }
   (!fields.is_empty()).then(|| format!("{{{}}}", fields.join(",")))
}

/// The saved state as JSON for the plugin's storage.
#[must_use]
pub fn saved_json(saved: &Saved) -> String {
   let status = saved.status.as_deref().map_or("null".to_owned(), |status| {
      format!(r#""{}""#, self::status(status))
   });
   let show = saved
      .show_game
      .map_or("null".to_owned(), |show| show.to_string());
   format!(r#"{{"status":{status},"showGame":{show}}}"#)
}

/// The argument shapes tried for Discord's `set_mic_test` command, the one that
/// worked first.
#[must_use]
pub fn mic_args(on: bool, worked: Option<usize>) -> Vec<(usize, String)> {
   let shapes = [
      format!(r#"{{"enabled":{on}}}"#),
      format!(r#"{{"active":{on}}}"#),
      format!(r#"{{"value":{on}}}"#),
      format!(r#"{{"on":{on}}}"#),
   ];
   let mut list: Vec<(usize, String)> = shapes.into_iter().enumerate().collect();
   if let Some(first) = worked.filter(|first| *first < list.len()) {
      let item = list.remove(first);
      list.insert(0, item);
   }
   list
}

/// Whether starting the mic test should deafen you: only in a call, only when
/// not already deaf.
#[must_use]
pub const fn deafen_for_test(wanted: bool, in_call: bool, deaf: bool) -> bool {
   wanted && in_call && !deaf
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn statuses() {
      assert_eq!(status("Idle"), "idle");
      assert_eq!(status("away"), "idle");
      assert_eq!(status("busy"), "dnd");
      assert_eq!(status("hidden"), "invisible");
      assert_eq!(status("nonsense"), "idle");
   }

   #[test]
   fn radar_bodies() {
      assert_eq!(
         radar_body("idle", true),
         r#"{"status":"idle","show_current_game":false}"#
      );
      assert_eq!(radar_body("dnd", false), r#"{"status":"dnd"}"#);
   }

   #[test]
   fn restore_bodies() {
      let saved = Saved {
         status:    Some("online".to_owned()),
         show_game: Some(true),
      };
      assert_eq!(
         restore_body(&saved).as_deref(),
         Some(r#"{"status":"online","show_current_game":true}"#)
      );
      assert_eq!(restore_body(&Saved::default()), None);
      let status_only = Saved {
         status:    Some("dnd".to_owned()),
         show_game: None,
      };
      assert_eq!(
         restore_body(&status_only).as_deref(),
         Some(r#"{"status":"dnd"}"#)
      );
   }

   #[test]
   fn saved_round_trip_text() {
      let saved = Saved {
         status:    Some("online".to_owned()),
         show_game: Some(false),
      };
      assert_eq!(
         saved_json(&saved),
         r#"{"status":"online","showGame":false}"#
      );
      assert_eq!(
         saved_json(&Saved::default()),
         r#"{"status":null,"showGame":null}"#
      );
   }

   #[test]
   fn mic_args_try_the_known_shape_first() {
      let first = mic_args(true, None);
      assert_eq!(first[0], (0, r#"{"enabled":true}"#.to_owned()));
      assert_eq!(first.len(), 4);
      let later = mic_args(false, Some(2));
      assert_eq!(later[0], (2, r#"{"value":false}"#.to_owned()));
      assert_eq!(later.len(), 4);
      assert_eq!(mic_args(true, Some(9)).len(), 4);
   }

   #[test]
   fn deafening() {
      assert!(deafen_for_test(true, true, false));
      assert!(!deafen_for_test(true, false, false));
      assert!(!deafen_for_test(true, true, true));
      assert!(!deafen_for_test(false, true, false));
   }
}
