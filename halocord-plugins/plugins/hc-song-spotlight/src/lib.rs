mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      VecDeque,
   },
   rc::Rc,
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use hcs_logic::{
   audio,
   json,
};
use logic::{
   LIST_LIMIT,
   PARSER_LABELS,
   Plan,
   SONG_LIMIT,
   Song,
};
use sunbird::plugin::{
   discord_write::authorize,
   host::{
      current_user,
      defer,
      now,
      sleep,
   },
   http::{
      Method,
      Request,
      Response,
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
   settings::{
      self,
      Kind as SettingKind,
      Spec,
      SwitchSpec,
   },
   storage,
   types::Place,
   ui::{
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Dialog,
      DialogSize,
      Image,
      Input,
      InputStyle,
      Mounted,
      Node,
      ProfileTab,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_profile_tab,
      choose,
      copy,
      open_dialog,
      open_url,
      play_sound,
      toast,
   },
};

const API: &str = "https://dc.songspotlight.nexpid.xyz/";
const AUTH: &str = "songspotlight-auth";
const CLIENT_ID: u64 = 1_157_745_434_140_344_321;
const USER_AGENT: &str = "SongSpotlight/2.2.0";
const SOUNDCLOUD_CLIENT: &str = "nIjtjiYnjkOhMyh5xrbqEW12DxeJVnic";
const SOUNDCLOUD_VERSION: &str = "1782997503";
const TIDAL_TOKEN: &str = "vNVdglQOjFJJGG2U";
const SIGNED_OUT: &str = "You have been signed out from Song Spotlight. Please sign in again.";

const MANAGER_KEY: &str = "manager";
const COLLAPSE: &str = "collapseSongList";
const LIMIT: &str = "profileSongsLimit";
const VOLUME: &str = "previewVolume";
/// How loud a preview plays at a volume of 100, the original's own level.
const LOUDEST: f64 = 0.35;

const USERS_MAX: usize = 500;
const RENDERS_MAX: usize = 200;
const PARSES_MAX: usize = 200;
const TOKENS_MAX: usize = 50;
const TARGETS_MAX: usize = 5000;
const RENDER_MS: u64 = 60 * 60 * 1000;
const THUMBNAIL: u32 = 48;

const START: u32 = 0;
const PLAYED: u32 = 1;
const TAB: u32 = 1;
const LIST_DIALOG: u32 = 2;
const MANAGER: u32 = 3;
const MORE: u32 = 4;
const EDIT: u32 = 5;
const COPY_JSON: u32 = 6;
const OPEN_ALL: u32 = 7;
const SIGN_IN: u32 = 10;
const SIGN_OUT: u32 = 11;
const DELETE: u32 = 12;
const SAVE: u32 = 13;
const EXPORT: u32 = 14;
const IMPORT: u32 = 15;
const ADD: u32 = 16;
const LINK_INPUT: u32 = 17;
const IMPORT_INPUT: u32 = 18;
const UP: u32 = 100;
const DOWN: u32 = 200;
const REMOVE: u32 = 300;
const COPY_LINK: u32 = 400;
const TARGET: u32 = 10_000;

#[derive(Clone)]
struct Tokens {
   access:  String,
   refresh: String,
}

#[derive(Clone, Default)]
struct UserData {
   at:    Option<String>,
   songs: Vec<Song>,
}

/// Where a preview plays from. SoundCloud and Tidal hand out short-lived
/// links, so those resolve when pressed.
#[derive(Clone)]
enum Source {
   Url(String),
   SoundCloud(String),
   Tidal(String),
}

impl Source {
   fn key(&self) -> &str {
      match self {
         Self::Url(key) | Self::SoundCloud(key) | Self::Tidal(key) => key,
      }
   }
}

#[derive(Clone)]
struct Audio {
   duration: u64,
   source:   Source,
}

#[derive(Clone)]
struct Track {
   label:    String,
   sublabel: String,
   link:     Option<String>,
   explicit: bool,
   audio:    Option<Audio>,
}

struct Render {
   head:      Track,
   thumbnail: Option<String>,
   /// `None` for a single track, the first tracks for a list.
   list:      Option<Vec<Track>>,
}

type Rendered = Option<Rc<Render>>;

#[derive(Clone)]
enum Target {
   Open(String),
   Preview {
      source: Source,
      button: Rc<Node>,
      /// The song card it is in, whose next preview follows this one.
      group:  u32,
   },
   More {
      link:  Option<String>,
      /// `None` for a track inside a list, which is looked up by its link.
      song:  Option<Song>,
      owned: bool,
   },
}

/// The preview that is loading or playing.
struct Playing {
   key:     String,
   tag:     u32,
   turn:    u64,
   started: bool,
}

struct Profile {
   user:     u64,
   root:     Node,
   body:     Option<Node>,
   _shown:   Option<Mounted>,
   songs:    Vec<Song>,
   renders:  Vec<Rendered>,
   loaded:   bool,
   expanded: bool,
}

struct Manager {
   root:    Node,
   body:    Option<Node>,
   _dialog: Mounted,
   songs:   Vec<Song>,
   link:    String,
   import:  String,
   loaded:  bool,
   busy:    bool,
}

#[derive(Default)]
struct State {
   tokens:  HashMap<String, Tokens>,
   me:      Option<(u64, UserData)>,
   users:   VecDeque<(u64, UserData)>,
   renders: VecDeque<(String, u64, Rendered)>,
   parsed:  VecDeque<(String, Option<Song>)>,
   valid:   VecDeque<String>,
   apple:   Option<String>,
   tab:     Option<ProfileTab>,
   profile: Option<Profile>,
   list:    Option<Mounted>,
   manager: Option<Manager>,
   targets: HashMap<u32, Target>,
   turn:    u64,
   playing: Option<Playing>,
   plays:   u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

// ---- settings
// ---------------------------------------------------------------------------------

fn define() {
   settings::define(&[
      Spec {
         key:         MANAGER_KEY.to_owned(),
         title:       "Song Spotlight".to_owned(),
         description: Some("Sign in, then pick the songs shown on your profile".to_owned()),
         kind:        SettingKind::Button(None),
      },
      Spec {
         key:         COLLAPSE.to_owned(),
         title:       "Collapse song list".to_owned(),
         description: Some(
            "Collapses the song list on user profiles to a button which opens a separate menu"
               .to_owned(),
         ),
         kind:        SettingKind::Switch(SwitchSpec {
            default: false,
            holds:   None,
         }),
      },
      Spec {
         key:         LIMIT.to_owned(),
         title:       "Profile songs limit".to_owned(),
         description: Some(
            "How many songs are shown when initially clicking on a user, from 1 to 6".to_owned(),
         ),
         kind:        SettingKind::Number(SONG_LIMIT as f64),
      },
      Spec {
         key:         VOLUME.to_owned(),
         title:       "Preview volume".to_owned(),
         description: Some("Volume of song previews when played, from 0 to 100".to_owned()),
         kind:        SettingKind::Number(100.0),
      },
   ]);
}

fn collapsed() -> bool {
   matches!(settings::get(COLLAPSE), settings::Value::Switch(true))
}

fn limit() -> f64 {
   match settings::get(LIMIT) {
      settings::Value::Number(number) => number,
      _ => SONG_LIMIT as f64,
   }
}

fn preview_volume() -> f64 {
   match settings::get(VOLUME) {
      settings::Value::Number(number) => number.clamp(0.0, 100.0),
      _ => 100.0,
   }
}

// ---- requests
// ---------------------------------------------------------------------------------

async fn request(
   method: Method,
   url: String,
   mut headers: Vec<(String, String)>,
   body: Option<Vec<u8>>,
) -> Option<Response> {
   headers.push(("accept".to_owned(), "*/*".to_owned()));
   headers.push(("user-agent".to_owned(), USER_AGENT.to_owned()));
   match fetch(Request {
      method,
      url,
      headers,
      body,
   })
   .await
   {
      Ok(response) => Some(response),
      Err(err) => {
         write(Level::Warn, &format!("request failed: {err:?}"));
         None
      },
   }
}

async fn get(url: String, headers: Vec<(String, String)>) -> Option<Response> {
   request(Method::Get, url, headers, None).await
}

fn ok(response: &Response) -> bool {
   (200..=299).contains(&response.status)
}

fn header(response: &Response, name: &str) -> Option<String> {
   response
      .headers
      .iter()
      .find(|(key, _)| key.eq_ignore_ascii_case(name))
      .map(|(_, value)| value.clone())
}

fn body_text(response: &Response) -> String {
   String::from_utf8_lossy(&response.body).into_owned()
}

fn body_json(response: &Response) -> Option<Value> {
   Value::parse(&body_text(response))
}

async fn get_json(url: String, headers: Vec<(String, String)>) -> Option<Value> {
   get(url, headers)
      .await
      .and_then(|response| body_json(&response))
}

async fn get_text(url: String) -> Option<String> {
   get(url, Vec::new())
      .await
      .map(|response| body_text(&response))
}

// ---- JSON
// -------------------------------------------------------------------------------------

fn at(value: &Value, keys: &[&str]) -> Option<Value> {
   let (first, rest) = keys.split_first()?;
   let mut current = value.get(first)?;
   for key in rest {
      current = current.get(key)?;
   }
   Some(current)
}

fn text_at(value: &Value, keys: &[&str]) -> Option<String> {
   at(value, keys)?.text()
}

/// `text_at` that skips empty text, as JavaScript's `||`.
fn filled(value: &Value, keys: &[&str]) -> Option<String> {
   text_at(value, keys).filter(|text| !text.is_empty())
}

fn truthy(value: &Value, keys: &[&str]) -> bool {
   at(value, keys).is_some_and(|value| {
      match value.kind() {
         Kind::Boolean => value.boolean() == Some(true),
         Kind::Number => value.number().is_some_and(|number| number != 0.0),
         Kind::Text => value.text().is_some_and(|text| !text.is_empty()),
         Kind::Array | Kind::Object => true,
         Kind::Null => false,
      }
   })
}

fn number_at(value: &Value, keys: &[&str]) -> Option<f64> {
   at(value, keys)?.number().filter(|number| *number > 0.0)
}

/// An id that may arrive as a number or a string.
fn id_at(value: &Value, key: &str) -> Option<String> {
   let value = value.get(key)?;
   value
      .text()
      .or_else(|| value.unsigned().map(|id| id.to_string()))
}

fn items_at(value: &Value, keys: &[&str]) -> Option<Vec<Value>> {
   let value = at(value, keys)?;
   (value.kind() == Kind::Array).then(|| value.items())
}

fn names(value: &Value, key: &str) -> Option<String> {
   let names: Vec<String> = items_at(value, &[key])?
      .iter()
      .filter_map(|artist| text_at(artist, &["name"]))
      .collect();
   Some(names.join(", "))
}

fn song_json(song: &Song) -> String {
   json::object([
      ("service", json::string(&song.service)),
      ("type", json::string(&song.kind)),
      ("id", json::string(&song.id)),
   ])
}

fn songs_json(songs: &[Song]) -> String {
   json::array(songs.iter().map(song_json))
}

/// The songs in `text`, or `None` when any entry is not a song.
fn parse_songs(text: &str) -> Option<Vec<Song>> {
   let value = Value::parse(text)?;
   if value.kind() != Kind::Array {
      return None;
   }
   value
      .items()
      .iter()
      .map(|item| {
         let song = Song::new(
            &text_at(item, &["service"])?,
            &text_at(item, &["type"])?,
            &text_at(item, &["id"])?,
         );
         song.supported().then_some(song)
      })
      .collect()
}

// ---- sign-in
// ----------------------------------------------------------------------------------

fn load_tokens() -> HashMap<String, Tokens> {
   let Some(value) = storage::get(AUTH).and_then(|raw| Value::parse(&raw)) else {
      return HashMap::new();
   };
   let Some(tokens) = value.get("tokens") else {
      return HashMap::new();
   };
   tokens
      .entries()
      .into_iter()
      .filter_map(|(user, token)| {
         Some((user, Tokens {
            access:  text_at(&token, &["access"])?,
            refresh: text_at(&token, &["refresh"])?,
         }))
      })
      .take(TOKENS_MAX)
      .collect()
}

fn store_tokens(tokens: &HashMap<String, Tokens>) {
   let tokens = json::object(tokens.iter().map(|(user, token)| {
      (
         user.as_str(),
         json::object([
            ("access", json::string(&token.access)),
            ("refresh", json::string(&token.refresh)),
         ]),
      )
   }));
   if let Err(err) = storage::set(AUTH, &json::object([("tokens", tokens)])) {
      toast(&format!(
         "Could not save the Song Spotlight sign-in ({})",
         err.name()
      ));
   }
}

fn my_tokens() -> Option<Tokens> {
   let me = current_user()?.to_string();
   STATE.with_borrow(|state| state.tokens.get(&me).cloned())
}

fn signed_in() -> bool {
   my_tokens().is_some()
}

fn set_tokens(tokens: Tokens) {
   let Some(me) = current_user() else {
      return;
   };
   STATE.with_borrow_mut(|state| {
      let me = me.to_string();
      if state.tokens.len() >= TOKENS_MAX && !state.tokens.contains_key(&me) {
         state.tokens.clear();
      }
      state.tokens.insert(me, tokens);
      store_tokens(&state.tokens);
   });
}

/// Signs every account out, as the original's `deleteTokens`.
fn delete_tokens() {
   STATE.with_borrow_mut(|state| {
      state.tokens.clear();
      state.me = None;
      store_tokens(&state.tokens);
   });
}

async fn refresh(tokens: Tokens) -> bool {
   let reply = request(
      Method::Post,
      format!("{API}api/auth/refresh"),
      vec![("X-Refresh-Token".to_owned(), tokens.refresh.clone())],
      Some(tokens.access.into_bytes()),
   )
   .await;
   match reply {
      Some(response) if ok(&response) => {
         let access = body_text(&response);
         if access.is_empty() {
            return false;
         }
         set_tokens(Tokens {
            access,
            refresh: tokens.refresh,
         });
         true
      },
      _ => false,
   }
}

/// A Song Spotlight API call with the sign-in attached, refreshed once on
/// 401. `None` after a toast saying what went wrong.
async fn auth_fetch(
   path: &str,
   method: Method,
   headers: Vec<(String, String)>,
   body: Option<Vec<u8>>,
) -> Option<Response> {
   let url = if path.starts_with("https://") {
      path.to_owned()
   } else {
      format!("{API}{path}")
   };
   // The sign-in redirect carries a code, so toasts name only the path.
   let shown = path
      .split('?')
      .next()
      .unwrap_or(path)
      .trim_start_matches(API);
   let mut retried = false;
   loop {
      let tokens = my_tokens();
      let mut all = headers.clone();
      if let Some(tokens) = &tokens {
         all.push(("Authorization".to_owned(), tokens.access.clone()));
      }
      let Some(response) = request(method, url.clone(), all, body.clone()).await else {
         toast(&format!("Song Spotlight fetch error at {shown}"));
         return None;
      };
      if ok(&response) || response.status == 304 {
         return Some(response);
      }
      if response.status == 401
         && !retried
         && let Some(tokens) = tokens
      {
         retried = true;
         if refresh(tokens).await {
            continue;
         }
         delete_tokens();
         redraw_all();
         toast(SIGNED_OUT);
         return None;
      }
      let text = body_text(&response);
      if (400..=599).contains(&response.status) && !text.contains("<body>") {
         toast(&format!("Song Spotlight: {text}"));
      } else {
         toast(&format!("Song Spotlight fetch error at {shown}"));
      }
      return None;
   }
}

async fn sign_in() -> Result<(), String> {
   let location = authorize(CLIENT_ID, format!("{API}api/auth/authorize"), vec![
      "applications.commands".to_owned(),
      "identify".to_owned(),
   ])
   .await
   .map_err(|err| {
      if err.is_empty() {
         "Authorization cancelled".to_owned()
      } else {
         err
      }
   })?;
   let joiner = if location.contains('?') { '&' } else { '?' };
   let url = format!("{location}{joiner}whois=equicord");
   let response = auth_fetch(&url, Method::Get, Vec::new(), None)
      .await
      .ok_or_else(|| "Response wasn't ok".to_owned())?;
   let access = body_text(&response);
   if access.is_empty() {
      return Err("Access token is missing".to_owned());
   }
   let refresh =
      header(&response, "x-refresh-token").ok_or_else(|| "Refresh token is missing".to_owned())?;
   set_tokens(Tokens { access, refresh });
   get_data().await;
   Ok(())
}

// ---- song data
// --------------------------------------------------------------------------------

fn my_data() -> Option<UserData> {
   let me = current_user()?;
   STATE.with_borrow(|state| {
      state
         .me
         .as_ref()
         .filter(|(user, _)| *user == me)
         .map(|(_, data)| data.clone())
   })
}

/// Fetches your own songs, as the original's `getData`.
async fn get_data() {
   let Some(me) = current_user() else {
      return;
   };
   if !signed_in() {
      return;
   }
   let headers = my_data()
      .and_then(|data| data.at)
      .map(|at| vec![("If-Modified-Since".to_owned(), at)])
      .unwrap_or_default();
   let Some(response) = auth_fetch("api/data", Method::Get, headers, None).await else {
      return;
   };
   if response.status == 304 {
      return;
   }
   let songs = parse_songs(&body_text(&response)).unwrap_or_default();
   let at = header(&response, "last-modified");
   STATE.with_borrow_mut(|state| state.me = Some((me, UserData { at, songs })));
}

/// Someone's songs, as the original's `listData`.
async fn list_data(user: u64) -> Vec<Song> {
   if current_user() == Some(user) {
      get_data().await;
      return my_data().map(|data| data.songs).unwrap_or_default();
   }
   let cached = STATE.with_borrow(|state| {
      state
         .users
         .iter()
         .find(|(id, _)| *id == user)
         .map(|(_, data)| data.clone())
   });
   let headers = cached
      .as_ref()
      .and_then(|data| data.at.clone())
      .map(|at| vec![("If-Modified-Since".to_owned(), at)])
      .unwrap_or_default();
   let response = auth_fetch(&format!("api/data/{user}"), Method::Get, headers, None).await;
   let data = match response {
      Some(response) if response.status != 304 => {
         UserData {
            at:    header(&response, "last-modified"),
            songs: parse_songs(&body_text(&response)).unwrap_or_default(),
         }
      },
      _ => return cached.map(|data| data.songs).unwrap_or_default(),
   };
   let songs = data.songs.clone();
   STATE.with_borrow_mut(|state| {
      state.users.retain(|(id, _)| *id != user);
      state.users.push_back((user, data));
      while state.users.len() > USERS_MAX {
         state.users.pop_front();
      }
   });
   songs
}

async fn save_data(songs: Vec<Song>) -> bool {
   let Some(me) = current_user() else {
      return false;
   };
   let body = songs_json(&songs).into_bytes();
   let headers = vec![("Content-Type".to_owned(), "application/json".to_owned())];
   if auth_fetch("api/data", Method::Put, headers, Some(body))
      .await
      .is_none()
   {
      return false;
   }
   let at = Some(logic::http_date(now()));
   STATE.with_borrow_mut(|state| state.me = Some((me, UserData { at, songs })));
   toast("Successfully saved songs!");
   true
}

async fn delete_data() -> bool {
   if auth_fetch("api/data", Method::Delete, Vec::new(), None)
      .await
      .is_none()
   {
      return false;
   }
   delete_tokens();
   toast("Successfully deleted songs!");
   true
}

// ---- parsing links
// ----------------------------------------------------------------------------

async fn apple_token(html: Option<String>) -> Option<String> {
   if let Some(token) = STATE.with_borrow(|state| state.apple.clone()) {
      return Some(token);
   }
   let html = match html {
      Some(html) => html,
      None => get_text("https://music.apple.com/us/new".to_owned()).await?,
   };
   let asset = logic::apple_asset(&html)?.to_owned();
   let script = get_text(format!("https://music.apple.com{asset}")).await?;
   let token = logic::apple_token(&script)?.to_owned();
   STATE.with_borrow_mut(|state| state.apple = Some(token.clone()));
   Some(token)
}

async fn spotify_embed(kind: &str, id: &str) -> Option<Value> {
   let html = get_text(format!("https://open.spotify.com/embed/{kind}/{id}")).await?;
   logic::next_data(&html).and_then(Value::parse)
}

async fn soundcloud_widget(kind: &str, id: &str, tracks: bool) -> Option<Value> {
   let url = format!(
      "https://api-widget.soundcloud.com/{kind}s/{id}{}",
      if tracks { "/tracks" } else { "" }
   );
   let url = logic::with_query(&url, &[
      ("format", "json"),
      ("limit", "20"),
      ("client_id", SOUNDCLOUD_CLIENT),
      ("app_version", SOUNDCLOUD_VERSION),
   ]);
   get_json(url, Vec::new()).await
}

async fn tidal_info(kind: &str, id: &str, path: &str, query: &[(&str, &str)]) -> Option<Value> {
   let mut pairs = vec![("countryCode", "US")];
   pairs.extend_from_slice(query);
   let url = logic::with_query(
      &format!("https://api.tidal.com/v1/{kind}s/{id}/{path}"),
      &pairs,
   );
   let response = get(url, vec![(
      "X-Tidal-Token".to_owned(),
      TIDAL_TOKEN.to_owned(),
   )])
   .await?;
   if ok(&response) {
      body_json(&response)
   } else {
      None
   }
}

/// Whether a song still exists, as each service's `validate`.
async fn validate(song: &Song) -> bool {
   let sid = song.sid();
   if STATE.with_borrow(|state| state.valid.contains(&sid)) {
      return true;
   }
   let valid = match song.service.as_str() {
      "applemusic" => {
         get(logic::apple_link(&song.kind, &song.id), Vec::new())
            .await
            .is_some_and(|response| response.status == 200)
      },
      "soundcloud" => {
         soundcloud_widget(&song.kind, &song.id, false)
            .await
            .is_some_and(|data| data.get("id").is_some())
      },
      "spotify" => spotify_valid(&song.kind, &song.id).await,
      "tidal" => tidal_info(&song.kind, &song.id, "", &[]).await.is_some(),
      _ => false,
   };
   if valid {
      remember_valid(sid);
   }
   valid
}

fn remember_valid(sid: String) {
   STATE.with_borrow_mut(|state| {
      if !state.valid.contains(&sid) {
         state.valid.push_back(sid);
      }
      while state.valid.len() > PARSES_MAX {
         state.valid.pop_front();
      }
   });
}

async fn spotify_valid(kind: &str, id: &str) -> bool {
   let Some(html) = get_text(format!("https://open.spotify.com/embed/{kind}/{id}")).await else {
      return false;
   };
   let data = logic::next_data(&html).and_then(Value::parse);
   !data.is_some_and(|data| truthy(&data, &["props", "pageProps", "title"]))
}

async fn run_plan(plan: Plan, link: &logic::Link) -> Option<Song> {
   match plan {
      Plan::SongLink => {
         let html = get_text(link.cleaned.clone()).await?;
         let data = Value::parse(logic::next_data(&html)?)?;
         let sections = items_at(&data, &["props", "pageProps", "pageData", "sections"])?;
         let links: Vec<(String, String)> = sections
            .iter()
            .flat_map(|section| items_at(section, &["links"]).unwrap_or_default())
            .filter_map(|link| Some((filled(&link, &["platform"])?, filled(&link, &["url"])?)))
            .collect();
         for platform in ["spotify", "soundcloud", "appleMusic", "tidal"] {
            if let Some((_, url)) = links.iter().find(|(name, _)| name == platform)
               && let Some(song) = Box::pin(parse_link(url)).await
            {
               return Some(song);
            }
         }
         None
      },
      Plan::Apple(song) => {
         let response = get(logic::apple_link(&song.kind, &song.id), Vec::new()).await?;
         if response.status != 200 {
            return None;
         }
         apple_token(Some(body_text(&response))).await;
         Some(song)
      },
      Plan::SoundcloudShort => {
         // Sunbird's fetch follows the redirect but hides where it landed, so
         // the page's canonical link stands in for it.
         let response = get(link.cleaned.clone(), Vec::new()).await?;
         if response.status != 200 {
            return None;
         }
         let landed = logic::canonical(&body_text(&response))?.to_owned();
         Box::pin(parse_link(&landed)).await
      },
      Plan::SoundcloudPage => {
         let url = logic::with_query("https://soundcloud.com/oembed", &[
            ("format", "json"),
            ("url", &link.cleaned),
         ]);
         let data = get_json(url, Vec::new()).await?;
         let (kind, id) = logic::soundcloud_embed(&text_at(&data, &["html"])?)?;
         let song = Song::new("soundcloud", &kind, &id);
         song.supported().then_some(song)
      },
      Plan::Spotify(song) => spotify_valid(&song.kind, &song.id).await.then_some(song),
      Plan::Tidal(song) => {
         tidal_info(&song.kind, &song.id, "", &[])
            .await
            .map(|_| song)
      },
   }
}

/// A link as a song, as the original's `parseLink`. Answers are cached.
async fn parse_link(text: &str) -> Option<Song> {
   let link = logic::clean(text)?;
   let cached = STATE.with_borrow(|state| {
      state
         .parsed
         .iter()
         .find(|(key, _)| *key == link.cleaned)
         .map(|(_, song)| song.clone())
   });
   if let Some(song) = cached {
      return song;
   }
   let mut song = None;
   for plan in logic::plans(&link) {
      song = run_plan(plan, &link).await;
      if song.is_some() {
         break;
      }
   }
   if let Some(song) = &song {
      remember_valid(song.sid());
   }
   STATE.with_borrow_mut(|state| {
      state.parsed.push_back((link.cleaned.clone(), song.clone()));
      while state.parsed.len() > PARSES_MAX {
         state.parsed.pop_front();
      }
   });
   song
}

// ---- rendering songs
// --------------------------------------------------------------------------

fn spotify_track(value: &Value) -> Track {
   let audio = match (
      text_at(value, &["audioPreview", "url"]),
      number_at(value, &["duration"]),
   ) {
      (Some(url), Some(duration)) => {
         Some(Audio {
            duration: duration as u64,
            source:   Source::Url(url),
         })
      },
      _ => None,
   };
   Track {
      label: text_at(value, &["title"]).unwrap_or_default(),
      sublabel: text_at(value, &["subtitle"])
         .or_else(|| names(value, "artists"))
         .unwrap_or_default(),
      link: text_at(value, &["uri"]).and_then(|uri| logic::spotify_link(&uri)),
      explicit: truthy(value, &["isExplicit"]),
      audio,
   }
}

async fn render_spotify(song: &Song) -> Option<Render> {
   let data = spotify_embed(&song.kind, &song.id).await?;
   let entity = at(&data, &["props", "pageProps", "state", "data", "entity"])?;
   let thumbnail = items_at(&entity, &["visualIdentity", "image"])
      .unwrap_or_default()
      .iter()
      .filter_map(|image| {
         Some((
            at(image, &["maxWidth"])?.number().unwrap_or(f64::MAX),
            text_at(image, &["url"])?,
         ))
      })
      .min_by(|a, b| a.0.total_cmp(&b.0))
      .map(|(_, url)| logic::spotify_picture(&url));
   let list = (song.kind != "track").then(|| {
      items_at(&entity, &["trackList"])
         .unwrap_or_default()
         .iter()
         .take(LIST_LIMIT)
         .map(spotify_track)
         .collect()
   });
   Some(Render {
      head: spotify_track(&entity),
      thumbnail,
      list,
   })
}

fn apple_track(attributes: &Value, fallback: &str) -> Track {
   let audio = match (
      text_at(attributes, &["previews"]).or_else(|| {
         items_at(attributes, &["previews"])?
            .first()
            .and_then(|preview| text_at(preview, &["url"]))
      }),
      number_at(attributes, &["durationInMillis"]),
   ) {
      (Some(url), Some(duration)) => {
         Some(Audio {
            duration: duration as u64,
            source:   Source::Url(url),
         })
      },
      _ => None,
   };
   Track {
      label: text_at(attributes, &["name"]).unwrap_or_default(),
      sublabel: text_at(attributes, &["artistName"]).unwrap_or_else(|| fallback.to_owned()),
      link: text_at(attributes, &["url"]),
      explicit: text_at(attributes, &["contentRating"]).as_deref() == Some("explicit"),
      audio,
   }
}

async fn render_apple(song: &Song) -> Option<Render> {
   let token = apple_token(None).await?;
   let url = logic::with_query(
      &format!(
         "https://amp-api.music.apple.com/v1/catalog/us/{}s",
         song.kind
      ),
      &[("include", "songs"), ("ids", &song.id)],
   );
   let response = get(url, vec![
      ("authorization".to_owned(), format!("Bearer {token}")),
      ("origin".to_owned(), "https://music.apple.com".to_owned()),
   ])
   .await?;
   if response.status != 200 {
      return None;
   }
   let data = body_json(&response)?;
   let first = items_at(&data, &["data"])?.into_iter().next()?;
   let attributes = first.get("attributes")?;
   let thumbnail = text_at(&attributes, &["artwork", "url"]).map(|url| logic::apple_artwork(&url));
   let list = (song.kind != "song").then(|| {
      items_at(&first, &["relationships", "tracks", "data"])
         .or_else(|| items_at(&first, &["relationships", "songs", "data"]))
         .unwrap_or_default()
         .iter()
         .take(LIST_LIMIT)
         .filter_map(|track| Some(apple_track(&track.get("attributes")?, "")))
         .collect()
   });
   Some(Render {
      head: apple_track(&attributes, "Top songs"),
      thumbnail,
      list,
   })
}

/// The transcoding the original's `parsePreview` picks: progressive MP3
/// first, else the first one.
fn soundcloud_audio(value: &Value) -> Option<Audio> {
   let transcodings = items_at(value, &["media", "transcodings"]).unwrap_or_default();
   let fits = |item: &Value| {
      text_at(item, &["format", "protocol"]).as_deref() == Some("progressive")
         && text_at(item, &["format", "mime_type"]).as_deref() == Some("audio/mpeg")
         && text_at(item, &["url"]).is_some()
         && number_at(item, &["duration"]).is_some()
   };
   let pick = transcodings
      .iter()
      .find(|item| fits(item))
      .or_else(|| transcodings.first())?;
   Some(Audio {
      duration: number_at(pick, &["duration"])? as u64,
      source:   Source::SoundCloud(text_at(pick, &["url"])?),
   })
}

fn soundcloud_track(value: &Value) -> Track {
   Track {
      label:    text_at(value, &["title"]).unwrap_or_default(),
      sublabel: text_at(value, &["user", "username"]).unwrap_or_else(|| "unknown".to_owned()),
      link:     text_at(value, &["permalink_url"]),
      explicit: truthy(value, &["publisher_metadata", "explicit"]),
      audio:    soundcloud_audio(value),
   }
}

async fn render_soundcloud(song: &Song) -> Option<Render> {
   let data = soundcloud_widget(&song.kind, &song.id, false).await?;
   data.get("id")?;
   let head = Track {
      label:    text_at(&data, &["title"])
         .or_else(|| text_at(&data, &["username"]))
         .unwrap_or_default(),
      sublabel: text_at(&data, &["user", "username"]).unwrap_or_else(|| "Top tracks".to_owned()),
      link:     text_at(&data, &["permalink_url"]),
      explicit: truthy(&data, &["publisher_metadata", "explicit"]),
      audio:    None,
   };
   let thumbnail = text_at(&data, &["artwork_url"]).or_else(|| text_at(&data, &["avatar_url"]));
   if song.kind == "track" {
      return Some(Render {
         head: Track {
            audio: soundcloud_audio(&data),
            ..head
         },
         thumbnail,
         list: None,
      });
   }
   let mut tracks = Vec::new();
   if song.kind == "user" {
      if let Some(got) = soundcloud_widget(&song.kind, &song.id, true).await {
         tracks = items_at(&got, &["collection"]).unwrap_or_default();
      }
   } else if let Some(listed) = items_at(&data, &["tracks"]) {
      tracks = listed;
      let missing: Vec<String> = tracks
         .iter()
         .filter(|track| {
            text_at(track, &["policy"]).as_deref() == Some("ALLOW") && !truthy(track, &["uri"])
         })
         .filter_map(|track| id_at(track, "id"))
         .take(LIST_LIMIT)
         .collect();
      if !missing.is_empty() {
         let url = logic::with_query("https://api-widget.soundcloud.com/tracks", &[
            ("ids", &missing.join(",")),
            ("playlistId", &song.id),
            ("playlistSecretToken", ""),
            ("format", "json"),
            ("client_id", SOUNDCLOUD_CLIENT),
            ("app_version", SOUNDCLOUD_VERSION),
         ]);
         if let Some(got) = get_json(url, Vec::new()).await
            && got.kind() == Kind::Array
         {
            let mut retrieved: Vec<(String, Value)> = got
               .items()
               .into_iter()
               .filter_map(|track| Some((id_at(&track, "id")?, track)))
               .collect();
            for track in &mut tracks {
               let Some(id) = id_at(track, "id") else {
                  continue;
               };
               if let Some(index) = retrieved.iter().position(|(have, _)| *have == id) {
                  *track = retrieved.swap_remove(index).1;
               }
            }
         }
      }
   }
   let list = tracks
      .iter()
      .filter(|track| truthy(track, &["uri"]))
      .take(LIST_LIMIT)
      .map(soundcloud_track)
      .collect();
   Some(Render {
      head,
      thumbnail,
      list: Some(list),
   })
}

fn tidal_audio(value: &Value) -> Option<Audio> {
   Some(Audio {
      duration: (number_at(value, &["duration"])? * 1000.0) as u64,
      source:   Source::Tidal(id_at(value, "id")?),
   })
}

async fn render_tidal(song: &Song) -> Option<Render> {
   let data = tidal_info(&song.kind, &song.id, "", &[]).await?;
   let fallback = if text_at(&data, &["type"]).as_deref() == Some("playlist") {
      "TIDAL"
   } else {
      "Top tracks"
   };
   let head = Track {
      label:    filled(&data, &["title"])
         .or_else(|| filled(&data, &["name"]))
         .unwrap_or_else(|| "Unknown".to_owned()),
      sublabel: names(&data, "artists")
         .filter(|names| !names.is_empty())
         .or_else(|| filled(&data, &["creator", "name"]))
         .unwrap_or_else(|| fallback.to_owned()),
      link:     text_at(&data, &["url"]).map(|url| logic::pretty_link(&url)),
      explicit: truthy(&data, &["explicit"]),
      audio:    None,
   };
   let thumbnail = text_at(&data, &["picture"])
      .or_else(|| text_at(&data, &["squareImage"]))
      .or_else(|| text_at(&data, &["cover"]))
      .map(|key| logic::tidal_picture(&key));
   if song.kind == "track" {
      return Some(Render {
         head: Track {
            audio: tidal_audio(&data).map(|audio| {
               Audio {
                  source: Source::Tidal(song.id.clone()),
                  ..audio
               }
            }),
            ..head
         },
         thumbnail,
         list: None,
      });
   }
   let path = if song.kind == "artist" {
      "toptracks"
   } else {
      "tracks"
   };
   let limit = LIST_LIMIT.to_string();
   let list = match tidal_info(&song.kind, &song.id, path, &[("limit", &limit)]).await {
      Some(tracks) => {
         items_at(&tracks, &["items"])
            .unwrap_or_default()
            .iter()
            .take(LIST_LIMIT)
            .map(|track| {
               Track {
                  label:    text_at(track, &["title"]).unwrap_or_default(),
                  sublabel: names(track, "artists").unwrap_or_default(),
                  link:     text_at(track, &["url"]).map(|url| logic::pretty_link(&url)),
                  explicit: truthy(track, &["explicit"]),
                  audio:    tidal_audio(track),
               }
            })
            .collect()
      },
      None => Vec::new(),
   };
   Some(Render {
      head,
      thumbnail,
      list: Some(list),
   })
}

fn cached_render(sid: &str, state: &State) -> Option<Rendered> {
   let time = now();
   state
      .renders
      .iter()
      .find(|(key, at, _)| key == sid && time.saturating_sub(*at) < RENDER_MS)
      .map(|(_, _, render)| render.clone())
}

/// A song's details, as the original's `renderSong`. Answers are cached for
/// an hour.
async fn render(song: &Song) -> Rendered {
   let sid = song.sid();
   if let Some(render) = STATE.with_borrow(|state| cached_render(&sid, state)) {
      return render;
   }
   let render = match song.service.as_str() {
      "spotify" => render_spotify(song).await,
      "applemusic" => render_apple(song).await,
      "soundcloud" => render_soundcloud(song).await,
      "tidal" => render_tidal(song).await,
      _ => None,
   }
   .map(Rc::new);
   STATE.with_borrow_mut(|state| {
      state.renders.retain(|(key, ..)| *key != sid);
      state.renders.push_back((sid, now(), render.clone()));
      while state.renders.len() > RENDERS_MAX {
         state.renders.pop_front();
      }
   });
   render
}

async fn render_all(songs: &[Song]) -> Vec<Rendered> {
   let mut renders = Vec::with_capacity(songs.len());
   for song in songs {
      renders.push(render(song).await);
   }
   renders
}

/// Finds a preview's playable link, as the original's audio loaders.
async fn preview_link(source: Source) -> Option<String> {
   match source {
      Source::Url(url) => Some(url),
      Source::SoundCloud(url) => {
         let url = logic::with_query(&url, &[("client_id", SOUNDCLOUD_CLIENT)]);
         text_at(&get_json(url, Vec::new()).await?, &["url"])
      },
      Source::Tidal(id) => {
         let info = tidal_info("track", &id, "playbackinfo", &[
            ("audioquality", "HIGH"),
            ("playbackmode", "STREAM"),
            ("assetpresentation", "FULL"),
         ])
         .await?;
         let manifest = logic::base64_decode(&text_at(&info, &["manifest"])?)?;
         let manifest = Value::parse(&String::from_utf8_lossy(&manifest))?;
         items_at(&manifest, &["urls"])?.first()?.text()
      },
   }
}

// ---- drawing
// ----------------------------------------------------------------------------------

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: true,
   }
}

