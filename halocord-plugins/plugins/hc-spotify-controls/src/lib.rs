mod logic;
#[path = "../../shared/window.rs"]
mod window;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::Repeat;
use sunbird::plugin::{
   discord::get,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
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
   types::{
      Icon,
      Place,
   },
   ui::{
      Choice,
      Component,
      Dialog,
      DialogSize,
      Image,
      Mounted,
      Node,
      Panel,
      PanelButton,
      PanelProgress,
      Slider,
      SliderMark,
      Space,
      Text,
      TextStyle,
      UiError,
      UserPanel,
      add_user_panel,
      choose,
      copy,
      open_dialog,
      open_url,
      toast,
   },
};

const SHUFFLE: u32 = 1;
const PREVIOUS: u32 = 2;
const PLAY: u32 = 3;
const NEXT: u32 = 4;
const REPEAT: u32 = 5;
const MORE: u32 = 6;
const SESSIONS: u32 = 10;
const READY: u32 = 11;
const TICK: u32 = 20;
const REFRESH: u32 = 21;
const VOLUME_SEND: u32 = 22;
const COVER: u32 = 30;
const VOLUME: u32 = 31;
const SLIDER: u32 = 32;
const PLAYER: &str = "https://api.spotify.com/v1/me/player";
/// Discord's Spotify tokens last an hour; this one is fetched again a little
/// before.
const TOKEN_LIFE: u64 = 50 * 60 * 1000;
/// Spotify takes a moment to show a press in what it reports.
const SETTLE: u32 = 700;
/// How long the volume slider rests before Spotify is told, so a drag is one
/// change.
const VOLUME_WAIT: u32 = 250;
const COVER_SIZE: u32 = 512;

// Material Symbols Rounded, the same shapes the original player draws.
const PLAY_ICON: &str = "M8 17.175V6.825q0-.425.3-.713t.7-.287q.125 0 .263.037t.262.113l8.15 \
                         5.175q.225.15.338.375t.112.475t-.112.475t-.338.375l-8.15 \
                         5.175q-.125.075-.262.113T9 18.175q-.4 0-.7-.288t-.3-.712";
const PAUSE_ICON: &str = "M16 19q-.825 0-1.412-.587T14 17V7q0-.825.588-1.412T16 5t1.413.588T18 \
                          7v10q0 .825-.587 1.413T16 19m-8 0q-.825 0-1.412-.587T6 \
                          17V7q0-.825.588-1.412T8 5t1.413.588T10 7v10q0 .825-.587 1.413T8 19";
const PREVIOUS_ICON: &str = "M6 17V7q0-.425.288-.712T7 6t.713.288T8 7v10q0 .425-.288.713T7 \
                             18t-.712-.288T6 17m10.45-.375l-6.2-4.15q-.225-.15-.337-.362T9.8 \
                             12t.113-.475t.337-.375l6.2-4.15q.125-.075.263-.112T17 6.85q.4 0 \
                             .7.288t.3.712v8.3q0 .425-.3.713t-.7.287q-.125 0-.263-.038t-.287-.112";
const NEXT_ICON: &str = "M16 17V7q0-.425.288-.712T17 6t.713.288T18 7v10q0 .425-.288.713T17 \
                         18t-.712-.288T16 17m-8.45-.375q-.15.075-.288.113T7 16.85q-.4 \
                         0-.7-.288t-.3-.712v-8.3q0-.425.3-.712t.7-.288q.125 0 \
                         .263.038t.287.112l6.2 4.15q.225.15.338.375t.112.475t-.112.475t-.338.375z";
