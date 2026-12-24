mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use logic::{
   Attempt,
   Audio,
   CarryOver,
   Live,
   Move,
   Own,
   Saved,
   Unit,
   WatchMode,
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
   ui::{
      Choice,
      choose,
      toast,
   },
};
use sunbird_sdk::Event;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Watching {
   #[choice(value = "safe", label = "Only on supported HaloCord builds (safe)")]
   Safe,
   #[choice(value = "never", label = "Never: just tell me who went live")]
   Never,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "autoWatch",
      title = "Watch streams in your call",
      description = "Streams that go live in a call you're in, and the ones already live as you \
                     join, open for you, up to 4 a call (Yapfast's auto-watch)",
      default = true
   )]
   auto_watch: bool,
   #[setting(
      key = "watchPeople",
      title = "Always watch these people",
      description = "Discord user ids (Developer Mode: right-click someone, Copy User ID), \
                     separated by spaces or commas. Their streams open whenever they go live in \
                     your call, even with the switch above off",
      default = ""
   )]
   people:   String,
   #[setting(
      key = "watchMode",
      title = "Opening streams",
      description = "Opening streams automatically can close Discord on older builds, so streams \
                     open by themselves only on supported HaloCord builds. Otherwise you get a note to \
                     click the stream",
      default = Watching::Safe
   )]
   mode:     Watching,
   #[setting(
      key = "unmuteOnJoin",
      title = "Join calls with your mic on",
      description = "When you join a call muted or deafened here, your mic turns on and you hear \
                     again, as in Yapfast",
      default = true
   )]
   unmute:   bool,
   #[setting(
      key = "deafenOnJoin",
      title = "Join calls deafened",
      description = "Deafens you as you join a call here; wins over the switch above",
      default = false
   )]
   deafen:   bool,
   #[setting(
      key = "yapfastSaved",
      title = "Saved in HaloCord Yapfast",
      description = "Per-person volumes, stream volumes, mutes, soundboard mutes and cameras off \
                     that Yapfast kept, one kind per line (filled in for you)",
      default = "",
      multiline
   )]
   saved:    String,
   #[setting(
      key = "bringOver",
      title = "Bring them into Discord",
      description = "Turn on to put the list above into Discord's own per-person settings. Those \
                     sync to your account, so your other devices get them too. Asks first. To do \
                     it again, turn it off and on",
      default = false
   )]
   bring:    bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Voice,
   Call,
   Start,
   Own,
   Streams,
   Bring,
}

#[derive(Default)]
struct State {
   me:         u64,
   /// This client's gateway session, from READY: only its own voice events describe a join here.
   session:    Option<String>,
   /// Whether where this client was at the start is known; until then nothing counts as a join.
   started:    bool,
   /// Bumped on an account switch, so an older start stops.
   generation: u64,
   /// This client's call, `(server or 0, channel)`, as its own voice state last said.
   here:       Option<(u64, u64)>,
   /// Bumped each time `here` changes, so work for an earlier call stops.
   call:       u64,
   /// Bumped on each of the account's own voice events that changes channel; only the newest
   /// check runs on.
   own_events: u64,
   /// The channel and mute/deafen this session's own voice event showed as it joined.
   at_join:    Option<(u64, Own)>,
   /// Who is live in this client's call.
   live:       HashSet<u64>,
   /// People whose stream, this time they went live, was already opened or pointed out.
   handled:    HashSet<u64>,
   /// People seen in this call before, so their streams starting now are new.
   known:      HashSet<u64>,
   /// Whether a stream first seen now may be opened: true after a join, and after the start
   /// only once the client's voice store said who was already live.
   trust_live: bool,
   /// Streams this call opened.
   opened:     usize,
   /// Names from the gateway's member data.
   names:      HashMap<u64, String>,
   bringing:   bool,
   hooks:      Vec<Subscription>,
}

