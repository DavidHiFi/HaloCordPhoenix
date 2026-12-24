//! What Clips says and does, without Discord: the toast for each answer of the clips helper,
//! `/clip`'s words, and when the buttons show.

/// How long a clip of the last seconds may take to appear in the folder after the press: the
/// helper gives gpu-screen-recorder 20 s to save it.
pub const SAVE_WAIT_MS: u64 = 25_000;
/// How long a stopped recording may take to appear: the helper gives the recorder 120 s.
pub const STOP_WAIT_MS: u64 = 130_000;
/// A clip of the next seconds appears after them; this much more is allowed for the save.
pub const NEXT_EXTRA_MS: u64 = 25_000;
/// The longest clip the helper makes (its lengths are 15, 30, 60 and 120 s).
const LONGEST_S: u64 = 120;
/// A saved file's time and the press are read on two clocks a request apart.
pub const SLACK_MS: u64 = 1_500;

/// What a press asks the helper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
   Clip,
   Record,
   Stop,
}

impl Ask {
   /// The bridge's route for it.
   #[must_use]
   pub const fn route(self) -> &'static str {
      match self {
         Self::Clip => "clip",
         Self::Record => "record",
         Self::Stop => "record/stop",
      }
   }
}

/// `/clip` with what was typed after it: nothing for a clip, `record` or `stop`.
#[must_use]
pub fn slash(args: &str) -> Option<Ask> {
   match args.trim().to_ascii_lowercase().as_str() {
      "" | "save" => Some(Ask::Clip),
      "record" | "rec" => Some(Ask::Record),
      "stop" => Some(Ask::Stop),
      _ => None,
   }
}

/// The file a press waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
   Clip,
   Recording,
}

impl Kind {
   /// The bridge's name for it.
   #[must_use]
   pub const fn name(self) -> &'static str {
      match self {
         Self::Clip => "clip",
         Self::Recording => "recording",
      }
   }

   #[must_use]
   pub fn of(text: &str) -> Option<Self> {
      match text {
         "clip" => Some(Self::Clip),
         "recording" => Some(Self::Recording),
         _ => None,
      }
   }
}

/// What to say now, and which file to wait for (for how long) before saying it was saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
   pub now:  Option<String>,
   pub wait: Option<(Kind, u64)>,
}

fn say(text: impl Into<String>) -> Said {
   Said {
      now:  Some(text.into()),
      wait: None,
   }
}

fn whose(whose: &str) -> &'static str {
   match whose {
      "mine" => "your stream",
      "watched" => "the stream you watch",
      _ => "the stream",
   }
}

/// `text: why`, or `text` alone when there is no why.
fn with_why(text: &str, why: &str) -> String {
   let why = why.trim();
   if why.is_empty() { text.to_owned() } else { format!("{text}: {why}") }
}

/// What the helper's answer to `ask` means for you. `why`, `seconds` and `whose` are the
/// helper's own when it gave them.
#[must_use]
pub fn answered(ask: Ask, result: &str, why: &str, seconds: Option<u64>, whose_: &str) -> Said {
   let thing = if ask == Ask::Clip { "Clip" } else { "Recording" };
   let nothing = if ask == Ask::Clip { "Nothing to clip" } else { "Nothing to record" };
   match result {
      "saving" => Said {
         now:  None,
         wait: Some((Kind::Clip, SAVE_WAIT_MS)),
      },
      "recording-next" => {
         let length = seconds.unwrap_or(30).clamp(1, LONGEST_S);
         Said {
            now:  Some(format!("No replay was kept, so this clips the next {length} s of {}", whose(whose_))),
            wait: Some((Kind::Clip, length * 1000 + NEXT_EXTRA_MS)),
         }
      },
      "recording" => say(format!("Recording {}. Press Record again to stop and save it", whose(whose_))),
      "stopping" => Said {
         now:  None,
         wait: Some((Kind::Recording, STOP_WAIT_MS)),
      },
      "not-recording" => say("Nothing is recording"),
      "busy" => say(with_why(&format!("{thing} not started"), why)),
      "disk-low" => say(format!("{thing} not saved: disk low")),
      "failed" => say(with_why(&format!("{thing} not saved"), why)),
      "not-in-call" => say(format!("{nothing}: you're not in a call")),
      "not-live" => say(format!("{nothing}: you're not live or watching a stream")),
      "not-watching" => say(format!("{nothing}: you're not watching a stream")),
      "no-picture" => say(with_why(nothing, why)),
      "unsupported" => say("The desktop clips helper isn't running"),
      other => say(with_why(&format!("{thing}: {other}"), why)),
   }
}

