//! When Do Not Disturb While Gaming changes your status and what it puts back, with no Sunbird
//! calls, so it tests on the host.

/// One of Discord's sessions for your account, as `SESSIONS_REPLACE` lists them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
   pub id:     String,
   pub status: String,
   /// Names of its "Playing" activities (type 0).
   pub games:  Vec<String>,
}

/// What the plugin set aside when it set the chosen status, kept on disk so a restart mid-game
/// still knows what to put back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hold {
   /// The status it replaced (`online` or `idle`, or `invisible` when that is allowed).
   pub previous: String,
   /// When it set the chosen status (ms).
   pub since:    u64,
   /// You changed your status yourself while it held, so it puts nothing back.
   pub touched:  bool,
   /// The status the plugin set (`dnd` for holds saved before this was stored).
   pub target:   String,
}

/// A hold older than this is dropped without putting anything back: Discord has been closed for
/// a long time, and the status you have now is yours.
pub const MAX_HOLD_MS: u64 = 24 * 60 * 60 * 1000;

#[must_use]
pub fn encode(hold: &Hold) -> String {
   format!("\"{}|{}|{}|{}\"", hold.previous, hold.since, u8::from(hold.touched), hold.target)
}

#[must_use]
pub fn decode(stored: &str) -> Option<Hold> {
   let inner = stored.trim().strip_prefix('"')?.strip_suffix('"')?;
   let mut parts = inner.split('|');
   let previous = known(parts.next()?)?.to_owned();
   let since = parts.next()?.parse().ok()?;
   let touched = match parts.next()? {
      "0" => false,
      "1" => true,
      _ => return None,
   };
   // Holds saved before the target was stored were always Do Not Disturb.
   let target = match parts.next() {
      Some(target) => known(target)?.to_owned(),
      None => "dnd".to_owned(),
   };
   parts.next().is_none().then_some(Hold {
      previous,
      since,
      touched,
      target,
   })
}

/// `status` when it is one of the four a person picks.
#[must_use]
pub fn known(status: &str) -> Option<&'static str> {
   ["online", "idle", "dnd", "invisible"].into_iter().find(|known| *known == status)
}

/// The names in the "Ignore" setting: comma or newline separated, trimmed, lowercase.
#[must_use]
pub fn ignore_list(setting: &str) -> Vec<String> {
   setting
      .split([',', '\n'])
      .map(|name| name.trim().to_lowercase())
      .filter(|name| !name.is_empty())
      .collect()
}

/// The game you are playing, from your sessions: this computer's session only, or every session
/// (`everywhere`). Games named in `ignore` don't count.
#[must_use]
pub fn game_of(sessions: &[Session], mine: Option<&str>, everywhere: bool, ignore: &[String]) -> Option<String> {
   sessions
      .iter()
      .filter(|session| if everywhere { true } else { mine.is_some_and(|mine| session.id == mine) })
      .flat_map(|session| session.games.iter())
      .find(|game| !ignore.contains(&game.trim().to_lowercase()))
      .cloned()
}

/// The status Discord shows for you: the `all` session's, else this computer's, else the first.
#[must_use]
pub fn status_of(sessions: &[Session], mine: Option<&str>) -> Option<String> {
   sessions
      .iter()
      .find(|session| session.id == "all")
      .or_else(|| mine.and_then(|mine| sessions.iter().find(|session| session.id == mine)))
      .or_else(|| sessions.first())
      .map(|session| session.status.clone())
      .filter(|status| !status.is_empty())
}

/// What the timer does now.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
   Wait,
   /// A game has run long enough: try to set Do Not Disturb.
   Start,
   /// No game for long enough while holding: put the status back (or drop a touched hold).
   End,
   /// The hold is too old: forget it without changing anything.
   Forget,
}

/// The step for the time `now`, given the hold, since when a game has been seen (none: no game),
/// since when none has been seen (none: a game is on), whether a start was already tried for this
/// game, the two delays, and when the plugin started (only a hold from before that can be stale).
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn step(
   started: u64,
   hold: Option<&Hold>,
   game_since: Option<u64>,
   quiet_since: Option<u64>,
   tried: bool,
   now: u64,
   start_after: u64,
   end_after: u64,
) -> Step {
   if let Some(hold) = hold {
      // A stale hold (set before this run, Discord closed for a long time) is forgotten; never one
      // set during this run, however long its game ran, nor one whose game still runs.
      if hold.since < started && game_since.is_none() && now.saturating_sub(hold.since) > MAX_HOLD_MS {
         return Step::Forget;
      }
      if game_since.is_none() && quiet_since.is_some_and(|since| now.saturating_sub(since) >= end_after) {
         return Step::End;
      }
      return Step::Wait;
   }
   match game_since {
      Some(since) if !tried && now.saturating_sub(since) >= start_after => Step::Start,
      _ => Step::Wait,
   }
}

