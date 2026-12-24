//! Call preferences' decisions, with no Discord in them: what to do when this client joins a call,
//! whose stream to open, whether Discord's command runner can be trusted with a watch, and how to
//! read the Yapfast values and Discord's saved per-person audio settings.

use std::collections::HashMap;

/// How many streams a call opens by itself, as HaloCord Yapfast's `voice::MOST_WATCHED`.
pub const MOST_WATCHED: usize = 4;

/// This client's own mute and deafen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Own {
   pub mute: bool,
   pub deaf: bool,
}

/// One of Discord's own voice toggles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
   Mute,
   Deaf,
}

impl Toggle {
   /// The command that flips it.
   #[must_use]
   pub const fn command(self) -> &'static str {
      match self {
         Self::Mute => "toggle_self_mute",
         Self::Deaf => "toggle_self_deaf",
      }
   }
}

/// The next toggle that brings a call just joined to the way Halo starts calls, or None once it
/// is there. Deafen on join wins over unmute on join. Unmuting also undeafens first, since
/// Yapfast always joined hearing; with both off the call is left as Discord joined it.
#[must_use]
pub const fn join_step(own: Own, unmute: bool, deafen: bool) -> Option<Toggle> {
   if deafen {
      return if own.deaf { None } else { Some(Toggle::Deaf) };
   }
   if !unmute {
      return None;
   }
   if own.deaf {
      Some(Toggle::Deaf)
   } else if own.mute {
      Some(Toggle::Mute)
   } else {
      None
   }
}

/// What this client's own voice did, from its voice state before and after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
   /// Into a call, from none or from another channel.
   Joined,
   Left,
   Stayed,
}

#[must_use]
pub fn moved(before: Option<u64>, after: Option<u64>) -> Move {
   match (before, after) {
      (_, Some(now)) if before != Some(now) => Move::Joined,
      (Some(_), None) => Move::Left,
      _ => Move::Stayed,
   }
}

/// When a stream may be opened through Discord's `watch_stream`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchMode {
   /// Only on Halo's own Sunbird build, whose command runner works inside Discord's runtime.
   /// There is no "always": on the standard build the command can close Discord mid-call.
   Safe,
   Never,
}

/// Whether the running Sunbird is Halo's private build (patch #12, commands run inside Discord's
/// runtime): its version ends in `-halo` or `-halo<n>` (`build.sh` sets
/// `2026.12.10.1147-771cf46b-halo`). Upstream versions are `<date>-<hash>`, with `-pre.<run>`
/// on the prerelease channel.
#[must_use]
pub fn private_build(version: &str) -> bool {
   version.rsplit('-').next().is_some_and(|last| {
      last.strip_prefix("halo").is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_digit()))
   })
}

/// Whether a watch goes through Discord's command, or only a note for Halo: only where commands
/// run inside Discord's runtime (`commands_safe`).
#[must_use]
pub fn may_watch(mode: WatchMode, commands_safe: bool) -> bool {
   match mode {
      WatchMode::Safe => commands_safe,
      WatchMode::Never => false,
   }
}

/// Discord user ids from text: digits runs of 17 to 20, so `<@123...>`, commas, spaces and new
/// lines all work. Each id once, in the order given.
#[must_use]
pub fn ids(text: &str) -> Vec<u64> {
   let mut out = Vec::new();
   for run in text.split(|ch: char| !ch.is_ascii_digit()) {
      if (17..=20).contains(&run.len())
         && let Ok(id) = run.parse::<u64>()
         && !out.contains(&id)
      {
         out.push(id);
      }
   }
   out
}

/// Whether `user`'s stream, just live in Halo's call, should open (or be pointed out).
#[must_use]
pub fn wants(user: u64, me: u64, auto_watch: bool, people: &[u64]) -> bool {
   user != me && (auto_watch || people.contains(&user))
}

/// The key Discord names a stream by: a server's channel or a DM call.
#[must_use]
pub fn stream_key(guild: u64, channel: u64, user: u64) -> String {
   if guild == 0 {
      format!("call:{channel}:{user}")
   } else {
      format!("guild:{guild}:{channel}:{user}")
   }
}