const REPEAT_ICON: &str =
   "m6.825 18l.9.9q.3.3.288.7t-.313.7q-.3.275-.7.288t-.7-.288l-2.6-2.6q-.15-.15-.213-.325T3.426 \
    17t.063-.375t.212-.325l2.6-2.6q.3-.3.7-.287t.7.312q.275.3.288.7t-.288.7l-.875.875H17v-3q0-.\
    425.288-.712T18 12t.713.288T19 13v3q0 .825-.587 1.413T17 18zm10.35-10H7v3q0 .425-.288.713T6 \
    12t-.712-.288T5 11V8q0-.825.588-1.412T7 \
    6h10.175l-.9-.9q-.3-.3-.287-.7t.312-.7q.3-.275.7-.288t.7.288l2.6 \
    2.6q.15.15.213.325t.062.375t-.062.375t-.213.325l-2.6 \
    2.6q-.3.3-.7.288t-.7-.313q-.275-.3-.288-.7t.288-.7z";
const REPEAT_ONE_ICON: &str =
   "M11.5 10.5H11q-.325 0-.537-.213t-.213-.537t.213-.537T11 9h1q.425 0 .713.288T13 10v4.25q0 \
    .325-.213.538T12.25 15t-.537-.213t-.213-.537zM6.825 \
    18l.9.9q.3.3.288.7t-.313.7q-.3.275-.7.288t-.7-.288l-2.6-2.6q-.15-.15-.213-.325T3.426 \
    17t.063-.375t.212-.325l2.6-2.6q.3-.3.7-.287t.7.312q.275.3.288.7t-.288.7l-.875.875H17v-3q0-.\
    425.288-.712T18 12t.713.288T19 13v3q0 .825-.587 1.413T17 18zm10.35-10H7v3q0 .425-.288.713T6 \
    12t-.712-.288T5 11V8q0-.825.588-1.412T7 \
    6h10.175l-.9-.9q-.3-.3-.287-.7t.312-.7q.3-.275.7-.288t.7.288l2.6 \
    2.6q.15.15.213.325t.062.375t-.062.375t-.213.325l-2.6 \
    2.6q-.3.3-.7.288t-.7-.313q-.275-.3-.288-.7t.288-.7z";
const SHUFFLE_ICON: &str = "M15 20q-.425 0-.712-.288T14 19t.288-.712T15 \
                            18h1.6l-3.175-3.175q-.3-.3-.3-.712t.3-.713t.713-.3t.712.3L18 \
                            16.575V15q0-.425.288-.712T19 14t.713.288T20 15v4q0 .425-.288.713T19 \
                            20zm-10.3-.3q-.275-.275-.275-.7t.275-.7L16.6 6H15q-.425 \
                            0-.712-.288T14 5t.288-.712T15 4h4q.425 0 .713.288T20 5v4q0 \
                            .425-.288.713T19 10t-.712-.288T18 9V7.4L6.1 \
                            19.3q-.275.275-.7.275t-.7-.275m-.025-9.975q-.3-.3-.3-.712t.3-.713t.\
                            713-.3t.712.3L10.3 8.2q.3.3.3.713t-.3.712t-.712.3t-.713-.3z";
const MORE_ICON: &str = "M6 14q-.825 0-1.412-.587T4 12t.588-1.412T6 10t1.413.588T8 12t-.587 \
                         1.413T6 14m6 0q-.825 0-1.412-.587T10 12t.588-1.412T12 10t1.413.588T14 \
                         12t-.587 1.413T12 14m6 0q-.825 0-1.412-.587T16 12t.588-1.412T18 \
                         10t1.413.588T20 12t-.587 1.413T18 14";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "useSpotifyUris",
      title = "Open Spotify URIs instead of Spotify URLs",
      description = "Open Spotify URIs instead of Spotify URLs. Will only work if you have \
                     Spotify installed and might not work on all platforms",
      default = false
   )]
   use_spotify_uris:  bool,
   #[setting(
      key = "previousButtonRestartsTrack",
      title = "Restart currently playing track when pressing the previous button if playtime is \
               >3s",
      description = "Restart currently playing track when pressing the previous button if \
                     playtime is >3s",
      default = true
   )]
   previous_restarts: bool,
   #[setting(
      key = "liveTime",
      title = "Count the time up",
      description = "Move the progress bar every second while a song plays",
      default = true
   )]
   live_time:         bool,
   #[setting(
      key = "showCover",
      title = "Show album art",
      description = "Draw the album cover beside the song",
      default = true
   )]
   show_cover:        bool,
}