fn column(tag: u32, gap: Space) -> Result<Node, UiError> {
   Node::create(tag, &Component::Column(stack(gap, Align::Stretch)))
}

fn row(tag: u32) -> Result<Node, UiError> {
   Node::create(tag, &Component::Row(stack(Space::Sm, Align::Center)))
}

fn text(tag: u32, value: String, style: TextStyle) -> Result<Node, UiError> {
   Node::create(
      tag,
      &Component::Text(Text {
         value,
         style,
         color: None,
      }),
   )
}

fn button(tag: u32, label: &str, style: ButtonStyle, disabled: bool) -> Result<Node, UiError> {
   Node::create(
      tag,
      &Component::Button(Button {
         label: label.to_owned(),
         icon: None,
         style,
         active: false,
         disabled,
      }),
   )
}

fn input(tag: u32, initial: &str, placeholder: &str, multiline: bool) -> Result<Node, UiError> {
   Node::create(
      tag,
      &Component::Input(Input {
         initial: initial.to_owned(),
         placeholder: placeholder.to_owned(),
         style: InputStyle::Plain,
         multiline,
      }),
   )
}

fn swap_body(root: &Node, old: &mut Option<Node>, new: Node) {
   if let Some(old) = old.take() {
      root.remove(&old);
   }
   root.insert(&new, None);
   *old = Some(new);
}

