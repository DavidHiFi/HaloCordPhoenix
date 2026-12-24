//! Voice guards: three of HaloCord Yapfast's call plugins.
//!
//! - Voice state fix: when the voice server keeps listing you muted or deafened (or not) while you
//!   aren't, for 2.5 s, your real state is sent again, at most every 15 s.
//! - Auto camera off: your camera goes off when the server's owner, an admin or a moderator joins
//!   the voice channel you're filming in. People there when the camera came on don't count.
//! - Fake detector: a banner names someone in your call who is heard while their mute or deafen
//!   is on, which no honest client does. Phoenix draws no plugin marks in voice lists, so it is a
//!   banner, once per person per call.
//!
//! Who is where comes from voice state events and the client's own voice store
//! (`voice_state`, `voice_participants`). Fixing and turning the camera off use the client's
//! commands `set_self_mute_deaf` and `stop_camera`.
mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use logic::{
   Detector,
   FixClock,
};
use sunbird::plugin::{
   discord_write::command,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
      now,
      sleep,
      sunbird_version,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   stores::{
      Cell,
      sql,
   },
   ui::notify,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "voiceStateFix",
      title = "Voice state fix",
      description = "When Discord keeps showing you muted or deafened in a call (or not) while you aren't, send your real state again, at most every 15 seconds",
      default = true
   )]
   fix:            bool,
   #[setting(
      key = "fixNotice",
      title = "Tell me when it fixes it",
      description = "A banner each time your state is sent again",
      default = true
   )]
   fix_notice:     bool,
   #[setting(
      key = "autoCameraOff",
      title = "Auto camera off",
      description = "Turn your camera off when the server's owner, an admin or a moderator joins the voice channel you're filming in",
      default = true
   )]
   camera:         bool,
   #[setting(key = "cameraOwner", title = "Server owner", description = "Turn it off when the owner joins", default = true)]
   camera_owner:   bool,
   #[setting(
      key = "cameraAdmins",
      title = "Admins",
      description = "Turn it off when someone with admin rights joins",
      default = true
   )]
   camera_admins:  bool,
   #[setting(
      key = "cameraMods",
      title = "Moderators",
      description = "Turn it off when someone who can manage or moderate the server joins",
      default = true
   )]
   camera_mods:    bool,
   #[setting(
      key = "cameraLeaveOut",
      title = "Leave these people out",
      description = "User IDs, split by commas, whose joining never turns the camera off",
      default = ""
   )]
   camera_skip:    String,
   #[setting(key = "cameraNotice", title = "Tell me when it acts", description = "A banner saying who joined", default = true)]
   camera_notice:  bool,
   #[setting(
      key = "fakeDetector",
      title = "Fake detector",
      description = "A banner names someone in your call who is heard while their mute or deafen is on",
      default = true
   )]
   detector:       bool,
   #[setting(
      key = "detectorCheck",
      title = "How often to look (ms)",
      description = "How often Fake detector looks at who is speaking in your call, from 500 to 5000",
      default = 1000.0
   )]
   detector_every: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Voice,
   Tick,
}