#[derive(Clone, Default)]
struct Named {
   name: String,
   /// Like `/artist/<id>`, empty for local files.
   path: String,
}

#[derive(Clone, Default)]
struct Track {
   song:    Named,
   artists: Vec<Named>,
   album:   Named,
   cover:   Option<String>,
   length:  u64,
}

#[derive(Clone, Default)]
struct Player {
   track:    Option<Track>,
   playing:  bool,
   shuffle:  bool,
   repeat:   Repeat,
   volume:   u32,
   device:   Option<String>,
   active:   bool,
   /// Where the song was when Spotify last said, and when that was.
   position: u64,
   at:       u64,
}

impl Player {
   fn position(&self, time: u64) -> u64 {
      let length = self.track.as_ref().map_or(0, |track| track.length);
      logic::position(self.position, self.at, time, self.playing, length)
   }
}

#[derive(Default)]
struct State {
   panel:       Option<UserPanel>,
   hooks:       Vec<Subscription>,
   token:       Option<(String, u64)>,
   player:      Option<Player>,
   fingerprint: String,
   /// Bumped whenever a new tick loop starts, so an older loop stops at its
   /// next wake.
   turn:        u64,
   cover:       Option<Mounted>,
   volume:      Option<VolumeWindow>,
   /// Bumped on every move of the slider, so only the last one is sent.
   volume_turn: u64,
}

struct VolumeWindow {
   label:   Node,
   _slider: Node,
   _dialog: Mounted,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn svg(path: &str) -> Option<Icon> {
   Some(Icon::Svg(format!(
      "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path \
       fill=\"currentColor\" d=\"{path}\"/></svg>"
   )))
}

fn button(tag: u32, label: &str, icon: &str, active: bool) -> PanelButton {
   PanelButton {
      tag,
      label: label.to_owned(),
      icon: svg(icon),
      active,
   }
}

fn panel(player: &Player, options: &Options) -> Option<Panel> {
   let track = player.track.as_ref().filter(|_| player.active)?;
   let position = player.position(now());
   let artists: Vec<String> = track
      .artists
      .iter()
      .map(|artist| artist.name.clone())
      .collect();
   let (play_label, play_icon) = if player.playing {
      ("Pause", PAUSE_ICON)
   } else {
      ("Play", PLAY_ICON)
   };
   let repeat_icon = if player.repeat == Repeat::Track {
      REPEAT_ONE_ICON
   } else {
      REPEAT_ICON
   };
   Some(Panel {
      image:    track.cover.clone().filter(|_| options.show_cover),
      title:    track.song.name.clone(),
      subtitle: logic::subtitle(&artists, &track.album.name),
      progress: Some(PanelProgress {
         value: logic::progress(position, track.length),
         start: logic::duration(position),
         end:   logic::duration(track.length),
      }),
      buttons:  vec![
         button(SHUFFLE, "Shuffle", SHUFFLE_ICON, player.shuffle),
         button(PREVIOUS, "Previous", PREVIOUS_ICON, false),
         button(PLAY, play_label, play_icon, false),
         button(NEXT, "Next", NEXT_ICON, false),
         button(REPEAT, "Repeat", repeat_icon, player.repeat != Repeat::Off),
         button(MORE, "More", MORE_ICON, false),
      ],
   })
}

fn draw(state: &mut State) {
   let options = Options::load();
   if state.panel.is_none() {
      state.panel = add_user_panel(None).ok();
   }
   let shown = state
      .player
      .as_ref()
      .and_then(|player| panel(player, &options));
   if let Some(view) = &state.panel {
      view.update(shown.as_ref());
   }
}

/// Starts the once-a-second redraw while a song plays, stopping any older one.
fn restart_tick(state: &mut State) {
   state.turn += 1;
   let playing = state
      .player
      .as_ref()
      .is_some_and(|player| player.playing && player.active);
   if playing && Options::load().live_time {
      defer(TICK, state.turn);
   }
}

async fn discord_json(path: String) -> Result<Value, String> {
   let response = get(path).await.map_err(|err| err.name().to_owned())?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Discord answered {}", response.status));
   }
   Value::parse(&response.body).ok_or_else(|| "Discord sent something unreadable".to_owned())
}