/// `30 s`, `2 min`, `1 min 5 s`.
#[must_use]
pub fn length(seconds: f64) -> String {
   let whole = seconds.max(0.0).round() as u64;
   match (whole / 60, whole % 60) {
      (0, s) => format!("{s} s"),
      (m, 0) => format!("{m} min"),
      (m, s) => format!("{m} min {s} s"),
   }
}

/// `31 MB`, or one decimal under 10 MB.
#[must_use]
pub fn size(megabytes: f64) -> String {
   if megabytes < 10.0 { format!("{megabytes:.1} MB") } else { format!("{megabytes:.0} MB") }
}

/// "Clip saved: NAME (30 s, 31 MB)".
#[must_use]
pub fn saved(kind: Kind, name: &str, seconds: Option<f64>, megabytes: f64) -> String {
   let what = if kind == Kind::Clip { "Clip saved" } else { "Recording saved" };
   let facts = match seconds {
      Some(seconds) if seconds > 0.0 => format!("{}, {}", length(seconds), size(megabytes)),
      _ => size(megabytes),
   };
   format!("{what}: {name} ({facts})")
}

/// Said when no file came in the helper's own time: it may still have saved one, and says on
/// the desktop either way.
#[must_use]
pub fn unconfirmed(kind: Kind) -> String {
   let what = if kind == Kind::Clip { "clip" } else { "recording" };
   format!("Couldn't confirm the {what} was saved (the desktop notification says if it was)")
}

/// Whether a file saved `age_ms` before `read` (both on this plugin's clock) came after `pressed`.
#[must_use]
pub fn after_press(pressed: u64, read: u64, age_ms: u64) -> bool {
   read.saturating_sub(age_ms) + SLACK_MS >= pressed
}

/// Whether a file saved `age_ms` before `read` can be the press's: after it within the clocks'
/// slack when the newest file before the press is `known` (and left out), else strictly after.
#[must_use]
pub fn accepts(pressed: u64, read: u64, age_ms: u64, known: bool) -> bool {
   if known { after_press(pressed, read, age_ms) } else { read.saturating_sub(age_ms) >= pressed }
}

/// When the buttons show: always, or in a call and while a recording runs (to stop it after the
/// call).
#[must_use]
pub fn buttons_shown(always: bool, in_call: bool, recording: bool) -> bool {
   always || in_call || recording
}

