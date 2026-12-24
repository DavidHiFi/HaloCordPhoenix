//! Navidrome RPC: shows the song your Navidrome server is playing for you as a "Listening to"
//! activity. Signs in with a Subsonic token, so the password never leaves this machine, and never
//! puts the server's address in the activity; covers come from Apple's public search.

mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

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
   #[choice(value = "details", label = "The first line (the song at first)")]
   Details,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "serverUrl", title = "Navidrome address", description = "Your server, like http://localhost:4533", default = "")]
   server_url:  String,
   #[setting(key = "username", title = "Username", description = "Your Navidrome username. Only your own playing shows", default = "")]
   username:    String,
   #[setting(
      key = "password",
      title = "Password",
      description = "Your Navidrome password. Only a one-time token made from it is sent",
      default = "",
      secret
   )]
   password:    String,
   #[setting(
      key = "clientId",
      title = "Discord app id",
      description = "The Discord app the activity shows under; used for the cover and the name when the name is empty",
      default = "1396969056136986775"
   )]
   client_id:   String,
   #[setting(
      key = "name",
      title = "Activity name",
      description = "What shows after Listening to. %TRACK%, %ARTIST%, %ARTISTS% and %ALBUM% are filled in",
      default = "Navidrome"
   )]
   name:        String,
   #[setting(key = "details", title = "First line", description = "%TRACK%, %ARTIST%, %ARTISTS% and %ALBUM% are filled in", default = "%TRACK%")]
   details:     String,
   #[setting(key = "state", title = "Second line", description = "%TRACK%, %ARTIST%, %ARTISTS% and %ALBUM% are filled in", default = "%ARTISTS%")]
   state:       String,
   #[setting(
      key = "coverText",
      title = "Cover hover text",
      description = "Shown when someone points at the cover. %TRACK%, %ARTIST%, %ARTISTS% and %ALBUM% are filled in",
      default = "%ALBUM%"
   )]
   cover_text:  String,
   #[setting(key = "display", title = "Name in the member list", description = "What shows after Listening to in the member list", default = Display::State)]
   display:     Display,
   #[setting(key = "artwork", title = "Album covers", description = "Look the cover up on Apple's public music search", default = true)]
   artwork:     bool,
   #[setting(
      key = "timestamps",
      title = "Progress bar",
      description = "Show how far into the song you are. Navidrome only gives whole minutes, so it can be up to a minute out",
      default = false
   )]
   timestamps:  bool,
   #[setting(key = "pollSeconds", title = "Seconds between checks", description = "How often to ask Navidrome what is playing", default = 5.0)]
   poll_second: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Poll,
}

/// The most album covers remembered; past it the list starts again.
const COVERS_CAP: usize = 300;
/// Checks in a row that may fail before the activity is taken down.
const FAILS: u32 = 3;
const AGENT: &str = "HaloCord-NavidromeRPC/0.1";