#[derive(Default)]
struct State {
   hooks:      Vec<Subscription>,
   /// The voice channel and server you're in, as your own voice state events say.
   channel:    Option<u64>,
   guild:      Option<u64>,
   /// What the voice server last listed for you: mute and deafen.
   listed:     Option<(bool, bool)>,
   clock:      FixClock,
   /// Whether your camera is on, and who was in your channel when it came on or joined since:
   /// none until that was read, and no join counts until then.
   camera:     bool,
   present:    Option<HashSet<u64>>,
   detector:   Detector,
   running:    bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Whether this Sunbird runs Discord's commands inside Discord's runtime, where one that waits on
/// the network can't crash it: Halo's private build (its version ends in `-halo`), or any build
/// whose command runner grants the `commands-in-runtime` capability tweak, which changes nothing
/// and is let go at once. Asked once per start.
fn commands_safe() -> bool {
   capable(&["commands-in-runtime"])
}

/// Halo's build, or one that grants every capability tweak in `names`, cached for the plugin's
/// life. A build without one refuses its name without asking Discord anything.
fn capable(names: &[&str]) -> bool {
   thread_local! {
      static KNOWN: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
   }
   KNOWN.with(|known| {
      if let Some(capable) = known.get() {
         return capable;
      }
      let capable = logic::private_build(&sunbird_version())
         || names.iter().all(|name| sunbird::plugin::tweaks::take(name).is_ok());
      known.set(Some(capable));
      capable
   })
}

fn snowflake(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn flag(json: &Value, key: &str) -> bool {
   json.get(key).and_then(|value| value.boolean()).unwrap_or(false)
}

/// Your voice state as the client holds it: channel, server, mute, deafen, camera.
async fn own_state() -> Option<(Option<u64>, Option<u64>, bool, bool, bool)> {
   let reply = command("voice_state".to_owned(), "{}".to_owned()).await.ok()?;
   let json = Value::parse(&reply)?;
   if json.kind() != Kind::Object {
      return Some((None, None, false, false, false));
   }
   let channel = json.get("channel_id").as_ref().and_then(snowflake);
   Some((
      channel,
      channel.and(json.get("guild_id").as_ref().and_then(snowflake)),
      flag(&json, "self_mute"),
      flag(&json, "self_deaf"),
      flag(&json, "self_video"),
   ))
}

/// Who sits in `channel`, with whether each is speaking, muted and deafened.
async fn participants(channel: u64) -> Option<Vec<(u64, bool, bool, bool)>> {
   let reply = command("voice_participants".to_owned(), format!("{{\"channel_id\":\"{channel}\"}}")).await.ok()?;
   let list = Value::parse(&reply).filter(|list| list.kind() == Kind::Array)?;
   Some(
      list.items()
         .iter()
         .filter_map(|person| {
            let user = person.get("user_id").as_ref().and_then(snowflake)?;
            Some((user, flag(person, "speaking"), flag(person, "muted"), flag(person, "deafened")))
         })
         .collect(),
   )
}

/// A person's name from the cache, else their id.
async fn name(user: u64) -> String {
   let query = "SELECT coalesce(json_extract(CAST(v AS TEXT), '$.global_name'), \
                json_extract(CAST(v AS TEXT), '$.username')) FROM users WHERE k = ?";
   match sql(query.to_owned(), vec![logic::key(user)]).await.ok().and_then(|rows| rows.rows.into_iter().next()) {
      Some(row) => match row.into_iter().next() {
         Some(Cell::Text(name)) => name,
         _ => user.to_string(),
      },
      None => user.to_string(),
   }
}

/// `user`'s rank on `guild`, from the cache.
async fn rank(guild: u64, user: u64) -> Option<logic::Rank> {
   let rows = sql("SELECT CAST(v AS TEXT) FROM guilds WHERE k = ?".to_owned(), vec![logic::key(guild)]).await.ok()?.rows;
   let Some(Cell::Text(text)) = rows.first().and_then(|row| row.first()) else { return None };
   let json = Value::parse(text)?;
   let owner = json.get("properties").and_then(|properties| properties.get("owner_id")).as_ref().and_then(snowflake);
   let roles: HashMap<u64, u64> = json
      .get("roles")
      .map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .filter_map(|role| {
         Some((role.get("id").as_ref().and_then(snowflake)?, role.get("permissions").as_ref().and_then(snowflake).unwrap_or(0)))
      })
      .collect();
   let rows = sql(
      "SELECT json_extract(CAST(v AS TEXT), '$.roles') FROM members WHERE k = ?".to_owned(),
      vec![format!("{}:{}", logic::key(guild), logic::key(user))],
   )
   .await
   .ok()?
   .rows;
   let member_roles: Vec<u64> = match rows.first().and_then(|row| row.first()) {
      Some(Cell::Text(text)) => Value::parse(text).map(|list| list.items().iter().filter_map(snowflake).collect()).unwrap_or_default(),
      _ => Vec::new(),
   };
   logic::rank(user, guild, owner, &member_roles, &roles)
}

/// Whether a fix decided for `channel` with your `mute` and `deaf` may still go out: the switch
/// is on, you're in the same call, and you still hold the same mute and deafen.
async fn fix_still_due(channel: u64, mute: bool, deaf: bool) -> bool {
   if !Options::load().fix || STATE.with_borrow(|state| state.channel) != Some(channel) {
      return false;
   }
   matches!(own_state().await, Some((Some(now_in), _, now_mute, now_deaf, _)) if now_in == channel && now_mute == mute && now_deaf == deaf)
}

/// Sends your real mute and deafen again. Phoenix's argument names aren't documented, so the
/// second spelling is tried when the first is refused. Each try checks the fix is still due.
async fn resend(channel: u64, mute: bool, deaf: bool) -> Result<(), String> {
   let spellings = [
      format!("{{\"self_mute\":{mute},\"self_deaf\":{deaf}}}"),
      format!("{{\"mute\":{mute},\"deaf\":{deaf}}}"),
   ];
   if !commands_safe() {
      return Err("needs a newer HaloCord build with desktop command support".to_owned());
   }
   let mut last = String::new();
   for args in spellings {
      if !fix_still_due(channel, mute, deaf).await {
         return Err("no longer due".to_owned());
      }
      match command("set_self_mute_deaf".to_owned(), args).await {
         Ok(_) => return Ok(()),
         Err(err) => last = err,
      }
   }
   Err(last)
}

/// Voice state fix: compares what the server listed with what you hold, and fixes it when due.
async fn check_fix() {
   let options = Options::load();
   if !options.fix {
      return;
   }
   let Some(listed) = STATE.with_borrow(|state| state.listed) else { return };
   let Some((Some(channel), _, mute, deaf, _)) = own_state().await else {
      STATE.with_borrow_mut(|state| state.clock.reset());
      return;
   };
   let apart = listed != (mute, deaf);
   if !STATE.with_borrow_mut(|state| state.clock.look(apart, now())) {
      return;
   }
   match resend(channel, mute, deaf).await {
      Ok(()) => {
         write(Level::Info, "hc-halo-voice-guards: sent your voice state again");
         if options.fix_notice {
            notify("Voice state fix", Some("Discord showed your mute or deafen wrong, so it was sent again."), false);
         }
      },
      Err(err) => write(Level::Warn, &format!("hc-halo-voice-guards: set_self_mute_deaf: {err}")),
   }
}

/// Whether Auto camera off may still act on `user`'s join of `channel`: the switch and the
/// rank's switch are on, they aren't left out, you're still in that channel, they're still there,
/// and your camera is on by the client's own state (the events may lag).
async fn camera_still_due(user: u64, channel: u64, rank: logic::Rank) -> bool {
   let options = Options::load();
   if !options.camera
      || logic::ids(&options.camera_skip).contains(&user)
      || !logic::counts(rank, options.camera_owner, options.camera_admins, options.camera_mods)
   {
      return false;
   }
   let here = STATE.with_borrow(|state| {
      state.channel == Some(channel) && state.present.as_ref().is_some_and(|present| present.contains(&user))
   });
   here && matches!(own_state().await, Some((Some(now_in), _, _, _, true)) if now_in == channel)
}

/// Auto camera off: someone joined `channel`, the one you film in.
async fn joined(user: u64, guild: Option<u64>, channel: u64) {
   let options = Options::load();
   if !options.camera || logic::ids(&options.camera_skip).contains(&user) {
      return;
   }
   let Some(guild) = guild else { return };
   let Some(rank) = rank(guild, user).await else { return };
   if !camera_still_due(user, channel, rank).await {
      return;
   }
   if !commands_safe() {
      write(Level::Warn, "hc-halo-voice-guards: Auto camera off needs a newer HaloCord build with desktop command support");
      return;
   }
   match command("stop_camera".to_owned(), "{}".to_owned()).await {
      Ok(_) => {
         STATE.with_borrow_mut(|state| state.camera = false);
         let who = name(user).await;
         write(Level::Info, "hc-halo-voice-guards: camera turned off for a joiner");
         if options.camera_notice {
            notify("Auto camera off", Some(&format!("{who}, {}, joined, so your camera is off.", rank.word())), false);
         }
      },
      Err(err) => write(Level::Warn, &format!("hc-halo-voice-guards: stop_camera: {err}")),
   }
}

/// Reads who is in `channel` as the camera comes on. Until that answer comes, no join counts.
async fn baseline(channel: u64) {
   let here: Option<HashSet<u64>> = participants(channel).await.map(|people| people.iter().map(|person| person.0).collect());
   STATE.with_borrow_mut(|state| {
      if state.channel == Some(channel) && state.camera {
         state.present = here;
      }
   });
}

async fn on_voice(payload: &Payload) {
   let Some(me) = current_user() else { return };
   let json = payload.json();
   let Some(user) = json.get("user_id").as_ref().and_then(snowflake) else { return };
   let channel = json.get("channel_id").as_ref().and_then(snowflake);
   let guild = json.get("guild_id").as_ref().and_then(snowflake);
   if user == me {
      let video = flag(&json, "self_video");
      let started = STATE.with_borrow_mut(|state| {
         if state.channel != channel {
            state.detector.clear();
            state.clock = FixClock::default();
            state.present = None;
            state.camera = false;
         }
         state.channel = channel;
         state.guild = if channel.is_some() { guild } else { None };
         // Only your own switches: a server mute or deafen is the server's, not something to fix.
         state.listed = channel.map(|_| (flag(&json, "self_mute"), flag(&json, "self_deaf")));
         let started = video && !state.camera;
         state.camera = video;
         started.then_some(channel).flatten()
      });
      if let Some(channel) = started {
         baseline(channel).await;
      }
      return;
   }
   let arrived = STATE.with_borrow_mut(|state| {
      let mine = state.channel.is_some() && state.channel == channel;
      let present = state.present.as_mut()?;
      if !mine {
         present.remove(&user);
         return None;
      }
      (state.camera && present.insert(user)).then_some(channel).flatten()
   });
   if let Some(channel) = arrived {
      joined(user, guild, channel).await;
   }
}

/// Fake detector: one look at who is speaking in your call.
async fn look() {
   if !Options::load().detector {
      return;
   }
   let Some(channel) = STATE.with_borrow(|state| state.channel) else { return };
   let Some(people) = participants(channel).await else { return };
   let me = current_user();
   let here: HashSet<u64> = people.iter().map(|person| person.0).collect();
   let mut found = Vec::new();
   STATE.with_borrow_mut(|state| {
      if state.channel != Some(channel) {
         return;
      }
      state.detector.keep_only(&here);
      for (user, speaking, muted, deafened) in &people {
         if Some(*user) != me
            && let Some(fake) = state.detector.see(*user, *speaking, *muted, *deafened)
         {
            found.push((*user, fake));
         }
      }
   });
   for (user, fake) in found {
      let who = name(user).await;
      write(Level::Info, &format!("hc-halo-voice-guards: {} in your call", fake.words()));
      notify("Fake detector", Some(&format!("{who}: {}. They're heard while it is on.", fake.words())), false);
   }
}

fn wait_ms(setting: f64) -> u32 {
   if !setting.is_finite() {
      return 1_000;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 500..=5000")]
   let ms = setting.clamp(500.0, 5_000.0) as u32;
   ms
}

struct VoiceGuards;

#[sunbird_sdk::plugin(
   platform: "desktop",
   tags: Hook,
   settings: Options,
   grants: [gateway, discord_write],
   enabled: false,
   warning: "Voice state fix sends your mute and deafen again, and Auto camera off turns your camera off, by themselves",
   description: "Voice state fix, Auto camera off and Fake detector: Yapfast's call guards",
   version: "0.1.1",
   author: "Halo",
)]
impl Plugin for VoiceGuards {
   async fn init() -> Result<(), String> {
      let none = Filter { channel: None, guild: None, author: None };
      let voice = subscribe(Hook::Voice.into(), Event::VoiceStateUpdate.name(), none)
         .map_err(|err| format!("voice states: {}", err.name()))?;
      STATE.with_borrow_mut(|state| {
         state.hooks = vec![voice];
         state.running = true;
      });
      if let Some((channel, guild, _, _, video)) = own_state().await {
         STATE.with_borrow_mut(|state| {
            state.channel = channel;
            state.guild = guild;
            state.camera = video;
         });
         if let Some(channel) = channel.filter(|_| video) {
            baseline(channel).await;
         }
      }
      defer(Hook::Tick.into(), 0);
      Ok(())
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      on_voice(payload).await;
   }

   async fn deferred(tag: Hook, _id: u64) {
      if tag != Hook::Tick {
         return;
      }
      sleep(wait_ms(Options::load().detector_every)).await;
      if STATE.with_borrow(|state| state.channel.is_some()) {
         check_fix().await;
         look().await;
         let retry = STATE.with_borrow(|state| state.channel.filter(|_| state.camera && state.present.is_none()));
         if let Some(channel) = retry {
            baseline(channel).await;
         }
      }
      if STATE.with_borrow(|state| state.running) {
         defer(Hook::Tick.into(), 0);
      }
   }

   async fn account_switched(_user: u64) {
      STATE.with_borrow_mut(|state| {
         state.channel = None;
         state.guild = None;
         state.listed = None;
         state.camera = false;
         state.present = None;
         state.detector.clear();
         state.clock = FixClock::default();
      });
   }
}
