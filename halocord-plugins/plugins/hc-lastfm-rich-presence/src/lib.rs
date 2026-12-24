//! Last.fm Rich Presence: shows the track Last.fm says you are scrobbling as a Discord activity,
//! with the cover, a link to the track and how long it has played.

mod logic;

use std::cell::RefCell;

use logic::{
   Look,
   Track,
};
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

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Display {
   #[choice(value = "app", label = "The app's name")]
   App,
   #[choice(value = "state", label = "The second line (the artist at first)")]
   State,
   #[choice(value = "details", label = "The first line (the track at first)")]
   Details,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "apiKey",
      title = "Last.fm API key",
      description = "Free from last.fm/api/account/create. Nothing is asked until you add one",
      default = "",
      secret
   )]
   api_key:      String,
   #[setting(key = "username", title = "Last.fm username", description = "Whose scrobbles to show", default = "")]
   username:     String,
   #[setting(
      key = "discordAppId",
      title = "Discord app id",
      description = "Make an app at discord.com/developers and paste its id; its name is what people see after Listening to",
      default = ""
   )]
   app_id:       String,
   #[setting(key = "details", title = "First line", description = "{track}, {artist} and {album} are filled in", default = "{track}")]
   details:      String,
   #[setting(key = "state", title = "Second line", description = "{track}, {artist} and {album} are filled in", default = "{artist}")]
   state:        String,
   #[setting(key = "coverText", title = "Cover hover text", description = "{track}, {artist} and {album} are filled in", default = "{album}")]
   cover_text:   String,
   #[setting(key = "display", title = "Name in the member list", description = "What shows after Listening to in the member list", default = Display::State)]
   display:      Display,
   #[setting(key = "showTrackLink", title = "Track button", description = "A button that opens the track on Last.fm", default = true)]
   track_link:   bool,
   #[setting(key = "trackLinkLabel", title = "Track button text", description = "Up to 32 characters", default = "Listen on Last.fm")]
   track_label:  String,
   #[setting(key = "showProfileLink", title = "Profile button", description = "A button that opens your Last.fm profile", default = false)]
   profile_link: bool,
   #[setting(key = "profileLinkLabel", title = "Profile button text", description = "Up to 32 characters", default = "Last.fm profile")]
   profile_label: String,
   #[setting(key = "useListeningStatus", title = "Show as Listening to", description = "Off shows it as Playing instead", default = true)]
   listening:    bool,
   #[setting(key = "showLogo", title = "Last.fm badge", description = "A small Last.fm logo on the cover", default = true)]
   logo:         bool,
   #[setting(key = "useLogoForMissingArt", title = "Logo when there is no cover", description = "Show the Last.fm logo when a track has no cover", default = true)]
   logo_fallback: bool,
   #[setting(key = "timestamps", title = "Time played", description = "Show how long the track has been playing", default = true)]
   timestamps:   bool,
   #[setting(key = "refreshInterval", title = "Seconds between checks", description = "How often to ask Last.fm, from 5 up", default = 15.0)]
   refresh:      f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Poll,
}

/// Checks in a row that may fail before the activity is taken down.
const FAILS: u32 = 3;
const AGENT: &str = "HaloCord-LastFMRichPresence/0.1";

#[derive(Default)]
struct State {
   generation: u64,
   shown:      Option<Activity>,
   sent:       Option<String>,
   /// The track's key and when it was first seen, in ms.
   started:    Option<(String, u64)>,
   fails:      u32,
   warned:     bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn log(text: &str) {
   write(Level::Info, &format!("hc-lastfm-rich-presence: {text}"));
}

/// Tells the user once per settings change, so a bad key does not toast every few seconds.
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
      state.started = None;
   });
}

fn text(value: Option<Value>, key: &str) -> String {
   value.and_then(|value| value.get(key)).and_then(|value| value.text()).unwrap_or_default()
}

