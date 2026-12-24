//! StreamEnhancer's plain logic: which request is Discord's stream preview upload and the picture
//! that goes in its place.

/// What a stream key names, for the log (the ids are left out).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
   /// `guild:{guild}:{channel}:{user}`
   Server,
   /// `call:{channel}:{user}`, a DM or group call.
   Call,
   /// A key of a shape Discord didn't use when this was written.
   Other,
}

/// The stream key of `path` when it is Discord's preview upload, `/streams/{key}/preview` (query
/// left out). The key's colons may come percent-encoded.
#[must_use]
pub fn preview_upload_key(path: &str) -> Option<String> {
   let path = path.split(['?', '#']).next().unwrap_or(path);
   let key = path.strip_prefix("/streams/")?.strip_suffix("/preview")?;
   if key.is_empty() || key.contains('/') {
      return None;
   }
   Some(key.replace("%3A", ":").replace("%3a", ":"))
}

/// Whether `method` and `path` are the preview upload, `POST /streams/{key}/preview`.
#[must_use]
pub fn is_preview_upload(method: &str, path: &str) -> bool {
   method.eq_ignore_ascii_case("POST") && preview_upload_key(path).is_some()
}

/// What `key` names.
#[must_use]
pub fn stream_kind(key: &str) -> StreamKind {
   let parts = key.split(':').collect::<Vec<_>>();
   let ids = |from: usize| {
      parts[from..]
         .iter()
         .all(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
   };
   match parts.first() {
      Some(&"guild") if parts.len() == 4 && ids(1) => StreamKind::Server,
      Some(&"call") if parts.len() == 3 && ids(1) => StreamKind::Call,
      _ => StreamKind::Other,
   }
}

/// Whether `thumbnail` is the picture Discord's upload carries: a `data:image/...;base64,` URI.
#[must_use]
pub fn is_picture_uri(thumbnail: &str) -> bool {
   let Some(rest) = thumbnail.strip_prefix("data:image/") else {
      return false;
   };
   let Some((kind, data)) = rest.split_once(";base64,") else {
      return false;
   };
   !kind.is_empty()
      && kind.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'-' || b == b'.')
      && !data.is_empty()
      && data.bytes().all(is_base64)
}

const fn is_base64(byte: u8) -> bool {
   byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=')
}

/// `uri` as a JSON string, when it is a picture URI. Its characters never need escaping.
#[must_use]
pub fn thumbnail_json(uri: &str) -> Option<String> {
   is_picture_uri(uri).then(|| format!("\"{uri}\""))
}

/// The native library's answer to `hc_stream_preview`: the picture's URI, or why there is none.
///
/// # Errors
///
/// When the library answered with an error or something that isn't a picture URI.
pub fn preview_answer(answer: &[u8]) -> Result<String, String> {
   let text = std::str::from_utf8(answer).map_err(|_| "the answer is not text".to_owned())?;
   if let Some(err) = text.strip_prefix("error: ") {
      return Err(err.to_owned());
   }
   if is_picture_uri(text) {
      Ok(text.to_owned())
   } else {
      Err("the answer is not a picture".to_owned())
   }
}

/// The streamer a stream key names: `guild:{guild}:{channel}:{user}` or `call:{channel}:{user}`.
#[must_use]
pub fn streamer_of(key: &str) -> Option<u64> {
   match stream_kind(key) {
      StreamKind::Server | StreamKind::Call => key.rsplit(':').next()?.parse().ok(),
      StreamKind::Other => None,
   }
}

/// Whether a valid stream key belongs to the signed-in account.
#[must_use]
pub fn owns_stream(me: Option<u64>, key: &str) -> bool {
   me.is_some_and(|me| me != 0 && streamer_of(key) == Some(me))
}

/// The locally observed Go Live, learned from the existing stream dispatches.
#[derive(Default)]
pub struct OwnStream {
   key: Option<String>,
}

impl OwnStream {
   #[must_use]
   pub fn active(&self, me: Option<u64>) -> bool {
      self.key.as_deref().is_some_and(|key| owns_stream(me, key))
   }