/// What to do about one stream that just went live in Halo's call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Live {
   Watch,
   /// Tell Halo it is there, since opening it might close Discord.
   Note,
   /// Wanted, but the call already opened [`MOST_WATCHED`]: stays waiting for a slot.
   Full,
   Nothing,
}

/// Decides one stream: not wanted, already handled this time they went live, or the call
/// already opened [`MOST_WATCHED`] streams.
#[must_use]
pub fn on_live(wanted: bool, handled: bool, opened: usize, can_watch: bool) -> Live {
   if !wanted || handled {
      Live::Nothing
   } else if !can_watch {
      Live::Note
   } else if opened >= MOST_WATCHED {
      Live::Full
   } else {
      Live::Watch
   }
}

// ── What Yapfast saved ─────────────────────────────────────────────────────────

/// HaloCord Yapfast's per-person call settings, as the carry-over text holds them: one kind per
/// line, `volume <id>=<level> ...`, `stream-volume <id>=<level> ...`, `mute <id> ...`,
/// `soundboard-mute <id> ...`, `video-off <id> ...`. Levels are Discord's own unit: the gain in
/// percent (100 as they come, 0 silent, 199.5 for the slider's 200%), which is Yapfast's gain
/// times 100.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CarryOver {
   pub volumes:         Vec<(u64, f64)>,
   pub stream_volumes:  Vec<(u64, f64)>,
   pub mutes:           Vec<u64>,
   pub soundboard_mutes: Vec<u64>,
   pub video_off:       Vec<u64>,
}

/// The loudest Discord keeps a person or a stream: its slider's 200%, 6 dB over 100.
pub const LOUDEST: f64 = 199.526_23;

impl CarryOver {
   /// Reads the text; unknown lines and malformed entries are skipped. Levels are kept within
   /// 0 and [`LOUDEST`] (Yapfast's booster went past it; the engine's call-voice boost covers
   /// that).
   #[must_use]
   pub fn parse(text: &str) -> Self {
      let mut out = Self::default();
      for line in text.lines() {
         let mut words = line.split_whitespace();
         let Some(kind) = words.next() else {
            continue;
         };
         let words: Vec<&str> = words.collect();
         let levels = || {
            words
               .iter()
               .filter_map(|word| {
                  let (id, level) = word.split_once('=')?;
                  let id = id.parse::<u64>().ok()?;
                  let level = level.parse::<f64>().ok().filter(|level| level.is_finite())?;
                  Some((id, level.clamp(0.0, LOUDEST)))
               })
               .collect::<Vec<_>>()
         };
         let people = || words.iter().filter_map(|word| word.parse::<u64>().ok()).collect::<Vec<_>>();
         match kind {
            "volume" => out.volumes.extend(levels()),
            "stream-volume" => out.stream_volumes.extend(levels()),
            "mute" => out.mutes.extend(people()),
            "soundboard-mute" => out.soundboard_mutes.extend(people()),
            "video-off" => out.video_off.extend(people()),
            _ => {},
         }
      }
      out
   }

   #[must_use]
   pub fn is_empty(&self) -> bool {
      self.volumes.is_empty()
         && self.stream_volumes.is_empty()
         && self.mutes.is_empty()
         && self.soundboard_mutes.is_empty()
         && self.video_off.is_empty()
   }
}

// ── Discord's saved per-person audio settings ──────────────────────────────────

/// One person's entry in Discord's synced `audio_context_settings`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Audio {
   pub muted:            bool,
   /// Gain in percent; 0 when the field is left out (protobuf leaves zero out).
   pub volume:           f64,
   pub soundboard_muted: bool,
}

/// Discord's saved audio settings by person: voices, then streams.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
   pub voices:  HashMap<u64, Audio>,
   pub streams: HashMap<u64, Audio>,
}

enum Field<'a> {
   Varint(u64),
   Fixed64([u8; 8]),
   Fixed32([u8; 4]),
   Bytes(&'a [u8]),
}

fn varint(buf: &[u8], at: &mut usize) -> Option<u64> {
   let mut out = 0u64;
   for shift in (0..64).step_by(7) {
      let byte = *buf.get(*at)?;
      *at += 1;
      out |= u64::from(byte & 0x7f) << shift;
      if byte & 0x80 == 0 {
         return Some(out);
      }
   }
   None
}