/// The helper's port from the setting: 1 to 65535, else HaloBridge's.
#[must_use]
pub fn port(value: f64) -> u16 {
   if value.is_finite() && (1.0..=65535.0).contains(&value) { value as u16 } else { 47836 }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn slash_words() {
      assert_eq!(slash(""), Some(Ask::Clip));
      assert_eq!(slash("  "), Some(Ask::Clip));
      assert_eq!(slash("Record"), Some(Ask::Record));
      assert_eq!(slash("stop"), Some(Ask::Stop));
      assert_eq!(slash("post it"), None);
      assert_eq!(Ask::Stop.route(), "record/stop");
   }

   #[test]
   fn a_clip_of_the_last_seconds_waits_for_its_file() {
      let said = answered(Ask::Clip, "saving", "", Some(30), "mine");
      assert_eq!(said.now, None);
      assert_eq!(said.wait, Some((Kind::Clip, SAVE_WAIT_MS)));
   }

   #[test]
   fn the_next_seconds_say_so_and_wait_longer() {
      let said = answered(Ask::Clip, "recording-next", "", Some(60), "watched");
      assert_eq!(said.now.as_deref(), Some("No replay was kept, so this clips the next 60 s of the stream you watch"));
      assert_eq!(said.wait, Some((Kind::Clip, 85_000)));
      assert_eq!(answered(Ask::Clip, "recording-next", "", Some(9_999), "").wait, Some((Kind::Clip, 145_000)));
   }

   #[test]
   fn refusals_read_as_the_helper_says_them() {
      let text = |ask, result, why| answered(ask, result, why, None, "").now.unwrap();
      assert_eq!(text(Ask::Clip, "disk-low", "LOW: free space 37 GiB"), "Clip not saved: disk low");
      assert_eq!(text(Ask::Record, "disk-low", ""), "Recording not saved: disk low");
      assert_eq!(text(Ask::Clip, "not-in-call", ""), "Nothing to clip: you're not in a call");
      assert_eq!(text(Ask::Clip, "not-live", ""), "Nothing to clip: you're not live or watching a stream");
      assert_eq!(text(Ask::Record, "not-watching", ""), "Nothing to record: you're not watching a stream");
      assert_eq!(text(Ask::Clip, "no-picture", "pop the stream out"), "Nothing to clip: pop the stream out");
      assert_eq!(text(Ask::Clip, "busy", "the last clip is still being saved"), "Clip not started: the last clip is still being saved");
      assert_eq!(text(Ask::Clip, "failed", " "), "Clip not saved");
      assert_eq!(text(Ask::Clip, "unsupported", "x"), "The desktop clips helper isn't running");
      assert_eq!(text(Ask::Clip, "bad-request", "odd"), "Clip: bad-request: odd");
      assert_eq!(text(Ask::Stop, "not-recording", ""), "Nothing is recording");
   }

   #[test]
   fn recording_starts_and_stops() {
      let said = answered(Ask::Record, "recording", "", None, "mine");
      assert_eq!(said.now.as_deref(), Some("Recording your stream. Press Record again to stop and save it"));
      assert_eq!(said.wait, None);
      assert_eq!(answered(Ask::Record, "stopping", "", None, "").wait, Some((Kind::Recording, STOP_WAIT_MS)));
   }

   #[test]
   fn saved_names_the_file() {
      assert_eq!(saved(Kind::Clip, "My stream clip 2026-12-12 16.05.11.mp4", Some(30.02), 31.4),
                 "Clip saved: My stream clip 2026-12-12 16.05.11.mp4 (30 s, 31 MB)");
      assert_eq!(saved(Kind::Recording, "r.mp4", Some(303.0), 4.25), "Recording saved: r.mp4 (5 min 3 s, 4.2 MB)");
      assert_eq!(saved(Kind::Clip, "c.mp4", None, 0.0), "Clip saved: c.mp4 (0.0 MB)");
      assert_eq!(length(120.2), "2 min");
      assert_eq!(unconfirmed(Kind::Recording), "Couldn't confirm the recording was saved (the desktop notification says if it was)");
      assert_eq!(Kind::of(Kind::Recording.name()), Some(Kind::Recording));
   }

   #[test]
   fn files_from_before_the_press_are_not_this_press() {
      assert!(after_press(10_000, 12_000, 1_000));
      assert!(after_press(10_000, 10_400, 1_000));
      assert!(!after_press(10_000, 12_000, 5_000));
      assert!(!after_press(10_000, 500, 1_000_000));
      assert!(accepts(10_000, 10_400, 1_000, true));
      assert!(!accepts(10_000, 10_400, 1_000, false));
      assert!(accepts(10_000, 12_000, 1_000, false));
   }

   #[test]
   fn shown_and_port() {
      assert!(buttons_shown(true, false, false));
      assert!(buttons_shown(false, true, false));
      assert!(buttons_shown(false, false, true));
      assert!(!buttons_shown(false, false, false));
      assert_eq!(port(47836.0), 47836);
      assert_eq!(port(0.0), 47836);
      assert_eq!(port(f64::NAN), 47836);
      assert_eq!(port(48000.9), 48000);
   }
}