   /// True when a different self stream started and any open draft must be dropped.
   pub fn create(&mut self, me: Option<u64>, key: &str) -> bool {
      if !owns_stream(me, key) || self.key.as_deref() == Some(key) {
         return false;
      }
      self.key = Some(key.to_owned());
      true
   }

   pub fn delete(&mut self, key: &str) -> bool {
      if self.key.as_deref() != Some(key) {
         return false;
      }
      self.clear();
      true
   }

   /// A missing self_stream flag alone does not say the share ended.
   pub fn voice_changed(&mut self, channel: Option<u64>, streaming: Option<bool>) -> bool {
      let Some(key) = self.key.as_deref() else {
         return false;
      };
      let stream_channel = key.rsplit(':').nth(1).and_then(|id| id.parse::<u64>().ok());
      if channel.is_some() && channel == stream_channel && streaming != Some(false) {
         return false;
      }
      self.clear();
      true
   }

   pub fn clear(&mut self) {
      self.key = None;
   }
}

#[derive(Clone, PartialEq, Eq)]
pub struct PreviewDraft {
   pub path: String,
   pub enabled: bool,
}

impl PreviewDraft {
   /// The file that needs to pass the existing decoder before these values can be saved.
   pub fn picture_to_check<'a>(&'a self, original: &Self) -> Result<Option<&'a str>, &'static str> {
      let path = self.path.trim();
      if !self.enabled && path == original.path.trim() {
         return Ok(None);
      }
      if path.is_empty() {
         return if self.enabled { Err("Enter a picture file path.") } else { Ok(None) };
      }
      if self.path.chars().any(char::is_control) || path.len() > 64 * 1024 {
         return Err("Enter a valid picture file path.");
      }
      Ok(Some(path))
   }
}

pub struct PreviewEdit {
   pub id: u32,
   pub original: PreviewDraft,
   pub draft: PreviewDraft,
   saving: bool,
}

impl PreviewEdit {
   pub fn new(id: u32, original: PreviewDraft) -> Self {
      Self { id, draft: original.clone(), original, saving: false }
   }

   pub fn begin_save(&mut self) -> Option<PreviewDraft> {
      if self.saving {
         return None;
      }
      self.saving = true;
      Some(self.draft.clone())
   }

   /// A cancelled dialog's work cannot finish in a different dialog.
   pub fn finish_save(&mut self, id: u32, submitted: &PreviewDraft) -> bool {
      self.id == id && std::mem::take(&mut self.saving) && &self.draft == submitted
   }
}

/// One streamer's picture, as StreamEnhancer's Picture panel kept it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Picture {
   pub brightness: f64,
   pub contrast:   f64,
   pub saturation: f64,
   pub hue:        f64,
   pub warmth:     f64,
   pub enhance:    bool,
}

impl Default for Picture {
   fn default() -> Self {
      Self { brightness: 1.0, contrast: 1.0, saturation: 1.0, hue: 0.0, warmth: 0.0, enhance: false }
   }
}

/// Each slider: its name, least, most and step.
pub const BRIGHTNESS: (f64, f64, f64) = (0.5, 1.8, 0.01);
pub const CONTRAST: (f64, f64, f64) = (0.5, 1.6, 0.01);
pub const SATURATION: (f64, f64, f64) = (0.0, 2.0, 0.01);
pub const HUE: (f64, f64, f64) = (-180.0, 180.0, 1.0);
pub const WARMTH: (f64, f64, f64) = (-1.0, 1.0, 0.01);
/// The most streamers kept, so the saved list can't grow without end.
pub const MOST_PICTURES: usize = 200;

/// Rec. 709's weights of red, green and blue in what the eye sees as light.
const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];
/// The middle grey contrast turns around, 128 of 255.
const MID: f64 = 128.0 / 255.0;
/// Saturation is drawn at least this much, so the colours never flatten to one line (the matrix
/// would then have no inverse to draw it through); grey to the eye.
const LEAST_SATURATION: f64 = 0.05;

fn clamp(value: f64, (least, most, _): (f64, f64, f64), plain: f64) -> f64 {
   if value.is_finite() { value.clamp(least, most) } else { plain }
}

