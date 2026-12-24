mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use logic::{
   Facts,
   Member,
   Person,
   Seat,
   Streams,
   Voice,
};
use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      command,
      send,
   },
   gateway::{
      Filter,
      GatewayError,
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
   http::{
      Method,
      Request,
      fetch,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   storage,
   stores::{
      Cell,
      sql,
   },
};
use sunbird_sdk::Event;

const VERSION: &str = "0.2.2";
const PAIR_HEADER: &str = "X-HaloCord-Sunbird";
const KEY_HEADER: &str = "X-HaloCord-Sunbird-Key";
const TOKEN_HEADER: &str = "X-HaloCord-Sunbird-Token";
/// A short gap gathers a burst of voice changes into one send.
const PUSH_GAP_MS: u32 = 250;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "port",
      title = "Helper port",
      description = "Where HaloBridge's desktop helper listens on this computer (127.0.0.1)",
      default = 47836.0
   )]
   port:      f64,
   #[setting(
      key = "wait",
      title = "Wait per request (ms)",
      description = "How long one request to the helper waits for a desktop action. Keep it under 14000",
      default = 10000.0
   )]
   wait:      f64,
   #[setting(
      key = "retry",
      title = "Retry after a failed request (ms)",
      description = "Pause before asking again while the helper is not running",
      default = 3000.0
   )]
   retry:     f64,
   #[setting(
      key = "heartbeat",
      title = "Heartbeat (ms)",
      description = "How often the voice state goes to the desktop when nothing changed, so it knows Discord is still here",
      default = 5000.0
   )]
   heartbeat: f64,
   #[setting(
      key = "speaking",
      title = "Show who is speaking",
      description = "In a call, read who is talking so the voice overlay can ring them",
      default = true
   )]
   speaking:  bool,
   #[setting(
      key = "speakingCheck",
      title = "Speaking check (ms)",
      description = "How often, in a call, who is talking is read again",
      default = 300.0
   )]
   speaking_check: f64,
   #[setting(
      key = "verbose",
      title = "Log every action",
      description = "Write each desktop action and its result to the HaloCord console",
      default = false
   )]
   verbose:   bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Supplemental,
   Guild,
   Voice,
   Passive,
   Call,
   CallGone,
   Sessions,
   Start,
   Ask,
   Push,
   Beat,
   Refresh,
   Talk,
   /// `STREAM_CREATE` and `STREAM_UPDATE`: a Go Live stream this client takes part in.
   Stream,
   /// `STREAM_DELETE`: it ended, or this client stopped watching it.
   StreamGone,
}

/// This account's own voice, as Discord's voice state says it.
#[derive(Default)]
struct Own {
   guild:     u64,
   channel:   u64,
   mute:      bool,
   deaf:      bool,
   video:     bool,
   streaming: bool,
}