#[derive(Default)]
struct State {
   generation: u64,
   calls:      u64,
   shown:      Option<Activity>,
   sent:       Option<String>,
   /// The track id and when it started, in ms.
   started:    Option<(String, u64)>,
   covers:     HashMap<String, Option<String>>,
   fails:      u32,
   warned:     bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn log(text: &str) {
   write(Level::Info, &format!("hc-navidrome-rpc: {text}"));
}

/// Tells the user once per settings change, so a wrong password does not toast every few seconds.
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

async fn get(url: String) -> Result<(u16, Value), String> {
   let response = fetch(Request {
      method: Method::Get,
      url: url.clone(),
      headers: vec![("User-Agent".to_owned(), AGENT.to_owned())],
      body: None,
   })
   .await
   .map_err(|err| logic::without_address(&format!("{err:?}"), &url))?;
   let text = String::from_utf8_lossy(&response.body).into_owned();
   let json = Value::parse(&text).ok_or_else(|| format!("the server answered {} with no JSON", response.status))?;
   Ok((response.status, json))
}

fn text(entry: &Value, key: &str) -> String {
   entry.get(key).and_then(|value| value.text()).unwrap_or_default()
}

fn track(entry: &Value) -> Track {
   let mut artists: Vec<String> = entry
      .get("artists")
      .map(|list| list.items().iter().filter_map(|artist| artist.get("name").and_then(|name| name.text())).collect())
      .unwrap_or_default();
   if artists.is_empty() {
      let artist = text(entry, "artist");
      if !artist.is_empty() {
         artists.push(artist);
      }
   }
   Track {
      id: text(entry, "id"),
      title: text(entry, "title"),
      artists,
      album: text(entry, "album"),
      album_artist: text(entry, "albumArtist"),
      duration: entry.get("duration").and_then(|value| value.unsigned()).unwrap_or(0),
      minutes_ago: entry.get("minutesAgo").and_then(|value| value.unsigned()).unwrap_or(0),
   }
}

/// What the server is playing for `options.username`, `Ok(None)` when nothing.
async fn playing(options: &Options, server: &str) -> Result<Option<Track>, String> {
   let salt = STATE.with_borrow_mut(|state| {
      state.calls += 1;
      logic::salt(now(), state.calls)
   });
   let url = logic::api_url(server, "getNowPlaying", options.username.trim(), &options.password, &salt);
   let (status, json) = get(url).await?;
   let reply = json.get("subsonic-response").ok_or_else(|| format!("the server answered {status} but not as Navidrome"))?;
   if text(&reply, "status") != "ok" {
      let message = reply.get("error").map(|error| text(&error, "message")).unwrap_or_default();
      return Err(if message.is_empty() { format!("Navidrome said no ({status})") } else { format!("Navidrome said: {message}") });
   }
   let user = options.username.trim();
   let entries = reply.get("nowPlaying").and_then(|now| now.get("entry")).map(|entry| entry.items()).unwrap_or_default();
   Ok(entries
      .iter()
      .filter(|entry| text(entry, "username").eq_ignore_ascii_case(user))
      .min_by_key(|entry| entry.get("minutesAgo").and_then(|value| value.unsigned()).unwrap_or(u64::MAX))
      .map(track))
}

async fn cover(track: &Track) -> Option<String> {
   let key = format!("{}\u{1}{}", track.artist(), track.album).to_lowercase();
   if let Some(found) = STATE.with_borrow(|state| state.covers.get(&key).cloned()) {
      return found;
   }
   let found = match get(logic::artwork_search(track.artist(), &track.album)).await {
      Ok((200, json)) => json
         .get("results")
         .and_then(|results| results.items().into_iter().next())
         .and_then(|first| first.get("artworkUrl100"))
         .and_then(|url| url.text())
         .map(|url| logic::bigger_artwork(&url)),
      Ok((status, _)) => {
         log(&format!("cover search said {status}"));
         return None;
      },
      Err(err) => {
         log(&format!("cover search failed: {err}"));
         return None;
      },
   };
   STATE.with_borrow_mut(|state| {
      if state.covers.len() >= COVERS_CAP {
         state.covers.clear();
      }
      state.covers.insert(key, found.clone());
   });
   found
}

fn look(options: &Options, track: &Track, image: Option<String>) -> Look {
   let times = options.timestamps.then(|| {
      let start = STATE.with_borrow_mut(|state| match &state.started {
         Some((id, start)) if *id == track.id => *start,
         _ => {
            let start = now().saturating_sub(track.minutes_ago * 60_000);
            state.started = Some((track.id.clone(), start));
            start
         },
      });
      (start, start + track.duration.max(1) * 1000)
   });
   Look {
      name: logic::clip(&logic::fill(&options.name, track)),
      details: logic::clip(&logic::fill(&options.details, track)),
      state: logic::clip(&logic::fill(&options.state, track)),
      large_text: logic::clip(&logic::fill(&options.cover_text, track)),
      image,
      times: times.filter(|_| track.duration > 0),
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
      Err(err) => warn_once(&format!("Navidrome RPC could not show the activity: {err}")),
   }
}

async fn tick(options: &Options) {
   let Some(server) = logic::server(&options.server_url) else {
      clear();
      warn_once("Navidrome RPC needs your server's address, like http://localhost:4533");
      return;
   };
   if options.username.trim().is_empty() || options.password.is_empty() {
      clear();
      warn_once("Navidrome RPC needs your Navidrome username and password");
      return;
   }
   let Ok(client) = options.client_id.trim().parse::<u64>() else {
      clear();
      warn_once("Navidrome RPC's Discord app id should be a number");
      return;
   };
   match playing(options, &server).await {
      Ok(Some(track)) if !track.title.is_empty() => {
         STATE.with_borrow_mut(|state| state.fails = 0);
         let image = if options.artwork { cover(&track).await } else { None };
         show(client, logic::activity(&look(options, &track, image))).await;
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
            warn_once(&format!("Navidrome RPC can't reach your server: {err}"));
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
      sleep(logic::poll_ms(options.poll_second)).await;
   }
}

struct NavidromeRpc;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [http, discord_write],
   enabled: false,
   warning: "Shows the song you play on Navidrome as your activity for everyone who can see it",
   description: "Shows the song your Navidrome server is playing as a Listening to activity",
   version: "0.2.0",
   author: "HaloCord (from TestCord's NavidromeRPC)",
)]
impl Plugin for NavidromeRpc {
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