impl Picture {
   /// The picture with every value inside its slider's range.
   #[must_use]
   pub fn clamped(self) -> Self {
      Self {
         brightness: clamp(self.brightness, BRIGHTNESS, 1.0),
         contrast:   clamp(self.contrast, CONTRAST, 1.0),
         saturation: clamp(self.saturation, SATURATION, 1.0),
         hue:        clamp(self.hue, HUE, 0.0),
         warmth:     clamp(self.warmth, WARMTH, 0.0),
         enhance:    self.enhance,
      }
   }

   /// Whether it draws the stream as Discord does.
   #[must_use]
   pub fn plain(self) -> bool {
      let near = |value: f64, to: f64| (value - to).abs() < 0.005;
      let picture = self.clamped();
      !picture.enhance
         && near(picture.brightness, 1.0)
         && near(picture.contrast, 1.0)
         && near(picture.saturation, 1.0)
         && near(picture.hue, 0.0)
         && near(picture.warmth, 0.0)
   }

   /// The colour change, `rgb' = m · rgb + b` with RGB from 0 to 1, as rows of three
   /// coefficients and the offset. Levels first (brightness and warmth scale each channel,
   /// contrast turns around the middle grey), then saturation and hue turn the colours keeping
   /// each one's light, as the Picture panel drew them.
   #[must_use]
   pub fn affine(self) -> [[f64; 4]; 3] {
      let picture = self.clamped();
      let (mut brightness, mut contrast, mut saturation) = (picture.brightness, picture.contrast, picture.saturation);
      if picture.enhance {
         brightness *= 1.04;
         contrast *= 1.12;
         saturation *= 1.25;
      }
      let saturation = saturation.max(LEAST_SATURATION);
      let gains = [1.0 + 0.15 * picture.warmth, 1.0, 1.0 - 0.15 * picture.warmth];
      let turn = multiply(hue_matrix(picture.hue), saturation_matrix(saturation));
      let offset = MID * (1.0 - contrast);
      let mut out = [[0.0; 4]; 3];
      for (row, line) in out.iter_mut().enumerate() {
         for column in 0..3 {
            line[column] = turn[row][column] * contrast * brightness * gains[column];
         }
         // Grey stays grey through the turn: each row's offset is the turn's row times the levels'.
         line[3] = (0..3).map(|k| turn[row][k] * offset).sum();
      }
      out
   }

   /// What the native library takes: `m=` and the twelve numbers.
   #[must_use]
   pub fn native_arg(self) -> String {
      let numbers = self.affine().iter().flatten().map(|n| format!("{n:.6}")).collect::<Vec<_>>();
      format!("m={}", numbers.join(","))
   }
}

fn saturation_matrix(saturation: f64) -> [[f64; 3]; 3] {
   let mut matrix = [[0.0; 3]; 3];
   for (row, line) in matrix.iter_mut().enumerate() {
      for (column, cell) in line.iter_mut().enumerate() {
         *cell = (1.0 - saturation) * LUMA[column] + if row == column { saturation } else { 0.0 };
      }
   }
   matrix
}

/// The hue turned by `degrees`, keeping each colour's light (as CSS's hue-rotate).
fn hue_matrix(degrees: f64) -> [[f64; 3]; 3] {
   let (sin, cos) = degrees.to_radians().sin_cos();
   [
      [0.213 + cos * 0.787 - sin * 0.213, 0.715 - cos * 0.715 - sin * 0.715, 0.072 - cos * 0.072 + sin * 0.928],
      [0.213 - cos * 0.213 + sin * 0.143, 0.715 + cos * 0.285 + sin * 0.140, 0.072 - cos * 0.072 - sin * 0.283],
      [0.213 - cos * 0.213 - sin * 0.787, 0.715 - cos * 0.715 + sin * 0.715, 0.072 + cos * 0.928 + sin * 0.072],
   ]
}

fn multiply(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
   let mut product = [[0.0; 3]; 3];
   for (row, line) in product.iter_mut().enumerate() {
      for (column, cell) in line.iter_mut().enumerate() {
         *cell = (0..3).map(|k| a[row][k] * b[k][column]).sum();
      }
   }
   product
}

