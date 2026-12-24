//! Media Status (TestCord's MediaStatus): shows what your Jellyfin or Plex
//! server is playing as your Discord activity.
//!
//! It asks the server what is playing on the update interval and shows it
//! through the local activity call, like Navidrome RPC. The original's cover
//! links carry your server key, and an activity is public, so here a cover is
//! linked without the key, and only once you ask for it: the link still shows
//! your server's address. Plex gives no covers without a token, so it has none.

mod logic;

use std::cell::RefCell;

use logic::{
   EpisodeFormat,
   Media,
};
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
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
use sunbird_sdk::Event;

const APP_ID: u64 = 1_333_493_119_525_720_082;
const FAILS: u32 = 3;
const AGENT: &str = "HaloCord-MediaStatus/0.2";

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum ServerKind {
   #[choice(value = "jellyfin", label = "Jellyfin")]
   Jellyfin,
   #[choice(value = "plex", label = "Plex")]
   Plex,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum EpisodeStyle {
   #[choice(value = "natural", label = "Season 1 Episode 2")]
   Natural,
   #[choice(value = "short", label = "S01E02")]
   Short,
   #[choice(value = "minimal", label = "1x02")]
   Minimal,
}

impl EpisodeStyle {
   fn format(self) -> EpisodeFormat {
      match self {
         Self::Natural => EpisodeFormat::Natural,
         Self::Short => EpisodeFormat::Short,
         Self::Minimal => EpisodeFormat::Minimal,
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "serverType",
      title = "Media server",
      description = "What media server you are using",
      default = ServerKind::Jellyfin
   )]
   kind:           ServerKind,
   #[setting(
      key = "serverUrl",
      title = "Server address",
      description = "Your server, like http://localhost:8096",
      default = ""
   )]
   server_url:     String,
   #[setting(
      key = "apiKey",
      title = "API key or token",
      description = "Your Jellyfin API key or Plex token. It never leaves this machine except to your server",
      default = "",
      secret
   )]
   api_key:        String,
   #[setting(
      key = "episodeFormat",
      title = "Episode numbers",
      description = "How episodes are written in your status",
      default = EpisodeStyle::Natural
   )]
   episode_format: EpisodeStyle,
   #[setting(
      key = "preferSeriesName",
      title = "Series name first",
      description = "For episodes, show the series name as the activity name instead of the episode title",
      default = false
   )]
   prefer_series:  bool,
   #[setting(
      key = "showTimestamps",
      title = "Progress times",
      description = "Show elapsed and remaining time on the activity",
      default = true
   )]
   show_times:     bool,
   #[setting(
      key = "updateInterval",
      title = "Seconds between checks",
      description = "How often to ask the server what is playing (5 to 60)",
      default = 10.0
   )]
   interval:       f64,
   #[setting(
      key = "hideWhenPaused",
      title = "Hide when paused",
      description = "Take the activity down while the media is paused",
      default = true
   )]
   hide_paused:    bool,
   #[setting(
      key = "hideWhenOtherActivity",
      title = "Hide for other activities",
      description = "Hide when you have another activity, like playing a game",
      default = false
   )]
   hide_other:     bool,
   #[setting(
      key = "covers",
      title = "Show the cover",
      description = "Jellyfin only. Everyone who sees your activity can also see your server's address, and \
                     the cover shows only if your server can be reached from the internet",
      default = false
   )]
   covers:         bool,
   #[setting(
      key = "serverName",
      title = "Server name",
      description = "The name on the small picture beside the cover. Empty for Jellyfin or Plex",
      default = ""
   )]
   server_name:    String,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Poll,
   Ready,
   Sessions,
}

