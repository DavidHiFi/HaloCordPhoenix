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
      key = "oauthToken",
      title = "SoundCloud token",
      description = "Your SoundCloud OAuth token, from soundcloud.com cookies (oauth_token). Nothing is asked until you add one",
      default = "",
      secret
   )]
   token:         String,
   #[setting(
      key = "discordAppId",
      title = "Discord app id",
      description = "The Discord application id the activity shows under. Create one at discord.com/developers and name it SoundCloud",
      default = ""
   )]
   app_id:        String,
   #[setting(
      key = "showSongLink",
      title = "Track button",
      description = "Show a button linking to the track",
      default = true
   )]
   show_link:     bool,
   #[setting(
      key = "shareProfile",
      title = "Profile button",
      description = "Show a button linking to the artist's SoundCloud profile",
      default = false
   )]
   share_profile: bool,
   #[setting(
      key = "useListeningStatus",
      title = "Listening to",
      description = "Show Listening to SoundCloud instead of Playing SoundCloud",
      default = true
   )]
   listening:     bool,
   #[setting(
      key = "refreshInterval",
      title = "Check every",
      description = "Seconds between checks of your SoundCloud play history",
      default = 10.0
   )]
   refresh:       f64,
   #[setting(
      key = "smallImage",
      title = "Small image",
      description = "An image link or asset name for the small picture. Leave empty for none",
      default = ""
   )]
   small:         String,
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
   defer(0, generation);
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
   let token = options.token.trim();
   let app: u64 = options.app_id.trim().parse().unwrap_or(0);
   if token.is_empty() || app == 0 {
      clear();
      return;
   }
   let reply = fetch(Request {
      method:  Method::Get,
      url:     "https://api-v2.soundcloud.com/me/play-history/tracks?limit=1".to_owned(),
      headers: vec![("Authorization".to_owned(), format!("OAuth {token}"))],
      body:    None,
   })
   .await;
   let body = match reply {
      Ok(reply) if reply.status == 200 => reply.body,
      Ok(reply) if reply.status == 401 => {
         clear();
         warn_once("SoundCloud RPC: your SoundCloud token has run out");
         return;
      },
      Ok(reply) => {
         write(Level::Info, &format!("hc-soundcloud-rpc: SoundCloud said {}", reply.status));
         return;
      },
      Err(err) => {
         write(Level::Info, &format!("hc-soundcloud-rpc: {err:?}"));
         return;
      },
   };
   let text = String::from_utf8_lossy(&body);
   let json = Value::parse(&text);
   let item = json.as_ref().and_then(|one| one.get("collection")).map(|list| list.items()).unwrap_or_default();
   let Some(first) = item.into_iter().next() else {
      clear();
      return;
   };
   let Some(track) = first.get("track") else {
      clear();
      return;
   };
   let played_at = first.get("played_at").and_then(|one| one.text()).and_then(|stamp| logic::epoch_ms(&stamp));
   let duration = track.get("duration").and_then(|one| one.unsigned()).unwrap_or(0);
   let Some(played_at) = played_at else {
      clear();
      return;
   };
   if !logic::still_playing(played_at, duration, now()) {
      clear();
      return;
   }
   let title = track.get("title").and_then(|one| one.text()).unwrap_or_default();
   let artist = track.get("user").and_then(|one| one.get("username")).and_then(|one| one.text()).unwrap_or_default();
   let mut buttons = Vec::new();
   if options.show_link && let Some(url) = track.get("permalink_url").and_then(|one| one.text()) {
      buttons.push(("Listen on SoundCloud".to_owned(), url));
   }
   if options.share_profile && let Some(url) = track.get("user").and_then(|one| one.get("permalink_url")).and_then(|one| one.text()) {
      buttons.push(("SoundCloud Profile".to_owned(), url));
   }
   let look = Look {
      listening: options.listening,
      title,
      artist,
      artwork: track.get("artwork_url").and_then(|one| one.text()).map(|url| logic::artwork(&url)).unwrap_or_default(),
      small: options.small.trim().to_owned(),
      start_ms: played_at,
      end_ms: played_at.saturating_add(duration),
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
      Err(err) => write(Level::Info, &format!("hc-soundcloud-rpc: could not show the activity ({err})")),
   }
}

async fn run(generation: u64) {
   while current(generation) {
      let options = Options::load();
      tick(&options).await;
      if !current(generation) {
         return;
      }
      sleep(logic::poll_ms(options.refresh)).await;
   }
}

struct SoundcloudRpc;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http, discord_write],
   description: "Shows the track SoundCloud says you played last as a listening activity",
   version: "0.1.0",
   author: "x2b",
   enabled: false,
   warning: "Shows your last SoundCloud track to everyone who can see your activity",
)]
impl Plugin for SoundcloudRpc {
   async fn init() -> Result<(), String> {
      restart();
      Ok(())
   }

   async fn deferred(_tag: u32, generation: u64) {
      run(generation).await;
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      clear();
      restart();
   }
}