/// A protobuf message's fields, or None when it is cut short.
fn fields(buf: &[u8]) -> Option<Vec<(u64, Field<'_>)>> {
   let mut at = 0;
   let mut out = Vec::new();
   while at < buf.len() {
      let key = varint(buf, &mut at)?;
      let field = match key & 7 {
         0 => Field::Varint(varint(buf, &mut at)?),
         1 => {
            let bytes = buf.get(at..at + 8)?;
            at += 8;
            Field::Fixed64(bytes.try_into().ok()?)
         },
         2 => {
            let len = usize::try_from(varint(buf, &mut at)?).ok()?;
            let bytes = buf.get(at..at.checked_add(len)?)?;
            at += len;
            Field::Bytes(bytes)
         },
         5 => {
            let bytes = buf.get(at..at + 4)?;
            at += 4;
            Field::Fixed32(bytes.try_into().ok()?)
         },
         _ => return None,
      };
      out.push((key >> 3, field));
   }
   Some(out)
}

fn audio(buf: &[u8]) -> Option<Audio> {
   let mut out = Audio::default();
   for (number, field) in fields(buf)? {
      match (number, field) {
         (1, Field::Varint(on)) => out.muted = on != 0,
         (2, Field::Fixed32(bytes)) => out.volume = f64::from(f32::from_le_bytes(bytes)),
         (4, Field::Varint(on)) => out.soundboard_muted = on != 0,
         _ => {},
      }
   }
   Some(out)
}

/// Reads `audio_context_settings` (field 16) out of Discord's `PreloadedUserSettings`, as
/// Phoenix caches it (`user_settings_proto`, `settings.preloaded`): `user` (1) and `stream` (2),
/// each a map from a user id (fixed64) to an `AudioContextSetting` (muted 1, volume 2, modified
/// 3, soundboard muted 4). None when the bytes don't read as protobuf.
#[must_use]
pub fn saved_audio(settings: &[u8]) -> Option<Saved> {
   let mut out = Saved::default();
   for (number, field) in fields(settings)? {
      let (16, Field::Bytes(contexts)) = (number, field) else {
         continue;
      };
      for (kind, entry) in fields(contexts)? {
         let Field::Bytes(entry) = entry else {
            continue;
         };
         let mut user = None;
         let mut setting = Audio::default();
         for (number, field) in fields(entry)? {
            match (number, field) {
               (1, Field::Fixed64(bytes)) => user = Some(u64::from_le_bytes(bytes)),
               (1, Field::Varint(id)) => user = Some(id),
               (2, Field::Bytes(bytes)) => setting = audio(bytes)?,
               _ => {},
            }
         }
         let Some(user) = user else {
            continue;
         };
         match kind {
            1 => out.voices.insert(user, setting),
            2 => out.streams.insert(user, setting),
            _ => None,
         };
      }
   }
   Some(out)
}

// ── Discord's volume commands ──────────────────────────────────────────────────

/// The unit Phoenix's `local_volume` answers in, found by comparing its answers with the
/// saved settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
   /// Gain in percent, as saved.
   Percent,
   /// Gain, 1.0 as they come.
   Gain,
   /// The slider's position, 0 to 200 (Discord's perceptual scale).
   Slider,
}

impl Unit {
   /// The smallest difference that counts in this unit.
   const fn step(self) -> f64 {
      match self {
         Self::Percent | Self::Slider => 0.05,
         Self::Gain => 0.0005,
      }
   }

   /// Whether `answered` is `want` within rounding (Discord keeps an f32). Silence matches
   /// only silence: when either is 0 both must be.
   #[must_use]
   pub fn same(self, answered: f64, want: f64) -> bool {
      if want <= 0.0 || answered <= 0.0 {
         return want.abs() < 1e-9 && answered.abs() < 1e-9;
      }
      (answered - want).abs() <= self.step() + want.abs() * 0.002
   }

   /// `percent` (the saved unit) in this unit.
   #[must_use]
   pub fn in_unit(self, percent: f64) -> f64 {
      match self {
         Self::Percent => percent,
         Self::Gain => percent / 100.0,
         Self::Slider => slider(percent),
      }
   }
}