#[derive(Default)]
struct State {
   generation: u64,
   shown:      Option<Activity>,
   sent:       Option<String>,
   fails:      u32,
   warned:     bool,
   /// Whether any of your devices shows an activity that is not this one.
   other:      bool,
   hooks:      Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn log(text: &str) {
   write(Level::Info, &format!("media-status: {text}"));
}

fn warn_once(text: &str) {
   let first = STATE.with_borrow_mut(|state| !std::mem::replace(&mut state.warned, true));
   log(text);
   if first {
      toast(text);
   }
}

fn restart() {
   let generation = STATE.with_borrow_mut(|state| {
      state.generation += 1;
      state.warned = false;
      state.fails = 0;
      state.generation
   });
   defer(Hook::Poll.into(), generation);
}

fn current(generation: u64) -> bool {
   STATE.with_borrow(|state| state.generation == generation)
}

fn clear() {
   STATE.with_borrow_mut(|state| {
      state.shown = None;
      state.sent = None;
   });
}

fn text(entry: &Value, key: &str) -> String {
   entry.get(key).and_then(|value| value.text()).unwrap_or_default()
}

/// Whether a sessions list holds an activity besides this plugin's. Your custom status is not one.
fn other_activity(sessions: &Value) -> bool {
   sessions.items().iter().any(|session| {
      session.get("activities").is_some_and(|list| {
         list.items().iter().any(|activity| {
            let kind = activity.get("type").and_then(|kind| kind.unsigned());
            logic::is_other(kind, &text(activity, "application_id"), APP_ID)
         })
      })
   })
}

async fn get(url: String, headers: Vec<(String, String)>) -> Result<Value, String> {
   let mut headers = headers;
   headers.push(("User-Agent".to_owned(), AGENT.to_owned()));
   let reply = fetch(Request { method: Method::Get, url, headers, body: None })
      .await
      .map_err(|err| format!("{err:?}"))?;
   let body = String::from_utf8_lossy(&reply.body).into_owned();
   if !(200..300).contains(&reply.status) {
      return Err(format!("the server answered {}", reply.status));
   }
   Value::parse(&body).ok_or_else(|| "the server answered with no JSON".to_owned())
}

/// What Jellyfin says is playing, or none when nothing is.
async fn jellyfin(options: &Options, server: &str) -> Result<Option<Media>, String> {
   let json = get(
      format!("{server}/Sessions"),
      vec![("X-Emby-Token".to_owned(), options.api_key.clone())],
   )
   .await?;
   let sessions = json.items();
   let Some(session) = sessions.iter().find(|session| session.get("NowPlayingItem").is_some()) else {
      return Ok(None);
   };
   let Some(item) = session.get("NowPlayingItem") else {
      return Ok(None);
   };
   let kind = text(&item, "Type").to_ascii_lowercase();
   let runtime = item.get("RunTimeTicks").and_then(|ticks| ticks.unsigned());
   let position = session
      .get("PlayState")
      .and_then(|play| play.get("PositionTicks"))
      .and_then(|ticks| ticks.unsigned());
   let has_cover = item
      .get("ImageTags")
      .and_then(|tags| tags.get("Primary")?.text())
      .is_some_and(|tag| !tag.is_empty());
   Ok(Some(Media {
      cover:        if has_cover { logic::cover(server, &text(&item, "Id")) } else { String::new() },
      title:        text(&item, "Name"),
      is_audio:     kind == "audio",
      is_episode:   kind == "episode",
      is_paused:    session
         .get("PlayState")
         .and_then(|play| play.get("IsPaused"))
         .and_then(|paused| paused.boolean())
         .unwrap_or(false),
      series:       text(&item, "SeriesName"),
      season:       item.get("ParentIndexNumber").and_then(|n| n.unsigned()),
      episode:      item.get("IndexNumber").and_then(|n| n.unsigned()),
      year:         item.get("ProductionYear").and_then(|n| n.unsigned()),
      artist:       item
         .get("Artists")
         .and_then(|list| list.items().into_iter().next())
         .and_then(|first| first.text())
         .unwrap_or_default(),
      album_title:  text(&item, "Album"),
      duration_ms:  runtime.map(logic::ticks_ms),
      position_ms:  position.map(logic::ticks_ms),
      ..Default::default()
   }))
}

/// What Plex says is playing, or none when nothing is.
async fn plex(options: &Options, server: &str) -> Result<Option<Media>, String> {
   let json = get(
      format!("{server}/status/sessions"),
      vec![
         ("X-Plex-Token".to_owned(), options.api_key.clone()),
         ("Accept".to_owned(), "application/json".to_owned()),
      ],
   )
   .await?;
   let Some(metadata) = json
      .get("MediaContainer")
      .and_then(|box_| box_.get("Metadata"))
      .and_then(|list| list.items().into_iter().next())
   else {
      return Ok(None);
   };
   let kind = text(&metadata, "type").to_ascii_lowercase();
   let duration = metadata.get("duration").and_then(|n| n.unsigned());
   let position = metadata.get("viewOffset").and_then(|n| n.unsigned());
   let paused = metadata
      .get("Player")
      .and_then(|player| player.get("state"))
      .and_then(|state| state.text())
      .is_none_or(|state| state != "playing");
   Ok(Some(Media {
      title:       text(&metadata, "title"),
      is_audio:    kind == "track",
      is_episode:  kind == "episode",
      is_photo:    kind == "photo",
      is_paused:   paused,
      series:      text(&metadata, "grandparentTitle"),
      season:      metadata.get("parentIndex").and_then(|n| n.unsigned()),
      episode:     metadata.get("index").and_then(|n| n.unsigned()),
      year:        metadata.get("year").and_then(|n| n.unsigned()),
      artist:      {
         let original = text(&metadata, "originalTitle");
         if original.is_empty() { text(&metadata, "grandparentTitle") } else { original }
      },
      album_title: text(&metadata, "parentTitle"),
      photographer: text(&metadata, "originalTitle"),
      duration_ms: duration,
      position_ms: position,
      ..Default::default()
   }))
}

async fn show(json: String) {
   if STATE.with_borrow(|state| state.sent.as_deref() == Some(json.as_str())) {
      return;
   }
   match show_activity(APP_ID, json.clone()).await {
      Ok(activity) => STATE.with_borrow_mut(|state| {
         state.shown = Some(activity);
         state.sent = Some(json);
      }),
      Err(err) => warn_once(&format!("Media Status could not show the activity: {err}")),
   }
}

async fn tick(options: &Options) {
   let Some(server) = logic::server(&options.server_url) else {
      clear();
      warn_once("Media Status needs your server's address, like http://localhost:8096");
      return;
   };
   if options.api_key.trim().is_empty() {
      clear();
      warn_once("Media Status needs your Jellyfin API key or Plex token");
      return;
   }
   let found = match options.kind {
      ServerKind::Jellyfin => jellyfin(options, &server).await,
      ServerKind::Plex => plex(options, &server).await,
   };
   match found {
      Ok(Some(media)) if !media.title.is_empty() => {
         STATE.with_borrow_mut(|state| state.fails = 0);
         let other = options.hide_other && STATE.with_borrow(|state| state.other);
         if other || (media.is_paused && options.hide_paused) {
            clear();
         } else {
            let name = match (options.server_name.trim(), options.kind) {
               ("", ServerKind::Jellyfin) => "Jellyfin",
               ("", ServerKind::Plex) => "Plex",
               (name, _) => name,
            };
            let look = logic::Look {
               format:        options.episode_format.format(),
               prefer_series: options.prefer_series,
               show_times:    options.show_times,
               badge:         options.covers.then(|| logic::Badge { server: &server, name }),
            };
            let json = logic::activity(&media, &look, now());
            show(json).await;
         }
      },
      Ok(_) => {
         STATE.with_borrow_mut(|state| state.fails = 0);
         clear();
      },
      Err(err) => {
         let give_up = STATE.with_borrow_mut(|state| {
            state.fails += 1;
            state.fails >= FAILS
         });
         if give_up {
            clear();
            warn_once(&format!("Media Status can't reach your server: {err}"));
         } else {
            log(&err);
         }
      },
   }
}

async fn run(generation: u64) {
   while current(generation) {
      let options = Options::load();
      tick(&options).await;
      if !current(generation) {
         return;
      }
      sleep(u32::try_from(logic::poll_ms(options.interval)).unwrap_or(10_000)).await;
   }
}

struct MediaStatus;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [http, discord_write, gateway],
   enabled: false,
   warning: "Shows what your Jellyfin or Plex server is playing as your activity for everyone who can see it",
   description: "Shows what your Jellyfin or Plex server is playing as your status",
   version: "0.2.0",
   author: "HaloCord (from TestCord's MediaStatus by x2b and nnenaza)",
)]
impl Plugin for MediaStatus {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::new();
      for (hook, event) in [(Hook::Ready, Event::Ready.name()), (Hook::Sessions, "SESSIONS_REPLACE")] {
         match subscribe(hook.into(), event, Filter { channel: None, guild: None, author: None }) {
            Ok(subscription) => hooks.push(subscription),
            Err(err) => log(&format!("{event}: {}", err.name())),
         }
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      restart();
      Ok(())
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      let other = if tag == Hook::Ready {
         json.get("sessions").is_some_and(|sessions| other_activity(&sessions))
      } else {
         other_activity(&json)
      };
      STATE.with_borrow_mut(|state| state.other = other);
   }

   async fn deferred(_tag: Hook, id: u64) {
      run(id).await;
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      clear();
      restart();
   }
}