/// The streamers' pictures as saved: `{"<user id>": [brightness, contrast, saturation, hue,
/// warmth, enhance 0 or 1], ...}`, plain pictures left out.
#[must_use]
pub fn encode_pictures(pictures: &std::collections::BTreeMap<u64, Picture>) -> String {
   let rows = pictures
      .iter()
      .filter(|(_, picture)| !picture.plain())
      .take(MOST_PICTURES)
      .map(|(user, picture)| {
         let p = picture.clamped();
         format!(
            "\"{user}\":[{:.3},{:.3},{:.3},{:.1},{:.3},{}]",
            p.brightness,
            p.contrast,
            p.saturation,
            p.hue,
            p.warmth,
            u8::from(p.enhance)
         )
      })
      .collect::<Vec<_>>();
   format!("{{{}}}", rows.join(","))
}

/// One saved row read back: six numbers, the last 0 or 1.
#[must_use]
pub fn decode_picture(numbers: &[f64]) -> Option<Picture> {
   let [brightness, contrast, saturation, hue, warmth, enhance] = numbers else {
      return None;
   };
   let picture = Picture {
      brightness: *brightness,
      contrast:   *contrast,
      saturation: *saturation,
      hue:        *hue,
      warmth:     *warmth,
      enhance:    *enhance >= 0.5,
   };
   numbers.iter().all(|n| n.is_finite()).then(|| picture.clamped())
}

/// Whose picture is drawn. The library adjusts every video frame Phoenix draws on the GPU (it
/// can't tell whose a frame is), so a picture is drawn only while one stream is watched: that
/// streamer's. With several watched, none (Discord's own). Until the watched streams are known
/// for sure (the plugin may have started while some were on screen, which no event names), and
/// while none is watched, only the streamer whose panel is open, so its sliders show.
#[must_use]
pub fn drawn_streamer(watching: &Watching, panel: Option<u64>) -> Option<u64> {
   if !watching.sure {
      return panel;
   }
   match watching.count() {
      0 => panel,
      1 => watching.streamer(),
      _ => None,
   }
}

/// The streams this client watches, newest last, from `STREAM_CREATE` and `STREAM_DELETE`; the
/// newest one watched is the one whose picture is drawn.
#[derive(Debug, Default)]
pub struct Watching {
   keys: Vec<String>,
   /// Whether `keys` are all the streams watched: from the gateway's `READY` (a fresh start,
   /// nothing watched yet) or this account leaving its call, until the plugin stops.
   sure: bool,
}

impl Watching {
   /// Nothing is watched now (a fresh session, or the call left): every later stream is known.
   pub fn start_over(&mut self) {
      self.keys.clear();
      self.sure = true;
   }

   /// A stream joined (or updated), unless it is `me`'s own.
   pub fn join(&mut self, key: &str, me: u64) {
      if streamer_of(key).is_none_or(|user| user == me) {
         return;
      }
      if !self.keys.iter().any(|known| known == key) {
         self.keys.push(key.to_owned());
      }
   }

   pub fn leave(&mut self, key: &str) {
      self.keys.retain(|known| known != key);
   }

   /// The streamer drawn now: the newest stream still watched.
   #[must_use]
   pub fn streamer(&self) -> Option<u64> {
      self.keys.last().and_then(|key| streamer_of(key))
   }

   /// How many streams are watched.
   #[must_use]
   pub fn count(&self) -> usize {
      self.keys.len()
   }

   /// Whether `user`'s stream is watched.
   #[must_use]
   pub fn watches(&self, user: u64) -> bool {
      self.keys.iter().any(|key| streamer_of(key) == Some(user))
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn apply(affine: [[f64; 4]; 3], rgb: [f64; 3]) -> [f64; 3] {
      [0, 1, 2].map(|row| (0..3).map(|k| affine[row][k] * rgb[k]).sum::<f64>() + affine[row][3])
   }

   #[test]
   fn a_plain_picture_draws_as_discord() {
      let plain = Picture::default();
      assert!(plain.plain());
      let affine = plain.affine();
      for rgb in [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0], [0.2, 0.6, 0.9]] {
         let out = apply(affine, rgb);
         for i in 0..3 {
            assert!((out[i] - rgb[i]).abs() < 1e-3, "{rgb:?} -> {out:?}");
         }
      }
      assert!(!Picture { enhance: true, ..plain }.plain());
      assert!(!Picture { hue: 10.0, ..plain }.plain());
   }

