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
   settings::{
      Kind,
      Select,
      Spec,
      SwitchSpec,
      define,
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
   #[setting(key = "pollSeconds", title = "Seconds between checks", description = "How often to ask Navidrome what is playing", default = 1.0)]
   poll_second: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Poll,
}

/// The most album covers remembered; past it the list starts again.
const COVERS_CAP: usize = 300;
const CONNECT: &str = "connect";
/// How long to wait after a failed check.
const RETRY_MS: u32 = 5_000;
const AGENT: &str = "HaloCord-NavidromeRPC/0.3";

#[derive(Default)]
struct State {
   generation: u64,
   calls:      u64,
   shown:      Option<Activity>,
   sent:       Option<String>,
   /// The track id and when it started, in ms.
   started:    Option<(String, u64)>,
   covers:     HashMap<String, Option<String>>,
   /// The last problem told, so the same one does not toast on every check.
   warned:     Option<String>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn log(text: &str) {
   write(Level::Info, &format!("hc-navidrome-rpc: {text}"));
}

/// Tells the user about a problem, once until it changes or goes away.
fn warn_once(text: &str) {
   let fresh = STATE.with_borrow_mut(|state| {
      let fresh = state.warned.as_deref() != Some(text);
      state.warned = Some(text.to_owned());
      fresh
   });
   if fresh {
      log(text);
      toast(text);
   }
}

fn restart() {
   let generation = STATE.with_borrow_mut(|state| {
      state.generation += 1;
      state.warned = None;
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

/// The server and app id to use, or what is missing.
fn sign_in(options: &Options) -> Result<(String, u64), &'static str> {
   if options.server_url.trim().is_empty()
      || options.username.trim().is_empty()
      || options.password.is_empty()
   {
      return Err("Fill in the server, username and password first");
   }
   let server = logic::server(&options.server_url)
      .ok_or("The server address has to start with http:// or https://")?;
   let client =
      options.client_id.trim().parse().map_err(|_| "The Discord app id should be a number")?;
   Ok((server, client))
}

/// One check. Says whether it worked.
async fn tick(generation: u64, options: &Options, server: &str, client: u64) -> bool {
   match playing(options, server).await {
      Ok(track) => {
         let track = track.filter(|track| !track.title.is_empty());
         let image = match &track {
            Some(track) if options.artwork => cover(track).await,
            _ => None,
         };
         if !current(generation) {
            return true;
         }
         STATE.with_borrow_mut(|state| state.warned = None);
         match track {
            Some(track) => show(client, logic::activity(&look(options, &track, image))).await,
            None => clear(),
         }
         true
      },
      Err(err) => {
         if current(generation) {
            clear();
            warn_once(&format!("NavidromeRPC: {err}"));
         }
         false
      },
   }
}

async fn run(generation: u64) {
   let options = Options::load();
   let Ok((server, client)) = sign_in(&options) else {
      warn_once("NavidromeRPC needs a server, username and password first");
      return;
   };
   while current(generation) {
      let worked = tick(generation, &options, &server, client).await;
      sleep(if worked { logic::poll_ms(options.poll_second) } else { RETRY_MS }).await;
   }
}

/// The Connect button: tries the sign-in and says how it went.
async fn connect() {
   let options = Options::load();
   let (server, _) = match sign_in(&options) {
      Ok(ready) => ready,
      Err(missing) => {
         toast(missing);
         return;
      },
   };
   match playing(&options, &server).await {
      Ok(_) => {
         restart();
         toast("Connected to Navidrome");
      },
      Err(err) => toast(&format!("Could not reach Navidrome: {err}")),
   }
}

fn spec(key: &str, title: &str, description: &str, kind: Kind) -> Spec {
   Spec {
      key: key.to_owned(),
      title: title.to_owned(),
      description: Some(description.to_owned()),
      kind,
   }
}

fn line(key: &str, title: &str, description: &str, default: &str) -> Spec {
   spec(key, title, description, Kind::Text(default.to_owned()))
}

fn switch(key: &str, title: &str, description: &str, default: bool) -> Spec {
   spec(key, title, description, Kind::Switch(SwitchSpec {
      default,
      holds: None,
   }))
}

/// The settings page. The derived one has no buttons, so it is put up by hand.
fn define_page() {
   const FILLED: &str = "%TRACK%, %ARTIST%, %ARTISTS% and %ALBUM% are filled in";
   define(&[
      line("serverUrl", "Navidrome address", "Your server, like http://localhost:4533", ""),
      line("username", "Username", "Your Navidrome username. Only your own playing shows", ""),
      spec(
         "password",
         "Password",
         "Your Navidrome password. Only a one-time token made from it is sent",
         Kind::Secret(String::new()),
      ),
      spec(
         CONNECT,
         "Connect",
         "Tries your sign-in and says whether Navidrome answered",
         Kind::Button(None),
      ),
      line(
         "clientId",
         "Discord app id",
         "The Discord app the activity shows under; used for the cover and the name when the name \
          is empty",
         "1396969056136986775",
      ),
      line(
         "name",
         "Activity name",
         &format!("What shows after Listening to. {FILLED}"),
         "Navidrome",
      ),
      line("details", "First line", FILLED, "%TRACK%"),
      line("state", "Second line", FILLED, "%ARTISTS%"),
      line(
         "coverText",
         "Cover hover text",
         &format!("Shown when someone points at the cover. {FILLED}"),
         "%ALBUM%",
      ),
      spec(
         "display",
         "Name in the member list",
         "What shows after Listening to in the member list",
         Kind::Select(Select {
            options: Display::choices(),
            default: Display::State.as_str().to_owned(),
         }),
      ),
      switch("artwork", "Album covers", "Look the cover up on Apple's public music search", true),
      switch(
         "timestamps",
         "Progress bar",
         "Show how far into the song you are. Navidrome only gives whole minutes, so it can be up \
          to a minute out",
         false,
      ),
      spec(
         "pollSeconds",
         "Seconds between checks",
         "How often to ask Navidrome what is playing",
         Kind::Number(1.0),
      ),
   ]);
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
   version: "0.3.0",
   author: "HaloCord (from TestCord's NavidromeRPC)",
)]
impl Plugin for NavidromeRpc {
   async fn init() -> Result<(), String> {
      define_page();
      restart();
      Ok(())
   }

   async fn deferred(_tag: Hook, id: u64) {
      run(id).await;
   }

   async fn setting_pressed(key: String) {
      if key == CONNECT {
         connect().await;
      }
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      clear();
      restart();
   }
}