/// The token Discord keeps for the Spotify account linked to it, as Discord's
/// own player uses. It stays in memory only.
async fn token(fresh: bool) -> Result<Option<String>, String> {
   if !fresh {
      let held = STATE.with_borrow(|state| state.token.clone());
      if let Some((token, until)) = held
         && now() < until
      {
         return Ok(Some(token));
      }
   }
   let connections = discord_json("/users/@me/connections".to_owned()).await?;
   let account = connections
      .items()
      .into_iter()
      .find(|each| each.get("type").and_then(|kind| kind.text()).as_deref() == Some("spotify"))
      .and_then(|each| each.get("id")?.text());
   let Some(account) = account else {
      STATE.with_borrow_mut(|state| state.token = None);
      return Ok(None);
   };
   let token = discord_json(format!(
      "/users/@me/connections/spotify/{account}/access-token"
   ))
   .await?
   .get("access_token")
   .and_then(|token| token.text())
   .ok_or_else(|| "Discord gave no Spotify access".to_owned())?;
   STATE.with_borrow_mut(|state| state.token = Some((token.clone(), now() + TOKEN_LIFE)));
   Ok(Some(token))
}

/// One call to Spotify's player, fetching the token again once if Spotify
/// turned it down.
async fn spotify(method: Method, route: &str) -> Result<Option<Vec<u8>>, String> {
   let mut fresh = false;
   loop {
      let Some(token) = token(fresh).await? else {
         return Err("no Spotify account is linked to Discord".to_owned());
      };
      let response = fetch(Request {
         method,
         url: format!("{PLAYER}{route}"),
         headers: vec![("Authorization".to_owned(), format!("Bearer {token}"))],
         body: matches!(method, Method::Put | Method::Post).then(Vec::new),
      })
      .await
      .map_err(|err| format!("{err:?}"))?;
      match response.status {
         401 if !fresh => fresh = true,
         204 => return Ok(None),
         status if (200..300).contains(&status) => return Ok(Some(response.body)),
         status => return Err(format!("Spotify answered {status}")),
      }
   }
}

fn named(value: Option<&Value>, kind: &str) -> Named {
   let Some(value) = value else {
      return Named::default();
   };
   Named {
      name: value
         .get("name")
         .and_then(|name| name.text())
         .unwrap_or_default(),
      path: value
         .get("id")
         .and_then(|id| id.text())
         .map(|id| format!("/{kind}/{id}"))
         .unwrap_or_default(),
   }
}

#[expect(
   clippy::cast_possible_truncation,
   clippy::cast_sign_loss,
   reason = "a percent"
)]
fn read_player(body: &Value) -> Player {
   let device = body.get("device");
   let track = body.get("item").map(|item| {
      let item = &item;
      let album = item.get("album");
      let cover = album
         .as_ref()
         .and_then(|album| album.get("images"))
         .and_then(|images| images.items().into_iter().next())
         .and_then(|image| image.get("url")?.text());
      Track {
         song: named(Some(item), "track"),
         artists: item
            .get("artists")
            .map(|artists| {
               artists
                  .items()
                  .into_iter()
                  .map(|artist| named(Some(&artist), "artist"))
                  .collect()
            })
            .unwrap_or_default(),
         album: named(album.as_ref(), "album"),
         cover,
         length: item
            .get("duration_ms")
            .and_then(|ms| ms.unsigned())
            .unwrap_or(0),
      }
   });
   Player {
      track,
      playing: body
         .get("is_playing")
         .and_then(|on| on.boolean())
         .unwrap_or(false),
      shuffle: body
         .get("shuffle_state")
         .and_then(|on| on.boolean())
         .unwrap_or(false),
      repeat: Repeat::parse(
         &body
            .get("repeat_state")
            .and_then(|state| state.text())
            .unwrap_or_default(),
      ),
      volume: device
         .as_ref()
         .and_then(|device| device.get("volume_percent")?.number())
         .map_or(0, |volume| volume.clamp(0.0, 100.0) as u32),
      device: device.as_ref().and_then(|device| device.get("id")?.text()),
      active: device
         .as_ref()
         .and_then(|device| device.get("is_active")?.boolean())
         .unwrap_or(false),
      position: body
         .get("progress_ms")
         .and_then(|ms| ms.unsigned())
         .unwrap_or(0),
      at: now(),
   }
}