fn add_target(targets: &mut HashMap<u32, Target>, target: Target) -> u32 {
   if targets.len() >= TARGETS_MAX {
      targets.clear();
   }
   let tag = TARGET + targets.len() as u32;
   targets.insert(tag, target);
   tag
}

fn details(track: &Track, service: Option<&str>) -> String {
   let mut parts = vec![track.sublabel.clone()];
   parts.extend(service.map(str::to_owned));
   if track.explicit {
      parts.push("Explicit".to_owned());
   }
   if let Some(audio) = &track.audio {
      parts.push(logic::format_duration_ms(audio.duration));
   }
   parts.retain(|part| !part.is_empty());
   parts.join(" · ")
}

/// Open, Preview and More buttons for a track. `song` is the picked song this
/// is, or `None` for a track inside a list.
fn track_buttons(
   tag: u32,
   track: &Track,
   song: Option<&Song>,
   owned: bool,
   group: u32,
   playing: Option<&str>,
   targets: &mut HashMap<u32, Target>,
) -> Result<Node, UiError> {
   let buttons = row(tag)?;
   if let Some(link) = &track.link {
      let open = add_target(targets, Target::Open(link.clone()));
      buttons.insert(&button(open, "Open", ButtonStyle::Ghost, false)?, None);
   }
   if let Some(audio) = &track.audio {
      // Its tag comes first, as the target holds the button made with it.
      let preview = add_target(targets, Target::Open(String::new()));
      let on = playing == Some(audio.source.key());
      let made = Rc::new(Node::create(preview, &preview_button(on))?);
      buttons.insert(&made, None);
      targets.insert(preview, Target::Preview {
         source: audio.source.clone(),
         button: made,
         group,
      });
   }
   if song.is_some() || track.link.is_some() {
      let more = add_target(targets, Target::More {
         link: track.link.clone(),
         song: song.cloned(),
         owned,
      });
      buttons.insert(&button(more, "More", ButtonStyle::Ghost, false)?, None);
   }
   Ok(buttons)
}