impl State {
   /// A new call (or none): everything about the last one goes.
   fn enter(&mut self, here: Option<(u64, u64)>, trust_live: bool) -> u64 {
      self.here = here;
      self.call += 1;
      self.live.clear();
      self.handled.clear();
      self.known.clear();
      self.trust_live = trust_live;
      self.opened = 0;
      self.call
   }
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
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

fn say(level: Level, text: &str) {
   write(level, &format!("callprefs: {text}"));
}

fn id(json: &Value, key: &str) -> Option<u64> {
   json.get(key)?.unsigned()
}

fn flag(json: &Value, key: &str) -> bool {
   json.get(key).and_then(|value| value.boolean()).unwrap_or(false)
}

fn text(json: Option<&Value>, key: &str) -> Option<String> {
   json?.get(key)?.text().filter(|text| !text.is_empty())
}

// ── This client's voice ──────────────────────────────────────────────────────

struct Now {
   guild:   u64,
   channel: Option<u64>,
   own:     Own,
}

fn now_of(reply: &str) -> Option<Now> {
   let json = Value::parse(reply)?;
   let channel = id(&json, "channel_id").filter(|&channel| channel != 0);
   Some(Now {
      guild: if channel.is_some() { id(&json, "guild_id").unwrap_or(0) } else { 0 },
      channel,
      own: Own {
         mute: flag(&json, "self_mute"),
         deaf: flag(&json, "self_deaf"),
      },
   })
}

/// This client's own voice state (`voice_state`, known safe from plugins).
async fn voice_now() -> Option<Now> {
   now_of(&command("voice_state".to_owned(), "{}".to_owned()).await.ok()?)
}

/// Who in `channel` is live, from the client's own voice store.
async fn live_in(channel: u64) -> Option<Vec<u64>> {
   let reply =
      command("voice_participants".to_owned(), format!("{{\"channel_id\":\"{channel}\"}}"))
         .await
         .ok()?;
   let list = Value::parse(&reply).filter(|list| list.kind() == Kind::Array)?;
   Some(
      list
         .items()
         .iter()
         .filter(|person| flag(person, "streaming"))
         .filter_map(|person| id(person, "user_id"))
         .collect(),
   )
}

fn still(call: u64) -> bool {
   STATE.with_borrow(|state| state.call == call)
}

/// Takes `now` as where this client already is: nothing is done to that call, and streams
/// already live there count as handled. If the voice store can't say who is live, a stream first
/// seen later counts as already live too, unless that person was seen in the call before it.
async fn baseline(now: &Now, generation: u64) {
   let live = match now.channel {
      Some(channel) => live_in(channel).await,
      None => Some(Vec::new()),
   };
   STATE.with_borrow_mut(|state| {
      if state.started || state.generation != generation {
         return;
      }
      state.started = true;
      state.at_join = None;
      let trust = live.is_some();
      state.enter(now.channel.map(|channel| (now.guild, channel)), trust);
      let me = state.me;
      state.live = live.unwrap_or_default().into_iter().filter(|&user| user != me).collect();
      state.handled = state.live.clone();
   });
}

/// Reads where this client is when the plugin starts (or the account changes), so turning it on
/// mid-call changes nothing. Early in Discord's start the command runner has no client yet.
async fn start(generation: u64) {
   for _ in 0..30 {
      if STATE.with_borrow(|state| state.started || state.generation != generation) {
         return;
      }
      if let Some(now) = voice_now().await {
         baseline(&now, generation).await;
         return;
      }
      sleep(1000).await;
   }
}

/// After one of the account's own voice events: whether this client joined, moved or left. The
/// event may be another device's (a phone), which this client's `voice_state` never shows.
/// Before the start's reading, whatever it finds is the baseline, never a join.
async fn own_changed(event: u64) {
   for _ in 0..8 {
      sleep(400).await;
      let (newest, started, generation) = STATE.with_borrow(|state| {
         (state.own_events == event, state.started, state.generation)
      });
      if !newest {
         return;
      }
      let Some(now) = voice_now().await else {
         continue;
      };
      if !started {
         baseline(&now, generation).await;
         return;
      }
      let before = STATE.with_borrow(|state| state.here.map(|(_, channel)| channel));
      match logic::moved(before, now.channel) {
         Move::Joined => {
            let at_join = STATE.with_borrow_mut(|state| {
               state.at_join.take().filter(|&(at, _)| Some(at) == now.channel).map(|(_, own)| own)
            });
            joined(now, at_join).await;
            return;
         },
         Move::Left => {
            STATE.with_borrow_mut(|state| {
               state.at_join = None;
               state.enter(None, true);
            });
            return;
         },
         Move::Stayed => {},
      }
   }
   // No join came of it here: what the event showed says nothing about a later one.
   STATE.with_borrow_mut(|state| {
      if state.own_events == event {
         state.at_join = None;
      }
   });
}

async fn joined(now: Now, at_join: Option<Own>) {
   let Some(channel) = now.channel else {
      return;
   };
   let call = STATE.with_borrow_mut(|state| state.enter(Some((now.guild, channel)), true));
   let options = Options::load();
   let mut own = now.own;
   // Halo pressed mute or deafen since joining, or the join's own event was not seen: the call
   // is his to set.
   let allowed = logic::may_toggle_join(at_join, own);
   for _ in 0..3 {
      if !allowed {
         break;
      }
      let Some(toggle) = logic::join_step(own, options.unmute, options.deafen) else {
         break;
      };
      if !still(call) {
         return;
      }
      // Read again just before: the toggles flip, so any change since means Halo pressed one.
      let Some(fresh) = voice_now().await.filter(|fresh| fresh.channel == Some(channel)) else {
         break;
      };
      if fresh.own != own {
         break;
      }
      match command(toggle.command().to_owned(), "{}".to_owned()).await {
         Ok(reply) => {
            let Some(after) = now_of(&reply) else {
               break;
            };
            if after.own == own {
               break;
            }
            own = after.own;
         },
         Err(err) => {
            say(Level::Warn, &format!("{} failed: {err}", toggle.command()));
            break;
         },
      }
   }
   if let Some(live) = live_in(channel).await {
      STATE.with_borrow_mut(|state| {
         if state.call == call {
            let me = state.me;
            state.live.extend(live.into_iter().filter(|&user| user != me));
         }
      });
   }
   streams(call).await;
}

// ── Streams ──────────────────────────────────────────────────────────────────

/// Someone's voice state in a call: who, where, and whether they stream.
fn seen(state: &mut State, json: &Value) {
   let Some(user) = id(json, "user_id") else {
      return;
   };
   let channel = id(json, "channel_id");
   if user == state.me {
      // Only this session's own events say how this client joined; until READY names the
      // session, none does.
      let ours = state
         .session
         .as_ref()
         .is_some_and(|mine| text(Some(json), "session_id").as_ref() == Some(mine));
      if ours && channel.is_none() {
         state.at_join = None;
      }
      if channel != state.here.map(|(_, channel)| channel) {
         if ours
            && let Some(channel) = channel
            && state.at_join.is_none_or(|(at, _)| at != channel)
         {
            state.at_join = Some((channel, Own {
               mute: flag(json, "self_mute"),
               deaf: flag(json, "self_deaf"),
            }));
         }
         state.own_events += 1;
         defer(Hook::Own.into(), state.own_events);
      }
      return;
   }
   let member = json.get("member");
   let person = member.as_ref().and_then(|member| member.get("user"));
   if let Some(name) = text(member.as_ref(), "nick")
      .or_else(|| text(person.as_ref(), "global_name"))
      .or_else(|| text(person.as_ref(), "username"))
   {
      state.names.insert(user, name);
   }
   let here = state.here.is_some_and(|(_, at)| channel == Some(at));
   if here && flag(json, "self_stream") {
      if state.live.insert(user) {
         if state.trust_live || state.known.contains(&user) {
            defer(Hook::Streams.into(), state.call);
         } else {
            // Live from before the plugin could see: not going live now.
            state.handled.insert(user);
         }
      }
   } else {
      state.live.remove(&user);
      state.handled.remove(&user);
   }
   if here {
      state.known.insert(user);
   }
}

fn seen_all(state: &mut State, list: Option<Value>) {
   if let Some(list) = list.filter(|list| list.kind() == Kind::Array) {
      for item in list.items() {
         seen(state, &item);
      }
   }
}

/// Someone's name from the gateway, or the client's cache of users.
async fn name_of(user: u64) -> String {
   if let Some(name) = STATE.with_borrow(|state| state.names.get(&user).cloned()) {
      return name;
   }
   let row = sql(
      "SELECT coalesce(json_extract(CAST(v AS TEXT), '$.global_name'), \
       json_extract(CAST(v AS TEXT), '$.username')) FROM users WHERE k = ? LIMIT 1"
         .to_owned(),
      vec![format!("{user:020}")],
   )
   .await
   .ok()
   .and_then(|rows| rows.rows.into_iter().next()?.into_iter().next());
   match row {
      Some(Cell::Text(name)) if !name.is_empty() => name,
      _ => "Someone".to_owned(),
   }
}

/// Gives back a stream slot taken for a watch that did not happen, and looks again at streams
/// that were waiting for one.
fn release(call: u64) {
   STATE.with_borrow_mut(|state| {
      if state.call == call {
         state.opened = state.opened.saturating_sub(1);
         defer(Hook::Streams.into(), call);
      }
   });
}

/// Whether this client is in `channel` right now, by its own voice state.
async fn there(channel: u64, call: u64) -> bool {
   voice_now().await.is_some_and(|now| now.channel == Some(channel)) && still(call)
}

/// Opens or points out each stream live in this client's call not yet handled.
async fn streams(call: u64) {
   let options = Options::load();
   let people = logic::ids(&options.people);
   let mode = match options.mode {
      Watching::Safe => WatchMode::Safe,
      Watching::Never => WatchMode::Never,
   };
   let can_watch = logic::may_watch(mode, commands_safe());
   let mut todo: Vec<u64> = STATE.with_borrow(|state| {
      if state.call != call {
         return Vec::new();
      }
      state.live.difference(&state.handled).copied().collect()
   });
   todo.sort_unstable();
   for user in todo {
      let decision = STATE.with_borrow_mut(|state| {
         let (Some((guild, channel)), true) = (state.here, state.call == call) else {
            return None;
         };
         if !state.live.contains(&user) {
            return None;
         }
         let wanted = logic::wants(user, state.me, options.auto_watch, &people);
         let live = logic::on_live(wanted, state.handled.contains(&user), state.opened, can_watch);
         // One waiting for a slot stays unhandled, to be looked at again when one frees.
         if live != Live::Full {
            state.handled.insert(user);
         }
         if live == Live::Watch {
            state.opened += 1;
         }
         Some((live, guild, channel))
      });
      let Some((live, guild, channel)) = decision else {
         continue;
      };
      if matches!(live, Live::Nothing | Live::Full) {
         continue;
      }
      if live == Live::Watch {
         // This client may have left a moment ago, before its own voice event was checked.
         if !there(channel, call).await {
            release(call);
            continue;
         }
         let key = logic::stream_key(guild, channel, user);
         match command("watch_stream".to_owned(), format!("{{\"stream_key\":\"{key}\"}}")).await {
            Ok(_) => {
               say(Level::Info, "opened a stream that went live in the call");
               continue;
            },
            Err(err) => {
               say(Level::Warn, &format!("watch_stream failed: {err}"));
               release(call);
            },
         }
      }
      // The name first: the check right before the note then has nothing to wait on after it.
      let name = name_of(user).await;
      if there(channel, call).await {
         toast(&format!("Watch {name}'s stream: it's live in your call"));
      }
   }
}

// ── Bringing Yapfast's values over ─────────────────────────────────────────

/// Why the carry-over stopped part way: another account came to the front, and commands act as
/// the account in front (Sunbird can't bind one to an account until patch #7).
#[derive(Clone, Copy, Debug)]
struct Abort;

/// The account that said yes.
#[derive(Clone, Copy)]
struct Guard {
   account: u64,
}

/// Runs one carry-over command while the account that said yes is in front, and checks again
/// after it: a switch in between may have sent it to the other account, which then stops
/// everything and is said. The inner result is the command's own.
async fn guarded(guard: Guard, name: &str, args: &str) -> Result<Result<String, String>, Abort> {
   if current_user() != Some(guard.account) {
      return Err(Abort);
   }
   let answer = command(name.to_owned(), args.to_owned()).await;
   if current_user() != Some(guard.account) {
      return Err(Abort);
   }
   Ok(answer)
}

/// A command's answer as a number: a bare number, or the first of `keys` in an object.
fn answer_number(reply: &str, keys: &[&str]) -> Option<f64> {
   let json = Value::parse(reply)?;
   match json.kind() {
      Kind::Number => json.number(),
      Kind::Object => keys.iter().find_map(|key| json.get(key)?.number()),
      _ => None,
   }
}

fn answer_flag(reply: &str, keys: &[&str]) -> Option<bool> {
   let json = Value::parse(reply)?;
   match json.kind() {
      Kind::Boolean => json.boolean(),
      Kind::Object => keys.iter().find_map(|key| json.get(key)?.boolean()),
      _ => None,
   }
}

async fn read_volume(guard: Guard, args: &str) -> Result<Option<f64>, Abort> {
   Ok(guarded(guard, "local_volume", args)
      .await?
      .ok()
      .and_then(|reply| answer_number(&reply, &["volume", "value"])))
}

async fn read_flag(guard: Guard, name: &str, args: &str) -> Result<Option<bool>, Abort> {
   Ok(guarded(guard, name, args).await?.ok().and_then(|reply| {
      answer_flag(&reply, &["muted", "mute", "disabled", "video_disabled", "value"])
   }))
}

async fn write_volume(
   guard: Guard,
   user: u64,
   stream: bool,
   value: f64,
   shape: usize,
) -> Result<(), Abort> {
   if let Some(args) = logic::volume_writes(user, stream, value).get(shape) {
      // Its answer says nothing either way: a refused or pending write may still have landed,
      // so every write is judged by reading back.
      let _ = guarded(guard, "set_local_volume", args).await?;
   }
   Ok(())
}

/// Discord's saved per-person audio settings, from the client's cache.
async fn saved_audio() -> Option<Saved> {
   let rows = sql(
      "SELECT v FROM user_settings_proto WHERE k = 'settings.preloaded' LIMIT 1".to_owned(),
      Vec::new(),
   )
   .await
   .ok()?;
   match rows.rows.into_iter().next()?.into_iter().next()? {
      Cell::Blob(bytes) => logic::saved_audio(&bytes),
      _ => None,
   }
}

/// How `local_volume` answers: which read shape and which unit, proved on people whose saved
/// level is known.
async fn volume_reading(
   guard: Guard,
   saved: &HashMap<u64, Audio>,
   skip: &[u64],
) -> Result<Option<(usize, Unit)>, Abort> {
   let people = logic::calibration(saved, skip, 3);
   for shape in 0..logic::volume_reads(0, false).len() {
      let mut pairs = Vec::new();
      for &(user, level) in &people {
         let Some(answer) = read_volume(guard, &logic::volume_reads(user, false)[shape]).await?
         else {
            break;
         };
         pairs.push((level, answer));
      }
      if pairs.len() == people.len()
         && let Some(unit) = logic::unit_of(&pairs)
      {
         return Ok(Some((shape, unit)));
      }
   }
   Ok(None)
}

/// Which stream read shape answers with people's stream levels rather than their voices'.
async fn stream_reading(
   guard: Guard,
   saved: &Saved,
   unit: Unit,
   skip: &[u64],
) -> Result<Option<usize>, Abort> {
   let mut people: Vec<(u64, f64, f64)> = saved
      .streams
      .iter()
      .filter(|(user, _)| !skip.contains(user))
      .filter_map(|(user, stream)| {
         let voice = saved.voices.get(user).map_or(100.0, |audio| audio.volume);
         ((stream.volume - voice).abs() > 5.0).then_some((*user, stream.volume, voice))
      })
      .collect();
   people.sort_unstable_by_key(|&(user, ..)| user);
   people.truncate(3);
   if people.len() < 2 {
      return Ok(None);
   }
   'shapes: for shape in 0..logic::volume_reads(0, true).len() {
      for &(user, stream, voice) in &people {
         let Some(answer) = read_volume(guard, &logic::volume_reads(user, true)[shape]).await?
         else {
            continue 'shapes;
         };
         if !unit.same(answer, unit.in_unit(stream))
            || unit.same(answer, unit.in_unit(voice))
         {
            continue 'shapes;
         }
      }
      return Ok(Some(shape));
   }
   Ok(None)
}