/// Discord's slider position for a gain in percent: from 0 to 100 it spans -50 dB to 0 dB, from
/// 100 to 200 it adds up to 6 dB.
#[must_use]
pub fn slider(percent: f64) -> f64 {
   if percent <= 0.0 {
      return 0.0;
   }
   let db = 20.0 * (percent / 100.0).log10();
   let position = if db > 0.0 { 100.0 + db / 6.0 * 100.0 } else { (db + 50.0) * 2.0 };
   position.clamp(0.0, 200.0)
}

/// How one write of a level went, from what was read before and after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attempt {
   /// The level reads as asked, and the voice (for a stream write) did not move.
   Set,
   /// Nothing moved: the shape was refused or ignored, so another may be tried.
   Untouched,
   /// Something moved the wrong way, or could not be read: put it back and stop.
   Wrong,
}

/// Judges a write. `voice` is `(before, after)` of the person's voice level for a stream write,
/// None for a voice write.
#[must_use]
pub fn attempt(
   unit: Unit,
   want: f64,
   before: f64,
   after: Option<f64>,
   voice: Option<(f64, Option<f64>)>,
) -> Attempt {
   let voice_kept = match voice {
      None => true,
      Some((before, after)) => after.is_some_and(|after| unit.same(after, before)),
   };
   match after {
      Some(after) if voice_kept && unit.same(after, want) => Attempt::Set,
      Some(after) if voice_kept && unit.same(after, before) => Attempt::Untouched,
      _ => Attempt::Wrong,
   }
}

/// Whether the join may be toggled: only when this session's own join event was seen
/// (`at_join`) and Halo's mute and deafen are still as it showed. A press since, or a join whose
/// event wasn't this session's (unknown before the first READY), is left alone.
#[must_use]
pub fn may_toggle_join(at_join: Option<Own>, now: Own) -> bool {
   at_join.is_some_and(|at_join| at_join == now)
}

/// The one unit every `(saved percent, answered)` pair agrees on, or None when they agree on
/// none or on more than one. At least two pairs are needed.
#[must_use]
pub fn unit_of(pairs: &[(f64, f64)]) -> Option<Unit> {
   if pairs.len() < 2 {
      return None;
   }
   let fits: Vec<Unit> = [Unit::Percent, Unit::Gain, Unit::Slider]
      .into_iter()
      .filter(|unit| {
         pairs.iter().all(|&(saved, answered)| unit.same(answered, unit.in_unit(saved)))
      })
      .collect();
   match fits.as_slice() {
      [unit] => Some(*unit),
      _ => None,
   }
}

/// People whose saved level tells the units apart: neither silent nor as they come, and not
/// among `skip` (the people about to change).
#[must_use]
pub fn calibration(saved: &HashMap<u64, Audio>, skip: &[u64], most: usize) -> Vec<(u64, f64)> {
   let mut out: Vec<(u64, f64)> = saved
      .iter()
      .filter(|(user, audio)| {
         !skip.contains(user) && audio.volume > 1.0 && (audio.volume - 100.0).abs() > 5.0
      })
      .map(|(user, audio)| (*user, audio.volume))
      .collect();
   out.sort_unstable_by_key(|&(user, _)| user);
   out.truncate(most);
   out
}

/// A JSON number as Discord's commands take it.
#[must_use]
pub fn number(value: f64) -> String {
   let text = format!("{value:.4}");
   let text = text.trim_end_matches('0').trim_end_matches('.');
   if text.is_empty() || text == "-" { "0".to_owned() } else { text.to_owned() }
}

/// The argument shapes `local_volume` might take for a person's voice or their stream, tried in
/// order: Phoenix's argument names are not in its command list.
#[must_use]
pub fn volume_reads(user: u64, stream: bool) -> Vec<String> {
   if stream {
      vec![
         format!("{{\"user_id\":\"{user}\",\"context\":\"stream\"}}"),
         format!("{{\"user_id\":\"{user}\",\"is_stream\":true}}"),
         format!("{{\"user_id\":\"{user}\",\"stream\":true}}"),
      ]
   } else {
      vec![
         format!("{{\"user_id\":\"{user}\"}}"),
         format!("{{\"user_id\":\"{user}\",\"context\":\"default\"}}"),
         format!("{{\"user_id\":\"{user}\",\"is_stream\":false}}"),
      ]
   }
}