/// The status to set aside when a game starts, given the status you have now and the one the
/// settings picked to set, or none to change nothing: already that status, or Invisible (the
/// chosen status would show you) unless allowed.
#[must_use]
pub fn set_aside(status: &str, invisible_too: bool, target: &str) -> Option<&'static str> {
   let current = known(status)?;
   let chosen = known(target)?;
   if current == chosen || (current == "invisible" && !invisible_too) {
      None
   } else {
      Some(current)
   }
}

/// The status to put back when the game ends, given what Discord has now, or none: you changed it
/// yourself while playing (it isn't the chosen status any more, or you touched it on the way).
#[must_use]
pub fn put_back(hold: &Hold, status_now: &str) -> Option<String> {
   (!hold.touched && status_now == hold.target).then(|| hold.previous.clone())
}

/// Whether a status Discord reported means you changed it yourself while it held. `confirmed`:
/// Discord has reported the chosen status since the plugin set it, so a different status after
/// that is new, not a report from before the change.
#[must_use]
pub fn touches(hold: &Hold, reported: &str, confirmed: bool) -> bool {
   !hold.touched && confirmed && known(reported).is_some() && reported != hold.target
}

/// Whether you picked another status while a game was starting (before the plugin acted): the
/// status Discord reported when the game was first seen, and the one it reports now.
#[must_use]
pub fn picked_while_starting(at_start: Option<&str>, reported: Option<&str>) -> bool {
   matches!((at_start, reported), (Some(before), Some(now)) if before != now && known(now).is_some())
}

/// The settings body for `status`.
#[must_use]
pub fn body(status: &str) -> String {
   format!("{{\"status\":\"{status}\"}}")
}

#[cfg(test)]
mod tests {
   use super::*;

   fn session(id: &str, status: &str, games: &[&str]) -> Session {
      Session { id: id.into(), status: status.into(), games: games.iter().map(|game| (*game).to_owned()).collect() }
   }

   const S: u64 = 1000;

   #[test]
   fn holds_round_trip() {
      let hold = Hold { previous: "idle".into(), since: 42, touched: true, target: "idle".into() };
      assert_eq!(decode(&encode(&hold)), Some(hold));
      for bad in ["", "\"online|x|0\"", "\"busy|1|0\"", "\"online|1|2\"", "\"online|1|0|9\"", "online|1|0"] {
         assert_eq!(decode(bad), None, "{bad}");
      }
      assert_eq!(
         decode("\"online|7|0\""),
         Some(Hold { previous: "online".into(), since: 7, touched: false, target: "dnd".into() }),
         "holds saved before the target was stored were Do Not Disturb"
      );
   }

   #[test]
   fn games_from_sessions() {
      let sessions = [
         session("all", "online", &["Portal 2"]),
         session("me", "online", &["Spotify Thing"]),
         session("other", "online", &["Portal 2"]),
      ];
      assert_eq!(game_of(&sessions, Some("me"), false, &[]), Some("Spotify Thing".into()));
      assert_eq!(game_of(&sessions, Some("me"), false, &ignore_list("spotify thing")), None);
      assert_eq!(game_of(&sessions, Some("me"), true, &ignore_list("Spotify Thing, x")), Some("Portal 2".into()));
      assert_eq!(game_of(&sessions, None, false, &[]), None, "no session of its own known yet");
      assert_eq!(game_of(&[session("all", "dnd", &[])], Some("me"), true, &[]), None);
   }

   #[test]
   fn status_prefers_all() {
      let sessions = [session("me", "idle", &[]), session("all", "dnd", &[])];
      assert_eq!(status_of(&sessions, Some("me")).as_deref(), Some("dnd"));
      assert_eq!(status_of(&sessions[..1], Some("me")).as_deref(), Some("idle"));
      assert_eq!(status_of(&[], Some("me")), None);
   }

   #[test]
   fn starts_after_the_delay_once() {
      assert_eq!(step(0, None, Some(0), None, false, 9 * S, 10 * S, 30 * S), Step::Wait);
      assert_eq!(step(0, None, Some(0), None, false, 10 * S, 10 * S, 30 * S), Step::Start);
      assert_eq!(step(0, None, Some(0), None, true, 60 * S, 10 * S, 30 * S), Step::Wait, "tried for this game");
      assert_eq!(step(0, None, None, Some(0), false, 60 * S, 10 * S, 30 * S), Step::Wait);
   }