   #[test]
   fn the_sliders_move_the_picture_the_right_way() {
      let grey = [0.5, 0.5, 0.5];
      let brighter = apply(Picture { brightness: 1.4, ..Picture::default() }.affine(), grey);
      assert!(brighter.iter().all(|c| *c > 0.6), "{brighter:?}");
      let warmer = apply(Picture { warmth: 1.0, ..Picture::default() }.affine(), grey);
      assert!(warmer[0] > grey[0] && warmer[2] < grey[2], "{warmer:?}");
      // Contrast turns around the middle grey: dark gets darker, light lighter, mid stays.
      let contrast = Picture { contrast: 1.5, ..Picture::default() }.affine();
      assert!(apply(contrast, [0.2; 3])[0] < 0.2 && apply(contrast, [0.8; 3])[0] > 0.8);
      assert!((apply(contrast, [MID; 3])[1] - MID).abs() < 1e-3);
      // No saturation: grey to the eye, but never quite flat.
      let grey_out = apply(Picture { saturation: 0.0, ..Picture::default() }.affine(), [1.0, 0.0, 0.0]);
      assert!((grey_out[0] - grey_out[1]).abs() < 0.06 && (grey_out[1] - grey_out[2]).abs() < 0.06, "{grey_out:?}");
      // Hue keeps grey grey.
      let turned = apply(Picture { hue: 120.0, ..Picture::default() }.affine(), grey);
      assert!(turned.iter().all(|c| (c - 0.5).abs() < 0.01), "{turned:?}");
   }

   #[test]
   fn values_are_held_to_the_sliders() {
      let wild = Picture { brightness: 9.0, contrast: -1.0, saturation: f64::NAN, hue: 500.0, warmth: -3.0, enhance: false };
      let held = wild.clamped();
      assert_eq!(held, Picture { brightness: 1.8, contrast: 0.5, saturation: 1.0, hue: 180.0, warmth: -1.0, enhance: false });
      let arg = Picture { brightness: 1.2, ..Picture::default() }.native_arg();
      assert!(arg.starts_with("m=") && arg[2..].split(',').count() == 12, "{arg}");
   }

   #[test]
   fn pictures_are_saved_and_read_back() {
      let mut pictures = std::collections::BTreeMap::new();
      pictures.insert(42, Picture { brightness: 1.2, hue: -30.0, enhance: true, ..Picture::default() });
      pictures.insert(7, Picture::default());
      let saved = encode_pictures(&pictures);
      assert_eq!(saved, "{\"42\":[1.200,1.000,1.000,-30.0,0.000,1]}");
      assert_eq!(decode_picture(&[1.2, 1.0, 1.0, -30.0, 0.0, 1.0]), Some(Picture { brightness: 1.2, hue: -30.0, enhance: true, ..Picture::default() }));
      assert_eq!(decode_picture(&[1.0, 1.0, 1.0, 0.0, 0.0]), None);
      assert_eq!(decode_picture(&[f64::INFINITY, 1.0, 1.0, 0.0, 0.0, 0.0]), None);
   }

   #[test]
   fn the_newest_watched_stream_is_drawn() {
      let mut watching = Watching::default();
      watching.join("guild:1:2:30", 9);
      watching.join("call:5:40", 9);
      watching.join("guild:1:2:9", 9);
      assert_eq!(watching.streamer(), Some(40));
      assert!(!watching.watches(9), "your own stream isn't watched");
      watching.join("guild:1:2:30", 9);
      assert_eq!(watching.streamer(), Some(40), "an update keeps the order");
      watching.leave("call:5:40");
      assert_eq!(watching.streamer(), Some(30));
      assert!(watching.watches(30) && !watching.watches(40));
      watching.join("other", 9);
      assert_eq!(watching.streamer(), Some(30), "a key of another shape is left out");
      assert_eq!(watching.count(), 1);
   }

