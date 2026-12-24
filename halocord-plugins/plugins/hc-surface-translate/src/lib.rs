//! Surface Translate (TestCord's surfaceTranslate idea), the channel-name
//! half Phoenix can hold today: server channel and thread names are
//! translated for you alone through Sunbird's local rename, as each name is
//! drawn. Topics and search results from the original need fork hooks
//! Phoenix does not have yet, so they are not here.
mod logic;

use std::collections::{
   HashMap,
   HashSet,
   VecDeque,
};

use sunbird::plugin::{
   gateway::{
      Filter,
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
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   rewrite::{
      LocalOverride,
      rename_channel,
   },
   ui::{
      Decorator,
      decorate,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "targetLanguage",
      title = "Language",
      description = "Language code to read channel names in, like en or de",
      default = "en"
   )]
   target: String,
   #[setting(
      key = "translateChannelNames",
      title = "Translate channel names",
      description = "Translate server channel and thread names. Only you see the translated names",
      default = true
   )]
   names: bool,
   #[setting(
      key = "showOriginal",
      title = "Show the original too",
      description = "Write the original name after the translated one, in brackets",
      default = false
   )]
   show_original: bool,
}

const ROW: u32 = 0;
const TRANSLATE: u32 = 1;
const READY: u32 = 2;
const GUILD: u32 = 3;
const CHANNEL: u32 = 4;
const UPDATED: u32 = 5;
const DELETED: u32 = 6;
/// Pause after Google Translate answers 429, like the original.
const PAUSE_MS: u32 = 60_000;
/// Gap between two translation requests, so a long channel list is gentle.
const STEP_MS: u32 = 250;

#[derive(Default)]
struct State {
   hooks:    Vec<Subscription>,
   row:      Option<Decorator>,
   /// Channel or thread id to its name as Discord sends it.
   names:    HashMap<u64, String>,
   /// Names already renamed on screen, with the handles keeping them there.
   shown:    HashMap<u64, (String, LocalOverride)>,
   /// (channel id, name) translated already, by target language.
   cache:    HashMap<(String, u64, String), String>,
   /// Names translation gave up on this run.
   skipped:  HashSet<(String, u64, String)>,
   queue:    VecDeque<u64>,
   pending:  HashSet<u64>,
   /// Bumped when the language changes, so an older loop stops.
   run:      u64,
   quiet_until: u64,
}