#[derive(Default)]
struct Tally {
   done:    usize,
   already: usize,
   failed:  usize,
   /// People whose level could not be put back after a wrong write.
   broken:  Vec<u64>,
   /// The write shape that read back right.
   shape:   Option<usize>,
}

/// How one kind of level is read and written.
#[derive(Clone, Copy)]
struct Levels {
   unit:        Unit,
   stream:      bool,
   /// Read shape for this kind.
   read:        usize,
   /// Read shape for voices, to check a stream write left the voice alone.
   voice_read:  usize,
   /// Write shape proved for voices, to put a voice back.
   voice_write: Option<usize>,
}

impl Levels {
   fn read_args(self, user: u64) -> String {
      logic::volume_reads(user, self.stream)[self.read].clone()
   }

   fn voice_args(self, user: u64) -> String {
      logic::volume_reads(user, false)[self.voice_read].clone()
   }
}

/// Sets voices' (or streams') levels, each read back after every write, answered or not. A
/// write that moved something the wrong way is put back and stops the rest, since then the unit
/// or the shape is not what it seemed.
async fn set_volumes(
   guard: Guard,
   targets: &[(u64, f64)],
   levels: Levels,
   tally: &mut Tally,
) -> Result<(), Abort> {
   let unit = levels.unit;
   let mut write_shape: Option<usize> = None;
   for (index, &(user, level)) in targets.iter().enumerate() {
      let want = unit.in_unit(level);
      let Some(before) = read_volume(guard, &levels.read_args(user)).await? else {
         tally.failed += 1;
         continue;
      };
      if unit.same(before, want) {
         tally.already += 1;
         continue;
      }
      let voice_before = if levels.stream {
         let Some(voice) = read_volume(guard, &levels.voice_args(user)).await? else {
            tally.failed += 1;
            continue;
         };
         Some(voice)
      } else {
         None
      };
      let shapes: Vec<usize> = match write_shape {
         Some(shape) => vec![shape],
         None => (0..logic::volume_writes(user, levels.stream, want).len()).collect(),
      };
      // Until a read-back clears them, they are named in the box, so a stop part way still says
      // whose level may have moved.
      tally.broken.push(user);
      let mut set = false;
      for shape in shapes {
         write_volume(guard, user, levels.stream, want, shape).await?;
         let after = read_volume(guard, &levels.read_args(user)).await?;
         let voice = match voice_before {
            Some(voice_before) => {
               Some((voice_before, read_volume(guard, &levels.voice_args(user)).await?))
            },
            None => None,
         };
         match logic::attempt(unit, want, before, after, voice) {
            Attempt::Set => {
               write_shape = Some(shape);
               tally.shape = write_shape;
               set = true;
               break;
            },
            Attempt::Untouched => {},
            Attempt::Wrong => {
               say(Level::Warn, &format!("a volume write did not read back right (shape {shape})"));
               if put_back(guard, user, levels, shape, before, voice_before).await? {
                  tally.broken.retain(|&other| other != user);
               }
               tally.failed += targets.len() - index;
               return Ok(());
            },
         }
      }
      tally.broken.retain(|&other| other != user);
      if set {
         tally.done += 1;
      } else {
         tally.failed += 1;
      }
   }
   Ok(())
}