   #[test]
   fn a_picture_is_drawn_only_for_one_stream() {
      let mut watching = Watching::default();
      // Started mid-call: a stream already watched is unknown, so only the panel's preview.
      watching.join("guild:1:2:40", 9);
      assert_eq!(drawn_streamer(&watching, None), None, "another stream may be on screen");
      assert_eq!(drawn_streamer(&watching, Some(40)), Some(40));
      watching.start_over();
      assert_eq!(drawn_streamer(&watching, None), None);
      assert_eq!(drawn_streamer(&watching, Some(5)), Some(5), "nothing known watched: the open panel's");
      watching.join("guild:1:2:30", 9);
      assert_eq!(drawn_streamer(&watching, None), Some(30));
      assert_eq!(drawn_streamer(&watching, Some(5)), Some(30), "another's panel never tints the watched stream");
      watching.join("guild:1:2:40", 9);
      assert_eq!(drawn_streamer(&watching, Some(30)), None, "two streams on screen: Discord's own");
      watching.leave("guild:1:2:30");
      assert_eq!(drawn_streamer(&watching, None), Some(40));
      assert_eq!(streamer_of("guild:1:2:3"), Some(3));
      assert_eq!(streamer_of("call:2:3"), Some(3));
      assert_eq!(streamer_of("guild:1:2"), None);
   }

   #[test]
   fn the_preview_upload_matches() {
      assert_eq!(
         preview_upload_key("/streams/guild:1:2:3/preview").as_deref(),
         Some("guild:1:2:3")
      );
      assert_eq!(
         preview_upload_key("/streams/call%3A2%3A3/preview").as_deref(),
         Some("call:2:3")
      );
      assert_eq!(
         preview_upload_key("/streams/call:2:3/preview?x=1").as_deref(),
         Some("call:2:3")
      );
      assert!(is_preview_upload("POST", "/streams/guild:1:2:3/preview"));
      assert!(is_preview_upload("post", "/streams/guild:1:2:3/preview"));
   }

   #[test]
   fn other_requests_dont_match() {
      assert!(!is_preview_upload("GET", "/streams/guild:1:2:3/preview"));
      assert!(!is_preview_upload("POST", "/streams/guild:1:2:3/notify"));
      assert!(!is_preview_upload("POST", "/streams//preview"));
      assert!(!is_preview_upload("POST", "/streams/a/b/preview"));
      assert!(!is_preview_upload("POST", "/channels/1/messages"));
      assert!(!is_preview_upload("POST", "/users/@me/billing/subscriptions/preview"));
      assert!(!is_preview_upload("POST", "/streams?user_id=1&first=1"));
      assert!(!is_preview_upload("POST", "/quests/1/preview/complete"));
   }

   #[test]
   fn stream_keys_are_named() {
      assert_eq!(stream_kind("guild:1:2:3"), StreamKind::Server);
      assert_eq!(stream_kind("call:2:3"), StreamKind::Call);
      assert_eq!(stream_kind("guild:1:2"), StreamKind::Other);
      assert_eq!(stream_kind("call:x:3"), StreamKind::Other);
      assert_eq!(stream_kind("other"), StreamKind::Other);
   }

   #[test]
   fn own_preview_requires_a_valid_self_stream_key() {
      assert!(owns_stream(Some(3), "guild:1:2:3"));
      assert!(owns_stream(Some(3), "call:2:3"));
      assert!(!owns_stream(Some(3), "call:2:4"));
      assert!(!owns_stream(Some(3), "call:2:3:extra"));
      assert!(!owns_stream(Some(3), "guild:1::3"));
      assert!(!owns_stream(None, "call:2:3"));
      assert!(!owns_stream(Some(0), "call:2:0"));
   }

   #[test]
   fn own_stream_ignores_other_users_and_old_deletes() {
      let mut stream = OwnStream::default();
      assert!(!stream.active(Some(3)));
      assert!(!stream.create(Some(3), "call:2:4"));
      assert!(stream.create(Some(3), "call:2:3"));
      assert!(!stream.create(Some(3), "call:2:3"));
      assert!(stream.active(Some(3)));
      assert!(!stream.active(Some(4)));
      assert!(stream.create(Some(3), "guild:1:5:3"));
      assert!(!stream.delete("call:2:3"));
      assert!(!stream.delete("guild:1:5:4"));
      assert!(stream.active(Some(3)));
      assert!(stream.delete("guild:1:5:3"));
      assert!(!stream.active(Some(3)));
   }

