//! Commands answered from Discord's own synced settings
//! ([`phoenix_runtime::user_settings`]) and from Sunbird's voice filter
//! switches: someone's local volume and mute, the language, the game
//! activity switch and the Studio input profile; and the input mode from
//! Discord's device preferences.
//!
//! Local volume and mute are saved in the account's settings, which is where
//! Discord's own slider and Mute item save them: a change is the partial
//! settings Discord's pages send, and Discord sends the merged settings back
//! to every session of the account, this client's included, which applies
//! them. Reads come from the cached copy, so a change reads back once that
//! copy is updated.

use std::{
   collections::HashMap,
   sync::{
      Mutex,
      PoisonError,
   },
   time::{
      Duration,
      Instant,
      SystemTime,
      UNIX_EPOCH,
   },
};

use phoenix_runtime::user_settings::{
   self,
   Audio,
   Context,
};
use serde_json::{
   Value,
   json,
};

/// How long a change may take to read back from the cache.
const SAVED: Duration = Duration::from_secs(4);
/// Saved changes kept until the cache shows them, the oldest dropped first.
const KEPT_CHANGES: usize = 256;

/// Changes saved lately by account, context and person, held for a whole
/// change so two never start from the same copy.
type Saved = HashMap<(u64, u8, u64), (Audio, Instant)>;
static CHANGES: Mutex<Option<Saved>> = Mutex::new(None);

fn preloaded(user: u64) -> Result<Vec<u8>, String> {
   let found = super::cache::rows(user, user_settings::QUERY, &[])?;
   match found.rows.first().and_then(|row| row.first()) {
      Some(phoenix_runtime::store::Cell::Blob(proto)) => Ok(proto.clone()),
      _ => Err("no saved settings in the cache yet".to_owned()),
   }
}

/// Which map `args` names: `context: "stream"`, `is_stream` or `stream`
/// true for a Go Live stream's sound, else the voice.
fn context(args: &Value) -> Context {
   let flag = |key: &str| args.get(key).and_then(Value::as_bool) == Some(true);
   if args.get("context").and_then(Value::as_str) == Some("stream") || flag("is_stream") || flag("stream") {
      Context::Stream
   } else {
      Context::Voice
   }
}

fn saved_audio(user: u64, context: Context, person: u64) -> Result<Audio, String> {
   user_settings::audio(&preloaded(user)?, context, person)
      .ok_or_else(|| "the saved settings don't read".to_owned())
      .map(|saved| saved.unwrap_or(Audio::DEFAULT))
}

/// `local_volume {user_id}`: `{user_id, volume}` in percent, 100 for someone
/// with nothing saved.
pub fn local_volume(user: u64, person: u64, args: &Value) -> Result<Value, String> {
   let audio = saved_audio(user, context(args), person)?;
   Ok(json!({ "user_id": person.to_string(), "volume": f64::from(audio.volume) }))
}

/// `local_mute {user_id}`: `{user_id, muted}`.
pub fn local_mute(user: u64, person: u64, args: &Value) -> Result<Value, String> {
   let audio = saved_audio(user, context(args), person)?;
   Ok(json!({ "user_id": person.to_string(), "muted": audio.muted }))
}

/// `set_local_volume {user_id, volume}` (percent, 0 to 200, Discord's
/// slider) and `set_local_mute {user_id, muted}`: saves the person's audio
/// with the one field changed, as `account` (`user`, resolved once by the
/// caller), then waits for the cached copy to say so. One change at a time;
/// a saved change the cache does not show yet is the one the next starts
/// from, however long the cache takes.
#[expect(
   clippy::significant_drop_tightening,
   reason = "held for the whole change, so two never start from the same copy"
)]
pub fn set_local(
   account: &str,
   user: u64,
   person: u64,
   args: &Value,
   change: impl FnOnce(&mut Audio) -> Result<(), String>,
) -> Result<Value, String> {
   let context = context(args);
   let key = (user, context as u8, person);
   let mut changes = CHANGES.lock().unwrap_or_else(PoisonError::into_inner);
   let changes = changes.get_or_insert_with(HashMap::new);
   let cached = saved_audio(user, context, person)?;
   if changes.get(&key).is_some_and(|(saved, _)| *saved == cached) {
      changes.remove(&key);
   }
   let mut audio = changes.get(&key).map_or(cached, |(saved, _)| *saved);
   change(&mut audio)?;
   let now = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX));
   patch(account, user_settings::audio_patch(context, person, audio, now))?;
   if changes.len() >= KEPT_CHANGES
      && let Some(oldest) = changes.iter().min_by_key(|(_, (_, at))| *at).map(|(key, _)| *key)
   {
      changes.remove(&oldest);
   }
   changes.insert(key, (audio, Instant::now()));
   let deadline = Instant::now() + SAVED;
   while Instant::now() < deadline {
      if saved_audio(user, context, person).is_ok_and(|now| now == audio) {
         changes.remove(&key);
         return Ok(Value::Null);
      }
      std::thread::sleep(Duration::from_millis(100));
   }
   log::info!("compat: saved a local audio change; the cache has not shown it yet");
   Ok(Value::Null)
}

