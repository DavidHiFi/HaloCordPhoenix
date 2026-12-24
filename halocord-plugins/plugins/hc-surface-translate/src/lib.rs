//! Surface Translate: channel names, channel topics and search results in your language, shown to
//! you alone. After TestCord's surfaceTranslate.
//!
//! A name is asked for when its row is drawn and a topic when its channel is opened, so only what
//! you look at is sent to Google. Three requests run at once, and a "too many requests" answer
//! stops them all for a minute.

#[path = "../../shared/cache.rs"]
mod cache;
mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
      VecDeque,
   },
};

use logic::Kind;
use sunbird::plugin::{
   discord::{
      Interceptor,
      Request as DiscordRequest,
      Response,
      Route,
      get,
   },
   discord_write::intercept_responses,
   entities::Body,
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      defer,
      now,
      sleep,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::{
      Kind as JsonKind,
      Value,
   },
   log::{
      Level,
      write,
   },
   rewrite::{
      LocalOverride,
      enqueue,
      rename_channel,
   },
   types::Place,
   ui::{
      Decorator,
      Rendered,
      current_place,
      decorate,
   },
};
use sunbird_sdk::{
   Api,
   Decoration,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "targetLanguage",
      title = "Target language",
      description = "Target language code for surface translations, like en or de.",
      default = "en"
   )]
   target:        String,
   #[setting(
      key = "translateChannelNames",
      title = "Translate channel names",
      description = "Translate guild channel and thread names.",
      default = true
   )]
   names:         bool,
   #[setting(
      key = "translateChannelTopics",
      title = "Translate channel topics",
      description = "Translate guild channel topics and descriptions.",
      default = true
   )]
   topics:        bool,
   #[setting(
      key = "translateSearchResults",
      title = "Translate search results",
      description = "Translate message text when Discord renders search results.",
      default = true
   )]
   search:        bool,
   #[setting(
      key = "showOriginal",
      title = "Show original",
      description = "Show the original text next to translated channel names and topics.",
      default = false
   )]
   show_original: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Row,
   Work,
   Resume,
   Ready,
   Guild,
   Channel,
   Deleted,
   Search,
}

/// How long everything waits after Google answers "too many requests".
const PAUSE_MS: u32 = 60_000;
/// Requests to Google at once.
const WORKERS: usize = 3;
/// The longest a page of search results is held back for its translations.
const SEARCH_WAIT_MS: u64 = 6_000;
const SEARCH_STEP_MS: u32 = 60;

/// Something on screen to translate: what it is, whose it is and its text.
type Job = (Kind, u64, String);

/// A channel whose topic is translated on screen, with the channel as Discord sent it.
struct Topic {
   channel: String,
   topic:   String,
   shown:   String,
}