   #[test]
   fn leaving_moving_and_stopping_clear_the_own_stream() {
      let mut stream = OwnStream::default();
      assert!(stream.create(Some(3), "call:2:3"));
      assert!(!stream.voice_changed(Some(2), None));
      assert!(stream.voice_changed(Some(2), Some(false)));
      assert!(!stream.active(Some(3)));
      assert!(stream.create(Some(3), "call:2:3"));
      assert!(stream.voice_changed(Some(5), Some(true)));
      assert!(stream.create(Some(3), "guild:1:5:3"));
      assert!(stream.voice_changed(None, None));
      assert!(!stream.active(Some(3)));
      assert!(stream.create(Some(3), "guild:1:5:3"));
      stream.clear();
      assert!(!stream.active(Some(3)));
   }

   #[test]
   fn preview_draft_needs_a_picture_when_on_and_allows_turning_off_a_missing_file() {
      let original = PreviewDraft { path: "/missing.jpg".to_owned(), enabled: true };
      let draft = |path: &str, enabled| PreviewDraft { path: path.to_owned(), enabled };
      assert_eq!(draft("  ", true).picture_to_check(&original), Err("Enter a picture file path."));
      assert_eq!(draft("/missing.jpg", false).picture_to_check(&original), Ok(None));
      assert_eq!(draft("", false).picture_to_check(&original), Ok(None));
      assert_eq!(
         draft(" ~/Photos/stream.jpg ", true).picture_to_check(&original),
         Ok(Some("~/Photos/stream.jpg"))
      );
      assert_eq!(
         draft("/new.jpg", false).picture_to_check(&original),
         Ok(Some("/new.jpg"))
      );
      assert!(draft("/new\0.jpg", true).picture_to_check(&original).is_err());
      assert!(draft(&"x".repeat(64 * 1024 + 1), false).picture_to_check(&original).is_err());
   }

   #[test]
   fn a_cancelled_or_edited_draft_cannot_finish_a_stale_save() {
      let saved = PreviewDraft { path: "/old.jpg".to_owned(), enabled: false };
      let mut first = PreviewEdit::new(1, saved.clone());
      first.draft.path = "/first.jpg".to_owned();
      let submitted = first.begin_save().unwrap();
      assert!(first.begin_save().is_none());
      drop(first);

      let mut reopened = PreviewEdit::new(2, saved.clone());
      assert!(reopened.draft == saved);
      reopened.draft.path = "/second.jpg".to_owned();
      let next = reopened.begin_save().unwrap();
      assert!(!reopened.finish_save(1, &submitted));
      reopened.draft.enabled = true;
      assert!(!reopened.finish_save(2, &next));
      let latest = reopened.begin_save().unwrap();
      assert!(reopened.finish_save(2, &latest));
   }

   #[test]
   fn picture_uris_are_recognised() {
      assert!(is_picture_uri("data:image/jpeg;base64,/9j/4AECAw=="));
      assert!(is_picture_uri("data:image/png;base64,iVBORw0KGgo="));
      assert!(!is_picture_uri("data:image/jpeg;base64,"));
      assert!(!is_picture_uri("data:text/plain;base64,aGk="));
      assert!(!is_picture_uri("https://example.com/a.jpg"));
      assert!(!is_picture_uri("data:image/jpeg;base64,ab\"cd"));
      assert!(!is_picture_uri("data:image/jpeg;base64,ab\\u0022"));
   }

   #[test]
   fn the_thumbnail_is_a_json_string() {
      assert_eq!(
         thumbnail_json("data:image/jpeg;base64,/9j/4A==").as_deref(),
         Some("\"data:image/jpeg;base64,/9j/4A==\"")
      );
      assert_eq!(thumbnail_json("data:image/jpeg;base64,a\"b"), None);
   }

   #[test]
   fn the_native_answer_is_read() {
      assert_eq!(
         preview_answer(b"data:image/jpeg;base64,/9j/4A=="),
         Ok("data:image/jpeg;base64,/9j/4A==".to_owned())
      );
      assert_eq!(
         preview_answer(b"error: could not read /x.jpg"),
         Err("could not read /x.jpg".to_owned())
      );
      assert!(preview_answer(b"something").is_err());
      assert!(preview_answer(&[0xFF, 0xFE]).is_err());
   }
}