fn song_card(
   tag: u32,
   song: &Song,
   render: Option<&Render>,
   owned: bool,
   playing: Option<&str>,
   targets: &mut HashMap<u32, Target>,
) -> Result<Node, UiError> {
   let card = column(tag, Space::Xs)?;
   let group = TARGET + targets.len() as u32;
   let service = logic::service_label(&song.service);
   let Some(render) = render else {
      card.insert(
         &text(tag, format!("{service}: Failed to load!"), TextStyle::Muted)?,
         None,
      );
      return Ok(card);
   };
   let top = row(tag)?;
   if let Some(url) = &render.thumbnail {
      top.insert(
         &Node::create(
            tag,
            &Component::Image(Image {
               url:    url.clone(),
               width:  THUMBNAIL,
               height: THUMBNAIL,
            }),
         )?,
         None,
      );
   }
   let words = Node::create(tag, &Component::Column(stack(Space::Xs, Align::Start)))?;
   words.insert(
      &text(tag, render.head.label.clone(), TextStyle::Heading)?,
      None,
   );
   let line = if logic::is_list_layout(&song.kind, Some(render.list.is_some())) {
      let cover = logic::cover_line(&song.kind, &render.head.label, &render.head.sublabel);
      details(
         &Track {
            sublabel: cover,
            ..render.head.clone()
         },
         Some(service),
      )
   } else {
      details(&render.head, Some(service))
   };
   words.insert(&text(tag, line, TextStyle::Muted)?, None);
   top.insert(&words, None);
   card.insert(&top, None);
   let buttons = track_buttons(tag, &render.head, Some(song), owned, group, playing, targets)?;
   card.insert(&buttons, None);
   if let Some(list) = &render.list
      && !list.is_empty()
   {
      let scroll = Node::create(
         tag,
         &Component::Scroll(Scroll {
            max_height: Some(240),
            columns:    1,
         }),
      )?;
      let tracks = column(tag, Space::Xs)?;
      for (index, track) in list.iter().enumerate() {
         let line = row(tag)?;
         line.insert(
            &text(
               tag,
               format!("{}. {}", index + 1, track.label),
               TextStyle::Body,
            )?,
            None,
         );
         line.insert(&text(tag, details(track, None), TextStyle::Muted)?, None);
         line.insert(&track_buttons(tag, track, None, owned, group, playing, targets)?, None);
         tracks.insert(&line, None);
      }
      scroll.insert(&tracks, None);
      card.insert(&scroll, None);
   }
   Ok(card)
}