/// Puts a person's level (and, after a stream write, their voice) back where it was, writing only
/// what moved, then reads both. Whether both are back.
async fn put_back(
   guard: Guard,
   user: u64,
   levels: Levels,
   shape: usize,
   before: f64,
   voice_before: Option<f64>,
) -> Result<bool, Abort> {
   let unit = levels.unit;
   let back = |now: Option<f64>, was: f64| now.is_some_and(|now| unit.same(now, was));
   if !back(read_volume(guard, &levels.read_args(user)).await?, before) {
      write_volume(guard, user, levels.stream, before, shape).await?;
   }
   // Checked after the write above too, which went through the shape that went wrong.
   if let Some(voice_before) = voice_before
      && !back(read_volume(guard, &levels.voice_args(user)).await?, voice_before)
   {
      write_volume(guard, user, false, voice_before, levels.voice_write.unwrap_or(0)).await?;
   }
   let level_back = back(read_volume(guard, &levels.read_args(user)).await?, before);
   let voice_back = match voice_before {
      Some(voice_before) => back(read_volume(guard, &levels.voice_args(user)).await?, voice_before),
      None => true,
   };
   Ok(level_back && voice_back)
}

/// Turns a flag on (`set_local_mute`, `set_local_video_disabled`) for each person, each read
/// back after every write, answered or not. `proof` holds people whose flag is known on and
/// off, to prove the read shape.
async fn set_flags(
   guard: Guard,
   names: (&str, &str),
   writes: fn(u64) -> Vec<String>,
   targets: &[u64],
   proof: Option<(u64, u64)>,
   tally: &mut Tally,
) -> Result<(), Abort> {
   let (read_name, write_name) = names;
   let mut read_shape = None;
   for shape in 0..logic::flag_reads(0).len() {
      let fits = match proof {
         Some((on, off)) => {
            read_flag(guard, read_name, &logic::flag_reads(on)[shape]).await? == Some(true)
               && read_flag(guard, read_name, &logic::flag_reads(off)[shape]).await?
                  == Some(false)
         },
         None => match targets.first() {
            Some(&user) => {
               read_flag(guard, read_name, &logic::flag_reads(user)[shape]).await?.is_some()
            },
            None => false,
         },
      };
      if fits {
         read_shape = Some(shape);
         break;
      }
   }
   let Some(read_shape) = read_shape else {
      tally.failed += targets.len();
      return Ok(());
   };
   let mut write_shape: Option<usize> = None;
   for &user in targets {
      let read = logic::flag_reads(user)[read_shape].clone();
      match read_flag(guard, read_name, &read).await? {
         Some(true) => {
            tally.already += 1;
            continue;
         },
         Some(false) => {},
         None => {
            tally.failed += 1;
            continue;
         },
      }
      let shapes: Vec<usize> = match write_shape {
         Some(shape) => vec![shape],
         None => (0..writes(user).len()).collect(),
      };
      let mut set = false;
      // Every shape only turns the flag on, so one that misses changes nothing.
      for shape in shapes {
         let _ = guarded(guard, write_name, &writes(user)[shape]).await?;
         if read_flag(guard, read_name, &read).await? == Some(true) {
            write_shape = Some(shape);
            set = true;
            break;
         }
      }
      if set {
         tally.done += 1;
      } else {
         tally.failed += 1;
      }
   }
   Ok(())
}

