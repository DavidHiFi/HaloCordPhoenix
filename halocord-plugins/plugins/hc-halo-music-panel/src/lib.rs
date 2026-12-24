mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use sunbird::plugin::{
   discord::get,
   host::{
      current_user,
      defer,
      now,
      sleep,
   },
   http::{
      Method,
      Request,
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
   storage,
   types::{
      Icon,
      Place,
   },
   ui::{
      Panel,
      PanelButton,
      PanelProgress,
      UserPanel,
      add_user_panel,
   },
   voice,
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Refresh {
   #[choice(value = "1000", label = "Fast (1 second)")]
   Fast,
   #[choice(value = "2000", label = "Normal (2 seconds)")]
   Normal,
   #[choice(value = "5000", label = "Eco (5 seconds)")]
   Eco,
}

impl Refresh {
   fn ms(self) -> u32 {
      logic::refresh_ms(match self {
         Self::Fast => "1000",
         Self::Normal => "2000",
         Self::Eco => "5000",
      })
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "showMusic", title = "Music Controls", description = "Spotify, TIDAL and Strawberry above your account: the song, its cover, progress, and previous, play or pause, next", default = true)]
   music:   bool,
   #[setting(key = "otherPlayers", title = "Other players too", description = "Also show another media player (a browser) while it plays and none of the three does", default = false)]
   others:  bool,
   #[setting(key = "showMonitor", title = "Ping and memory line", description = "A row with the ping, Discord's memory and how long it has run", default = true)]
   monitor: bool,
   #[setting(key = "showPing", title = "Connection ping", description = "The voice server's ping during calls, Discord's response time otherwise", default = true)]
   ping:    bool,
   #[setting(key = "showRam", title = "Memory", description = "How much memory Discord holds", default = true)]
   ram:     bool,
   #[setting(key = "showUptime", title = "Uptime", description = "How long Discord has run", default = true)]
   uptime:  bool,
   #[setting(key = "refreshInterval", title = "Refresh", description = "How often the music and the numbers are read", default = Refresh::Normal)]
   refresh: Refresh,
   #[setting(key = "helperPort", title = "Helper port", description = "Where HaloBridge's desktop helper listens (127.0.0.1), the same as HaloBridge's Helper port", default = 47836.0)]
   port:    f64,
}

const PREVIOUS: u32 = 1;
const PLAY: u32 = 2;
const NEXT: u32 = 3;
const TICK: u32 = 10;
const SOON: u32 = 11;
/// Discord's response time is measured this often out of a call.
const PING_EVERY_MS: u64 = 15_000;
const PAIR_HEADER: &str = "X-HaloCord-Sunbird";
const PLUGIN_HEADER: &str = "X-HaloCord-Sunbird-Plugin";
const NAME: &str = "hc-halo-music-panel";
/// The storage key of the challenge the helper has to echo.
const CHALLENGE: &str = "challenge";

// Material Symbols Rounded, as Spotify Controls draws them.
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

#[derive(Clone, Default)]
struct Song {
   /// The player's bus name, which its buttons name.
   player:   String,
   name:     String,
   title:    String,
   artist:   String,
   art:      Option<String>,
   length:   u64,
   /// Where it was when read, and when that was.
   position: u64,
   read:     u64,
   playing:  bool,
}

#[derive(Default)]
struct State {
   music:     Option<UserPanel>,
   monitor:   Option<UserPanel>,
   challenge: String,
   song:      Option<Song>,
   /// Discord's memory (MB) and uptime (s) when read, and when that was.
   discord:   Option<(Option<u64>, Option<u64>, u64)>,
   ping:      Option<(u64, bool)>,
   pinged:    u64,
   /// When the helper, and when the ping, was last asked.
   fetched:   u64,
   measured:  u64,
   turn:      u64,
   /// Whether the helper answered as itself last time, so a change is logged once.
   answered:  Option<bool>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   /// What each panel last got (music, monitor), so an unchanged panel is not sent again:
   /// every update makes Discord lay out the user area anew.
   static SENT: RefCell<[Option<String>; 2]> = const { RefCell::new([None, None]) };
}

/// Sends `shown` to `view` unless it already shows exactly that.
fn show(slot: usize, view: &UserPanel, shown: Option<&Panel>) {
   let key = format!("{shown:?}");
   let fresh = SENT.with_borrow_mut(|sent| {
      let fresh = sent[slot].as_deref() != Some(key.as_str());
      if fresh {
         sent[slot] = Some(key);
      }
      fresh
   });
   if fresh {
      view.update(shown);
   }
}

fn log(level: Level, text: &str) {
   write(level, &format!("{NAME}: {text}"));
}

fn svg(path: &str) -> Option<Icon> {
   Some(Icon::Svg(format!(
      "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path fill=\"currentColor\" d=\"{path}\"/></svg>"
   )))
}

fn button(tag: u32, label: &str, icon: &str) -> PanelButton {
   PanelButton { tag, label: label.to_owned(), icon: svg(icon), active: false }
}

fn music_panel(song: &Song, time: u64) -> Panel {
   let position = logic::position(song.position, song.read, time, song.playing, song.length);
   let (label, icon) = if song.playing { ("Pause", PAUSE_ICON) } else { ("Play", PLAY_ICON) };
   Panel {
      image:    song.art.clone(),
      // One line: the panel's height is fixed for the default text size.
      title:    logic::heading(&song.title, &song.artist, (song.length == 0).then_some(song.name.as_str())),
      subtitle: String::new(),
      progress: (song.length > 0).then(|| PanelProgress {
         value: logic::progress(position, song.length),
         start: logic::duration(position),
         end:   logic::end_label(&logic::duration(song.length), &song.name),
      }),
      buttons:  vec![button(PREVIOUS, "Previous", PREVIOUS_ICON), button(PLAY, label, icon), button(NEXT, "Next", NEXT_ICON)],
   }
}

/// Adds each panel the host does not hold yet, music first: the host keeps panels in the
/// order they were added, and the monitor only follows once the music panel is held.
fn ensure_panels(state: &mut State) {
   if state.music.is_none() {
      state.music = add_user_panel(None).ok();
   }
   if state.music.is_some() && state.monitor.is_none() {
      state.monitor = add_user_panel(None).ok();
   }
}

fn draw(state: &State, options: &Options) {
   let time = now();
   if let Some(view) = &state.music {
      let shown = state.song.as_ref().filter(|_| options.music).map(|song| music_panel(song, time));
      show(0, view, shown.as_ref());
   }
   if let Some(view) = &state.monitor {
      let ping = state.ping.filter(|_| options.ping);
      let (memory, uptime) = match state.discord {
         Some((memory, uptime, read)) => (memory.filter(|_| options.ram), uptime.filter(|_| options.uptime).map(|seconds| seconds + time.saturating_sub(read) / 1000)),
         None => (None, None),
      };
      // One line only: the panel's height is fixed for its title and subtitle at the default
      // text size, so a second line clips at a larger one.
      let line = logic::monitor(ping, memory, uptime);
      let shown = (options.monitor && !line.is_empty()).then(|| Panel {
         image:    None,
         title:    line,
         subtitle: String::new(),
         progress: None,
         buttons:  Vec::new(),
      });
      show(1, view, shown.as_ref());
   }
}

fn redraw() {
   let options = Options::load();
   STATE.with_borrow(|state| draw(state, &options));
}

/// A challenge nobody else can guess: how long short sleeps really take, and the clock.
async fn challenge() -> String {
   use std::hash::{
      BuildHasher,
      Hasher,
   };
   let mut wobble = format!("{}:{}", now(), current_user().unwrap_or(0));
   for _ in 0..24 {
      sleep(1).await;
      wobble.push_str(&now().to_string());
   }
   let half = |domain: u8| {
      let mut hasher = std::hash::RandomState::new().build_hasher();
      hasher.write_u8(domain);
      hasher.write(wobble.as_bytes());
      hasher.finish()
   };
   format!("{:016x}{:016x}", half(1), half(2))
}

fn headers() -> Vec<(String, String)> {
   vec![(PAIR_HEADER.to_owned(), "1".to_owned()), (PLUGIN_HEADER.to_owned(), NAME.to_owned())]
}

/// The helper's answer, only when it proves it runs as you: it echoes the challenge in this
/// plugin's own storage file, from the port asked (Sunbird follows redirects).
fn proven(json: &Value, port: u16) -> bool {
   let challenge = STATE.with_borrow(|state| state.challenge.clone());
   let proof = json.get("proof").and_then(|proof| proof.text()).unwrap_or_default();
   !challenge.is_empty() && proof == challenge && json.get("port").and_then(|port| port.unsigned()) == Some(u64::from(port))
}

fn text(json: &Value, key: &str) -> String {
   json.get(key).and_then(|value| value.text()).unwrap_or_default()
}

fn number(json: &Value, key: &str) -> Option<u64> {
   json.get(key).and_then(|value| value.unsigned())
}

fn song_of(playing: &Value, time: u64) -> Option<Song> {
   if playing.kind() != Kind::Object {
      return None;
   }
   Some(Song {
      player:   text(playing, "player"),
      name:     text(playing, "name"),
      title:    text(playing, "title"),
      artist:   text(playing, "artist"),
      art:      playing.get("artUrl").and_then(|url| url.text()).filter(|url| url.starts_with("https://") || url.starts_with("http://")),
      length:   number(playing, "length").unwrap_or(0),
      position: number(playing, "position").unwrap_or(0),
      read:     time,
      playing:  text(playing, "status") == "Playing",
   })
}

/// Reads what music plays and Discord's numbers from the helper.
async fn read_media(options: &Options) {
   let port = logic::port(options.port);
   let query = if options.others { "?others=1" } else { "" };
   let reply = fetch(Request { method: Method::Get, url: format!("http://127.0.0.1:{port}/sunbird/media{query}"), headers: headers(), body: None }).await;
   let time = now();
   let json = match reply {
      Ok(reply) if reply.status == 200 => Value::parse(&String::from_utf8_lossy(&reply.body)),
      _ => None,
   };
   let json = json.filter(|json| proven(json, port));
   STATE.with_borrow_mut(|state| {
      state.fetched = time;
      let ok = json.is_some();
      if state.answered != Some(ok) {
         log(Level::Info, if ok { "the helper answers" } else { "the helper is not answering as itself; no music shown" });
         state.answered = Some(ok);
      }
      let Some(json) = json else {
         state.song = None;
         state.discord = None;
         return;
      };
      state.song = json.get("playing").and_then(|playing| song_of(&playing, time)).filter(|song| !song.title.is_empty());
      state.discord = json.get("discord").filter(|stats| stats.kind() == Kind::Object).map(|stats| (number(&stats, "memoryMb"), number(&stats, "uptime"), time));
   });
}

/// The voice server's ping in a call; Discord's response time otherwise, every so often.
async fn read_ping() {
   if let Ok(state) = voice::state().await
      && state.connected
      && let Some(ms) = state.ping_ms
   {
      STATE.with_borrow_mut(|state| state.ping = Some((u64::from(ms), true)));
      return;
   }
   let due = STATE.with_borrow(|state| state.ping.is_none_or(|(_, voice)| voice) || now().saturating_sub(state.pinged) >= PING_EVERY_MS);
   if !due {
      return;
   }
   let start = now();
   let answered = get("/gateway".to_owned()).await.is_ok_and(|reply| reply.status < 500);
   let time = now();
   STATE.with_borrow_mut(|state| {
      state.ping = answered.then(|| (time.saturating_sub(start), false));
      state.pinged = time;
   });
}

/// Presses a button on the player shown.
async fn press(action: &str) {
   let Some(song) = STATE.with_borrow(|state| state.song.clone()) else {
      return;
   };
   // Bus names hold only these; anything else would not be the helper's.
   if song.player.is_empty() || !song.player.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
      return;
   }
   let port = logic::port(Options::load().port);
   let mut headers = headers();
   headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
   let reply = fetch(Request {
      method: Method::Post,
      url: format!("http://127.0.0.1:{port}/sunbird/media/{action}"),
      headers,
      body: Some(format!("{{\"player\":\"{}\"}}", song.player).into_bytes()),
   })
   .await;
   match reply {
      Ok(reply) if reply.status == 200 => {},
      Ok(reply) => log(Level::Info, &format!("{action}: the helper answered {}", reply.status)),
      Err(err) => log(Level::Info, &format!("{action}: {err:?}")),
   }
   // Players take a moment to show a press in what they report.
   defer(SOON, 0);
}