thread_local! {
   static STATE: std::cell::RefCell<State> = std::cell::RefCell::new(State::default());
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn items(json: &Value, key: &str) -> Vec<Value> {
   json.get(key).filter(|list| list.kind() == Kind::Array).map(|list| list.items()).unwrap_or_default()
}

fn learn_channel(json: &Value, guild: Option<u64>) {
   let (Some(channel), Some(name)) = (id(json, "id"), json.get("name").and_then(|name| name.text())) else { return };
   if !logic::worth(&name) {
      return;
   }
   // Server channels and threads only, like the original.
   if guild.is_none() && id(json, "guild_id").is_none() {
      return;
   }
   STATE.with_borrow_mut(|state| {
      state.names.insert(channel, name);
   });
}

fn learn_guild(guild: &Value) {
   let guild_id = id(guild, "id");
   for channel in items(guild, "channels") {
      learn_channel(&channel, guild_id);
   }
   for thread in items(guild, "threads") {
      learn_channel(&thread, guild_id);
   }
}

fn key(target: &str, channel: u64, name: &str) -> (String, u64, String) {
   (target.to_owned(), channel, name.to_owned())
}

/// One translation request. Ok(None) means nothing to show (already in the
/// target language, or empty); Err("429") means Google asked for a pause.
async fn fetch_name(target: &str, name: &str) -> Result<Option<String>, String> {
   let request = Request {
      method: Method::Get,
      url: logic::google_url(target, name),
      headers: Vec::new(),
      body: None,
   };
   let response = fetch(request).await.map_err(|err| format!("{err:?}"))?;
   if response.status == 429 {
      return Err("429".to_owned());
   }
   if !(200..300).contains(&response.status) {
      return Err(format!("HTTP {}", response.status));
   }
   let body = String::from_utf8_lossy(&response.body);
   let json = Value::parse(&body).ok_or("unreadable answer")?;
   let src = json.get("src").and_then(|src| src.text()).unwrap_or_default();
   if !src.is_empty() && logic::base(&src) == logic::base(target) {
      return Ok(None);
   }
   let mut out = String::new();
   for sentence in json.get("sentences").map(|list| list.items()).unwrap_or_default() {
      if let Some(trans) = sentence.get("trans").and_then(|trans| trans.text()) {
         out.push_str(&trans);
      }
   }
   let out = out.trim().to_owned();
   Ok((!out.is_empty() && out != name).then_some(out))
}

/// Drains the queue one name at a time, renaming each channel locally as it
/// lands. Stops when the language changes under it.
async fn drain(run: u64) {
   loop {
      let next = STATE.with_borrow_mut(|state| {
         if state.run != run {
            return None;
         }
         let channel = state.queue.pop_front()?;
         state.pending.remove(&channel);
         let name = state.names.get(&channel)?.clone();
         Some((channel, name))
      });
      let Some((channel, name)) = next else { return };
      let options = Options::load();
      let target = logic::language(&options.target, "en");
      let cache_key = key(&target, channel, &name);
      let done = STATE.with_borrow(|state| state.cache.contains_key(&cache_key) || state.skipped.contains(&cache_key));
      if done {
         continue;
      }
      if now() < STATE.with_borrow(|state| state.quiet_until) {
         STATE.with_borrow_mut(|state| {
            state.queue.push_front(channel);
            state.pending.insert(channel);
         });
         sleep(PAUSE_MS).await;
         continue;
      }
      let mut attempt = fetch_name(&target, &name).await;
      if matches!(attempt, Err(ref err) if err == "429") {
         write(Level::Warn, "surface-translate: paused 60s after a 429");
         sleep(PAUSE_MS).await;
         if STATE.with_borrow(|state| state.run != run) {
            return;
         }
         attempt = fetch_name(&target, &name).await;
      }
      match attempt {
         Ok(Some(translated)) => {
            let shown = logic::shown(&translated, &name, options.show_original);
            STATE.with_borrow_mut(|state| {
               state.cache.insert(cache_key, translated);
            });
            match rename_channel(channel, shown.clone()).await {
               Ok(held) => {
                  STATE.with_borrow_mut(|state| {
                     state.shown.insert(channel, (shown, held));
                  });
               },
               Err(err) => write(Level::Info, &format!("surface-translate: rename refused ({err})")),
            }
         },
         Ok(None) => {
            STATE.with_borrow_mut(|state| {
               state.skipped.insert(cache_key);
            });
         },
         Err(err) => {
            write(Level::Warn, &format!("surface-translate: {err}"));
            STATE.with_borrow_mut(|state| {
               state.skipped.insert(cache_key);
            });
         },
      }
      sleep(STEP_MS).await;
   }
}

struct SurfaceTranslate;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, http, rewrite],
   enabled: false,
   description: "Surface Translate: server channel names in your language, only you see them",
   version: "0.1.0",
   author: "Halo (from TestCord's surfaceTranslate)",
)]
impl Plugin for SurfaceTranslate {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let hooks = vec![
         subscribe(READY, Event::Ready.name(), all()).map_err(gateway)?,
         subscribe(GUILD, Event::GuildCreate.name(), all()).map_err(gateway)?,
         subscribe(CHANNEL, Event::ChannelCreate.name(), all()).map_err(gateway)?,
         subscribe(UPDATED, Event::ChannelUpdate.name(), all()).map_err(gateway)?,
         subscribe(DELETED, Event::ChannelDelete.name(), all()).map_err(gateway)?,
      ];
      let row = decorate(ROW, Decoration::ChannelStart.name(), 0).map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.row = Some(row);
      });
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      // A new language (or names turned off) forgets every rename and cache;
      // drawn rows queue their names again through `render`.
      STATE.with_borrow_mut(|state| {
         state.run += 1;
         state.cache.clear();
         state.skipped.clear();
         state.queue.clear();
         state.pending.clear();
         state.shown.clear();
         state.quiet_until = 0;
      });
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      match tag {
         READY => {
            for guild in items(&payload.json(), "guilds") {
               learn_guild(&guild);
            }
         },
         GUILD => learn_guild(&payload.json()),
         CHANNEL | UPDATED => {
            let json = payload.json();
            learn_channel(&json, None);
            if let Some(channel) = json.get("channel") {
               learn_channel(&channel, None);
            }
         },
         DELETED => {
            if let Some(channel) = payload.channel() {
               STATE.with_borrow_mut(|state| {
                  state.names.remove(&channel);
                  state.shown.remove(&channel);
               });
            }
         },
         _ => {},
      }
   }

   fn render(_tag: u32, channel: u64) -> Option<sunbird::plugin::ui::Rendered> {
      let options = Options::load();
      if !options.names {
         return None;
      }
      let target = logic::language(&options.target, "en");
      let run = STATE.with_borrow_mut(|state| {
         let name = state.names.get(&channel)?.clone();
         let cache_key = key(&target, channel, &name);
         if state.cache.contains_key(&cache_key)
            || state.skipped.contains(&cache_key)
            || state.pending.contains(&channel)
            || now() < state.quiet_until
         {
            return Some(state.run);
         }
         state.queue.push_back(channel);
         state.pending.insert(channel);
         Some(state.run)
      });
      if let Some(run) = run {
         defer(TRANSLATE, run);
      }
      None
   }

   async fn deferred(_tag: u32, run: u64) {
      drain(run).await;
   }
}