/// Reads what Spotify is playing and draws it.
async fn refresh() {
   let player = match spotify(Method::Get, "").await {
      Ok(Some(body)) => {
         Value::parse(&String::from_utf8_lossy(&body)).map(|body| read_player(&body))
      },
      Ok(None) => None,
      Err(err) => {
         write(Level::Debug, &format!("spotify: {err}"));
         None
      },
   };
   STATE.with_borrow_mut(|state| {
      state.player = player;
      draw(state);
      restart_tick(state);
   });
}

/// Sends a control, adding the device it plays on as the original does.
async fn control(method: Method, route: &str) {
   let device = STATE.with_borrow(|state| {
      state
         .player
         .as_ref()
         .filter(|player| player.active)
         .and_then(|player| player.device.clone())
   });
   let route = match device {
      Some(device) => {
         let join = if route.contains('?') { '&' } else { '?' };
         format!("{route}{join}device_id={device}")
      },
      None => route.to_owned(),
   };
   if let Err(err) = spotify(method, &route).await {
      write(Level::Warn, &format!("spotify {route}: {err}"));
      toast(&format!("Spotify Controls: {err}"));
   }
   defer(REFRESH, 0);
}

/// Changes what the panel shows straight away, before Spotify confirms it.
fn guess(change: impl FnOnce(&mut Player)) {
   STATE.with_borrow_mut(|state| {
      if let Some(player) = &mut state.player {
         let time = now();
         player.position = player.position(time);
         player.at = time;
         change(player);
      }
      draw(state);
      restart_tick(state);
   });
}

fn open(path: &str) {
   if path.is_empty() {
      return;
   }
   if let Err(err) = open_url(&logic::external(path, Options::load().use_spotify_uris)) {
      toast(&format!("Spotify Controls: {}", err.name()));
   }
}

fn copied(text: &str) {
   copy(text);
   toast("Copied to clipboard!");
}

fn show_cover(url: String) {
   let image = Image {
      url,
      width: COVER_SIZE,
      height: COVER_SIZE,
   };
   let shown = Node::create(COVER, &Component::Image(image)).and_then(|root| {
      open_dialog(
         &Dialog {
            title:    "Album Cover".to_owned(),
            subtitle: None,
            size:     DialogSize::Medium,
         },
         &root,
         None,
      )
   });
   match shown {
      Ok(mounted) => STATE.with_borrow_mut(|state| state.cover = Some(mounted)),
      Err(err) => toast(&format!("Spotify Controls: {}", err.name())),
   }
}

#[derive(Clone)]
enum Pick {
   CopyName(String),
   CopyLink(String),
   Open(String),
   Cover(String),
   Volume,
}

fn row(label: String) -> Choice {
   Choice {
      label,
      icon: None,
      danger: false,
   }
}

