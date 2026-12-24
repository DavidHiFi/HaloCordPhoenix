//! The parts of Lyrics Status that need no host: reading synced lyrics, picking the playing
//! song, writing the status line and pacing the saves.

/// Discord's longest custom status.
pub const STATUS_MAX: usize = 128;

/// The format used when the setting is empty or broken.
pub const DEFAULT_FORMAT: &str = "\u{1f3b5} {lyrics}";

/// What a lyric line with no words (an instrumental break) shows as.
pub const BREAK: &str = "\u{266a}";

/// The gap kept between two custom status saves, in seconds, whatever the setting says. Discord
/// answers faster saves with a 429 after five.
pub const MIN_SAVE_S: u32 = 3;

/// A number setting as a whole count or milliseconds, kept between `min` and `max`.
#[must_use]
pub fn whole(value: f64, min: u32, max: u32) -> u32 {
   if value.is_nan() {
      return min;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
   let n = value.round().clamp(f64::from(min), f64::from(max)) as u32;
   n
}

/// A signed number setting in milliseconds, kept within `limit` either way.
#[must_use]
pub fn signed(value: f64, limit: i64) -> i64 {
   if value.is_nan() {
      return 0;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "clamped first")]
   let n = value.round().clamp(-(limit as f64), limit as f64) as i64;
   n
}

/// One timed line of a song's lyrics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
   pub at:   u64,
   pub text: String,
}

/// Reads LRC text (`[mm:ss.xx]words`) into lines sorted by time. A line may carry several
/// times; tags like `[ar:...]` and lines with no time are skipped.
#[must_use]
pub fn parse_lrc(text: &str) -> Vec<Line> {
   let mut lines = Vec::new();
   for raw in text.lines() {
      let mut rest = raw.trim();
      let mut times = Vec::new();
      while let Some(after) = rest.strip_prefix('[') {
         let Some(end) = after.find(']') else { break };
         let Some(at) = timestamp(&after[..end]) else { break };
         times.push(at);
         rest = &after[end + 1..];
      }
      let words = rest.trim();
      for at in times {
         lines.push(Line { at, text: words.to_owned() });
      }
   }
   lines.sort_by_key(|line| line.at);
   lines
}

/// `mm:ss`, `mm:ss.xx` or `mm:ss.xxx` as milliseconds.
fn timestamp(tag: &str) -> Option<u64> {
   let (minutes, seconds) = tag.split_once(':')?;
   let minutes: u64 = minutes.trim().parse().ok()?;
   let (whole_s, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
   let whole_s: u64 = whole_s.trim().parse().ok()?;
   if whole_s >= 60 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
      return None;
   }
   let ms = match fraction.len() {
      0 => 0,
      1 => fraction.parse::<u64>().ok()? * 100,
      2 => fraction.parse::<u64>().ok()? * 10,
      _ => fraction[..3].parse::<u64>().ok()?,
   };
   Some(minutes * 60_000 + whole_s * 1000 + ms)
}

/// The index of the line playing at `position`, or `None` before the first one.
#[must_use]
pub fn line_at(lines: &[Line], position: u64) -> Option<usize> {
   lines.partition_point(|line| line.at <= position).checked_sub(1)
}

/// When the line after `index` starts, or the first line when `index` is `None`.
#[must_use]
pub fn next_at(lines: &[Line], index: Option<usize>) -> Option<u64> {
   let next = index.map_or(0, |i| i + 1);
   lines.get(next).map(|line| line.at)
}

/// Where a song is, from its start and the per-song delay. A positive delay holds the lyrics
/// back.
#[must_use]
pub fn position(now: u64, started: u64, delay: i64) -> u64 {
   let played = i128::from(now) - i128::from(started) - i128::from(delay);
   u64::try_from(played.max(0)).unwrap_or(u64::MAX)
}

/// An activity timestamp as milliseconds: services send seconds or milliseconds.
#[must_use]
pub fn stamp_ms(raw: u64) -> u64 {
   if raw < 1_000_000_000_000 { raw * 1000 } else { raw }
}