/// `set_local_volume`'s shapes, paired with [`volume_reads`] by position.
#[must_use]
pub fn volume_writes(user: u64, stream: bool, value: f64) -> Vec<String> {
   let value = number(value);
   if stream {
      vec![
         format!("{{\"user_id\":\"{user}\",\"volume\":{value},\"context\":\"stream\"}}"),
         format!("{{\"user_id\":\"{user}\",\"volume\":{value},\"is_stream\":true}}"),
         format!("{{\"user_id\":\"{user}\",\"volume\":{value},\"stream\":true}}"),
      ]
   } else {
      vec![
         format!("{{\"user_id\":\"{user}\",\"volume\":{value}}}"),
         format!("{{\"user_id\":\"{user}\",\"volume\":{value},\"context\":\"default\"}}"),
         format!("{{\"user_id\":\"{user}\",\"volume\":{value},\"is_stream\":false}}"),
      ]
   }
}

/// `local_mute` and `local_video_disabled`'s shapes.
#[must_use]
pub fn flag_reads(user: u64) -> Vec<String> {
   vec![
      format!("{{\"user_id\":\"{user}\"}}"),
      format!("{{\"user_id\":\"{user}\",\"context\":\"default\"}}"),
   ]
}

/// `set_local_mute`'s shapes, all turning the mute on.
#[must_use]
pub fn mute_writes(user: u64) -> Vec<String> {
   vec![
      format!("{{\"user_id\":\"{user}\",\"muted\":true}}"),
      format!("{{\"user_id\":\"{user}\",\"mute\":true}}"),
      format!("{{\"user_id\":\"{user}\",\"muted\":true,\"context\":\"default\"}}"),
   ]
}

/// `set_local_video_disabled`'s shapes, all turning the camera off.
#[must_use]
pub fn video_writes(user: u64) -> Vec<String> {
   vec![
      format!("{{\"user_id\":\"{user}\",\"disabled\":true}}"),
      format!("{{\"user_id\":\"{user}\",\"video_disabled\":true}}"),
      format!("{{\"user_id\":\"{user}\",\"disabled\":true,\"context\":\"default\"}}"),
   ]
}

#[cfg(test)]
mod tests {
   use super::*;

   const OWN: Own = Own {
      mute: false,
      deaf: false,
   };

   #[test]
   fn join_unmutes_and_undeafens_by_default() {
      let muted = Own { mute: true, ..OWN };
      assert_eq!(join_step(muted, true, false), Some(Toggle::Mute));
      let deaf = Own {
         mute: true,
         deaf: true,
      };
      assert_eq!(join_step(deaf, true, false), Some(Toggle::Deaf));
      assert_eq!(join_step(OWN, true, false), None);
   }

   #[test]
   fn join_deafens_when_asked_and_leaves_alone_when_both_off() {
      assert_eq!(join_step(OWN, true, true), Some(Toggle::Deaf));
      let deaf = Own { deaf: true, ..OWN };
      assert_eq!(join_step(deaf, true, true), None);
      let muted = Own {
         mute: true,
         deaf: true,
      };
      assert_eq!(join_step(muted, false, false), None);
   }

   #[test]
   fn join_steps_settle() {
      // Discord: undeafening gives back the mute from before the deafen.
      let mut own = Own {
         mute: true,
         deaf: true,
      };
      let mut steps = 0;
      while let Some(toggle) = join_step(own, true, false) {
         match toggle {
            Toggle::Deaf => own.deaf = !own.deaf,
            Toggle::Mute => own.mute = !own.mute,
         }
         steps += 1;
         assert!(steps <= 3);
      }
      assert_eq!(own, OWN);
   }

   #[test]
   fn moves() {
      assert_eq!(moved(None, Some(5)), Move::Joined);
      assert_eq!(moved(Some(4), Some(5)), Move::Joined);
      assert_eq!(moved(Some(5), Some(5)), Move::Stayed);
      assert_eq!(moved(Some(5), None), Move::Left);
      assert_eq!(moved(None, None), Move::Stayed);
   }