async fn more() {
   let Some(player) = STATE.with_borrow(|state| state.player.clone()) else {
      return;
   };
   let Some(track) = player.track.clone() else {
      return;
   };
   let mut picks = Vec::new();
   let mut rows = Vec::new();
   let several = track.artists.len() > 1;
   let mut add = |kind: &str, item: &Named| {
      if item.name.is_empty() {
         return;
      }
      let suffix = if several && kind == "Artist" {
         format!(" ({})", item.name)
      } else {
         String::new()
      };
      rows.push(row(format!("Copy {kind} Name{suffix}")));
      picks.push(Pick::CopyName(item.name.clone()));
      if !item.path.is_empty() {
         rows.push(row(format!("Copy {kind} Link{suffix}")));
         picks.push(Pick::CopyLink(format!(
            "https://open.spotify.com{}",
            item.path
         )));
         rows.push(row(format!("Open {kind} in Spotify{suffix}")));
         picks.push(Pick::Open(item.path.clone()));
      }
   };
   add("Song", &track.song);
   for artist in &track.artists {
      add("Artist", artist);
   }
   add("Album", &track.album);
   if let Some(cover) = &track.cover {
      rows.push(row("View Album Cover".to_owned()));
      picks.push(Pick::Cover(cover.clone()));
   }
   rows.push(row(format!("Volume: {}%", player.volume)));
   picks.push(Pick::Volume);
   let Some(picked) = choose(Some(track.song.name.clone()), None, rows).await else {
      return;
   };
   match picks.get(picked as usize).cloned() {
      Some(Pick::CopyName(text) | Pick::CopyLink(text)) => copied(&text),
      Some(Pick::Open(path)) => open(&path),
      Some(Pick::Cover(url)) => show_cover(url),
      Some(Pick::Volume) => volume(player.volume),
      None => {},
   }
}

/// The volume slider, as a small window: a menu cannot hold one.
fn volume(current: u32) {
   match volume_window(current) {
      Ok(opened) => STATE.with_borrow_mut(|state| state.volume = Some(opened)),
      Err(err) => toast(&format!("Couldn't open the volume: {}", err.name())),
   }
}

fn volume_text(level: u32) -> Component {
   Component::Text(Text {
      value: format!("Volume {level}%"),
      style: TextStyle::Label,
      color: None,
   })
}

fn volume_window(current: u32) -> Result<VolumeWindow, UiError> {
   let label = Node::create(0, &volume_text(current))?;
   #[expect(clippy::cast_precision_loss, reason = "a volume is 0 to 100")]
   let mark = |level: u32| {
      SliderMark {
         value: level as f32,
         label: Some(format!("{level}%")),
      }
   };
   let slider = Node::create_slider(SLIDER, &Slider {
      min:   0.0,
      max:   100.0,
      step:  1.0,
      value: mark(current.min(100)).value,
      marks: vec![mark(0), mark(50), mark(100)],
   })?;
   let root = window::tagged_column(VOLUME, Space::Md, Vec::new())?;
   root.insert(&label, None);
   root.insert(&slider, None);
   let dialog = window::open("Volume", DialogSize::Small, &root, None)?;
   Ok(VolumeWindow {
      label,
      _slider: slider,
      _dialog: dialog,
   })
}

fn volume_moved(level: u32) {
   guess(|player| player.volume = level);
   let turn = STATE.with_borrow_mut(|state| {
      if let Some(open) = &state.volume {
         let _ = open.label.update(&volume_text(level));
      }
      state.volume_turn += 1;
      state.volume_turn
   });
   defer(VOLUME_SEND, turn);
}

/// What the Spotify activity Discord shows for you looks like now, across your
/// sessions.
fn sessions_fingerprint(json: &Value) -> String {
   json
      .items()
      .into_iter()
      .flat_map(|session| {
         session
            .get("activities")
            .map(|list| list.items())
            .unwrap_or_default()
      })
      .find(|activity| {
         activity.get("name").and_then(|name| name.text()).as_deref() == Some("Spotify")
            || activity
               .get("party")
               .and_then(|party| party.get("id")?.text())
               .is_some_and(|id| id.starts_with("spotify:"))
      })
      .map(|activity| {
         let times = activity.get("timestamps");
         let time = |key: &str| times.as_ref().and_then(|times| times.get(key)?.unsigned());
         logic::fingerprint(
            activity
               .get("sync_id")
               .and_then(|id| id.text())
               .as_deref()
               .or(Some("")),
            time("start"),
            time("end"),
         )
      })
      .unwrap_or_default()
}