/// What Last.fm says is scrobbling now, `Ok(None)` when nothing.
async fn playing(options: &Options) -> Result<Option<Track>, String> {
   let response = fetch(Request {
      method: Method::Get,
      url: logic::recent_url(&options.username, &options.api_key),
      headers: vec![("User-Agent".to_owned(), AGENT.to_owned())],
      body: None,
   })
   .await
   .map_err(|err| format!("{err:?}"))?;
   let body = String::from_utf8_lossy(&response.body).into_owned();
   let json = Value::parse(&body).ok_or_else(|| format!("Last.fm answered {} with no JSON", response.status))?;
   if json.get("error").is_some() {
      let message = text(Some(json), "message");
      return Err(if message.is_empty() { format!("Last.fm said no ({})", response.status) } else { format!("Last.fm said: {message}") });
   }
   let Some(first) = json.get("recenttracks").and_then(|recent| recent.get("track")).and_then(|tracks| tracks.items().into_iter().next()) else {
      return Ok(None);
   };
   if text(first.get("@attr"), "nowplaying") != "true" {
      return Ok(None);
   }
   let images = first.get("image").map(|list| list.items()).unwrap_or_default();
   let image = ["extralarge", "large", "medium"].iter().find_map(|size| {
      images
         .iter()
         .find(|image| image.get("size").and_then(|value| value.text()).as_deref() == Some(*size))
         .and_then(|image| image.get("#text"))
         .and_then(|url| url.text())
         .and_then(|url| logic::usable_image(&url))
   });
   Ok(Some(Track {
      name: first.get("name").and_then(|value| value.text()).unwrap_or_default(),
      artist: text(first.get("artist"), "#text"),
      album: text(first.get("album"), "#text"),
      url: first.get("url").and_then(|value| value.text()).unwrap_or_default(),
      image,
   }))
}

fn look(options: &Options, track: &Track) -> Look {
   let start = options.timestamps.then(|| {
      let key = track.key();
      STATE.with_borrow_mut(|state| match &state.started {
         Some((seen, start)) if *seen == key => *start,
         _ => {
            let start = now();
            state.started = Some((key, start));
            start
         },
      })
   });
   let mut buttons = Vec::new();
   if options.track_link {
      buttons.push((options.track_label.clone(), track.url.clone()));
   }
   if options.profile_link {
      buttons.push((options.profile_label.clone(), logic::profile_url(&options.username)));
   }
   let large = track.image.clone().or_else(|| options.logo_fallback.then(|| logic::LOGO.to_owned()));
   let badge = options.logo && track.image.is_some();
   Look {
      kind: if options.listening { 2 } else { 0 },
      details: logic::clip(&logic::fill(&options.details, track)),
      state: logic::clip(&logic::fill(&options.state, track)),
      large_text: large.as_ref().and_then(|_| logic::clip(&logic::fill(&options.cover_text, track))),
      large,
      small: badge.then(|| logic::LOGO.to_owned()),
      small_text: badge.then(|| "Last.fm".to_owned()),
      start,
      buttons,
      display: match options.display {
         Display::App => 0,
         Display::State => 1,
         Display::Details => 2,
      },
   }
}

async fn show(client: u64, json: String) {
   if STATE.with_borrow(|state| state.sent.as_deref() == Some(json.as_str())) {
      return;
   }
   match show_activity(client, json.clone()).await {
      Ok(activity) => STATE.with_borrow_mut(|state| {
         // The old handle goes only after the new activity is up, so it never flickers off.
         state.shown = Some(activity);
         state.sent = Some(json);
      }),
      Err(err) => warn_once(&format!("Last.fm Rich Presence could not show the activity: {err}")),
   }
}

async fn tick(options: &Options) {
   if options.username.trim().is_empty() || options.api_key.trim().is_empty() {
      clear();
      warn_once("Last.fm Rich Presence needs your Last.fm username and API key");
      return;
   }
   if !logic::looks_like_key(&options.api_key) {
      clear();
      warn_once("That Last.fm API key doesn't look right; it is 32 letters and numbers");
      return;
   }
   let Ok(client) = options.app_id.trim().parse::<u64>() else {
      clear();
      warn_once("Last.fm Rich Presence needs a Discord app id, a number from discord.com/developers");
      return;
   };
   match playing(options).await {
      Ok(Some(track)) if !track.name.is_empty() => {
         STATE.with_borrow_mut(|state| state.fails = 0);
         show(client, logic::activity(&look(options, &track))).await;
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
            warn_once(&format!("Last.fm Rich Presence can't reach Last.fm: {err}"));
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
      sleep(logic::poll_ms(options.refresh)).await;
   }
}

struct LastFmRichPresence;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [http, discord_write],
   enabled: false,
   warning: "Shows the track you scrobble on Last.fm as your activity for everyone who can see it",
   description: "Shows the track you are scrobbling on Last.fm as a Listening to activity",
   version: "0.1.0",
   author: "HaloCord (from TestCord's LastFMRichPresence by Sharp)",
)]
impl Plugin for LastFmRichPresence {
   async fn init() -> Result<(), String> {
      restart();
      Ok(())
   }

   async fn deferred(_tag: Hook, id: u64) {
      run(id).await;
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      clear();
      restart();
   }
}