   #[test]
   fn private_build_only_for_halo_versions() {
      assert!(private_build("2026.12.10.1147-771cf46b-halo"));
      assert!(private_build("2026.12.10.0000-halo1"));
      assert!(!private_build("2026.12.10.1147-771cf46b9"));
      assert!(!private_build("2026.12.10.1147-771cf46b-pre.12"));
      assert!(!private_build("2026.12.10.1147-halon"));
      assert!(!private_build("0"));
      assert!(!private_build(""));
   }

   #[test]
   fn watch_modes() {
      assert!(may_watch(WatchMode::Safe, true));
      assert!(!may_watch(WatchMode::Safe, false));
      assert!(!may_watch(WatchMode::Never, true));
   }

   #[test]
   fn ids_from_any_text() {
      let text = "<@123456789012345678>, 98765432109876543 12 123456789012345678\nabc 11111111111111111111";
      assert_eq!(ids(text), vec![
         123_456_789_012_345_678,
         98_765_432_109_876_543,
         11_111_111_111_111_111_111
      ]);
      assert!(ids("").is_empty());
      // Too long for an id: never parsed as one.
      assert!(ids("123456789012345678901").is_empty());
   }

   #[test]
   fn who_is_wanted() {
      assert!(wants(5, 1, true, &[]));
      assert!(wants(5, 1, false, &[5]));
      assert!(!wants(5, 1, false, &[6]));
      assert!(!wants(1, 1, true, &[1]));
   }

   #[test]
   fn stream_keys() {
      assert_eq!(stream_key(0, 10, 7), "call:10:7");
      assert_eq!(stream_key(3, 10, 7), "guild:3:10:7");
   }

   #[test]
   fn live_decisions() {
      assert_eq!(on_live(true, false, 0, true), Live::Watch);
      assert_eq!(on_live(true, false, 0, false), Live::Note);
      assert_eq!(on_live(true, true, 0, true), Live::Nothing);
      assert_eq!(on_live(false, false, 0, true), Live::Nothing);
      assert_eq!(on_live(true, false, MOST_WATCHED, true), Live::Full);
      // A note is never held back by the count: nothing opened.
      assert_eq!(on_live(true, false, MOST_WATCHED, false), Live::Note);
   }

   #[test]
   fn carry_over_reads_every_kind() {
      let text = "volume 11111111111111111=18.75 22222222222222222=150.5\n\
                  stream-volume 33333333333333333=0 44444444444444444=500\n\
                  mute 55555555555555555\nsoundboard-mute 66666666666666666 77777777777777777\n\
                  video-off 88888888888888888\nnonsense 1\nvolume bad=1 99=x 12=NaN\n";
      let carry = CarryOver::parse(text);
      assert_eq!(carry.volumes, vec![(11_111_111_111_111_111, 18.75), (
         22_222_222_222_222_222,
         150.5
      )]);
      assert_eq!(carry.stream_volumes, vec![(33_333_333_333_333_333, 0.0), (
         44_444_444_444_444_444,
         LOUDEST
      )]);
      assert_eq!(carry.mutes, vec![55_555_555_555_555_555]);
      assert_eq!(carry.soundboard_mutes.len(), 2);
      assert_eq!(carry.video_off, vec![88_888_888_888_888_888]);
      assert!(!carry.is_empty());
      assert!(CarryOver::parse("").is_empty());
   }

   fn put_varint(out: &mut Vec<u8>, mut value: u64) {
      loop {
         let byte = (value & 0x7f) as u8;
         value >>= 7;
         if value == 0 {
            out.push(byte);
            return;
         }
         out.push(byte | 0x80);
      }
   }

   fn put_bytes(out: &mut Vec<u8>, number: u64, bytes: &[u8]) {
      put_varint(out, number << 3 | 2);
      put_varint(out, bytes.len() as u64);
      out.extend_from_slice(bytes);
   }