fn draw_profile(state: &mut State) -> Result<(), UiError> {
   let State {
      profile,
      targets,
      playing,
      ..
   } = state;
   let playing = playing.as_ref().map(|playing| playing.key.as_str());
   let Some(profile) = profile.as_mut() else {
      return Ok(());
   };
   let body = column(TAB, Space::Md)?;
   if !current_user().is_some_and(|uid| state.tokens.contains_key(&uid.to_string())) {
      body.insert(
         &text(
            TAB,
            "Sign in to Song Spotlight to see the songs people pick.".to_owned(),
            TextStyle::Muted,
         )?,
         None,
      );
      body.insert(
         &button(
            SIGN_IN,
            "Sign in to Song Spotlight",
            ButtonStyle::Primary,
            false,
         )?,
         None,
      );
   } else if !profile.loaded {
      body.insert(
         &text(TAB, "Loading songs...".to_owned(), TextStyle::Muted)?,
         None,
      );
   } else {
      let actions = row(TAB)?;
      let owned = current_user() == Some(profile.user);
      if owned {
         actions.insert(
            &button(EDIT, "Edit songs", ButtonStyle::Secondary, false)?,
            None,
         );
      }
      actions.insert(
         &button(
            COPY_JSON,
            "Copy JSON",
            ButtonStyle::Secondary,
            profile.songs.is_empty(),
         )?,
         None,
      );
      body.insert(&actions, None);
      if profile.songs.is_empty() {
         body.insert(
            &text(TAB, "No songs picked yet.".to_owned(), TextStyle::Muted)?,
            None,
         );
      } else if collapsed() {
         let label = format!("Show {} songs", profile.songs.len());
         body.insert(
            &button(OPEN_ALL, &label, ButtonStyle::Primary, false)?,
            None,
         );
      } else {
         let count = logic::shown(profile.songs.len(), limit(), profile.expanded);
         for (song, render) in profile.songs.iter().zip(&profile.renders).take(count) {
            body.insert(
               &song_card(TAB, song, render.as_deref(), owned, playing, targets)?,
               None,
            );
         }
         let left = profile.songs.len() - count;
         if left > 0 {
            let label = format!("Show {left} more");
            body.insert(&button(MORE, &label, ButtonStyle::Ghost, false)?, None);
         }
      }
   }
   swap_body(&profile.root, &mut profile.body, body);
   Ok(())
}