fn restart() {
   let turn = STATE.with_borrow_mut(|state| {
      state.turn += 1;
      state.fetched = 0;
      state.measured = 0;
      state.turn
   });
   defer(TICK, turn);
}

struct MusicPanel;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http, discord_read, voice],
   description: "Music Controls for Spotify, TIDAL and Strawberry (MPRIS through HaloBridge's desktop helper) and a ping and memory row, above your account",
   version: "0.1.1",
   author: "SickoHours",
)]
impl Plugin for MusicPanel {
   async fn init() -> Result<(), String> {
      // No panels here: the user area may not exist yet when plugins start, so the
      // tick loop adds them and retries until the host holds them.
      let challenge = challenge().await;
      if storage::set(CHALLENGE, &format!("\"{challenge}\"")).is_err() {
         log(Level::Warn, "could not keep the helper's challenge; no music shown");
      } else {
         STATE.with_borrow_mut(|state| state.challenge = challenge);
      }
      // Storage reaches the disk just behind the call.
      sleep(300).await;
      restart();
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      restart();
   }

   async fn deferred(tag: u32, id: u64) {
      match tag {
         TICK => {
            while STATE.with_borrow(|state| state.turn) == id {
               let options = Options::load();
               let every = u64::from(options.refresh.ms());
               let (fetched, measured, silent) = STATE.with_borrow(|state| (state.fetched, state.measured, state.answered == Some(false)));
               if (options.music || options.monitor) && now().saturating_sub(fetched) >= logic::helper_wait(every, silent) {
                  read_media(&options).await;
               }
               if options.monitor && options.ping && now().saturating_sub(measured) >= every {
                  read_ping().await;
                  STATE.with_borrow_mut(|state| state.measured = now());
               }
               if STATE.with_borrow(|state| state.turn) != id {
                  return;
               }
               STATE.with_borrow_mut(ensure_panels);
               STATE.with_borrow(|state| draw(state, &options));
               sleep(1000).await;
            }
         },
         SOON => {
            sleep(400).await;
            read_media(&Options::load()).await;
            redraw();
         },
         _ => {},
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      if !matches!(event, UiEvent::Press) {
         return;
      }
      match tag {
         PREVIOUS => press("previous").await,
         PLAY => {
            STATE.with_borrow_mut(|state| {
               let time = now();
               if let Some(song) = &mut state.song {
                  song.position = logic::position(song.position, song.read, time, song.playing, song.length);
                  song.read = time;
                  song.playing = !song.playing;
               }
            });
            redraw();
            press("play-pause").await;
         },
         NEXT => press("next").await,
         _ => {},
      }
   }
}