   fn entry(user: u64, muted: bool, volume: Option<f32>, soundboard: bool) -> Vec<u8> {
      let mut setting = Vec::new();
      if muted {
         setting.extend([1 << 3, 1]);
      }
      if let Some(volume) = volume {
         setting.push(2 << 3 | 5);
         setting.extend(volume.to_le_bytes());
      }
      setting.push(3 << 3 | 1);
      setting.extend(1_700_000_000_000u64.to_le_bytes());
      if soundboard {
         setting.extend([4 << 3, 1]);
      }
      let mut out = vec![1 << 3 | 1];
      out.extend(user.to_le_bytes());
      put_bytes(&mut out, 2, &setting);
      out
   }

   #[test]
   fn reads_saved_audio_settings() {
      let mut contexts = Vec::new();
      put_bytes(&mut contexts, 1, &entry(7, false, Some(35.36), false));
      put_bytes(&mut contexts, 1, &entry(8, true, None, true));
      put_bytes(&mut contexts, 2, &entry(7, false, None, false));
      let mut settings = Vec::new();
      // Another top-level message before and after.
      put_bytes(&mut settings, 1, &[8, 21, 24, 0xab, 0x7c]);
      put_bytes(&mut settings, 16, &contexts);
      put_varint(&mut settings, 19 << 3);
      settings.push(1);
      let saved = saved_audio(&settings).expect("reads");
      assert!((saved.voices[&7].volume - 35.36).abs() < 1e-4);
      assert!(!saved.voices[&7].muted);
      assert!(saved.voices[&8].muted && saved.voices[&8].soundboard_muted);
      assert!(saved.voices[&8].volume.abs() < f64::EPSILON);
      assert!(saved.streams[&7].volume.abs() < f64::EPSILON);
      assert_eq!(saved.voices.len(), 2);
      assert_eq!(saved.streams.len(), 1);
   }

   #[test]
   fn saved_audio_refuses_cut_bytes() {
      let mut contexts = Vec::new();
      put_bytes(&mut contexts, 1, &entry(7, false, Some(35.0), false));
      let mut settings = Vec::new();
      put_bytes(&mut settings, 16, &contexts);
      settings.truncate(settings.len() - 3);
      assert_eq!(saved_audio(&settings), None);
      assert_eq!(saved_audio(&[0xff]), None);
      assert_eq!(saved_audio(&[]), Some(Saved::default()));
   }

   #[test]
   fn sliders_match_discord() {
      assert!(Unit::Slider.same(slider(100.0), 100.0));
      assert!(Unit::Slider.same(slider(LOUDEST), 200.0));
      assert!(Unit::Slider.same(slider(10.0), 60.0));
      assert!(slider(0.0).abs() < f64::EPSILON);
      assert!(slider(0.000_001).abs() < f64::EPSILON);
   }

   #[test]
   fn attempts() {
      let unit = Unit::Percent;
      assert_eq!(attempt(unit, 80.0, 30.0, Some(80.0), None), Attempt::Set);
      assert_eq!(attempt(unit, 80.0, 30.0, Some(30.0), None), Attempt::Untouched);
      assert_eq!(attempt(unit, 80.0, 30.0, Some(55.0), None), Attempt::Wrong);
      assert_eq!(attempt(unit, 80.0, 30.0, None, None), Attempt::Wrong);
      // A stream write that moved the voice is wrong even when the stream reads right.
      assert_eq!(attempt(unit, 80.0, 30.0, Some(80.0), Some((50.0, Some(80.0)))), Attempt::Wrong);
      // One that wrote the voice instead and left the stream: wrong, the voice moved.
      assert_eq!(attempt(unit, 80.0, 30.0, Some(30.0), Some((50.0, Some(80.0)))), Attempt::Wrong);
      // The voice already at the asked level and written again: nothing moved.
      assert_eq!(
         attempt(unit, 80.0, 30.0, Some(30.0), Some((80.0, Some(80.0)))),
         Attempt::Untouched
      );
      assert_eq!(attempt(unit, 80.0, 30.0, Some(80.0), Some((50.0, None))), Attempt::Wrong);
      assert_eq!(attempt(unit, 80.0, 30.0, Some(80.0), Some((50.0, Some(50.0)))), Attempt::Set);
      // A quiet voice silenced by a stream write that left the stream alone: wrong, not untouched.
      assert_eq!(
         attempt(Unit::Gain, 0.8, 0.3, Some(0.3), Some((0.0004, Some(0.0)))),
         Attempt::Wrong
      );
   }

