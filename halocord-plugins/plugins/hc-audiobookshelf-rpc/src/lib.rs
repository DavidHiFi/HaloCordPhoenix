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
      now,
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
      key = "serverUrl",
      title = "AudioBookShelf address",
      description = "Your server, like http://localhost:3333. Nothing is asked until you add one",
      default = ""
   )]
   server_url: String,
   #[setting(
      key = "username",
      title = "Username",
      description = "Your AudioBookShelf username",
      default = ""
   )]
   username:   String,
   #[setting(
      key = "password",
      title = "Password",
      description = "Your AudioBookShelf password. It is only sent to your own server to sign in",
      default = "",
      secret
   )]
   password:   String,
   #[setting(
      key = "discordAppId",
      title = "Discord app id",
      description = "The Discord application id the activity shows under",
      default = "1381423044907503636"
   )]
   app_id:     String,
   #[setting(
      key = "refreshInterval",
      title = "Check every",
      description = "Seconds between checks of your listening sessions",
      default = 10.0
   )]
   refresh:    f64,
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
   token:      Option<String>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn restart() {
   let generation = STATE.with_borrow_mut(|state| {
      state.generation += 1;
      state.warned = false;
      state.token = None;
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

async fn login(options: &Options, base: &str) -> bool {
   let reply = fetch(Request {
      method:  Method::Post,
      url:     format!("{base}/login"),
      headers: vec![("Content-Type".to_owned(), "application/json".to_owned())],
      body:    Some(logic::login_body(options.username.trim(), &options.password).into_bytes()),
   })
   .await;
   let token = match reply {
      Ok(reply) if reply.status == 200 => {
         let text = String::from_utf8_lossy(&reply.body);
         Value::parse(&text)
            .and_then(|json| json.get("user").and_then(|user| user.get("token").and_then(|token| token.text())))
      },
      Ok(reply) => {
         write(Level::Info, &format!("hc-audiobookshelf-rpc: sign-in said {}", reply.status));
         None
      },
      Err(err) => {
         write(Level::Info, &format!("hc-audiobookshelf-rpc: sign-in failed: {err:?}"));
         None
      },
   };
   let ok = token.is_some();
   STATE.with_borrow_mut(|state| state.token = token);
   ok
}

/// Your listening sessions, signing in first, and signing in again once on a refused token.
async fn sessions(options: &Options, base: &str) -> Option<Value> {
   for attempt in 0..2 {
      if STATE.with_borrow(|state| state.token.is_none()) && !login(options, base).await {
         return None;
      }
      let token = STATE.with_borrow(|state| state.token.clone()).unwrap_or_default();
      let reply = fetch(Request {
         method:  Method::Get,
         url:     format!("{base}/api/me/listening-sessions"),
         headers: vec![("Authorization".to_owned(), format!("Bearer {token}"))],
         body:    None,
      })
      .await;
      match reply {
         Ok(reply) if reply.status == 200 => {
            let text = String::from_utf8_lossy(&reply.body);
            return Value::parse(&text);
         },
         Ok(reply) if reply.status == 401 && attempt == 0 => {
            STATE.with_borrow_mut(|state| state.token = None);
         },
         Ok(reply) => {
            write(Level::Info, &format!("hc-audiobookshelf-rpc: sessions said {}", reply.status));
            return None;
         },
         Err(err) => {
            write(Level::Info, &format!("hc-audiobookshelf-rpc: {err:?}"));
            return None;
         },
      }
   }
   None
}

async fn tick(options: &Options) {
   let Some(base) = logic::base_url(&options.server_url) else {
      clear();
      return;
   };
   let app: u64 = options.app_id.trim().parse().unwrap_or(0);
   if options.username.trim().is_empty() || options.password.is_empty() || app == 0 {
      clear();
      warn_once("AudioBookShelf RPC needs your server address, username and password");
      return;
   }
   let Some(json) = sessions(options, &base).await else {
      return;
   };
   let now_ms = now();
   let list = json.get("sessions").map(|sessions| sessions.items()).unwrap_or_default();
   let Some(session) = list.into_iter().find(|session| {
      let updated = session.get("updatedAt").and_then(|one| one.unsigned()).unwrap_or(0);
      let finished = session.get("isFinished").and_then(|one| one.boolean()) == Some(true);
      logic::active(updated, finished, now_ms)
   }) else {
      clear();
      return;
   };
   let Some(media) = session.get("mediaMetadata") else {
      clear();
      return;
   };
   let title = media.get("title").and_then(|one| one.text()).unwrap_or_default();
   if title.is_empty() {
      clear();
      return;
   }
   let author = media
      .get("author")
      .and_then(|one| one.text())
      .filter(|text| !text.is_empty())
      .or_else(|| media.get("publisher").and_then(|one| one.text()))
      .unwrap_or_default();
   let series = media
      .get("series")
      .and_then(|list| list.items().into_iter().next())
      .and_then(|first| first.get("name").and_then(|name| name.text()))
      .unwrap_or_default();
   let artwork = session
      .get("libraryItemId")
      .and_then(|one| one.text())
      .map(|id| logic::cover_url(&base, &id))
      .unwrap_or_default();
   let current_s = session.get("currentTime").and_then(|one| one.number()).unwrap_or(0.0);
   let duration_s = session.get("duration").and_then(|one| one.number()).unwrap_or(0.0);
   let (start_ms, end_ms) = logic::times(current_s, duration_s, now_ms);
   let look = Look {
      title,
      state: logic::state_text(&series, &author),
      artwork,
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
      Err(err) => warn_once(&format!("AudioBookShelf RPC could not show the activity: {err}")),
   }
}

async fn run(generation: u64) {
   while current(generation) {
      let options = Options::load();
      tick(&options).await;
      if !current(generation) {
         return;
      }
      sleep(logic::poll_ms(options.refresh, 10_000)).await;
   }
}

struct AudiobookShelfRpc;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [http, discord_write],
   description: "Shows the book you are listening to on AudioBookShelf as a listening activity",
   version: "0.2.0",
   author: "vmohammad",
   enabled: false,
   warning: "Shows the book you are listening to, to everyone who can see your activity",
)]
impl Plugin for AudiobookShelfRpc {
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