fn open_list(state: &mut State) -> Result<(), UiError> {
   let State {
      profile,
      targets,
      list,
      playing,
      ..
   } = state;
   let playing = playing.as_ref().map(|playing| playing.key.as_str());
   let Some(profile) = profile.as_ref() else {
      return Ok(());
   };
   let owned = current_user() == Some(profile.user);
   let root = column(LIST_DIALOG, Space::Md)?;
   for (song, render) in profile.songs.iter().zip(&profile.renders) {
      root.insert(
         &song_card(LIST_DIALOG, song, render.as_deref(), owned, playing, targets)?,
         None,
      );
   }
   let dialog = Dialog {
      title:    "Song Spotlight".to_owned(),
      subtitle: None,
      size:     DialogSize::Medium,
   };
   *list = Some(open_dialog(&dialog, &root, None)?);
   Ok(())
}

fn draw_manager(state: &mut State) -> Result<(), UiError> {
   let saved = state.me.as_ref().filter(|(who, _)| Some(*who) == current_user()).map(|(_, profile)| profile.clone());
   let State {
      manager, renders, ..
   } = state;
   let Some(manager) = manager.as_mut() else {
      return Ok(());
   };
   let body = column(MANAGER, Space::Md)?;
   if !current_user().is_some_and(|uid| state.tokens.contains_key(&uid.to_string())) {
      body.insert(
         &text(
            MANAGER,
            "Sign in to pick the songs shown on your profile.".to_owned(),
            TextStyle::Body,
         )?,
         None,
      );
      body.insert(
         &button(
            SIGN_IN,
            "Sign in to Song Spotlight",
            ButtonStyle::Primary,
            false,
         )?,
         None,
      );
      swap_body(&manager.root, &mut manager.body, body);
      return Ok(());
   }
   if !manager.loaded {
      body.insert(
         &text(MANAGER, "Loading songs...".to_owned(), TextStyle::Muted)?,
         None,
      );
      swap_body(&manager.root, &mut manager.body, body);
      return Ok(());
   }
   body.insert(
      &text(
         MANAGER,
         "You can also view your songs with the /songspotlight command!".to_owned(),
         TextStyle::Muted,
      )?,
      None,
   );
   let heading = row(MANAGER)?;
   heading.insert(
      &text(MANAGER, "Songs".to_owned(), TextStyle::Heading)?,
      None,
   );
   if let Some(date) = saved
      .as_ref()
      .and_then(|data| data.at.as_deref())
      .and_then(logic::date_part)
   {
      heading.insert(
         &text(MANAGER, format!("Last updated {date}"), TextStyle::Muted)?,
         None,
      );
   }
   body.insert(&heading, None);
   if manager.songs.is_empty() {
      body.insert(
         &text(
            MANAGER,
            "No songs yet. Add one below.".to_owned(),
            TextStyle::Muted,
         )?,
         None,
      );
   }
   let last = manager.songs.len().saturating_sub(1);
   for (index, song) in manager.songs.iter().enumerate() {
      let time = now();
      let label = renders
         .iter()
         .find(|(key, at, _)| *key == song.sid() && time.saturating_sub(*at) < RENDER_MS)
         .and_then(|(_, _, render)| render.as_ref().map(|render| render.head.label.clone()))
         .unwrap_or_else(|| format!("{} {}", song.kind, song.id));
      let line = row(MANAGER)?;
      line.insert(
         &text(MANAGER, format!("{}. {label}", index + 1), TextStyle::Body)?,
         None,
      );
      line.insert(
         &text(
            MANAGER,
            logic::service_label(&song.service).to_owned(),
            TextStyle::Muted,
         )?,
         None,
      );
      let at = index as u32;
      line.insert(
         &button(UP + at, "Up", ButtonStyle::Ghost, index == 0)?,
         None,
      );
      line.insert(
         &button(DOWN + at, "Down", ButtonStyle::Ghost, index == last)?,
         None,
      );
      line.insert(
         &button(REMOVE + at, "Remove song", ButtonStyle::Ghost, false)?,
         None,
      );
      line.insert(
         &button(COPY_LINK + at, "Copy link", ButtonStyle::Ghost, false)?,
         None,
      );
      body.insert(&line, None);
   }
   body.insert(
      &text(MANAGER, "Add a song".to_owned(), TextStyle::Label)?,
      None,
   );
   let adding = row(MANAGER)?;
   adding.insert(
      &input(
         LINK_INPUT,
         &manager.link,
         "https://open.spotify.com/...",
         false,
      )?,
      None,
   );
   let full = manager.songs.len() >= SONG_LIMIT;
   adding.insert(
      &button(ADD, "Add song", ButtonStyle::Primary, full || manager.busy)?,
      None,
   );
   body.insert(&adding, None);
   body.insert(
      &text(
         MANAGER,
         format!("Song Spotlight supports these services: {PARSER_LABELS}"),
         TextStyle::Muted,
      )?,
      None,
   );
   body.insert(&text(MANAGER, "Import".to_owned(), TextStyle::Label)?, None);
   body.insert(
      &input(
         IMPORT_INPUT,
         &manager.import,
         "Paste Song Spotlight JSON here",
         true,
      )?,
      None,
   );
   let sharing = row(MANAGER)?;
   sharing.insert(
      &button(IMPORT, "Import", ButtonStyle::Secondary, manager.busy)?,
      None,
   );
   sharing.insert(
      &button(EXPORT, "Copy to clipboard", ButtonStyle::Secondary, false)?,
      None,
   );
   body.insert(&sharing, None);
   let changed = saved.as_ref().map_or(!manager.songs.is_empty(), |data| {
      data.songs != manager.songs
   });
   let account = row(MANAGER)?;
   account.insert(
      &button(SAVE, "Save", ButtonStyle::Primary, !changed || manager.busy)?,
      None,
   );
   account.insert(
      &button(SIGN_OUT, "Sign out", ButtonStyle::Secondary, false)?,
      None,
   );
   account.insert(
      &button(
         DELETE,
         "Delete songs",
         ButtonStyle::Danger,
         saved.is_none() || manager.busy,
      )?,
      None,
   );
   body.insert(&account, None);
   swap_body(&manager.root, &mut manager.body, body);
   Ok(())
}

fn report(result: Result<(), UiError>) {
   if let Err(err) = result {
      toast(&format!("Song Spotlight: {}", err.name()));
   }
}

fn redraw_profile() {
   report(STATE.with_borrow_mut(draw_profile));
}

fn redraw_manager() {
   report(STATE.with_borrow_mut(draw_manager));
}

fn redraw_all() {
   redraw_profile();
   redraw_manager();
}

// ---- flows
// ------------------------------------------------------------------------------------

fn next_turn() -> u64 {
   STATE.with_borrow_mut(|state| {
      state.turn += 1;
      state.turn
   })
}

fn current_turn(turn: u64) -> bool {
   STATE.with_borrow(|state| state.turn == turn)
}