   #[test]
   fn presses_after_the_join_count() {
      let muted = Own { mute: true, ..OWN };
      assert!(!may_toggle_join(Some(OWN), muted));
      assert!(may_toggle_join(Some(muted), muted));
      assert!(!may_toggle_join(None, muted));
   }

   #[test]
   fn silence_reads_silent_only_at_zero() {
      // A gain of 0.04 is 4%: audible, never "already silent".
      assert!(!Unit::Gain.same(0.04, 0.0));
      assert!(!Unit::Percent.same(0.04, 0.0));
      assert!(Unit::Percent.same(0.0, 0.0));
      // A voice newly silenced never reads as the quiet level it had.
      assert!(!Unit::Gain.same(0.0, 0.0004));
      assert!(!Unit::Percent.same(0.0, 0.0228));
      assert!(Unit::Gain.same(0.3536, 0.353_600_01));
      assert!(!Unit::Gain.same(0.3536, 0.36));
      assert!(Unit::Percent.same(35.36, 35.360_001));
      assert!(!Unit::Percent.same(35.36, 36.0));
   }

   #[test]
   fn units_need_two_agreeing_pairs() {
      assert_eq!(unit_of(&[(35.36, 35.36), (8.81, 8.81)]), Some(Unit::Percent));
      assert_eq!(unit_of(&[(35.36, 0.3536), (8.81, 0.0881)]), Some(Unit::Gain));
      assert_eq!(unit_of(&[(35.36, slider(35.36)), (LOUDEST, 200.0)]), Some(Unit::Slider));
      assert_eq!(unit_of(&[(35.36, 35.36)]), None);
      // Disagreeing pairs prove nothing.
      assert_eq!(unit_of(&[(35.36, 35.36), (8.81, 0.0881)]), None);
      assert_eq!(unit_of(&[(35.36, 12.0), (8.81, 3.0)]), None);
   }

   #[test]
   fn calibration_skips_plain_silent_and_changing_people() {
      let audio = |volume| {
         Audio {
            volume,
            ..Audio::default()
         }
      };
      let saved = HashMap::from([
         (1, audio(100.0)),
         (2, audio(0.0)),
         (3, audio(35.0)),
         (4, audio(150.0)),
         (5, audio(8.8)),
      ]);
      assert_eq!(calibration(&saved, &[4], 5), vec![(3, 35.0), (5, 8.8)]);
      assert_eq!(calibration(&saved, &[], 1), vec![(3, 35.0)]);
   }

   #[test]
   fn numbers_as_json() {
      assert_eq!(number(18.75), "18.75");
      assert_eq!(number(100.0), "100");
      assert_eq!(number(0.0), "0");
      assert_eq!(number(0.000_01), "0");
      assert_eq!(number(199.526_23), "199.5262");
   }

   #[test]
   fn shapes_pair_up_and_name_the_person() {
      let user = 123_456_789_012_345_678;
      for stream in [false, true] {
         let reads = volume_reads(user, stream);
         let writes = volume_writes(user, stream, 18.75);
         assert_eq!(reads.len(), writes.len());
         for (read, write) in reads.iter().zip(&writes) {
            assert!(read.contains("\"user_id\":\"123456789012345678\""));
            assert!(write.contains("\"volume\":18.75"));
            // A write names the same context as the read it pairs with.
            assert!(write.starts_with(&read[..read.len() - 1].replace(
               "\"user_id\":\"123456789012345678\"",
               "\"user_id\":\"123456789012345678\",\"volume\":18.75"
            )));
         }
      }
      // No stream shape is a voice shape, so a stream write never reads as a voice's.
      let voices = volume_writes(user, false, 1.0);
      assert!(volume_writes(user, true, 1.0).iter().all(|shape| !voices.contains(shape)));
      assert!(mute_writes(user).iter().all(|shape| shape.contains("true")));
      assert!(video_writes(user).iter().all(|shape| shape.contains("true")));
      assert_eq!(flag_reads(user).len(), 2);
   }
}