#[derive(Default)]
struct State {
   hooks:      Vec<Subscription>,
   _search:    Option<Interceptor>,
   row:        Option<Decorator>,
   /// Names of server channels and threads as Discord sends them.
   names:      HashMap<u64, String>,
   /// Names changed on screen. Dropping one puts Discord's name back.
   renamed:    HashMap<u64, (String, LocalOverride)>,
   topics:     HashMap<u64, Topic>,
   /// Finished work. None is text that needs no translation, or that failed.
   done:       HashMap<Job, Option<String>>,
   queue:      VecDeque<Job>,
   /// Everything queued or being fetched.
   pending:    HashSet<Job>,
   workers:    usize,
   /// Goes up when the language changes, so answers in the old one are thrown away.
   run:        u64,
   quiet:      u64,
   told_quiet: bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn id(json: &Value, key: &str) -> Option<u64> {
   json.get(key)?.unsigned()
}

fn items(json: &Value, key: &str) -> Vec<Value> {
   json.get(key).filter(|list| list.kind() == JsonKind::Array).map(|list| list.items()).unwrap_or_default()
}

/// Remembers a server channel's name. A name that changed loses the old translation.
fn learn(json: &Value, guild: Option<u64>) {
   let Some(channel) = id(json, "id").filter(|_| guild.or_else(|| id(json, "guild_id")).is_some()) else { return };
   let Some(name) = json.get("name").and_then(|name| name.text()) else { return };
   STATE.with_borrow_mut(|state| {
      if state.names.insert(channel, name.clone()).is_some_and(|old| old != name) {
         state.renamed.remove(&channel);
         if let Some(row) = &state.row {
            row.invalidate(Some(channel));
         }
      }
   });
}

fn learn_guild(guild: &Value) {
   let guild_id = id(guild, "id");
   for channel in ["channels", "threads"].into_iter().flat_map(|key| items(guild, key)) {
      learn(&channel, guild_id);
   }
}

/// The translation of `job` when it is ready, asking for it the first time.
fn translated(job: Job) -> Option<String> {
   if job.2.trim().is_empty() {
      return None;
   }
   let wake = STATE.with_borrow_mut(|state| {
      if let Some(done) = state.done.get(&job) {
         return Err(done.clone());
      }
      if now() < state.quiet || !state.pending.insert(job.clone()) {
         return Ok(None);
      }
      state.queue.push_back(job);
      if state.workers >= WORKERS {
         return Ok(None);
      }
      state.workers += 1;
      Ok(Some(state.run))
   });
   match wake {
      Ok(Some(run)) => {
         defer(Hook::Work.into(), run);
         None
      },
      Ok(None) => None,
      Err(done) => done,
   }
}

/// What came back for one text.
enum Answer {
   Text(String),
   /// Already in the language asked for, or nothing to say.
   Same,
   TooMany,
}

async fn ask(target: &str, text: &str) -> Result<Answer, String> {
   let request = Request {
      method:  Method::Get,
      url:     logic::google_url(target, text),
      headers: Vec::new(),
      body:    None,
   };
   let response = fetch(request).await.map_err(|err| format!("{err:?}"))?;
   if response.status == 429 {
      return Ok(Answer::TooMany);
   }
   if !(200..300).contains(&response.status) {
      return Err(format!("the translator answered {}", response.status));
   }
   let json = Value::parse(&String::from_utf8_lossy(&response.body)).ok_or("the answer was not readable")?;
   let source = json.get("src").and_then(|source| source.text()).unwrap_or_default();
   if !source.is_empty() && logic::base(&source) == logic::base(target) {
      return Ok(Answer::Same);
   }
   let out: String = items(&json, "sentences").iter().filter_map(|part| part.get("trans")?.text()).collect();
   let out = out.trim();
   Ok(if out.is_empty() || out == text { Answer::Same } else { Answer::Text(out.to_owned()) })
}

/// Works through the queue until it is empty, the language changes or Google asks for a pause.
async fn work(run: u64) {
   loop {
      let job = STATE.with_borrow_mut(|state| {
         if state.run != run {
            return None;
         }
         let job = state.queue.pop_front();
         if job.is_none() {
            state.workers = state.workers.saturating_sub(1);
         }
         job
      });
      let Some(job) = job else { return };
      let answer = ask(&logic::language(&Options::load().target, "en"), job.2.trim()).await;
      if STATE.with_borrow(|state| state.run != run) {
         return;
      }
      let text = match answer {
         Ok(Answer::TooMany) => {
            pause();
            continue;
         },
         Ok(Answer::Text(text)) => Some(text),
         Ok(Answer::Same) => None,
         Err(err) => {
            write(Level::Warn, &format!("could not translate: {err}"));
            None
         },
      };
      STATE.with_borrow_mut(|state| {
         state.told_quiet = false;
         state.pending.remove(&job);
         state.done.insert(job.clone(), text.clone());
      });
      if text.is_some() {
         match job.0 {
            Kind::Name => show_name(job.1).await,
            Kind::Topic => show_topic(job.1),
            Kind::Message => {},
         }
      }
   }
}

/// Drops everything waiting for a minute. What is on screen asks again after it.
fn pause() {
   let (tell, run) = STATE.with_borrow_mut(|state| {
      state.quiet = now() + u64::from(PAUSE_MS);
      state.queue.clear();
      state.pending.clear();
      (!std::mem::replace(&mut state.told_quiet, true), state.run)
   });
   if tell {
      write(Level::Warn, "the translator had too many requests, so translations stop for 60 seconds");
      defer(Hook::Resume.into(), run);
   }
}

/// Puts a channel's translated name on screen, asking for it the first time.
async fn show_name(channel: u64) {
   let options = Options::load();
   if !options.names {
      return;
   }
   let Some(name) = STATE.with_borrow(|state| state.names.get(&channel).cloned()) else { return };
   let Some(text) = translated((Kind::Name, channel, name.clone())) else { return };
   let shown = logic::shown(&text, &name, options.show_original);
   if STATE.with_borrow(|state| state.renamed.get(&channel).is_some_and(|(old, _)| *old == shown)) {
      return;
   }
   // The old one goes first, so what it puts back is Discord's own name.
   drop(STATE.with_borrow_mut(|state| state.renamed.remove(&channel)));
   match rename_channel(channel, shown.clone()).await {
      Ok(held) => STATE.with_borrow_mut(|state| {
         if state.names.get(&channel) == Some(&name) {
            state.renamed.insert(channel, (shown, held));
         }
      }),
      Err(err) => write(Level::Info, &format!("could not show a channel name: {err}")),
   }
}

/// Shows `channel` with `topic`, for you alone.
fn put_topic(state: &State, id: u64, channel: &str, topic: &str) {
   let Some(json) = Value::parse(channel) else { return };
   if !json.set("topic", &hcs_logic::json::string(topic)) {
      return;
   }
   if let Some((name, _)) = state.renamed.get(&id) {
      json.set("name", &hcs_logic::json::string(name));
   }
   if let Err(err) = enqueue(Event::ChannelUpdate.name(), &json.to_text()) {
      write(Level::Info, &format!("could not show a channel topic: {}", err.name()));
   }
}

/// Puts a channel's translated topic on screen, asking for it the first time.
fn show_topic(channel: u64) {
   let options = Options::load();
   let Some(topic) = STATE.with_borrow(|state| state.topics.get(&channel).map(|topic| topic.topic.clone())) else { return };
   let shown = if options.topics {
      let Some(text) = translated((Kind::Topic, channel, topic.clone())) else { return };
      logic::shown_topic(&text, &topic, options.show_original)
   } else {
      topic
   };
   STATE.with_borrow_mut(|state| {
      let Some(mut entry) = state.topics.remove(&channel) else { return };
      if entry.shown != shown {
         put_topic(state, channel, &entry.channel, &shown);
         entry.shown = shown;
      }
      state.topics.insert(channel, entry);
   });
}

/// Keeps a server channel as Discord sent it, and shows its topic translated.
fn learn_topic(json: &Value) {
   let Some(channel) = id(json, "id").filter(|_| id(json, "guild_id").is_some()) else { return };
   let topic = json.get("topic").and_then(|topic| topic.text()).unwrap_or_default();
   STATE.with_borrow_mut(|state| {
      if topic.trim().is_empty() {
         state.topics.remove(&channel);
      } else {
         state.topics.insert(channel, Topic {
            channel: json.to_text(),
            shown: topic.clone(),
            topic,
         });
      }
   });
   show_topic(channel);
}

/// Looks up the opened channel's topic, once per channel. Discord is asked only when the copy on
/// this computer says the channel has one.
async fn open_topic(place: Place) {
   let Some(channel) = place.channel.filter(|_| Options::load().topics) else { return };
   if STATE.with_borrow(|state| state.topics.contains_key(&channel)) {
      show_topic(channel);
      return;
   }
   let query = "SELECT json_extract(CAST(v AS TEXT), '$.topic') FROM channels WHERE k LIKE ? LIMIT 1";
   let row = cache::first_row(query, format!("%:{channel:020}")).await;
   if row.and_then(|row| cache::text(row.first())).is_none_or(|topic| topic.trim().is_empty()) {
      return;
   }
   match get(format!("/channels/{channel}")).await {
      Ok(reply) if reply.status == 200 => {
         if let Some(json) = Value::parse(&reply.body) {
            learn_topic(&json);
         }
      },
      Ok(reply) => write(Level::Info, &format!("Discord answered {} for a topic", reply.status)),
      Err(err) => write(Level::Info, &format!("could not read a topic: {}", err.name())),
   }
}

/// Brings everything on screen in line with the settings.
async fn refresh() {
   if !Options::load().names {
      drop(STATE.with_borrow_mut(|state| std::mem::take(&mut state.renamed)));
   }
   let (renamed, topics) = STATE.with_borrow(|state| {
      if let Some(row) = &state.row {
         row.invalidate(None);
      }
      (
         state.renamed.keys().copied().collect::<Vec<_>>(),
         state.topics.keys().copied().collect::<Vec<_>>(),
      )
   });
   for channel in renamed {
      show_name(channel).await;
   }
   for channel in topics {
      show_topic(channel);
   }
   open_topic(current_place()).await;
}

struct SurfaceTranslate;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, http, rewrite, discord_read, discord_write],
   enabled: false,
   description: "Translate channel names, channel topics, and search result text.",
   version: "0.2.0",
   author: "Halo (from TestCord's surfaceTranslate)",
)]
impl Plugin for SurfaceTranslate {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let listen = |hook: Hook, event: &str| subscribe(hook.into(), event, all).map_err(|err: GatewayError| err.name().to_owned());
      let mut hooks = vec![
         listen(Hook::Ready, Event::Ready.name())?,
         listen(Hook::Guild, Event::GuildCreate.name())?,
         listen(Hook::Channel, Event::ChannelCreate.name())?,
         listen(Hook::Channel, Event::ChannelUpdate.name())?,
         listen(Hook::Deleted, Event::ChannelDelete.name())?,
      ];
      // Threads keep their names without these, only later.
      hooks.extend(["THREAD_CREATE", "THREAD_UPDATE"].into_iter().filter_map(|event| listen(Hook::Channel, event).ok()));
      hooks.extend(listen(Hook::Guild, "THREAD_LIST_SYNC"));
      hooks.extend(listen(Hook::Deleted, "THREAD_DELETE"));
      let row = decorate(Hook::Row.into(), Decoration::ChannelStart.name(), 0).map_err(|err| err.name().to_owned())?;
      let search = intercept_responses(Hook::Search.into(), &Route {
         method:   None,
         endpoint: Api::Search.into(),
      });
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.row = Some(row);
         state._search = Some(search);
      });
      open_topic(current_place()).await;
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, _options: Options) {
      if key == OptionsKey::Target {
         // Every translation is in the old language now.
         let topics = STATE.with_borrow_mut(|state| {
            state.run += 1;
            state.workers = 0;
            state.done.clear();
            state.queue.clear();
            state.pending.clear();
            state.quiet = 0;
            state.told_quiet = false;
            state.renamed.clear();
            state.topics.keys().copied().collect::<Vec<_>>()
         });
         STATE.with_borrow_mut(|state| {
            for channel in topics {
               let Some(mut entry) = state.topics.remove(&channel) else { continue };
               if entry.shown != entry.topic {
                  put_topic(state, channel, &entry.channel, &entry.topic);
                  entry.shown.clone_from(&entry.topic);
               }
               state.topics.insert(channel, entry);
            }
         });
      }
      refresh().await;
   }

   async fn place_changed(place: Place) {
      open_topic(place).await;
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      match tag {
         Hook::Ready => items(&json, "guilds").iter().for_each(learn_guild),
         Hook::Guild => learn_guild(&json),
         Hook::Channel => {
            learn(&json, None);
            // A changed channel is shown with Discord's topic again, so it needs ours put back.
            let channel = id(&json, "id");
            let open = current_place().channel;
            if channel.is_some_and(|channel| {
               open == Some(channel) || STATE.with_borrow(|state| state.topics.contains_key(&channel))
            }) {
               learn_topic(&json);
            }
         },
         Hook::Deleted => {
            if let Some(channel) = id(&json, "id") {
               STATE.with_borrow_mut(|state| {
                  state.names.remove(&channel);
                  state.renamed.remove(&channel);
                  state.topics.remove(&channel);
               });
            }
         },
         _ => {},
      }
   }

   fn render(_tag: Hook, channel: u64) -> Option<Rendered> {
      if !Options::load().names {
         return None;
      }
      let name = STATE.with_borrow(|state| {
         if state.renamed.contains_key(&channel) { None } else { state.names.get(&channel).cloned() }
      })?;
      // A name translated before is put back by the same worker that fetches new ones.
      if translated((Kind::Name, channel, name)).is_some() {
         defer(Hook::Row.into(), channel);
      }
      None
   }

   async fn deferred(tag: Hook, id: u64) {
      match tag {
         Hook::Work => work(id).await,
         Hook::Row => show_name(id).await,
         Hook::Resume => {
            sleep(PAUSE_MS).await;
            if STATE.with_borrow_mut(|state| {
               state.told_quiet = false;
               state.run == id
            }) {
               refresh().await;
            }
         },
         _ => {},
      }
   }

   async fn discord_rewrite_response(_tag: Hook, _request: DiscordRequest, status: u16, body: &Body) -> Option<Response> {
      if !(200..300).contains(&status) || !Options::load().search {
         return None;
      }
      let messages: Vec<_> = body
         .messages()
         .into_iter()
         .filter_map(|message| {
            let job = (Kind::Message, message.id()?, message.content()?);
            translated(job.clone());
            Some((message, job))
         })
         .collect();
      let until = now() + SEARCH_WAIT_MS;
      while now() < until && STATE.with_borrow(|state| messages.iter().any(|(_, job)| state.pending.contains(job))) {
         sleep(SEARCH_STEP_MS).await;
      }
      for (message, job) in &messages {
         if let Some(text) = STATE.with_borrow(|state| state.done.get(job).cloned().flatten()) {
            let _ = message.set_content(&text);
         }
      }
      None
   }
}
