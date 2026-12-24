//! StreamProof's plain logic: which request is Discord's stream preview upload, when a dropped
//! one is worth a log line, and what the header shield does and says.

/// Sunbird's switch that keeps Discord's Streamer Mode on while a plugin holds it.
pub const TWEAK: &str = "streamer-mode";
/// Sunbird's switch that keeps Discord's windows out of screen captures while held.
pub const BLACKOUT_TWEAK: &str = "hide-from-capture";
/// The note after the shield turns Streamer Mode on.
pub const TAKEN: &str = "StreamProof on: Streamer Mode on";
/// The note after the shield lets Streamer Mode go.
pub const RELEASED: &str = "StreamProof off: Streamer Mode back as it was";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
   Header = 1,
   Account = 2,
}

pub const fn placement(show_account_shortcut: bool, header_shield: bool) -> Option<Placement> {
   if show_account_shortcut {
      Some(Placement::Account)
   } else if header_shield {
      Some(Placement::Header)
   } else {
      None
   }
}

/// What a press on the shield does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
   /// Hold Streamer Mode on.
   Take,
   /// Let it go.
   Release,
}

/// A press while the shield holds Streamer Mode lets it go; otherwise it takes it.
#[must_use]
pub const fn press(holding: bool) -> Press {
   if holding { Press::Release } else { Press::Take }
}

/// The shield's label (its tooltip), from whether it holds Streamer Mode.
#[must_use]
pub const fn shield_label(on: bool) -> &'static str {
   if on { "StreamProof on: Streamer Mode held (press to let go)" } else { "StreamProof: turn Streamer Mode on" }
}

/// The note when Sunbird refuses the switch: `missing` when this build has none.
#[must_use]
pub fn refused(missing: bool, why: &str) -> String {
   if missing {
      "StreamProof's shield needs the newer HaloCord build (no Streamer Mode switch for plugins here)".to_owned()
   } else {
      format!("StreamProof: HaloCord refused Streamer Mode ({why})")
   }
}

/// Whether Discord's windows stay out of captures: only while the shield is on and the
/// "Black out your stream" setting is on, as the original's content protection.
#[must_use]
pub const fn wants_blackout(shield_on: bool, setting: bool) -> bool {
   shield_on && setting
}

/// Whether `method` and `path` are Discord's stream preview upload,
/// `POST /streams/{key}/preview` (query left out; the key's colons may come percent-encoded).
#[must_use]
pub fn is_preview_upload(method: &str, path: &str) -> bool {
   let path = path.split(['?', '#']).next().unwrap_or(path);
   method.eq_ignore_ascii_case("POST")
      && path
         .strip_prefix("/streams/")
         .and_then(|rest| rest.strip_suffix("/preview"))
         .is_some_and(|key| !key.is_empty() && !key.contains('/'))
}

/// Whether the `count`th drop (from 1) gets a log line: the first, then every tenth, so a client
/// that retries doesn't fill the log.
#[must_use]
pub const fn log_drop(count: u32) -> bool {
   count == 1 || count % 10 == 0
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn the_account_shortcut_replaces_the_header_only_while_selected() {
      assert_eq!(placement(false, true), Some(Placement::Header));
      assert_eq!(placement(false, false), None);
      assert_eq!(placement(true, true), Some(Placement::Account));
      assert_eq!(placement(true, false), Some(Placement::Account));
   }

   #[test]
   fn blackout_follows_the_shield_and_the_setting() {
      assert!(wants_blackout(true, true));
      assert!(!wants_blackout(true, false));
      assert!(!wants_blackout(false, true));
      assert!(!wants_blackout(false, false));
      assert_eq!(BLACKOUT_TWEAK, "hide-from-capture");
   }

   #[test]
   fn the_preview_upload_matches() {
      assert!(is_preview_upload("POST", "/streams/guild:1:2:3/preview"));
      assert!(is_preview_upload("POST", "/streams/call:2:3/preview"));
      assert!(is_preview_upload("POST", "/streams/call%3A2%3A3/preview?x=1"));
      assert!(is_preview_upload("post", "/streams/guild:1:2:3/preview"));
   }

   #[test]
   fn other_requests_pass() {
      assert!(!is_preview_upload("GET", "/streams/guild:1:2:3/preview"));
      assert!(!is_preview_upload("POST", "/streams/guild:1:2:3/notify"));
      assert!(!is_preview_upload("POST", "/streams//preview"));
      assert!(!is_preview_upload("POST", "/streams/a/b/preview"));
      assert!(!is_preview_upload("POST", "/users/@me/billing/subscriptions/preview"));
      assert!(!is_preview_upload("POST", "/quests/1/preview/complete"));
      assert!(!is_preview_upload("POST", "/channels/1/messages"));
   }

   #[test]
   fn the_shield_takes_then_lets_go() {
      assert_eq!(press(false), Press::Take);
      assert_eq!(press(true), Press::Release);
      assert_ne!(shield_label(true), shield_label(false));
      assert!(refused(true, "not-found-in-this-build").contains("newer HaloCord"));
      assert!(refused(false, "unsupported").ends_with("(unsupported)"));
      assert_eq!(TWEAK, "streamer-mode");
   }

   #[test]
   fn drops_are_logged_sparingly() {
      let logged = (1..=30).filter(|&n| log_drop(n)).collect::<Vec<_>>();
      assert_eq!(logged, [1, 10, 20, 30]);
   }
}