/// The volume `args` asks for, in percent.
pub fn volume_of(args: &Value) -> Result<f32, String> {
   let volume = args
      .get("volume")
      .or_else(|| args.get("value"))
      .and_then(Value::as_f64)
      .ok_or("needs volume")?;
   if !(0.0..=200.0).contains(&volume) {
      return Err("volume is 0 to 200 (percent)".to_owned());
   }
   #[expect(clippy::cast_possible_truncation, reason = "checked to be 0 to 200")]
   Ok(volume as f32)
}

/// The mute `args` asks for.
pub fn muted_of(args: &Value) -> Result<bool, String> {
   ["muted", "mute", "value"]
      .iter()
      .find_map(|key| args.get(key).and_then(Value::as_bool))
      .ok_or_else(|| "needs muted".to_owned())
}

/// Sends a partial settings `body` as `account` only.
fn patch(account: &str, body: String) -> Result<(), String> {
   let headers = vec![("content-type".to_owned(), "application/json".to_owned())];
   let sent = crate::discord::send_as(account, "PATCH", user_settings::PATH, headers, body.into_bytes())
      .map_err(|err| err.to_string())?;
   if (200..300).contains(&sent.status) {
      Ok(())
   } else {
      Err(format!("Discord answered {}", sent.status))
   }
}

/// `get_locale`: `{locale}`.
pub fn get_locale(user: u64) -> Result<Value, String> {
   let locale = user_settings::locale(&preloaded(user)?);
   Ok(json!({ "locale": locale }))
}

/// `get_settings`: the settings plugins read, `{show_current_game, locale}`.
pub fn get_settings(user: u64) -> Result<Value, String> {
   let proto = preloaded(user)?;
   Ok(json!({
      "show_current_game": user_settings::shows_current_game(&proto),
      "locale": user_settings::locale(&proto),
   }))
}

/// `set_setting {key, value}`, for `status.show_current_game` only.
pub fn set_setting(account: &str, args: &Value) -> Result<Value, String> {
   match args.get("key").and_then(Value::as_str) {
      Some("status.show_current_game") => {
         let on = args
            .get("value")
            .and_then(Value::as_bool)
            .ok_or("needs a true or false value")?;
         patch(account, user_settings::show_current_game_patch(on))?;
         Ok(Value::Null)
      },
      Some(other) => Err(format!("{other} is not one this build can set")),
      None => Err("needs key".to_owned()),
   }
}

/// The profiles answered and taken.
#[cfg(all(any(windows, target_os = "linux"), x86_desktop))]
const PROFILES: [&str; 2] = ["studio", "custom"];

#[cfg(not(all(any(windows, target_os = "linux"), x86_desktop)))]
pub fn voice_input_profile() -> Result<Value, String> {
   Err("not in this Discord build (it has no command layer)".to_owned())
}

#[cfg(not(all(any(windows, target_os = "linux"), x86_desktop)))]
pub fn set_voice_input_profile(_args: &Value) -> Result<Value, String> {
   Err("not in this Discord build (it has no command layer)".to_owned())
}

/// `voice_input_profile`: `{available, profile}`. `studio` while Sunbird
/// keeps Discord's four voice filters off at each start (what Discord's
/// Studio profile does), else the profile Discord saved.
#[cfg(all(any(windows, target_os = "linux"), x86_desktop))]
#[expect(clippy::unnecessary_wraps, reason = "other platforms answer an error")]
pub fn voice_input_profile() -> Result<Value, String> {
   let filters = crate::stereo::current();
   let studio = filters.manage_filters && !filters.echo && !filters.noise && !filters.krisp && !filters.agc;
   let profile = if studio {
      Some("studio".to_owned())
   } else {
      saved_profile()
   };
   Ok(json!({ "available": PROFILES, "profile": profile }))
}

/// Discord's own saved input profile, from its device preferences.
#[cfg(all(any(windows, target_os = "linux"), x86_desktop))]
fn saved_profile() -> Option<String> {
   let state = phoenix_runtime::state()?;
   let prefs = std::fs::read(state.files_dir().join("device_prefs.json")).ok()?;
   let prefs = serde_json::from_slice::<Value>(&prefs).ok()?;
   let voice = serde_json::from_str::<Value>(prefs.get("libdiscord.voice.preferences")?.as_str()?).ok()?;
   Some(voice.get("input_profile")?.as_str()?.to_owned())
}