/// Which player's activity to follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
   Auto,
   Dopamine,
   Spotify,
   Tidal,
   AnyMusic,
}

/// The part of a Discord activity the plugin uses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Activity {
   pub app:     Option<u64>,
   pub name:    String,
   pub kind:    u64,
   pub details: String,
   pub state:   String,
   pub start:   Option<u64>,
   pub end:     Option<u64>,
}

impl Activity {
   fn is(&self, source: Source, dopamine: Option<u64>) -> bool {
      let dopamine_app = dopamine.is_some() && self.app == dopamine;
      match source {
         Source::Dopamine => dopamine_app || self.name.eq_ignore_ascii_case("dopamine"),
         Source::Spotify => self.name == "Spotify",
         Source::Tidal => self.name.to_ascii_uppercase().contains("TIDAL"),
         Source::AnyMusic => self.kind == 2,
         Source::Auto => {
            self.is(Source::Dopamine, dopamine)
               || self.is(Source::Spotify, dopamine)
               || self.is(Source::Tidal, dopamine)
         },
      }
   }

   /// The song's title.
   #[must_use]
   pub fn song(&self) -> &str {
      self.details.trim()
   }

   /// The first artist: players list several split by `;` or `,`.
   #[must_use]
   pub fn artist(&self) -> &str {
      let state = self.state.trim();
      let state = state.strip_prefix("by ").unwrap_or(state);
      state.split([';', ',']).next().unwrap_or("").trim()
   }

   /// What tells one song from the next.
   #[must_use]
   pub fn key(&self) -> String {
      format!("{}:{}:{}", self.app.unwrap_or(0), self.song(), self.state.trim())
   }
}

/// The first activity of `source` with a song title, in Auto order Dopamine, TIDAL, Spotify.
#[must_use]
pub fn pick(activities: &[Activity], source: Source, dopamine: Option<u64>) -> Option<&Activity> {
   let usable = |a: &&Activity| !a.song().is_empty();
   if source == Source::Auto {
      for each in [Source::Dopamine, Source::Tidal, Source::Spotify] {
         if let Some(found) = activities.iter().filter(usable).find(|a| a.is(each, dopamine)) {
            return Some(found);
         }
      }
      return None;
   }
   activities.iter().filter(usable).find(|a| a.is(source, dopamine))
}

/// What a patched Dopamine says over its local bridge.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bridge {
   pub title:   String,
   pub artists: String,
   pub playing: bool,
   pub start:   u64,
}

/// The song to follow. A bridge that answers speaks for Dopamine in place of its activity; while
/// it is paused, Auto moves on to TIDAL and Spotify.
#[must_use]
pub fn choose(
   activities: &[Activity],
   bridge: Option<&Bridge>,
   source: Source,
   dopamine: Option<u64>,
) -> Option<Activity> {
   let Some(bridge) = bridge.filter(|_| matches!(source, Source::Auto | Source::Dopamine)) else {
      return pick(activities, source, dopamine).cloned();
   };
   if bridge.playing {
      return Some(Activity {
         app:     dopamine,
         name:    "Dopamine".to_owned(),
         kind:    2,
         details: bridge.title.clone(),
         state:   bridge.artists.clone(),
         start:   (bridge.start > 0).then_some(bridge.start),
         end:     None,
      });
   }
   if source == Source::Dopamine {
      return None;
   }
   pick(activities, Source::Tidal, dopamine)
      .or_else(|| pick(activities, Source::Spotify, dopamine))
      .cloned()
}