fn counts(what: &str, total: usize, tally: &Tally) -> String {
   let mut line = format!("{what}: {} of {total} set", tally.done + tally.already);
   if tally.already > 0 {
      line.push_str(&format!(" ({} already were)", tally.already));
   }
   if tally.failed > 0 {
      line.push_str(&format!(", {} not", tally.failed));
   }
   line
}

async fn names(people: &[u64]) -> String {
   let mut out = Vec::new();
   for &user in people {
      out.push(name_of(user).await);
   }
   out.join(", ")
}

async fn ok_box(title: &str, message: String) {
   choose(Some(title.to_owned()), Some(message), vec![Choice {
      label:  "OK".to_owned(),
      icon:   None,
      danger: false,
   }])
   .await;
}

async fn bring_over() {
   if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.bringing, true)) {
      return;
   }
   bring().await;
   STATE.with_borrow_mut(|state| state.bringing = false);
}

/// What the carry-over did, kind by kind.
#[derive(Default)]
struct Brought {
   report: Vec<String>,
   broken: Vec<u64>,
}

async fn bring() {
   let options = Options::load();
   if !options.bring {
      return;
   }
   let carry = CarryOver::parse(&options.saved);
   if carry.is_empty() {
      toast("Nothing from Yapfast to bring over");
      return;
   }
   // The commands it needs are unproven from plugins on the standard build, where one could
   // close Discord, and nothing there can stop a call starting under one.
   if !commands_safe() {
      ok_box(
         "Update HaloCord to bring over call settings",
         "Bringing the Yapfast settings over uses Discord commands that can close Discord on the \
          older builds. Once HaloCord has the crash fix, \
          turn \"Bring them into Discord\" off and on."
            .to_owned(),
      )
      .await;
      return;
   }
   let Some(account) = current_user() else {
      return;
   };
   let picked = choose(
      Some("Bring Yapfast's settings over?".to_owned()),
      Some(format!(
         "{} volumes, {} stream volumes, {} mutes and {} cameras off go into Discord's own \
          per-person settings. Those sync to your account, so your phone gets them too. Each one \
          is read back; anything that doesn't fit is put back. Don't switch accounts meanwhile.",
         carry.volumes.len(),
         carry.stream_volumes.len(),
         carry.mutes.len(),
         carry.video_off.len(),
      )),
      vec![
         Choice {
            label:  "Bring them over".to_owned(),
            icon:   None,
            danger: false,
         },
         Choice {
            label:  "Not now".to_owned(),
            icon:   None,
            danger: false,
         },
      ],
   )
   .await;
   if picked != Some(0) {
      return;
   }
   // Bound to the account that said yes; every command checks it before and after.
   let guard = Guard { account };
   let saved = saved_audio().await.unwrap_or_default();
   let mut brought = Brought::default();
   let stopped = carry_over(guard, &carry, &saved, &mut brought).await.err();
   let why = if stopped.is_some() {
      "\n\nStopped: another account came to the front, and the last change may have gone to \
       that account. Switch back and turn the switch off and on to finish."
   } else {
      ""
   };
   say(Level::Info, &format!("brought over: {}{}", brought.report.join("; "), why.trim()));
   let mut message = brought.report.join("\n");
   message.push_str(why);
   if !brought.broken.is_empty() {
      message.push_str(&format!(
         "\n\nCheck the volume of {} in their menu: it may not be back where it was.",
         names(&brought.broken).await
      ));
   }
   let soundboard: Vec<u64> = carry
      .soundboard_mutes
      .iter()
      .copied()
      .filter(|user| !saved.voices.get(user).is_some_and(|audio| audio.soundboard_muted))
      .collect();
   if !soundboard.is_empty() {
      message.push_str(&format!(
         "\n\nBy hand (no command for it): Mute Soundboard in the menu of {}.",
         names(&soundboard).await
      ));
   }
   ok_box("Brought over from Yapfast", message).await;
}