/// `set_voice_input_profile {profile}`: `studio` has Sunbird keep Discord's
/// echo cancelling, noise suppression, Krisp and automatic gain off at each
/// start; `custom` hands them back to Discord's own settings. Discord reads
/// them when it starts, so the change counts from the next start.
#[cfg(all(any(windows, target_os = "linux"), x86_desktop))]
pub fn set_voice_input_profile(args: &Value) -> Result<Value, String> {
   let profile = args
      .get("profile")
      .and_then(Value::as_str)
      .ok_or("needs profile")?;
   let mut next = crate::stereo::current();
   match profile {
      "studio" => {
         next.manage_filters = true;
         next.echo = false;
         next.noise = false;
         next.krisp = false;
         next.agc = false;
      },
      "custom" => next.manage_filters = false,
      other => return Err(format!("{other}: this build takes studio or custom")),
   }
   crate::stereo::set(next);
   Ok(Value::Null)
}

/// The device preferences key Discord saves the input mode under. Its Voice
/// settings write `{push_to_talk, vad_threshold_db, vad_auto_threshold,
/// vad_use_krisp, ptt_release_delay_ms}` there, as JSON in a string like every
/// value in that file.
const INPUT_MODE: &str = "libdiscord.voice.input_mode";

/// `voice_input_mode`: the input mode Discord saved in its device
/// preferences, its own fields with `mode` (`push_to_talk` or
/// `voice_activity`) and `saved` beside them; nothing saved is Discord's
/// default, voice activity. Read only: Discord reads the file when it starts
/// and writes it when the mode changes in its Voice settings.
pub fn voice_input_mode() -> Result<Value, String> {
   let state = phoenix_runtime::state().ok_or("Sunbird has not started")?;
   let prefs = match std::fs::read(state.files_dir().join("device_prefs.json")) {
      Ok(bytes) => {
         serde_json::from_slice::<Value>(&bytes).map_err(|_| "Discord's device preferences are not JSON".to_owned())?
      },
      Err(err) if err.kind() == std::io::ErrorKind::NotFound => Value::Null,
      Err(err) => return Err(format!("Discord's device preferences: {err}")),
   };
   input_mode_of(&prefs)
}

/// [`voice_input_mode`]'s answer from the device preferences `prefs`.
fn input_mode_of(prefs: &Value) -> Result<Value, String> {
   let saved = match prefs.get(INPUT_MODE) {
      None | Some(Value::Null) => None,
      Some(Value::String(text)) => {
         Some(serde_json::from_str::<Value>(text).map_err(|_| "Discord's saved input mode is not JSON".to_owned())?)
      },
      Some(other) => Some(other.clone()),
   };
   let is_saved = saved.is_some();
   let mut reply = match saved {
      None => serde_json::Map::new(),
      Some(Value::Object(fields)) => fields,
      Some(_) => return Err("Discord's saved input mode is not the object this build saves".to_owned()),
   };
   let push_to_talk = match reply.get("push_to_talk") {
      None if !is_saved => false,
      Some(Value::Bool(on)) => *on,
      _ => return Err("Discord's saved input mode has no push_to_talk switch".to_owned()),
   };
   reply.insert("push_to_talk".to_owned(), Value::Bool(push_to_talk));
   reply.insert(
      "mode".to_owned(),
      json!(if push_to_talk { "push_to_talk" } else { "voice_activity" }),
   );
   reply.insert("saved".to_owned(), Value::Bool(is_saved));
   Ok(Value::Object(reply))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn the_input_mode_reads_as_discord_saves_it() {
      let nothing = input_mode_of(&json!({"libdiscord.device_prefs.version": "1"})).unwrap();
      assert_eq!(nothing, json!({"mode": "voice_activity", "push_to_talk": false, "saved": false}));
      assert_eq!(input_mode_of(&Value::Null).unwrap()["saved"], false);

      let saved = r#"{"push_to_talk":true,"vad_threshold_db":-60.0,"vad_auto_threshold":true,"vad_use_krisp":true,"ptt_release_delay_ms":20}"#;
      let ptt = input_mode_of(&json!({ INPUT_MODE: saved })).unwrap();
      assert_eq!(ptt["mode"], "push_to_talk");
      assert_eq!(ptt["push_to_talk"], true);
      assert_eq!(ptt["saved"], true);
      assert_eq!(ptt["ptt_release_delay_ms"], 20);
      assert_eq!(ptt["vad_threshold_db"], -60.0);

      let vad = r#"{"push_to_talk":false,"vad_threshold_db":-50.0,"vad_auto_threshold":false,"vad_use_krisp":true,"ptt_release_delay_ms":20}"#;
      assert_eq!(input_mode_of(&json!({ INPUT_MODE: vad })).unwrap()["mode"], "voice_activity");

      for bad in ["not json", "\"push_to_talk\"", r#"{"vad_threshold_db":-60.0}"#, r#"{"push_to_talk":"yes"}"#] {
         assert!(input_mode_of(&json!({ INPUT_MODE: bad })).is_err(), "{bad}");
      }
   }
}
