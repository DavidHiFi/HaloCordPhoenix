//! When Streamer Mode on Go Live turns Streamer Mode on and off, with no Sunbird calls, so it
//! tests on the host.

/// Whether Halo is live after a voice state, or none when the voice state is someone else's.
/// `channel` is whether it has a channel (none: he left voice, which ends any stream).
#[must_use]
pub fn own_live(event_user: Option<u64>, me: u64, channel: bool, self_stream: Option<bool>) -> Option<bool> {
   if me == 0 || event_user != Some(me) {
      return None;
   }
   Some(channel && self_stream.unwrap_or(false))
}

/// What to do with Streamer Mode now, from whether Halo is live, the plugin's switch and whether
/// it holds Streamer Mode.
#[derive(Debug, PartialEq, Eq)]
pub enum Turn {
   On,
   Off,
   Stay,
}

/// `refused`: this Sunbird already said no during this stream, so it isn't asked again until the
/// next one.
#[must_use]
pub fn turn(live: bool, enabled: bool, holding: bool, refused: bool) -> Turn {
   match (live && enabled, holding) {
      (true, false) if !refused => Turn::On,
      (false, true) => Turn::Off,
      _ => Turn::Stay,
   }
}

/// The Sunbird tweak that holds Streamer Mode on while any plugin holds it. A Sunbird without it
/// answers `not-found-in-this-build`.
pub const TWEAK: &str = "streamer-mode";

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn only_his_own_voice_state() {
      assert_eq!(own_live(Some(7), 7, true, Some(true)), Some(true));
      assert_eq!(own_live(Some(7), 7, true, Some(false)), Some(false));
      assert_eq!(own_live(Some(7), 7, true, None), Some(false));
      assert_eq!(own_live(Some(7), 7, false, Some(true)), Some(false), "left voice: the stream is over");
      assert_eq!(own_live(Some(8), 7, true, Some(true)), None);
      assert_eq!(own_live(None, 7, true, Some(true)), None);
      assert_eq!(own_live(Some(0), 0, true, Some(true)), None, "no account yet");
   }

   #[test]
   fn turns_with_the_stream() {
      assert_eq!(turn(true, true, false, false), Turn::On);
      assert_eq!(turn(true, true, true, false), Turn::Stay);
      assert_eq!(turn(false, true, true, false), Turn::Off);
      assert_eq!(turn(false, true, false, false), Turn::Stay);
      assert_eq!(turn(true, false, true, false), Turn::Off, "switched off while live");
      assert_eq!(turn(true, false, false, false), Turn::Stay);
      assert_eq!(turn(true, true, false, true), Turn::Stay, "refused once this stream: not asked again");
   }
}
