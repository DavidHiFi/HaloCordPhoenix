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
      key = "username",
      title = "Stats.fm name",
      description = "Your stats.fm username. Nothing is asked until you add one",
      default = ""
   )]
   username:      String,
   #[setting(
      key = "discordAppId",
      title = "Discord app id",
      description = "The Discord application id the activity shows under",
      default = "1325126169179197500"
   )]
   app_id:        String,
   #[setting(
      key = "showSongLink",
      title = "Track button",
      description = "Show a button linking to the track on stats.fm",
      default = true
   )]
   show_link:     bool,
   #[setting(
      key = "shareProfile",
      title = "Profile button",
      description = "Show a button linking to your stats.fm profile",
      default = false
   )]
   share_profile: bool,
   #[setting(
      key = "useListeningStatus",
      title = "Listening to",
      description = "Show Listening to stats.fm instead of Playing",
      default = true
   )]
   listening:     bool,
   #[setting(
      key = "refreshInterval",
      title = "Check every",
      description = "Seconds between checks of your current stats.fm stream",
      default = 16.0
   )]
   refresh:       f64,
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
   let user = options.username.trim();
   let app: u64 = options.app_id.trim().parse().unwrap_or(0);
   if user.is_empty() || app == 0 {
      clear();
      return;
   }
   let reply = fetch(Request {
      method:  Method::Get,
      url:     format!("https://api.stats.fm/api/v1/users/{user}/streams/current"),
      headers: vec![],
      body:    None,
   })
   .await;
   let body = match reply {
      Ok(reply) if reply.status == 200 => reply.body,
      Ok(reply) => {
         write(Level::Info, &format!("hc-statsfm-rpc: stats.fm said {}", reply.status));
         return;
      },
      Err(err) => {
         write(Level::Info, &format!("hc-statsfm-rpc: {err:?}"));
         return;
      },
   };
   let text = String::from_utf8_lossy(&body);
   let json = Value::parse(&text);
   // stats.fm keeps the last stream in this reply after it ends, as the original showed it.
   let Some(track) = json.as_ref().and_then(|one| one.get("item")).and_then(|item| item.get("track")) else {
      clear();
      return;
   };
   let title = track.get("name").and_then(|one| one.text()).unwrap_or_default();
   if title.is_empty() {
      clear();
      return;
   }
   let artist = track
      .get("artists")
      .and_then(|list| list.items().into_iter().next())
      .and_then(|first| first.get("name").and_then(|name| name.text()))
      .unwrap_or_default();
   let albums = track
      .get("albums")
      .map(|list| {
         list.items()
            .iter()
            .filter_map(|album| album.get("name").and_then(|name| name.text()))
            .collect::<Vec<String>>()
            .join(", ")
      })
      .unwrap_or_default();
   let artwork = track
      .get("albums")
      .and_then(|list| list.items().into_iter().next())
      .and_then(|first| first.get("image").and_then(|url| url.text()))
      .map(|url| logic::artwork(&url))
      .unwrap_or_default();
   let mut buttons = Vec::new();
   if options.show_link && let Some(id) = track.get("id").and_then(|one| one.unsigned()) {
      buttons.push(("View Song".to_owned(), format!("https://stats.fm/track/{id}")));
   }
   if options.share_profile {
      buttons.push(("Stats.fm Profile".to_owned(), format!("https://stats.fm/{user}")));
   }
   let look = Look {
      listening: options.listening,
      title,
      artist,
      artwork,
      large_text: albums,
      buttons,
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
      Err(err) => warn_once(&format!("Stats.fm RPC could not show the activity: {err}")),
   }
}

async fn run(generation: u64) {
   while current(generation) {
      let options = Options::load();
      tick(&options).await;
      if !current(generation) {
         return;
      }
      sleep(logic::poll_ms(options.refresh, 16_000)).await;
   }
}

struct StatsfmRpc;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [http, discord_write],
   description: "Shows the track stats.fm says you are playing as a listening activity",
   version: "0.1.0",
   author: "vmohammad",
   enabled: false,
   warning: "Shows your current stats.fm track to everyone who can see your activity",
)]
impl Plugin for StatsfmRpc {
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