/// The bridge port setting as a port, or the original's when it isn't one.
#[must_use]
pub fn port(value: f64) -> u16 {
   if !(1.0..=65535.0).contains(&value) {
      return 35499;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked above")]
   let port = value as u16;
   port
}

/// A JavaScript time as whole milliseconds, 0 for one that makes no sense.
#[must_use]
pub fn millis(value: f64) -> u64 {
   if !(0.0..=1e15).contains(&value) {
      return 0;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked above")]
   let whole = value as u64;
   stamp_ms(whole)
}

const NOISE: [&str; 14] = [
   "original mix",
   "radio edit",
   "remastered",
   "remaster",
   "remix",
   "live",
   "version",
   "edit",
   "acoustic",
   "demo",
   "instrumental",
   "extended",
   "deluxe",
   "anniversary",
];

/// Whether `tail` names a version, as whole words: "Remastered 2011", "Radio Edit".
fn is_noise(tail: &str) -> bool {
   let words: Vec<&str> = tail.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
   NOISE.iter().any(|noise| {
      let want: Vec<&str> = noise.split(' ').collect();
      words.windows(want.len()).any(|run| run == want.as_slice())
   })
}

/// The title with its trailing "(Remastered 2011)", "- Radio Edit" and the like taken off, one
/// part at a time from the end.
#[must_use]
pub fn clean_title(title: &str) -> String {
   let mut out = title.trim().to_owned();
   loop {
      let last = ["(", "[", " - ", " \u{2013} ", " \u{2014} "]
         .iter()
         .filter_map(|open| out.rfind(open).map(|at| (at, open.len())))
         .max_by_key(|(at, _)| *at);
      match last {
         Some((at, len)) if at > 0 && is_noise(&out[at + len..].to_lowercase()) => {
            out = out[..at].trim_end().to_owned();
         },
         _ => break,
      }
   }
   out
}

/// Titles worth asking LrcLib for, best first, without repeats.
#[must_use]
pub fn title_guesses(title: &str) -> Vec<String> {
   let raw = title.trim().to_owned();
   let clean = clean_title(&raw);
   let mut out = vec![clean.clone(), raw.clone()];
   for sep in [" - ", " \u{2013} ", " \u{2014} ", " | "] {
      if let Some(at) = clean.rfind(sep) {
         out.push(clean[at + sep.len()..].trim().to_owned());
      }
   }
   let mut seen = Vec::new();
   out.retain(|t| !t.is_empty() && !seen.contains(t) && {
      seen.push(t.clone());
      true
   });
   out
}

/// Lower case letters and digits only, to compare titles loosely.
#[must_use]
pub fn simplify(text: &str) -> String {
   text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Escapes text for a URL query.
#[must_use]
pub fn encode(text: &str) -> String {
   let mut out = String::with_capacity(text.len() * 3);
   for byte in text.bytes() {
      if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
         out.push(byte as char);
      } else {
         out.push_str(&format!("%{byte:02X}"));
      }
   }
   out
}

/// LrcLib's exact lookup for a song.
#[must_use]
pub fn get_url(base: &str, title: &str, artist: &str) -> String {
   format!(
      "{}/api/get?track_name={}&artist_name={}",
      base.trim().trim_end_matches('/'),
      encode(title),
      encode(artist)
   )
}

/// LrcLib's loose search for a song.
#[must_use]
pub fn search_url(base: &str, title: &str, artist: &str) -> String {
   format!(
      "{}/api/search?track_name={}&artist_name={}",
      base.trim().trim_end_matches('/'),
      encode(title),
      encode(artist)
   )
}

/// The iTunes search for a song's cover.
#[must_use]
pub fn cover_search_url(title: &str, artist: &str) -> String {
   format!(
      "https://itunes.apple.com/search?entity=song&limit=1&term={}",
      encode(&format!("{artist} {title}"))
   )
}

/// The 512 pixel cover from iTunes' 100 pixel one.
#[must_use]
pub fn big_cover(url: &str) -> String {
   url.replace("100x100bb", "512x512bb")
}

/// The status text: `{lyrics}`, `{song}` and `{artist}` filled in one pass, so words in a lyric
/// that look like a placeholder stay as they are, then cut to Discord's 128 characters.
#[must_use]
pub fn render(format: &str, lyrics: &str, song: &str, artist: &str) -> String {
   let format = if format.trim().is_empty() || format.contains("??") {
      DEFAULT_FORMAT
   } else {
      format
   };
   let lyrics = if lyrics.trim().is_empty() { BREAK } else { lyrics };
   let mut out = String::new();
   let mut rest = format;
   while let Some(at) = rest.find('{') {
      out.push_str(&rest[..at]);
      let tail = &rest[at..];
      let (value, len) = if tail.starts_with("{lyrics}") {
         (lyrics, 8)
      } else if tail.starts_with("{song}") {
         (song, 6)
      } else if tail.starts_with("{artist}") {
         (artist, 8)
      } else {
         ("{", 1)
      };
      out.push_str(value);
      rest = &tail[len..];
   }
   out.push_str(rest);
   cut(out.trim(), STATUS_MAX)
}

/// `text` cut to `max` characters, ending in an ellipsis when cut.
#[must_use]
pub fn cut(text: &str, max: usize) -> String {
   if text.chars().count() <= max {
      return text.to_owned();
   }
   let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
   out = out.trim_end().to_owned();
   out.push('\u{2026}');
   out
}

/// Writes `text` as a JSON string, quotes included.
#[must_use]
pub fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

/// The body for `PATCH /users/@me/settings`: a status with no emoji or end, or none.
#[must_use]
pub fn status_body(text: Option<&str>) -> String {
   match text.map(str::trim).filter(|t| !t.is_empty()) {
      Some(text) => format!("{{\"custom_status\":{{\"text\":{},\"expires_at\":null}}}}", quote(text)),
      None => "{\"custom_status\":null}".to_owned(),
   }
}

/// When the next save may go: `interval` after the last, or after Discord's retry-after.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pacer {
   pub next: u64,
}

impl Pacer {
   /// How long to wait before saving at `now`.
   #[must_use]
   pub const fn wait(&self, now: u64) -> u64 {
      self.next.saturating_sub(now)
   }

   /// A save went out at `now`.
   pub fn saved(&mut self, now: u64, interval_s: u32) {
      self.next = now + u64::from(interval_s.max(MIN_SAVE_S)) * 1000;
   }

   /// Discord said wait `retry_after` seconds.
   pub fn limited(&mut self, now: u64, retry_after: Option<f64>) {
      self.next = now + backoff_ms(retry_after, 7000);
   }
}

/// A 429's retry-after in milliseconds, kept between a quarter second and a minute.
#[must_use]
pub fn backoff_ms(retry_after: Option<f64>, fallback: u64) -> u64 {
   let ms = retry_after.filter(|s| s.is_finite() && *s > 0.0).map_or(fallback, |s| {
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped below")]
      let ms = (s * 1000.0).ceil().min(60_000.0) as u64;
      ms
   });
   ms.clamp(250, 60_000)
}

/// `m:ss` for the panel's progress bar.
#[must_use]
pub fn clock(ms: u64) -> String {
   let s = ms / 1000;
   format!("{}:{:02}", s / 60, s % 60)
}

/// How far through a song is, 0 to 1.
#[must_use]
pub fn fraction(played: u64, length: u64) -> f32 {
   if length == 0 {
      return 0.0;
   }
   #[expect(clippy::cast_precision_loss, reason = "a song is far shorter than 2^24 seconds")]
   let f = (played.min(length) as f64 / length as f64) as f32;
   f
}

/// Keeps a map under `cap` entries by clearing it when full.
pub fn cap<K, V>(map: &mut std::collections::HashMap<K, V>, cap: usize) {
   if map.len() >= cap {
      map.clear();
   }
}

#[cfg(test)]
mod tests {
   use std::collections::HashMap;

   use super::*;

   #[test]
   fn reads_whole_numbers() {
      assert_eq!(whole(2.6, 0, 10), 3);
      assert_eq!(whole(-5.0, 1, 10), 1);
      assert_eq!(whole(f64::NAN, 4, 9), 4);
      assert_eq!(signed(-900.4, 500), -500);
      assert_eq!(signed(120.6, 60_000), 121);
      assert_eq!(signed(f64::NAN, 10), 0);
   }

   #[test]
   fn reads_lrc() {
      let lines = parse_lrc("[ar:Someone]\n[00:12.34]Hello\n[00:05.1][01:00.000]Twice\nno time\n[00:20.00]");
      assert_eq!(
         lines,
         vec![
            Line { at: 5100, text: "Twice".into() },
            Line { at: 12_340, text: "Hello".into() },
            Line { at: 20_000, text: String::new() },
            Line { at: 60_000, text: "Twice".into() },
         ]
      );
      assert!(parse_lrc("[00:61.00]bad").is_empty());
   }

   #[test]
   fn follows_the_song() {
      let lines = parse_lrc("[00:01.00]a\n[00:03.00]b\n[00:05.00]c");
      assert_eq!(line_at(&lines, 500), None);
      assert_eq!(line_at(&lines, 1000), Some(0));
      assert_eq!(line_at(&lines, 4999), Some(1));
      assert_eq!(line_at(&lines, 99_999), Some(2));
      assert_eq!(next_at(&lines, None), Some(1000));
      assert_eq!(next_at(&lines, Some(1)), Some(5000));
      assert_eq!(next_at(&lines, Some(2)), None);
      assert_eq!(position(10_000, 4000, 500), 5500);
      assert_eq!(position(1000, 4000, 0), 0);
      assert_eq!(position(10_000, 4000, -1000), 7000);
      assert_eq!(stamp_ms(1_700_000_000), 1_700_000_000_000);
      assert_eq!(stamp_ms(1_700_000_000_000), 1_700_000_000_000);
   }

   #[test]
   fn picks_the_player() {
      let game = Activity { name: "Some Game".into(), kind: 0, details: "Lobby".into(), ..Activity::default() };
      let spotify = Activity {
         name: "Spotify".into(),
         kind: 2,
         details: "Song A".into(),
         state: "Artist One; Artist Two".into(),
         ..Activity::default()
      };
      let dopamine = Activity {
         app: Some(826_521_040_275_636_325),
         name: "Dopamine".into(),
         kind: 2,
         details: "Song B".into(),
         state: "by Band".into(),
         ..Activity::default()
      };
      let list = vec![game, spotify.clone(), dopamine.clone()];
      let id = Some(826_521_040_275_636_325);
      assert_eq!(pick(&list, Source::Auto, id), Some(&dopamine));
      assert_eq!(pick(&list, Source::Spotify, id), Some(&spotify));
      assert_eq!(pick(&list, Source::Tidal, id), None);
      assert_eq!(pick(&list, Source::AnyMusic, id), Some(&spotify));
      assert_eq!(spotify.artist(), "Artist One");
      assert_eq!(dopamine.artist(), "Band");
      assert_ne!(spotify.key(), dopamine.key());
   }

   #[test]
   fn the_bridge_speaks_for_dopamine() {
      let play = |name: &str, details: &str| Activity {
         name: name.into(),
         kind: 2,
         details: details.into(),
         state: "Band".into(),
         ..Activity::default()
      };
      let list = vec![play("Dopamine", "Old"), play("Spotify", "Song S")];
      let mut bridge = Bridge {
         title:   "New".into(),
         artists: "Band".into(),
         playing: true,
         start:   5,
      };
      let title = |bridge: Option<&Bridge>, source| {
         choose(&list, bridge, source, None).map(|found| found.details)
      };
      assert_eq!(title(Some(&bridge), Source::Auto).as_deref(), Some("New"));
      assert_eq!(title(Some(&bridge), Source::Spotify).as_deref(), Some("Song S"));
      bridge.playing = false;
      assert_eq!(title(Some(&bridge), Source::Auto).as_deref(), Some("Song S"));
      assert_eq!(title(Some(&bridge), Source::Dopamine), None);
      assert_eq!(title(None, Source::Dopamine).as_deref(), Some("Old"));
   }

   #[test]
   fn reads_the_port() {
      assert_eq!(port(35499.0), 35499);
      assert_eq!(port(8080.0), 8080);
      assert_eq!(port(0.0), 35499);
      assert_eq!(port(f64::NAN), 35499);
   }

   #[test]
   fn cleans_titles() {
      assert_eq!(clean_title("Song (Remastered 2011)"), "Song");
      assert_eq!(clean_title("Song - Radio Edit"), "Song");
      assert_eq!(clean_title("Song [Live] (Deluxe Edition)"), "Song");
      assert_eq!(clean_title("Live Forever"), "Live Forever");
      assert_eq!(clean_title("Song (feat. Someone)"), "Song (feat. Someone)");
      assert_eq!(clean_title("Song (Deliverance)"), "Song (Deliverance)");
      assert_eq!(title_guesses("Band - Song (Remix)"), vec!["Band - Song", "Band - Song (Remix)", "Song"]);
      assert_eq!(title_guesses("Song"), vec!["Song"]);
      assert_eq!(simplify("Don't Stop!"), "dontstop");
   }

   #[test]
   fn builds_urls() {
      assert_eq!(
         get_url("https://lrclib.net/", "A B", "C&D"),
         "https://lrclib.net/api/get?track_name=A%20B&artist_name=C%26D"
      );
      assert!(search_url("https://lrclib.net", "x", "y").starts_with("https://lrclib.net/api/search?"));
      assert_eq!(
         cover_search_url("T", "A"),
         "https://itunes.apple.com/search?entity=song&limit=1&term=A%20T"
      );
      assert_eq!(big_cover("https://x/100x100bb.jpg"), "https://x/512x512bb.jpg");
   }

   #[test]
   fn renders_the_status() {
      assert_eq!(render("\u{1f3b5} {lyrics}", "Hi {song}", "S", "A"), "\u{1f3b5} Hi {song}");
      assert_eq!(render("{song} by {artist}: {lyrics}", "la", "S", "A"), "S by A: la");
      assert_eq!(render("??", "la", "S", "A"), "\u{1f3b5} la");
      assert_eq!(render("{lyrics}", "  ", "S", "A"), "\u{266a}");
      assert_eq!(render("{x} {lyrics}", "la", "S", "A"), "{x} la");
      let long = render("{lyrics}", &"a".repeat(300), "S", "A");
      assert_eq!(long.chars().count(), 128);
      assert!(long.ends_with('\u{2026}'));
   }

   #[test]
   fn writes_the_body() {
      assert_eq!(
         status_body(Some("say \"hi\"")),
         "{\"custom_status\":{\"text\":\"say \\\"hi\\\"\",\"expires_at\":null}}"
      );
      assert_eq!(status_body(Some("  ")), "{\"custom_status\":null}");
      assert_eq!(status_body(None), "{\"custom_status\":null}");
   }

   #[test]
   fn paces_saves() {
      let mut pacer = Pacer::default();
      assert_eq!(pacer.wait(1000), 0);
      pacer.saved(1000, 5);
      assert_eq!(pacer.wait(2000), 4000);
      pacer.saved(1000, 1);
      assert_eq!(pacer.wait(1000), 3000);
      pacer.limited(1000, Some(7.0));
      assert_eq!(pacer.wait(1000), 7000);
      pacer.limited(1000, None);
      assert_eq!(pacer.wait(1000), 7000);
      assert_eq!(backoff_ms(Some(999.0), 1), 60_000);
   }

   #[test]
   fn draws_progress_and_caps() {
      assert_eq!(clock(83_000), "1:23");
      assert!((fraction(50, 100) - 0.5).abs() < f32::EPSILON);
      assert!((fraction(500, 100) - 1.0).abs() < f32::EPSILON);
      assert!(fraction(5, 0).abs() < f32::EPSILON);
      let mut map: HashMap<u32, u32> = (0..3).map(|i| (i, i)).collect();
      cap(&mut map, 4);
      assert_eq!(map.len(), 3);
      cap(&mut map, 3);
      assert!(map.is_empty());
   }
}