async fn open_profile(user: u64) {
   stop_preview();
   let root = match column(TAB, Space::Md) {
      Ok(root) => root,
      Err(err) => return report(Err(err)),
   };
   let shown = STATE.with_borrow(|state| state.tab.as_ref().map(|tab| tab.show(user, &root)));
   let shown = match shown.transpose() {
      Ok(shown) => shown,
      Err(err) => return report(Err(err)),
   };
   let turn = next_turn();
   STATE.with_borrow_mut(|state| {
      state.targets.clear();
      state.profile = Some(Profile {
         user,
         root,
         body: None,
         _shown: shown,
         songs: Vec::new(),
         renders: Vec::new(),
         loaded: false,
         expanded: false,
      });
   });
   redraw_profile();
   load_profile(user, turn).await;
}

async fn load_profile(user: u64, turn: u64) {
   if !signed_in() {
      return;
   }
   let songs = list_data(user).await;
   let renders = render_all(&songs).await;
   if !current_turn(turn) {
      return;
   }
   STATE.with_borrow_mut(|state| {
      if let Some(profile) = state.profile.as_mut()
         && profile.user == user
      {
         profile.songs = songs;
         profile.renders = renders;
         profile.loaded = true;
      }
   });
   redraw_profile();
}

async fn open_manager() {
   if STATE.with_borrow(|state| state.manager.is_some()) {
      return;
   }
   let opened = column(MANAGER, Space::Md).and_then(|root| {
      let dialog = Dialog {
         title:    "Song Spotlight".to_owned(),
         subtitle: None,
         size:     DialogSize::Medium,
      };
      let mounted = open_dialog(&dialog, &root, None)?;
      Ok((root, mounted))
   });
   let (root, dialog) = match opened {
      Ok(opened) => opened,
      Err(err) => return report(Err(err)),
   };
   STATE.with_borrow_mut(|state| {
      state.manager = Some(Manager {
         root,
         body: None,
         _dialog: dialog,
         songs: Vec::new(),
         link: String::new(),
         import: String::new(),
         loaded: false,
         busy: false,
      });
   });
   redraw_manager();
   load_manager().await;
}

async fn load_manager() {
   if !signed_in() {
      return;
   }
   get_data().await;
   let songs = my_data().map(|data| data.songs).unwrap_or_default();
   render_all(&songs).await;
   STATE.with_borrow_mut(|state| {
      if let Some(manager) = state.manager.as_mut() {
         manager.songs = songs;
         manager.loaded = true;
      }
   });
   redraw_manager();
}

/// Runs `work` with the manager marked busy so buttons can't stack calls.
fn set_busy(busy: bool) {
   STATE.with_borrow_mut(|state| {
      if let Some(manager) = state.manager.as_mut() {
         manager.busy = busy;
      }
   });
   redraw_manager();
}

fn manager_songs() -> Option<Vec<Song>> {
   STATE.with_borrow(|state| state.manager.as_ref().map(|manager| manager.songs.clone()))
}

fn edit_songs(edit: impl FnOnce(&mut Manager)) {
   STATE.with_borrow_mut(|state| {
      if let Some(manager) = state.manager.as_mut() {
         edit(manager);
      }
   });
   redraw_manager();
}

async fn add_song() {
   let Some(text) = STATE.with_borrow(|state| {
      state
         .manager
         .as_ref()
         .filter(|manager| !manager.busy)
         .map(|manager| manager.link.trim().to_owned())
   }) else {
      return;
   };
   let Some(link) = logic::clean(&text) else {
      return toast("Invalid URL");
   };
   if logic::plans(&link).is_empty() {
      return toast("Invalid link");
   }
   set_busy(true);
   let song = parse_link(&text).await;
   if let Some(song) = &song {
      render(song).await;
   }
   let mut result = Err("Failed to parse link");
   edit_songs(|manager| {
      manager.busy = false;
      if let Some(song) = song {
         result = logic::add(&mut manager.songs, song);
         if result.is_ok() {
            manager.link.clear();
         }
      }
   });
   match result {
      Ok(()) => toast("Added song!"),
      Err(err) => toast(err),
   }
}

async fn import_songs() {
   let Some((text, have)) = STATE.with_borrow(|state| {
      state
         .manager
         .as_ref()
         .filter(|manager| !manager.busy)
         .map(|manager| (manager.import.trim().to_owned(), !manager.songs.is_empty()))
   }) else {
      return;
   };
   if text.is_empty() {
      return toast("No JSON in the import box!");
   }
   let Some(songs) = parse_songs(&text).filter(|songs| songs.len() <= SONG_LIMIT) else {
      return toast("Invalid Song Spotlight data in the import box!");
   };
   if have {
      let picked = choose(
         Some("Are you sure?".to_owned()),
         Some("This will overwrite your current songs.".to_owned()),
         vec![
            Choice {
               label:  "Continue".to_owned(),
               icon:   None,
               danger: false,
            },
            Choice {
               label:  "Nevermind".to_owned(),
               icon:   None,
               danger: false,
            },
         ],
      )
      .await;
      if picked != Some(0) {
         return;
      }
   }
   set_busy(true);
   let mut valid = true;
   for song in &songs {
      if !validate(song).await {
         valid = false;
         break;
      }
   }
   if valid {
      render_all(&songs).await;
   }
   edit_songs(|manager| {
      manager.busy = false;
      if valid {
         manager.songs = songs;
         manager.import.clear();
      }
   });
   if valid {
      toast("Imported songs!");
   } else {
      toast("One or more imported songs were invalid.");
   }
}

async fn delete_songs() {
   let picked = choose(
      Some("Are you sure?".to_owned()),
      Some("This will permanently delete all of your songs.".to_owned()),
      vec![
         Choice {
            label:  "Delete".to_owned(),
            icon:   None,
            danger: true,
         },
         Choice {
            label:  "Nevermind".to_owned(),
            icon:   None,
            danger: false,
         },
      ],
   )
   .await;
   if picked != Some(0) {
      return;
   }
   set_busy(true);
   let deleted = delete_data().await;
   edit_songs(|manager| {
      manager.busy = false;
      if deleted {
         manager.songs.clear();
      }
   });
   redraw_profile();
}

async fn press_sign_in() {
   match sign_in().await {
      Ok(()) => toast("Successfully authorized!"),
      Err(err) => {
         write(Level::Error, &format!("Failed to authorize: {err}"));
         toast(&format!("Failed to authorize: {err}"));
         return;
      },
   }
   let user = STATE.with_borrow(|state| state.profile.as_ref().map(|profile| profile.user));
   redraw_all();
   load_manager().await;
   if let Some(user) = user {
      load_profile(user, next_turn()).await;
   }
}

async fn press_target(tag: u32) {
   let Some(target) = STATE.with_borrow(|state| state.targets.get(&tag).cloned()) else {
      return;
   };
   match target {
      Target::Open(link) => open_link(&link),
      Target::Preview { source, .. } => {
         let playing =
            STATE.with_borrow(|state| state.playing.as_ref().map(|playing| playing.key.clone()));
         stop_preview();
         if playing.as_deref() != Some(source.key()) {
            play_preview(tag, source).await;
         }
      },
      Target::More { link, song, owned } => more(link, song, owned).await,
   }
}

fn open_link(link: &str) {
   if let Err(err) = open_url(link) {
      toast(&format!("Song Spotlight: {}", err.name()));
   }
}

/// The menu a right-click opens on a song in the original.
async fn more(link: Option<String>, song: Option<Song>, owned: bool) {
   #[derive(Clone, Copy)]
   enum Pick {
      Copy,
      Steal,
      Remove,
   }
   let link = link.or_else(|| song.as_ref().and_then(logic::song_link));
   let mut picks = Vec::new();
   if link.is_some() {
      picks.push((Pick::Copy, "Copy link"));
   }
   if !owned || song.is_none() {
      picks.push((Pick::Steal, "Steal song"));
   } else {
      picks.push((Pick::Remove, "Remove song"));
   }
   let rows = picks
      .iter()
      .map(|(pick, label)| {
         Choice {
            label:  (*label).to_owned(),
            icon:   None,
            danger: matches!(pick, Pick::Remove),
         }
      })
      .collect();
   let picked = choose(None, None, rows).await;
   match picked.and_then(|at| picks.get(at as usize)).map(|(pick, _)| *pick) {
      Some(Pick::Copy) => {
         if let Some(link) = link {
            copy(&link);
            toast("Copied link!");
         }
      },
      Some(Pick::Steal) => steal(link, song).await,
      Some(Pick::Remove) => {
         if let Some(song) = song {
            remove_song(&song).await;
         }
      },
      None => {},
   }
}

async fn my_songs() -> Vec<Song> {
   if my_data().is_none() {
      get_data().await;
   }
   my_data().map(|data| data.songs).unwrap_or_default()
}

