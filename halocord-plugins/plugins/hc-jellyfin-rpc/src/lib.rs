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
      title = "Jellyfin address",
      description = "Your server, like http://localhost:8096. Nothing is asked until you add one",
      default = ""
   )]
   server_url:   String,
   #[setting(
      key = "apiKey",
      title = "API key",
      description = "A Jellyfin API key for your server",
      default = "",
      secret
   )]
   api_key:      String,
   #[setting(
      key = "userId",
      title = "Your Jellyfin user id",
      description = "Only what this user is playing shows. It is in your Jellyfin profile's web address",
      default = ""
   )]
   user_id:      String,
   #[setting(
      key = "discordAppId",
      title = "Discord app id",
      description = "The Discord application id the activity shows under",
      default = "1381368130164625469"
   )]
   app_id:       String,
   #[setting(
      key = "showPaused",
      title = "Show when paused",
      description = "Keep showing the activity while playback is paused",
      default = true
   )]
   show_paused:  bool,
   #[setting(
      key = "seriesCover",
      title = "Series cover for episodes",
      description = "Use the show's cover picture for episodes instead of the episode's own",
      default = true
   )]
   series_cover: bool,
   #[setting(
      key = "refreshInterval",
      title = "Check every",
      description = "Seconds between checks of your Jellyfin sessions",
      default = 10.0
   )]
   refresh:      f64,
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

fn text(value: &Value, key: &str) -> String {
   value.get(key).and_then(|one| one.text()).unwrap_or_default()
}

async fn tick(options: &Options) {
   let Some(base) = logic::base_url(&options.server_url) else {
      clear();
      return;
   };
   let app: u64 = options.app_id.trim().parse().unwrap_or(0);
   let user = options.user_id.trim();
   if options.api_key.trim().is_empty() || user.is_empty() || app == 0 {
      clear();
      warn_once("Jellyfin RPC needs your server address, API key and user id");
      return;
   }
   let reply = fetch(Request {
      method:  Method::Get,
      url:     format!("{base}/Sessions"),
      headers: vec![
         ("Accept".to_owned(), "application/json".to_owned()),
         ("Authorization".to_owned(), format!("MediaBrowser Token=\"{}\"", options.api_key.trim())),
      ],
      body:    None,
   })
   .await;
   let body = match reply {
      Ok(reply) if reply.status == 200 => reply.body,
      Ok(reply) => {
         write(Level::Info, &format!("hc-jellyfin-rpc: Jellyfin said {}", reply.status));
         return;
      },
      Err(err) => {
         write(Level::Info, &format!("hc-jellyfin-rpc: {err:?}"));
         return;
      },
   };
   let text_body = String::from_utf8_lossy(&body);
   let Some(json) = Value::parse(&text_body) else {
      return;
   };
   let Some(session) = json
      .items()
      .into_iter()
      .find(|session| text(session, "UserId") == user && session.get("NowPlayingItem").is_some())
   else {
      clear();
      return;
   };
   let Some(item) = session.get("NowPlayingItem") else {
      clear();
      return;
   };
   let paused = session
      .get("PlayState")
      .and_then(|play| play.get("IsPaused"))
      .and_then(|one| one.boolean())
      == Some(true);
   if paused && !options.show_paused {
      clear();
      return;
   }
   let kind_name = text(&item, "Type");
   let is_episode = kind_name == "Episode";
   let name = text(&item, "Name");
   if name.is_empty() {
      clear();
      return;
   }
   let series_name = text(&item, "SeriesName");
   let mut details = if is_episode && !series_name.is_empty() { series_name.clone() } else { name.clone() };
   if paused {
      details.push_str(" - Paused");
   }
   let season = item.get("ParentIndexNumber").and_then(|one| one.unsigned());
   let episode = item.get("IndexNumber").and_then(|one| one.unsigned());
   let episode_text = logic::episode_text(season, episode);
   let artist = item
      .get("Artists")
      .and_then(|list| list.items().into_iter().next())
      .and_then(|first| first.text())
      .filter(|text| !text.is_empty())
      .unwrap_or_else(|| text(&item, "AlbumArtist"));
   let state = if is_episode && !episode_text.is_empty() {
      format!("{episode_text} - {name}")
   } else if !artist.is_empty() {
      artist.clone()
   } else if let Some(year) = item.get("ProductionYear").and_then(|one| one.unsigned()) {
      format!("({year})")
   } else {
      String::new()
   };
   let has_primary = item
      .get("ImageTags")
      .and_then(|tags| tags.get("Primary").and_then(|one| one.text()))
      .is_some_and(|tag| !tag.is_empty());
   let artwork = logic::cover_url(
      &base,
      &text(&item, "Id"),
      &text(&item, "SeriesId"),
      is_episode,
      options.series_cover,
      has_primary,
   );
   let large_text = if !series_name.is_empty() { series_name.clone() } else { text(&item, "Album") };
   let position_ms = session
      .get("PlayState")
      .and_then(|play| play.get("PositionTicks"))
      .and_then(|one| one.unsigned())
      .map(logic::ticks_ms)
      .unwrap_or(0);
   let duration_ms = item.get("RunTimeTicks").and_then(|one| one.unsigned()).map(logic::ticks_ms).unwrap_or(0);
   let (start_ms, end_ms) = if paused { (0, 0) } else { logic::times(position_ms, duration_ms, now()) };
   let look = Look {
      kind: if kind_name == "Audio" { 2 } else { 3 },
      title: details,
      state,
      artwork,
      large_text,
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
      Err(err) => warn_once(&format!("Jellyfin RPC could not show the activity: {err}")),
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

struct JellyfinRpc;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [http, discord_write],
   description: "Shows what you are playing on Jellyfin as your status",
   version: "0.1.1",
   author: "vmohammad",
   enabled: false,
   warning: "Shows what you play on Jellyfin to everyone who can see your activity",
)]
impl Plugin for JellyfinRpc {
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