#[derive(Default)]
struct State {
   voice:    Voice,
   own:      Own,
   me:       u64,
   presence: Option<String>,
   ready:    bool,
   key:      Option<String>,
   token:    Option<String>,
   paired_port: u16,
   pushing:  bool,
   /// Channel and server names read from the cache, by id.
   names:    HashMap<u64, Option<String>>,
   watched:  Option<u64>,
   /// Someone to watch once this account has joined their channel: user, channel, until when,
   /// and the account that asked.
   to_watch: Option<(u64, u64, u64, u64)>,
   tries:    u64,
   /// The challenge already in the storage file, kept while nothing answers the port.
   challenge: Option<String>,
   speaking: HashSet<u64>,
   /// Go Live streams this client is in, with their viewers.
   streams:  Streams,
   /// Whether this Discord build lets plugins follow the stream events.
   stream_events: bool,
   support:  Vec<(String, String)>,
   hooks:    Vec<Subscription>,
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

fn log(level: Level, text: &str) {
   write(level, &format!("HaloBridge: {text}"));
}

fn id(json: &Value, key: &str) -> Option<u64> {
   json.get(key)?.unsigned().filter(|id| *id != 0)
}

fn flag(json: &Value, key: &str) -> bool {
   json.get(key).and_then(|value| value.boolean()).unwrap_or(false)
}

fn text(json: Option<&Value>, key: &str) -> Option<String> {
   json?.get(key)?.text()
}

/// Sends the state to the helper soon, once for a burst of changes.
fn changed() {
   STATE.with_borrow_mut(|state| {
      if !state.pushing {
         state.pushing = true;
         defer(Hook::Push.into(), 0);
      }
   });
}

// ── What the gateway says ─────────────────────────────────────────────────────

/// One voice state as a seat, or `None` for someone who left voice.
fn seat_of(state: &Value, guild: u64) -> Option<(u64, Option<Seat>)> {
   let user = id(state, "user_id")?;
   let guild = id(state, "guild_id").unwrap_or(guild);
   let Some(channel) = id(state, "channel_id") else {
      return Some((user, None));
   };
   let member = state.get("member");
   let person = member.as_ref().and_then(|member| member.get("user"));
   let name = logic::display_name(
      text(member.as_ref(), "nick").as_deref(),
      text(person.as_ref(), "global_name").as_deref(),
      text(person.as_ref(), "username").as_deref(),
   );
   let avatar = logic::avatar_url(
      user,
      guild,
      text(member.as_ref(), "avatar").as_deref(),
      text(person.as_ref(), "avatar").as_deref(),
   );
   Some((user, Some(Seat {
      guild,
      channel,
      self_mute: flag(state, "self_mute"),
      self_deaf: flag(state, "self_deaf"),
      server_mute: flag(state, "mute"),
      server_deaf: flag(state, "deaf"),
      suppress: flag(state, "suppress"),
      streaming: flag(state, "self_stream"),
      video: flag(state, "self_video"),
      name,
      avatar,
   })))
}

fn take_seat(state: &mut State, json: &Value, guild: u64) {
   let Some((user, seat)) = seat_of(json, guild) else {
      return;
   };
   if user == state.me {
      let own = &mut state.own;
      match &seat {
         Some(seat) => {
            own.guild = seat.guild;
            own.channel = seat.channel;
            own.mute = seat.self_mute;
            own.deaf = seat.self_deaf;
            own.video = seat.video;
            own.streaming = seat.streaming;
         },
         None => {
            own.guild = 0;
            own.channel = 0;
            own.video = false;
            own.streaming = false;
            state.streams.clear();
         },
      }
      // The state may be another of this account's sessions (a phone), so this client's own is
      // read again once the hook is over.
      defer(Hook::Refresh.into(), 0);
   }
   state.voice.set(user, seat);
}

fn take_seats(state: &mut State, list: Option<Value>, guild: u64) {
   if let Some(list) = list.filter(|list| list.kind() == Kind::Array) {
      for item in list.items() {
         take_seat(state, &item, guild);
      }
   }
}

/// A whole server, as READY, READY_SUPPLEMENTAL and GUILD_CREATE send it.
fn take_guild(state: &mut State, guild: &Value) {
   let Some(id) = id(guild, "id") else {
      return;
   };
   if let Some(states) = guild.get("voice_states") {
      state.voice.clear_guild(id);
      take_seats(state, Some(states), id);
   }
}

fn take_guilds(state: &mut State, json: &Value) {
   if let Some(guilds) = json.get("guilds").filter(|list| list.kind() == Kind::Array) {
      for guild in guilds.items() {
         take_guild(state, &guild);
      }
   }
}

fn take_sessions(state: &mut State, list: &Value) {
   if list.kind() != Kind::Array {
      return;
   }
   let sessions: Vec<(String, String)> = list
      .items()
      .iter()
      .map(|session| {
         (
            text(Some(session), "session_id").unwrap_or_default(),
            text(Some(session), "status").unwrap_or_default(),
         )
      })
      .collect();
   if let Some(presence) = logic::presence_of(&sessions) {
      state.presence = Some(presence);
   }
}

/// Discord's voice state reply (`voice_state`, and the toggles' answers) as this account's.
fn take_voice_state(reply: &str) {
   let Some(json) = Value::parse(reply) else {
      return;
   };
   STATE.with_borrow_mut(|state| {
      let own = &mut state.own;
      own.channel = id(&json, "channel_id").unwrap_or(0);
      own.guild = if own.channel == 0 { 0 } else { id(&json, "guild_id").unwrap_or(0) };
      own.mute = flag(&json, "self_mute");
      own.deaf = flag(&json, "self_deaf");
      own.video = flag(&json, "self_video");
      own.streaming = flag(&json, "streaming");
      if own.channel == 0 {
         state.streams.clear();
      }
   });
}

// ── Names from Phoenix's cache ────────────────────────────────────────────────

async fn cached(table: &str, key: String) -> Option<Value> {
   let query = format!("select cast(v as text) from {table} where k = ?");
   let rows = sql(query, vec![key]).await.ok()?;
   let text = match rows.rows.into_iter().next()?.into_iter().next()? {
      Cell::Text(text) => text,
      Cell::Blob(bytes) => String::from_utf8(bytes).ok()?,
      _ => return None,
   };
   Value::parse(&text)
}

/// A channel's or server's name, read once.
async fn name_of(table: &str, id: u64, key: String) -> Option<String> {
   if let Some(known) = STATE.with_borrow(|state| state.names.get(&id).cloned()) {
      return known;
   }
   let json = cached(table, key).await;
   let name = json.as_ref().and_then(|json| {
      text(Some(json), "name").or_else(|| text(json.get("properties").as_ref(), "name"))
   });
   STATE.with_borrow_mut(|state| {
      state.names.insert(id, name.clone());
   });
   name
}

/// Someone's name and avatar from the cache, for a seat whose voice state carried none.
async fn person(guild: u64, user: u64) -> (Option<String>, Option<String>) {
   let member = if guild == 0 {
      None
   } else {
      cached("members", format!("{}:{}", logic::cache_key(guild), logic::cache_key(user))).await
   };
   let account = cached("users", logic::cache_key(user)).await;
   let name = logic::display_name(
      text(member.as_ref(), "nick").as_deref(),
      text(account.as_ref(), "global_name").as_deref(),
      text(account.as_ref(), "username").as_deref(),
   );
   let avatar = logic::avatar_url(
      user,
      guild,
      text(member.as_ref(), "avatar").as_deref(),
      text(account.as_ref(), "avatar").as_deref(),
   );
   (name, avatar)
}

/// What the helper is told, with names filled from the cache.
async fn facts() -> Facts {
   let (mut facts, guild, channel, nameless, viewer_ids, watched_ids) = STATE.with_borrow(|state| {
      let own = &state.own;
      let in_call = own.channel != 0;
      let mut members: Vec<Member> = if in_call {
         state
            .voice
            .in_channel(own.channel)
            .into_iter()
            .map(|(user, seat)| {
               let mut member = Member::of(user, seat, state.me, "?");
               member.speaking = state.speaking.contains(&user);
               member
            })
            .collect()
      } else {
         Vec::new()
      };
      if in_call && state.me != 0 && !members.iter().any(|member| member.me) {
         members.push(Member {
            id:          state.me,
            name:        "?".to_owned(),
            avatar:      None,
            mute:        own.mute,
            deaf:        own.deaf,
            server_mute: false,
            streaming:   own.streaming,
            video:       own.video,
            speaking:    state.speaking.contains(&state.me),
            me:          true,
         });
      }
      let nameless: Vec<u64> = members
         .iter()
         .filter(|member| member.name == "?")
         .map(|member| member.id)
         .collect();
      // Viewers of this account's own stream while it is live, and the streams it watches in
      // this call (their owners still streaming here).
      let viewer_ids = if in_call && own.streaming {
         state.streams.viewers(own.guild, own.channel, state.me)
      } else {
         Vec::new()
      };
      let watched_ids: Vec<u64> = if in_call {
         state
            .streams
            .watched(own.channel, state.me)
            .into_iter()
            .filter(|user| {
               state.voice.seat(*user).is_none_or(|seat| seat.channel == own.channel && seat.streaming)
            })
            .collect()
      } else {
         Vec::new()
      };
      let facts = Facts {
         version: VERSION.to_owned(),
         ready: state.ready,
         me: (state.me != 0).then_some(state.me),
         in_call,
         guild_id: own.guild,
         channel_id: own.channel,
         mute: own.mute,
         deaf: own.deaf,
         streaming: own.streaming,
         video: own.video,
         presence: state.presence.clone(),
         members,
         stream_events: state.stream_events,
         support: state.support.clone(),
         ..Facts::default()
      };
      (facts, own.guild, own.channel, nameless, viewer_ids, watched_ids)
   });
   if facts.in_call {
      let key = format!("{}:{}", logic::cache_key(guild), logic::cache_key(channel));
      facts.channel = name_of("channels", channel, key).await;
      if guild != 0 {
         facts.guild = name_of("guilds", guild, logic::cache_key(guild)).await;
      }
      for user in nameless {
         let (name, avatar) = person(guild, user).await;
         if let Some(member) = facts.members.iter_mut().find(|member| member.id == user) {
            if let Some(name) = name {
               member.name = name;
            }
            if member.avatar.is_none() {
               member.avatar = avatar;
            }
         }
      }
      facts.viewers = people(&facts.members, guild, &viewer_ids).await;
      facts.watching = people(&facts.members, guild, &watched_ids).await;
   }
   facts
}

/// `users` named: from the call's members when there, else from the cache.
async fn people(members: &[Member], guild: u64, users: &[u64]) -> Vec<Person> {
   let mut found = Vec::with_capacity(users.len());
   for user in users {
      let named = match members.iter().find(|member| member.id == *user) {
         Some(member) if member.name != "?" => Person {
            id:     *user,
            name:   member.name.clone(),
            avatar: member.avatar.clone(),
         },
         _ => {
            let (name, avatar) = person(guild, *user).await;
            Person { id: *user, name: name.unwrap_or_else(|| "Someone".to_owned()), avatar }
         },
      };
      found.push(named);
   }
   found
}

// ── The helper ─────────────────────────────────────────────────────────────────

/// One request to the helper on `port`. Keyed requests go to the port the plugin paired on, read
/// before any await, so a port changed meanwhile never gets the key or the call.
async fn call(
   port: u16,
   method: Method,
   path: &str,
   key: Option<&str>,
   body: Option<String>,
) -> Result<(u16, String), String> {
   let mut headers = vec![("Content-Type".to_owned(), "application/json".to_owned())];
   match key {
      Some(key) => headers.push((KEY_HEADER.to_owned(), key.to_owned())),
      None => {
         headers.push((PAIR_HEADER.to_owned(), "1".to_owned()));
         headers.push(("X-HaloCord-Sunbird-Version".to_owned(), VERSION.to_owned()));
      },
   }
   let response = fetch(Request {
      method,
      url: format!("http://127.0.0.1:{port}{path}"),
      headers,
      body: body.map(String::into_bytes),
   })
   .await
   .map_err(|err| format!("{err:?}"))?;
   if response.status == 401 {
      unpair();
   } else if key.is_some() {
      // Only the helper that paired knows the token: anything else on the port gets ignored.
      let token = STATE.with_borrow(|state| state.token.clone());
      let carried = response
         .headers
         .iter()
         .find(|(name, _)| name.eq_ignore_ascii_case(TOKEN_HEADER))
         .map(|(_, value)| value.trim().to_owned());
      if token.is_none() || carried != token {
         unpair();
         return Err("the answer did not come from the paired helper".to_owned());
      }
   }
   Ok((response.status, String::from_utf8_lossy(&response.body).into_owned()))
}

fn unpair() {
   STATE.with_borrow_mut(|state| {
      state.key = None;
      state.token = None;
   });
}

fn stored(key: &str) -> String {
   storage::get(key)
      .and_then(|json| Value::parse(&json))
      .and_then(|value| value.text())
      .unwrap_or_default()
}

/// A challenge nobody but this user can guess: the seed earlier pairings left (from the helper's
/// random keys), recent message ids from the cache, and the time.
async fn challenge() -> String {
   // Rows only this user can read, which differ from one install to another even before any
   // message is cached.
   let mut parts = vec![stored("seed")];
   for query in [
      "select group_concat(k) from (select k from messages order by k desc limit 32)",
      "select group_concat(k) from (select k from read_states order by k desc limit 64)",
      "select group_concat(hex(v)) from user_settings_proto",
      "select group_concat(k) from (select k from channels order by k desc limit 64)",
   ] {
      let text = sql(query.to_owned(), Vec::new())
         .await
         .ok()
         .and_then(|rows| rows.rows.into_iter().next()?.into_iter().next())
         .and_then(|cell| match cell {
            Cell::Text(text) => Some(text),
            _ => None,
         })
         .unwrap_or_default();
      parts.push(text);
   }
   // How long short sleeps really take wobbles with the machine's load.
   let mut wobble = String::new();
   for _ in 0..16 {
      sleep(1).await;
      wobble.push_str(&now().to_string());
   }
   parts.push(wobble);
   let tries = STATE.with_borrow_mut(|state| {
      state.tries += 1;
      state.tries
   });
   parts.push(tries.to_string());
   let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
   logic::mix(&parts)
}

/// The helper's key for this start, pairing first when there is none. The plugin leaves a
/// challenge in its storage file, which only this user can read; a helper that can't echo it
/// back is someone else listening on the port, and gets nothing.
async fn key() -> Result<(String, u16), String> {
   let port = logic::port(Options::load().port);
   let kept = STATE.with_borrow(|state| state.key.clone().filter(|_| state.paired_port == port));
   if let Some(key) = kept {
      return Ok((key, port));
   }
   unpair();
   // Making one reads the cache and writes the storage file. While nothing answers the port
   // nobody has seen it, so the next try uses it again.
   let challenge = match STATE.with_borrow_mut(|state| state.challenge.take()) {
      Some(challenge) => challenge,
      None => {
         let challenge = challenge().await;
         storage::set("challenge", &logic::json_text(&challenge))
            .map_err(|err| format!("could not keep the pairing challenge: {err:?}"))?;
         // Storage reaches the disk just behind the call.
         sleep(300).await;
         challenge
      },
   };
   let (status, body) = match call(port, Method::Get, "/sunbird/hello", None, None).await {
      Ok(reply) => reply,
      Err(err) => {
         STATE.with_borrow_mut(|state| state.challenge = Some(challenge));
         return Err(err);
      },
   };
   let json = (status == 200)
      .then(|| Value::parse(&body))
      .flatten()
      .ok_or_else(|| format!("pairing answered {status}"))?;
   let proof = json.get("proof").and_then(|proof| proof.text()).unwrap_or_default();
   // Sunbird follows redirects: the answer must come from the helper on this very port.
   let answered_on = json.get("port").and_then(|port| port.unsigned());
   if proof != challenge || answered_on != Some(u64::from(port)) {
      return Err("the program on the helper's port could not prove it runs as you".to_owned());
   }
   let key = json
      .get("key")
      .and_then(|key| key.text())
      .filter(|key| !key.is_empty())
      .ok_or("pairing gave no key")?;
   let token = json
      .get("token")
      .and_then(|token| token.text())
      .filter(|token| !token.is_empty())
      .ok_or("pairing gave no token")?;
   storage::delete("challenge");
   let seed = logic::mix(&[&stored("seed"), &key]);
   if storage::set("seed", &logic::json_text(&seed)).is_err() {
      log(Level::Warn, "could not keep the pairing seed");
   }
   STATE.with_borrow_mut(|state| {
      state.key = Some(key.clone());
      state.token = Some(token);
      state.paired_port = port;
   });
   changed();
   Ok((key, port))
}

async fn push() {
   let port = logic::port(Options::load().port);
   let Some(key) = STATE.with_borrow(|state| state.key.clone().filter(|_| state.paired_port == port))
   else {
      return;
   };
   let body = facts().await.json();
   if let Err(err) = call(port, Method::Post, "/sunbird/state", Some(&key), Some(body)).await
      && Options::load().verbose
   {
      log(Level::Debug, &format!("state not sent: {err}"));
   }
}

async fn ask_loop() {
   let mut failing = false;
   let mut fails = 0;
   loop {
      let options = Options::load();
      let retry = logic::millis(options.retry, 500, 60_000);
      let wait = logic::millis(options.wait, 1000, 14_000);
      let asked = match key().await {
         Ok((key, port)) => {
            call(port, Method::Get, &format!("/sunbird/next?wait={wait}"), Some(&key), None).await
         },
         Err(err) => Err(err),
      };
      match asked {
         Ok((200, body)) => {
            if failing {
               log(Level::Info, "connected to the desktop helper");
               failing = false;
            }
            fails = 0;
            answer(&body).await;
         },
         Ok((204 | 401, _)) => {
            if failing {
               log(Level::Info, "connected to the desktop helper");
               failing = false;
            }
            fails = 0;
         },
         Ok((status, _)) => {
            if !failing {
               log(Level::Info, &format!("the desktop helper answered {status}, retrying"));
            }
            failing = true;
            sleep(logic::retry_wait(retry, fails)).await;
            fails += 1;
         },
         Err(err) => {
            if !failing {
               log(Level::Info, &format!("the desktop helper is not reachable ({err}), retrying"));
            }
            failing = true;
            sleep(logic::retry_wait(retry, fails)).await;
            fails += 1;
         },
      }
   }
}

/// Runs one job the helper handed over and sends back how it went, with the state it left.
async fn answer(body: &str) {
   let Some(job) = Value::parse(body) else {
      return;
   };
   let Some(job_id) = job.get("id").and_then(|id| id.integer()) else {
      return;
   };
   let Some((key, port)) = STATE.with_borrow(|state| state.key.clone().map(|key| (key, state.paired_port)))
   else {
      return;
   };
   let action = job.get("action").and_then(|action| action.text()).unwrap_or_default();
   let args = job.get("args");
   let outcome = run(&action, args.as_ref()).await;
   if Options::load().verbose {
      log(Level::Info, &format!("{action} -> {outcome:?}"));
   }
   if let Err(why) = &outcome {
      STATE.with_borrow_mut(|state| {
         state.support.retain(|(known, _)| *known != action);
         state.support.push((action.clone(), why.clone()));
      });
   } else {
      STATE.with_borrow_mut(|state| state.support.retain(|(known, _)| *known != action));
   }
   let state = facts().await.json();
   let (ok, result, error) = match &outcome {
      Ok(result) => (true, result.as_deref().map(logic::json_text), None),
      Err(why) => (false, None, Some(logic::json_text(why))),
   };
   let reply = format!(
      "{{\"id\":{job_id},\"ok\":{ok},\"result\":{},\"error\":{},\"state\":{state}}}",
      result.unwrap_or_else(|| "null".to_owned()),
      error.unwrap_or_else(|| "null".to_owned()),
   );
   if let Err(err) = call(port, Method::Post, "/sunbird/result", Some(&key), Some(reply)).await {
      log(Level::Warn, &format!("{action}: the answer did not reach the helper ({err})"));
   }
}

// ── Actions ─────────────────────────────────────────────────────────────────────

/// Runs one of Discord's own commands and gives back its answer.
async fn discord(name: &str, args: String) -> Result<String, String> {
   if !logic::safe_on_stock(name) && !commands_safe() {
      return Err(format!("{name} needs a newer HaloCord build with desktop command support"));
   }
   command(name.to_owned(), args).await
}

/// Reads who is in the call and who is talking from Phoenix. Fills in people the gateway
/// told nothing about (the plugin started after they joined). Whether anything changed.
async fn participants() -> bool {
   let (guild, channel) = STATE.with_borrow(|state| (state.own.guild, state.own.channel));
   if channel == 0 {
      return false;
   }
   let Ok(reply) = discord("voice_participants", format!("{{\"channel_id\":\"{channel}\"}}")).await
   else {
      return false;
   };
   let Some(list) = Value::parse(&reply).filter(|list| list.kind() == Kind::Array) else {
      return false;
   };
   STATE.with_borrow_mut(|state| {
      if state.own.channel != channel {
         return false;
      }
      let mut changed = false;
      let mut speaking = HashSet::new();
      for item in list.items() {
         let Some(user) = id(&item, "user_id") else {
            continue;
         };
         if flag(&item, "speaking") {
            speaking.insert(user);
         }
         if !state.voice.seat(user).is_some_and(|seat| seat.channel == channel) {
            state.voice.set(user, Some(Seat {
               guild,
               channel,
               self_mute: flag(&item, "muted"),
               self_deaf: flag(&item, "deafened"),
               streaming: flag(&item, "streaming"),
               video: flag(&item, "video"),
               ..Seat::default()
            }));
            changed = true;
         }
      }
      if state.speaking != speaking {
         state.speaking = speaking;
         changed = true;
      }
      changed
   })
}

/// Opens the voice channel this account is connected to (Halo's bar click), read fresh from
/// `voice_state` so an old state can never select, and so join, another channel. `opened`, else
/// `not-moved` (the window as it was) or `not-in-call`.
async fn show_call() -> String {
   // The call as the gateway last said, Discord's own answer, and the gateway again after that
   // answer: all three must be the same channel. The answer is never written back into the
   // state, so a leave or move that landed while it was pending wins.
   let before = STATE.with_borrow(|state| state.own.channel);
   let Ok(reply) = discord("voice_state", "{}".to_owned()).await else {
      return "not-moved".to_owned();
   };
   let Some(json) = Value::parse(&reply) else {
      return "not-moved".to_owned();
   };
   let Some(channel) = id(&json, "channel_id") else {
      return "not-in-call".to_owned();
   };
   let guild_field = id(&json, "guild_id").map_or_else(String::new, |guild| format!(",\"guild_id\":\"{guild}\""));
   // No await from this check to the command being sent.
   if before != channel || STATE.with_borrow(|state| state.own.channel) != channel {
      return "not-moved".to_owned();
   }
   match discord("select_channel", format!("{{\"channel_id\":\"{channel}\"{guild_field}}}")).await {
      Ok(_) => "opened".to_owned(),
      Err(err) => {
         log(Level::Warn, &format!("select_channel for the call: {err}"));
         "not-moved".to_owned()
      },
   }
}

/// Watches the person `watch-user` joined, once they are seen streaming in this call.
async fn watch_joined() {
   let due = STATE.with_borrow_mut(|state| {
      let (user, channel, until, asked_by) = state.to_watch?;
      if now() > until || asked_by != state.me {
         state.to_watch = None;
         return None;
      }
      let live = state.voice.seat(user).is_some_and(|seat| seat.channel == channel && seat.streaming);
      (state.own.channel == channel && live).then(|| {
         state.to_watch = None;
         (state.own.guild, channel, user)
      })
   });
   if let Some((guild, channel, user)) = due
      && let Err(err) = watch(guild, channel, user).await
   {
      log(Level::Warn, &format!("watching after the join failed: {err}"));
   }
}

/// Reads this account's voice state again from Discord.
async fn refresh() {
   if let Ok(reply) = discord("voice_state", "{}".to_owned()).await {
      take_voice_state(&reply);
   }
}

/// How a job went: `Ok` with HaloBridge's `result` word, or why it failed.
async fn run(action: &str, args: Option<&Value>) -> Result<Option<String>, String> {
   let (in_call, guild, channel, me, streaming) = STATE.with_borrow(|state| {
      (state.own.channel != 0, state.own.guild, state.own.channel, state.me, state.own.streaming)
   });
   match action {
      "mute" | "deafen" => {
         let name = if action == "mute" { "toggle_self_mute" } else { "toggle_self_deaf" };
         let reply = discord(name, "{}".to_owned()).await?;
         // The toggles answer with the voice state they leave.
         take_voice_state(&reply);
         Ok(None)
      },
      "leave" => {
         if !in_call {
            return Ok(Some("not-in-call".to_owned()));
         }
         discord("leave_voice", "{}".to_owned()).await?;
         refresh().await;
         Ok(Some("left".to_owned()))
      },
      "show" | "friends" => {
         // From the tray the window has to be opened before the desktop can bring it forward.
         discord("set_main_window_visible", "{\"visible\":true}".to_owned()).await?;
         if action == "friends" {
            discord("select_home", "{}".to_owned()).await?;
         }
         // The call's channel only on Halo's own Sunbird build (version `...-halo`), whose runner
         // runs `select_channel` inside Discord's runtime; Sunbird's own would poll it once, and a
         // command that starts a task on that poll crashes Discord.
         let open_call = args.and_then(|args| args.get("openCall")).and_then(|open| open.boolean()) == Some(true);
         if action == "show" && in_call && open_call && commands_safe() {
            return Ok(Some(show_call().await));
         }
         Ok((action == "show" && in_call).then(|| "not-moved".to_owned()))
      },
      "presence" => {
         let status = args
            .and_then(|args| args.get("status"))
            .and_then(|status| status.text())
            .filter(|status| ["online", "idle", "dnd", "invisible"].contains(&status.as_str()))
            .ok_or("no presence asked for")?;
         let response = send(Write {
            method: WriteMethod::Patch,
            path:   "/users/@me/settings".to_owned(),
            body:   Some(format!("{{\"status\":{}}}", logic::json_text(&status))),
         })
         .await
         .map_err(|err| format!("{err:?}"))?;
         if !(200..300).contains(&response.status) {
            return Err(format!("Discord answered {}", response.status));
         }
         STATE.with_borrow_mut(|state| state.presence = Some(status));
         Ok(None)
      },
      "stream" => {
         if streaming {
            let key = logic::stream_key(guild, channel, me);
            discord("stop_stream", format!("{{\"stream_key\":{}}}", logic::json_text(&key))).await?;
            refresh().await;
            return Ok(Some("stopped".to_owned()));
         }
         if !in_call {
            return Ok(Some("not-in-call".to_owned()));
         }
         discord("start_stream", "{}".to_owned()).await?;
         Ok(Some("picker".to_owned()))
      },
      "read-all" => {
         let reply = discord("list_unread_channels", "{}".to_owned()).await?;
         let list = Value::parse(&reply).ok_or("the unread list is not JSON")?;
         // Server channels only, as HaloBridge's Read All: direct messages stay unread.
         let mut guilds: Vec<u64> = list
            .items()
            .iter()
            .filter_map(|entry| id(entry, "guild_id"))
            .collect();
         let channels = guilds.len();
         guilds.sort_unstable();
         guilds.dedup();
         if guilds.is_empty() {
            return Ok(Some("read 0".to_owned()));
         }
         let ids: Vec<String> = guilds.iter().map(|id| format!("\"{id}\"")).collect();
         discord("ack_guilds", format!("{{\"guild_ids\":[{}]}}", ids.join(","))).await?;
         Ok(Some(format!("read {channels}")))
      },
      "watch-next" => {
         if !in_call {
            return Ok(Some("not-in-call".to_owned()));
         }
         let after = STATE.with_borrow(|state| state.watched);
         let Some(user) = STATE.with_borrow(|state| state.voice.next_stream(channel, me, after)) else {
            return Ok(Some("no-stream".to_owned()));
         };
         watch(guild, channel, user).await
      },
      "watch-user" => {
         let user = args
            .and_then(|args| args.get("user"))
            .and_then(|user| user.unsigned())
            .ok_or("no user asked for")?;
         let Some((their_guild, their_channel, live)) = STATE.with_borrow(|state| {
            state.voice.seat(user).map(|seat| (seat.guild, seat.channel, seat.streaming))
         }) else {
            return Ok(Some("not-in-voice".to_owned()));
         };
         if their_channel == channel && live {
            return watch(guild, channel, user).await;
         }
         if their_channel == channel {
            return Ok(Some("no-stream".to_owned()));
         }
         let guild_field = if their_guild == 0 {
            String::new()
         } else {
            format!(",\"guild_id\":\"{their_guild}\"")
         };
         discord("join_voice", format!("{{\"channel_id\":\"{their_channel}\"{guild_field}}}")).await?;
         // Watched once the join lands and their stream is listed, within 30 s.
         STATE.with_borrow_mut(|state| {
            state.to_watch = Some((user, their_channel, now() + 30_000, state.me));
         });
         Ok(Some("joining".to_owned()))
      },
      other => Err(format!("unknown action {other}")),
   }
}

async fn watch(guild: u64, channel: u64, user: u64) -> Result<Option<String>, String> {
   let key = logic::stream_key(guild, channel, user);
   discord("watch_stream", format!("{{\"stream_key\":{}}}", logic::json_text(&key))).await?;
   STATE.with_borrow_mut(|state| state.watched = Some(user));
   Ok(Some("watching".to_owned()))
}

// ── The plugin ─────────────────────────────────────────────────────────────────

struct HaloBridge;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, http, discord_read, discord_write],
   description: "Lets Halo's desktop tools (the halocord command, the bar's mic, the voice keys, the voice overlay and the Stream Deck) drive Discord through a small helper on this computer",
   version: "0.2.2",
   author: "DavidHiFi",
)]
impl Plugin for HaloBridge {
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
         (Hook::Supplemental, Event::ReadySupplemental.name()),
         (Hook::Guild, Event::GuildCreate.name()),
         (Hook::Voice, Event::VoiceStateUpdate.name()),
         (Hook::Passive, Event::PassiveUpdateV2.name()),
         (Hook::Call, Event::CallCreate.name()),
         (Hook::CallGone, Event::CallDelete.name()),
         (Hook::Sessions, "SESSIONS_REPLACE"),
      ] {
         match subscribe(hook.into(), event, all()) {
            Ok(subscription) => hooks.push(subscription),
            Err(GatewayError::NotInThisBuild) => {
               log(Level::Warn, &format!("{event} is not in this Discord build"));
            },
            Err(err) => return Err(format!("{event}: {}", err.name())),
         }
      }
      // Who watches Halo's stream and whose streams he watches: optional, so a build without
      // these events (or a failed swap) never stops the bridge itself.
      let mut stream_events = true;
      for (hook, event) in [
         (Hook::Stream, "STREAM_CREATE"),
         (Hook::Stream, "STREAM_UPDATE"),
         (Hook::StreamGone, "STREAM_DELETE"),
      ] {
         match subscribe(hook.into(), event, all()) {
            Ok(subscription) => hooks.push(subscription),
            Err(err) => {
               stream_events = false;
               log(Level::Warn, &format!("{event}: {}; no viewers or watched streams", err.name()));
            },
         }
      }
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.stream_events = stream_events;
         state.me = current_user().unwrap_or(0);
      });
      defer(Hook::Start.into(), 0);
      Ok(())
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      STATE.with_borrow_mut(|state| {
         if state.me == 0 {
            state.me = current_user().unwrap_or(0);
         }
         match tag {
            Hook::Ready => {
               state.ready = true;
               if let Some(me) = json.get("user").as_ref().and_then(|user| id(user, "id")) {
                  state.me = me;
               }
               take_guilds(state, &json);
               if let Some(sessions) = json.get("sessions") {
                  take_sessions(state, &sessions);
               }
            },
            Hook::Supplemental => take_guilds(state, &json),
            Hook::Guild => take_guild(state, &json),
            Hook::Voice => take_seat(state, &json, 0),
            Hook::Passive => {
               let guild = id(&json, "guild_id").unwrap_or(0);
               take_seats(state, json.get("updated_voice_states"), guild);
               if let Some(gone) = json
                  .get("removed_voice_states")
                  .filter(|list| list.kind() == Kind::Array)
               {
                  for user in gone.items() {
                     if let Some(user) = user.unsigned() {
                        state.voice.set(user, None);
                     }
                  }
               }
            },
            Hook::Call => take_seats(state, json.get("voice_states"), 0),
            Hook::CallGone => {
               if let Some(channel) = id(&json, "channel_id") {
                  state.voice.clear_channel(channel);
               }
            },
            Hook::Sessions => take_sessions(state, &json),
            Hook::Stream => {
               if let Some(key) = text(Some(&json), "stream_key") {
                  let viewers = json.get("viewer_ids").filter(|list| list.kind() == Kind::Array).map(|list| {
                     list.items().iter().filter_map(Value::unsigned).filter(|user| *user != 0).collect()
                  });
                  let new = !state.streams.has(&key);
                  if state.streams.set(&key, viewers) && new {
                     log(Level::Info, &format!("stream followed ({})", if logic::parse_stream_key(&key).is_some_and(|(_, _, user)| user == state.me) { "yours" } else { "watched" }));
                  }
               }
            },
            Hook::StreamGone => {
               if let Some(key) = text(Some(&json), "stream_key")
                  && state.streams.remove(&key)
               {
                  log(Level::Info, "stream ended or left");
               }
            },
            Hook::Start | Hook::Ask | Hook::Push | Hook::Beat | Hook::Refresh | Hook::Talk => {},
         }
      });
      changed();
   }

   async fn deferred(tag: Hook, _id: u64) {
      match tag {
         Hook::Start => {
            // Commands never run from a gateway hook (they take the store lock a hook holds),
            // so the first reads happen here.
            refresh().await;
            if let Ok(reply) = discord("get_local_presence", "{}".to_owned()).await
               && let Some(status) = Value::parse(&reply).and_then(|json| json.get("status")?.text())
            {
               STATE.with_borrow_mut(|state| {
                  state.presence = Some(status);
                  state.ready = true;
               });
            }
            let port = logic::port(Options::load().port);
            log(Level::Info, &format!("{VERSION} started, helper on 127.0.0.1:{port}"));
            defer(Hook::Beat.into(), 0);
            defer(Hook::Talk.into(), 0);
            changed();
            ask_loop().await;
         },
         Hook::Push => {
            sleep(PUSH_GAP_MS).await;
            STATE.with_borrow_mut(|state| state.pushing = false);
            push().await;
         },
         Hook::Beat => {
            loop {
               sleep(logic::millis(Options::load().heartbeat, 1000, 60_000)).await;
               push().await;
            }
         },
         Hook::Refresh => {
            refresh().await;
            changed();
         },
         Hook::Talk => {
            loop {
               watch_joined().await;
               let options = Options::load();
               let in_call = STATE.with_borrow(|state| state.own.channel != 0);
               if in_call && options.speaking {
                  if participants().await {
                     changed();
                  }
                  sleep(logic::millis(options.speaking_check, 100, 5000)).await;
               } else {
                  let quiet = STATE.with_borrow_mut(|state| {
                     let had = !state.speaking.is_empty();
                     state.speaking.clear();
                     had
                  });
                  if quiet {
                     changed();
                  }
                  sleep(1000).await;
               }
            }
         },
         _ => {},
      }
   }

   async fn account_switched(user: u64) {
      STATE.with_borrow_mut(|state| {
         state.me = user;
         state.own = Own::default();
         state.watched = None;
         state.to_watch = None;
         state.speaking.clear();
         state.voice = Voice::default();
         state.streams.clear();
         state.names.clear();
      });
      refresh().await;
      changed();
   }
}