/// Puts someone's song in your own list. It is only saved from the window this
/// opens, like the original.
async fn steal(link: Option<String>, song: Option<Song>) {
   let mine = my_songs().await;
   if mine.len() >= SONG_LIMIT {
      return toast("You don't have enough space!");
   }
   let song = match (song, link) {
      (Some(song), _) => Some(song),
      (None, Some(link)) => parse_link(&link).await,
      (None, None) => None,
   };
   let Some(song) = song else {
      return toast("Uh oh, this song doesn't exist!");
   };
   if mine.iter().any(|known| known.sid() == song.sid()) {
      return toast("You already have this song added!");
   }
   render(&song).await;
   open_manager().await;
   let mut result = Ok(());
   edit_songs(|manager| result = logic::add(&mut manager.songs, song));
   if let Err(err) = result {
      toast(err);
   }
}

async fn remove_song(song: &Song) {
   let sid = song.sid();
   if !my_songs().await.iter().any(|known| known.sid() == sid) {
      return toast("You... don't have this song added?");
   }
   open_manager().await;
   edit_songs(|manager| manager.songs.retain(|known| known.sid() != sid));
}

fn preview_button(on: bool) -> Component {
   Component::Button(Button {
      label:    if on { "Stop" } else { "Preview" }.to_owned(),
      icon:     None,
      style:    ButtonStyle::Ghost,
      active:   on,
      disabled: false,
   })
}

/// Turns every button for the preview `key` to Stop, or back.
fn mark_preview(state: &State, key: &str, on: bool) {
   for target in state.targets.values() {
      if let Target::Preview { source, button, .. } = target
         && source.key() == key
      {
         let _ = button.update(&preview_button(on));
      }
   }
}

fn stop_preview() {
   STATE.with_borrow_mut(|state| {
      if let Some(playing) = state.playing.take() {
         mark_preview(state, &playing.key, false);
         if playing.started {
            let _ = play_sound(None, 0);
         }
      }
   });
}

fn still_playing(turn: u64) -> bool {
   STATE.with_borrow(|state| {
      let playing = state.playing.as_ref();
      playing.is_some_and(|playing| playing.turn == turn)
   })
}

async fn play_preview(tag: u32, source: Source) {
   let turn = STATE.with_borrow_mut(|state| {
      state.plays += 1;
      state.playing = Some(Playing {
         key: source.key().to_owned(),
         tag,
         turn: state.plays,
         started: false,
      });
      mark_preview(state, source.key(), true);
      state.plays
   });
   let link = preview_link(source).await;
   let sound = match &link {
      Some(link) => get(link.clone(), Vec::new()).await.filter(ok),
      None => None,
   };
   if !still_playing(turn) {
      return;
   }
   let (Some(link), Some(sound)) = (link, sound) else {
      stop_preview();
      return toast("Failed to play song preview!");
   };
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "clamped"
   )]
   let volume = (LOUDEST * preview_volume()).round() as u8;
   // Discord plays MP3, Ogg and WAV. Apple's previews are none of those, so
   // those open in the browser instead.
   if play_sound(Some(&sound.body), volume).is_err() {
      stop_preview();
      return open_link(&link);
   }
   STATE.with_borrow_mut(|state| {
      if let Some(playing) = &mut state.playing {
         playing.started = true;
      }
   });
   if let Some(length) = audio::duration_ms(&sound.body) {
      sleep(u32::try_from(length).unwrap_or(u32::MAX)).await;
      if still_playing(turn) {
         defer(PLAYED, turn);
      }
   }
}

/// Goes on to the next preview in the same song, like the original.
async fn preview_ended(turn: u64) {
   if !still_playing(turn) {
      return;
   }
   let next = STATE.with_borrow(|state| {
      let tag = state.playing.as_ref()?.tag;
      let Some(Target::Preview { group, .. }) = state.targets.get(&tag) else {
         return None;
      };
      state
         .targets
         .iter()
         .filter_map(|(at, target)| {
            match target {
               Target::Preview {
                  source, group: of, ..
               } if *at > tag && of == group => Some((*at, source.clone())),
               _ => None,
            }
         })
         .min_by_key(|(at, _)| *at)
   });
   stop_preview();
   if let Some((tag, source)) = next {
      play_preview(tag, source).await;
   }
}

fn song_link(index: usize) -> Option<String> {
   STATE.with_borrow(|state| {
      let song = state.manager.as_ref()?.songs.get(index)?.clone();
      cached_render(&song.sid(), state)
         .flatten()
         .and_then(|render| render.head.link.clone())
         .or_else(|| logic::song_link(&song))
   })
}

struct SongSpotlight;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [discord_write, http],
   enabled: false,
   warning: "Signs in to dc.songspotlight.nexpid.xyz with your Discord account, sends it your \
             song list, and asks Spotify, Apple Music, SoundCloud and Tidal for song details",
   description: "Show off songs on your profile",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for SongSpotlight {
   async fn init() -> Result<(), String> {
      define();
      let tokens = load_tokens();
      let tab = add_profile_tab(TAB, "Song Spotlight", 0)
         .map_err(|err| format!("profile tab: {}", err.name()))?;
      STATE.with_borrow_mut(|state| {
         state.tokens = tokens;
         state.tab = Some(tab);
      });
      defer(START, 0);
      Ok(())
   }

   async fn deferred(tag: u32, id: u64) {
      match tag {
         START => get_data().await,
         PLAYED => preview_ended(id).await,
         _ => {},
      }
   }

   async fn setting_changed(_key: String, _value: settings::Value) {
      redraw_profile();
   }

   async fn setting_pressed(key: String) {
      if key == MANAGER_KEY {
         open_manager().await;
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match (tag, event) {
         (TAB, UiEvent::Opened(user)) => open_profile(user).await,
         (TAB, UiEvent::Dismissed) => {
            stop_preview();
            STATE.with_borrow_mut(|state| state.profile = None);
         },
         (LIST_DIALOG, UiEvent::Dismissed) => {
            stop_preview();
            STATE.with_borrow_mut(|state| state.list = None);
         },
         (MANAGER, UiEvent::Dismissed) => STATE.with_borrow_mut(|state| state.manager = None),
         (MORE, UiEvent::Press) => {
            STATE.with_borrow_mut(|state| {
               if let Some(profile) = state.profile.as_mut() {
                  profile.expanded = true;
               }
            });
            redraw_profile();
         },
         (OPEN_ALL, UiEvent::Press) => report(STATE.with_borrow_mut(open_list)),
         (EDIT, UiEvent::Press) => open_manager().await,
         (COPY_JSON, UiEvent::Press) => {
            let songs = STATE.with_borrow(|state| {
               state
                  .profile
                  .as_ref()
                  .map(|profile| songs_json(&profile.songs))
            });
            if let Some(songs) = songs {
               copy(&songs);
               toast("Copied to clipboard!");
            }
         },
         (SIGN_IN, UiEvent::Press) => press_sign_in().await,
         (SIGN_OUT, UiEvent::Press) => {
            delete_tokens();
            redraw_all();
            toast("Successfully signed out!");
         },
         (DELETE, UiEvent::Press) => delete_songs().await,
         (SAVE, UiEvent::Press) => {
            let Some(songs) = manager_songs() else {
               return;
            };
            set_busy(true);
            save_data(songs).await;
            set_busy(false);
         },
         (EXPORT, UiEvent::Press) => {
            if let Some(songs) = manager_songs() {
               copy(&songs_json(&songs));
               toast("Copied to clipboard!");
            }
         },
         (IMPORT, UiEvent::Press) => import_songs().await,
         (ADD, UiEvent::Press) => add_song().await,
         (LINK_INPUT, UiEvent::Input(value)) => {
            STATE.with_borrow_mut(|state| {
               if let Some(manager) = state.manager.as_mut() {
                  manager.link = value;
               }
            });
         },
         (LINK_INPUT, UiEvent::Submit(value)) => {
            STATE.with_borrow_mut(|state| {
               if let Some(manager) = state.manager.as_mut() {
                  manager.link = value;
               }
            });
            add_song().await;
         },
         (IMPORT_INPUT, UiEvent::Input(value) | UiEvent::Submit(value)) => {
            STATE.with_borrow_mut(|state| {
               if let Some(manager) = state.manager.as_mut() {
                  manager.import = value;
               }
            });
         },
         (UP..DOWN, UiEvent::Press) => {
            edit_songs(|manager| {
               logic::shift(&mut manager.songs, (tag - UP) as usize, true);
            })
         },
         (DOWN..REMOVE, UiEvent::Press) => {
            edit_songs(|manager| {
               logic::shift(&mut manager.songs, (tag - DOWN) as usize, false);
            })
         },
         (REMOVE..COPY_LINK, UiEvent::Press) => {
            let index = (tag - REMOVE) as usize;
            edit_songs(|manager| {
               if index < manager.songs.len() {
                  manager.songs.remove(index);
               }
            });
            toast("Removed song!");
         },
         (COPY_LINK..TARGET, UiEvent::Press) => {
            match song_link((tag - COPY_LINK) as usize) {
               Some(link) => {
                  copy(&link);
                  toast("Copied link!");
               },
               None => toast("No link for this song yet"),
            }
         },
         (TARGET.., UiEvent::Press) => press_target(tag).await,
         _ => {},
      }
   }
}