struct SpotifyControls;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read, http],
   enabled: false,
   warning: "Controls Spotify through the Spotify account linked to your Discord, with the \
             token Discord keeps for it",
   description: "Adds a Spotify player above the account panel",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for SpotifyControls {
   async fn init() -> Result<(), String> {
      let all = || {
         Filter {
            channel: None,
            guild:   None,
            author:  None,
         }
      };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let hooks = vec![
         subscribe(SESSIONS, "SESSIONS_REPLACE", all()).map_err(gateway)?,
         subscribe(READY, "READY", all()).map_err(gateway)?,
      ];
      let panel = add_user_panel(None).ok();
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.panel = panel;
      });
      refresh().await;
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {
      STATE.with_borrow_mut(|state| {
         draw(state);
         restart_tick(state);
      });
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let changed = match tag {
         SESSIONS => {
            let print = sessions_fingerprint(&payload.json());
            STATE.with_borrow_mut(|state| {
               let changed = state.fingerprint != print;
               state.fingerprint = print;
               changed
            })
         },
         READY => true,
         _ => false,
      };
      if changed {
         refresh().await;
      }
   }

   async fn deferred(tag: u32, id: u64) {
      match tag {
         TICK => {
            sleep(1000).await;
            let ended = STATE.with_borrow_mut(|state| {
               if state.turn != id {
                  return false;
               }
               draw(state);
               let ended = state.player.as_ref().is_some_and(|player| {
                  let length = player.track.as_ref().map_or(0, |track| track.length);
                  length > 0 && player.position(now()) >= length
               });
               if !ended {
                  defer(TICK, id);
               }
               ended
            });
            // The song ran out, so Spotify has moved on: read the next one.
            if ended {
               sleep(SETTLE).await;
               refresh().await;
            }
         },
         REFRESH => {
            sleep(SETTLE).await;
            refresh().await;
         },
         VOLUME_SEND => {
            sleep(VOLUME_WAIT).await;
            let level = STATE.with_borrow(|state| {
               (state.volume_turn == id)
                  .then(|| state.player.as_ref().map(|player| player.volume))
                  .flatten()
            });
            if let Some(level) = level {
               control(Method::Put, &format!("/volume?volume_percent={level}")).await;
            }
         },
         _ => {},
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      if tag == COVER {
         if matches!(event, UiEvent::Dismissed) {
            STATE.with_borrow_mut(|state| state.cover = None);
         }
         return;
      }
      if tag == VOLUME {
         if matches!(event, UiEvent::Dismissed) {
            STATE.with_borrow_mut(|state| state.volume = None);
         }
         return;
      }
      if let (SLIDER, UiEvent::Input(value)) = (tag, &event) {
         if let Some(level) = logic::volume(value) {
            volume_moved(level);
         }
         return;
      }
      if !matches!(event, UiEvent::Press) {
         return;
      }
      let Some(player) = STATE.with_borrow(|state| state.player.clone()) else {
         return;
      };
      match tag {
         SHUFFLE => {
            let on = !player.shuffle;
            guess(|player| player.shuffle = on);
            control(Method::Put, &format!("/shuffle?state={on}")).await;
         },
         PREVIOUS => {
            if logic::restarts(player.position(now()), Options::load().previous_restarts) {
               guess(|player| player.position = 0);
               control(Method::Put, "/seek?position_ms=0").await;
            } else {
               control(Method::Post, "/previous").await;
            }
         },
         PLAY => {
            let on = !player.playing;
            guess(|player| player.playing = on);
            control(Method::Put, if on { "/play" } else { "/pause" }).await;
         },
         NEXT => control(Method::Post, "/next").await,
         REPEAT => {
            let next = player.repeat.next();
            guess(|player| player.repeat = next);
            control(Method::Put, &format!("/repeat?state={}", next.name())).await;
         },
         MORE => more().await,
         _ => {},
      }
   }
}