   #[test]
   fn ends_after_the_quiet_delay() {
      let hold = Hold { previous: "online".into(), since: 0, touched: false, target: "dnd".into() };
      assert_eq!(step(0, Some(&hold), Some(5 * S), None, true, 100 * S, 10 * S, 30 * S), Step::Wait);
      assert_eq!(step(0, Some(&hold), None, Some(80 * S), true, 100 * S, 10 * S, 30 * S), Step::Wait);
      assert_eq!(step(0, Some(&hold), None, Some(70 * S), true, 100 * S, 10 * S, 30 * S), Step::End);
      assert_eq!(step(0, Some(&hold), None, None, true, 100 * S, 10 * S, 30 * S), Step::Wait, "nothing known yet");
      assert_eq!(step(1, Some(&hold), None, Some(MAX_HOLD_MS - 40 * S), true, MAX_HOLD_MS + 1, 10 * S, 30 * S), Step::Forget);
      assert_eq!(
         step(0, Some(&hold), None, Some(MAX_HOLD_MS - 40 * S), true, MAX_HOLD_MS + 1, 10 * S, 30 * S),
         Step::End,
         "a hold set during this run is put back, however long its game ran"
      );
      assert_eq!(
         step(0, Some(&hold), Some(0), None, true, MAX_HOLD_MS + 1, 10 * S, 30 * S),
         Step::Wait,
         "a game running for over a day keeps its hold"
      );
   }

   #[test]
   fn never_overrides_his_own_choice() {
      assert_eq!(set_aside("online", false, "dnd"), Some("online"));
      assert_eq!(set_aside("idle", false, "dnd"), Some("idle"));
      assert_eq!(set_aside("dnd", false, "dnd"), None, "already Do Not Disturb");
      assert_eq!(set_aside("invisible", false, "dnd"), None, "Do Not Disturb would show you");
      assert_eq!(set_aside("invisible", true, "dnd"), Some("invisible"));
      assert_eq!(set_aside("", false, "dnd"), None);
      assert_eq!(set_aside("idle", false, "idle"), None, "already Idle");
      assert_eq!(set_aside("online", false, "idle"), Some("online"));
      assert_eq!(set_aside("invisible", false, "idle"), None, "Idle would show you too");

      let hold = Hold { previous: "online".into(), since: 0, touched: false, target: "dnd".into() };
      assert_eq!(put_back(&hold, "dnd").as_deref(), Some("online"));
      assert_eq!(put_back(&hold, "idle"), None, "you picked Idle while playing");
      assert_eq!(put_back(&Hold { touched: true, ..hold.clone() }, "dnd"), None, "you changed it and back");

      let idle_hold = Hold { target: "idle".into(), ..hold };
      assert_eq!(put_back(&idle_hold, "idle").as_deref(), Some("online"));
      assert_eq!(put_back(&idle_hold, "dnd"), None, "you picked Do Not Disturb while playing");
   }

   #[test]
   fn status_reports_after_confirmation_touch() {
      let hold = Hold { previous: "online".into(), since: 0, touched: false, target: "dnd".into() };
      assert!(!touches(&hold, "online", false), "not confirmed: may be from before the change");
      assert!(touches(&hold, "online", true));
      assert!(touches(&hold, "idle", true), "picked Idle, even if you go back to DND later");
      assert!(!touches(&hold, "dnd", true));
      assert!(!touches(&hold, "offline", true), "not a status you pick");
      assert!(!touches(&Hold { touched: true, ..hold.clone() }, "idle", true));

      let idle_hold = Hold { target: "idle".into(), ..hold };
      assert!(!touches(&idle_hold, "idle", true), "still the chosen status");
      assert!(touches(&idle_hold, "dnd", true), "picked Do Not Disturb while held at Idle");
   }

   #[test]
   fn a_choice_while_the_game_starts_wins() {
      assert!(picked_while_starting(Some("online"), Some("idle")));
      assert!(!picked_while_starting(Some("online"), Some("online")));
      assert!(!picked_while_starting(None, Some("idle")), "nothing known when it started");
      assert!(!picked_while_starting(Some("online"), Some("offline")));
   }

   #[test]
   fn ignore_setting() {
      assert_eq!(ignore_list(" A, b ,\nC,,"), vec!["a", "b", "c"]);
      assert!(ignore_list("").is_empty());
   }

   #[test]
   fn settings_body() {
      assert_eq!(body("dnd"), "{\"status\":\"dnd\"}");
   }
}
