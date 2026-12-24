mod logic;

use std::cell::RefCell;

use logic::Look;
use sunbird::plugin::{
   discord_write::{
      Activity,
      show_activity,
   },
   host::{
      defer,
      sleep,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   ui::toast,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "discordAppId",
      title = "Discord app id",
      description = "The Discord application id the activity shows under",
      default = "1253772057926303804"
   )]
   app_id:  String,
   #[setting(
      key = "refreshInterval",
      title = "Check every",
      description = "Seconds between checks of what Gensokyo Radio is playing",
      default = 15.0
   )]
   refresh: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Poll,
}

#[derive(Default)]
struct State {
   shown:      Option<Activity>,
   sent:       Option<String>,
   generation: u64,
   warned:     bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn restart() {
   let generation = STATE.with_borrow_mut(|state| {
      state.generation += 1;
      state.warned = false;
      state.generation
   });
   defer(Hook::Poll.into(), generation);
}

fn current(generation: u64) -> bool {
   STATE.with_borrow(|state| state.generation == generation)
}

fn warn_once(text: &str) {
   let fresh = STATE.with_borrow_mut(|state| {
      let fresh = !state.warned;
      state.warned = true;
      fresh
   });
   if fresh {
      write(Level::Warn, text);
      toast(text);
   }
}

fn clear() {
   STATE.with_borrow_mut(|state| {
      state.shown = None;
      state.sent = None;
   });
}

async fn tick(options: &Options) {
   let app: u64 = options.app_id.trim().parse().unwrap_or(0);
   if app == 0 {
      clear();
      return;
   }
   let reply = fetch(Request {
      method:  Method::Get,
      url:     "https://gensokyoradio.net/api/station/playing/".to_owned(),
      headers: vec![],
      body:    None,
   })
   .await;
   let body = match reply {
      Ok(reply) if reply.status == 200 => reply.body,
      Ok(reply) => {
         write(Level::Info, &format!("hc-gensokyo-radio-rpc: Gensokyo Radio said {}", reply.status));
         return;
      },
      Err(err) => {
         write(Level::Info, &format!("hc-gensokyo-radio-rpc: {err:?}"));
         return;
      },
   };
   let text = String::from_utf8_lossy(&body);
   let json = Value::parse(&text);
   let Some(info) = json.as_ref().and_then(|one| one.get("SONGINFO")) else {
      clear();
      return;
   };
   let title = info.get("TITLE").and_then(|one| one.text()).unwrap_or_default();
   if title.is_empty() {
      clear();
      return;
   }
   let artist = info.get("ARTIST").and_then(|one| one.text()).unwrap_or_default();
   let album = info.get("ALBUM").and_then(|one| one.text()).unwrap_or_default();
   let artwork = json
      .as_ref()
      .and_then(|one| one.get("MISC"))
      .and_then(|misc| misc.get("ALBUMART").and_then(|one| one.text()))
      .map(|file| logic::artwork_url(&file))
      .unwrap_or_default();
   let (start_s, end_s) = json
      .as_ref()
      .and_then(|one| one.get("SONGTIMES"))
      .map(|times| {
         (
            times.get("SONGSTART").and_then(|one| one.unsigned()).unwrap_or(0),
            times.get("SONGEND").and_then(|one| one.unsigned()).unwrap_or(0),
         )
      })
      .unwrap_or((0, 0));
   let (start_ms, end_ms) = logic::times_ms(start_s, end_s);
   let look = Look {
      title,
      artist,
      artwork,
      large_text: album,
      start_ms,
      end_ms,
   };
   let json = logic::activity(&look);
   if STATE.with_borrow(|state| state.sent.as_deref() == Some(json.as_str())) {
      return;
   }
   match show_activity(app, json.clone()).await {
      Ok(activity) => STATE.with_borrow_mut(|state| {
         state.shown = Some(activity);
         state.sent = Some(json);
      }),
      Err(err) => warn_once(&format!("Gensokyo Radio RPC could not show the activity: {err}")),
   }
}

async fn run(generation: u64) {
   while current(generation) {
      let options = Options::load();
      tick(&options).await;
      if !current(generation) {
         return;
      }
      sleep(logic::poll_ms(options.refresh, 15_000)).await;
   }
}

struct GensokyoRadioRpc;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [http, discord_write],
   description: "Shows the song Gensokyo Radio is playing now as a listening activity",
   version: "0.1.0",
   author: "vmohammad",
   enabled: false,
   warning: "Shows the song Gensokyo Radio is playing to everyone who can see your activity",
)]
impl Plugin for GensokyoRadioRpc {
   async fn init() -> Result<(), String> {
      restart();
      Ok(())
   }

   async fn deferred(_tag: Hook, generation: u64) {
      run(generation).await;
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      clear();
      restart();
   }
}