async fn carry_over(
   guard: Guard,
   carry: &CarryOver,
   saved: &Saved,
   brought: &mut Brought,
) -> Result<(), Abort> {
   let mut voices = Tally::default();
   let mut streams_tally = Tally::default();
   let changing: Vec<u64> = carry
      .volumes
      .iter()
      .chain(&carry.stream_volumes)
      .map(|&(user, _)| user)
      .collect();
   if !changing.is_empty() {
      if let Some((voice_read, unit)) = volume_reading(guard, &saved.voices, &changing).await? {
         say(Level::Info, &format!("local_volume answers in {unit:?}, read shape {voice_read}"));
         let voice_levels = Levels {
            unit,
            stream: false,
            read: voice_read,
            voice_read,
            voice_write: None,
         };
         let result = set_volumes(guard, &carry.volumes, voice_levels, &mut voices).await;
         brought.broken.append(&mut voices.broken);
         result?;
         if !carry.stream_volumes.is_empty() {
            match stream_reading(guard, saved, unit, &changing).await? {
               Some(read) => {
                  let stream_levels = Levels {
                     unit,
                     stream: true,
                     read,
                     voice_read,
                     voice_write: voices.shape,
                  };
                  let result =
                     set_volumes(guard, &carry.stream_volumes, stream_levels, &mut streams_tally)
                        .await;
                  brought.broken.append(&mut streams_tally.broken);
                  result?;
               },
               None => streams_tally.failed = carry.stream_volumes.len(),
            }
         }
      } else {
         say(Level::Warn, "could not prove how local_volume answers; volumes left alone");
         voices.failed = carry.volumes.len();
         streams_tally.failed = carry.stream_volumes.len();
      }
      if !carry.volumes.is_empty() {
         brought.report.push(counts("Volumes", carry.volumes.len(), &voices));
      }
      if !carry.stream_volumes.is_empty() {
         brought.report.push(counts("Stream volumes", carry.stream_volumes.len(), &streams_tally));
      }
   }
   if !carry.mutes.is_empty() {
      let mut on = saved.voices.iter().filter(|(user, audio)| {
         audio.muted && !carry.mutes.contains(user)
      });
      let mut off = saved.voices.iter().filter(|(user, audio)| {
         !audio.muted && !carry.mutes.contains(user)
      });
      let proof = on.next().zip(off.next()).map(|((&on, _), (&off, _))| (on, off));
      let mut tally = Tally::default();
      if proof.is_some() {
         let names = ("local_mute", "set_local_mute");
         set_flags(guard, names, logic::mute_writes, &carry.mutes, proof, &mut tally).await?;
      } else {
         tally.failed = carry.mutes.len();
      }
      brought.report.push(counts("Mutes", carry.mutes.len(), &tally));
   }
   if !carry.video_off.is_empty() {
      let mut tally = Tally::default();
      let names = ("local_video_disabled", "set_local_video_disabled");
      set_flags(guard, names, logic::video_writes, &carry.video_off, None, &mut tally).await?;
      brought.report.push(counts("Cameras off", carry.video_off.len(), &tally));
   }
   Ok(())
}

struct CallPrefs;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_write],
   description: "Call preferences: watches streams in your call (everyone's or chosen people's), \
                 joins calls unmuted or deafened as you choose, and brings HaloCord Yapfast's \
                 per-person volumes and mutes into Discord",
   version: "0.1.1",
   author: "Halo",
   tags: Hook,
   enabled: false,
)]
impl Plugin for CallPrefs {
   async fn init() -> Result<(), String> {
      let all = || {
         Filter {
            channel: None,
            guild:   None,
            author:  None,
         }
      };
      let mut hooks = Vec::new();
      for (hook, event) in [
         (Hook::Ready, Event::Ready.name()),
         (Hook::Voice, Event::VoiceStateUpdate.name()),
         (Hook::Call, Event::CallCreate.name()),
      ] {
         hooks.push(subscribe(hook.into(), event, all()).map_err(|err| err.name().to_owned())?);
      }
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.me = current_user().unwrap_or(0);
      });
      let private = commands_safe();
      say(Level::Info, &format!("on; commands run inside Discord's runtime: {private}"));
      defer(Hook::Start.into(), 0);
      Ok(())
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      STATE.with_borrow_mut(|state| {
         match tag {
            Hook::Ready => {
               if let Some(me) = json.get("user").and_then(|user| id(&user, "id")) {
                  state.me = me;
               }
               state.session = text(Some(&json), "session_id");
            },
            Hook::Voice => seen(state, &json),
            Hook::Call => seen_all(state, json.get("voice_states")),
            _ => {},
         }
      });
   }

   async fn account_switched(user: u64) {
      let generation = STATE.with_borrow_mut(|state| {
         state.me = user;
         state.started = false;
         state.generation += 1;
         state.call += 1;
         state.here = None;
         state.live.clear();
         state.handled.clear();
         state.generation
      });
      defer(Hook::Start.into(), generation);
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if key == OptionsKey::Bring && settings.bring {
         defer(Hook::Bring.into(), 0);
      }
   }

   async fn deferred(tag: Hook, id: u64) {
      match tag {
         Hook::Start => start(id).await,
         Hook::Own => own_changed(id).await,
         Hook::Streams => streams(id).await,
         Hook::Bring => bring_over().await,
         _ => {},
      }
   }
}
