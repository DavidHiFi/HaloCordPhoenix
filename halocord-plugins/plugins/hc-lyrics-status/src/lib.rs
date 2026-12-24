mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::{
   Activity,
   Bridge,
   Line,
   Pacer,
   Source,
};
use sunbird::plugin::{
   discord::get as read,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   gateway::{
      Filter,
      GatewayError,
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
   storage,
   types::{
      Icon,
      Place,
   },
   ui::{
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      Panel,
      PanelButton,
      PanelProgress,
      UserPanel,
      add_user_panel,
      mount,
      toast,
   },
};
use sunbird_sdk::Slot;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Player {
   #[choice(value = "auto", label = "Whichever is playing (Dopamine, TIDAL, Spotify)")]
   Auto,
   #[choice(value = "dopamine", label = "Dopamine")]
   Dopamine,
   #[choice(value = "spotify", label = "Spotify")]
   Spotify,
   #[choice(value = "tidal", label = "TIDAL")]
   Tidal,
   #[choice(value = "any", label = "Any music activity")]
   AnyMusic,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "format",
      title = "Status format",
      description = "What your status says. {lyrics} is the line, {song} the title, {artist} the artist",
      default = "\u{1f3b5} {lyrics}"
   )]
   format:                 String,
   #[setting(
      key = "source",
      title = "Music player",
      description = "Whose song to show lyrics for",
      default = Player::Auto
   )]
   source:                 Player,
   #[setting(
      key = "dopamineAppId",
      title = "Dopamine app id",
      description = "The id Dopamine shows its activity under; change it only for a patched Dopamine",
      default = "826521040275636325"
   )]
   dopamine_app_id:        String,
   #[setting(
      key = "dopamineBridgePort",
      title = "Dopamine bridge port",
      description = "The local port a patched Dopamine answers on (its DOPAMINE_DISCORD_PORT)",
      default = 35499.0
   )]
   dopamine_bridge_port:   f64,
   #[setting(
      key = "dopamineCovers",
      title = "Album covers",
      description = "Look the song's cover up on iTunes and show it in the panel",
      default = true
   )]
   dopamine_covers:        bool,
   #[setting(
      key = "customMessageOnStop",
      title = "Set a message when the music stops",
      description = "When the song stops, set the message below; left empty it clears your status",
      default = true
   )]
   custom_message_on_stop: bool,
   #[setting(
      key = "customMessage",
      title = "Message when stopped",
      description = "Your status while nothing plays. Empty clears it",
      default = ""
   )]
   custom_message:         String,
   #[setting(
      key = "lastStatusOnStop",
      title = "Put my old status back",
      description = "When the song stops, restore the status you had before the lyrics. Wins over the message above",
      default = false
   )]
   last_status_on_stop:    bool,
   #[setting(
      key = "showPanelButton",
      title = "Button by your name",
      description = "A button by your name that turns Lyrics Status on and off",
      default = true
   )]
   show_panel_button:      bool,
   #[setting(
      key = "songPanel",
      title = "Show the song panel",
      description = "A panel above your account with the song, the line, and buttons to pause lyrics or nudge their timing",
      default = true
   )]
   song_panel:             bool,
   #[setting(
      key = "lyricDelay",
      title = "Lyric timing (ms)",
      description = "Moves every song's lyrics later (positive) or earlier (negative)",
      default = 0.0
   )]
   lyric_delay:            f64,
   #[setting(
      key = "delayStep",
      title = "Timing step (ms)",
      description = "How far the panel's earlier and later buttons move one song's lyrics",
      default = 250.0
   )]
   delay_step:             f64,
   #[setting(
      key = "saveInterval",
      title = "Seconds between status saves",
      description = "Discord refuses faster saves; 3 is the least allowed",
      default = 5.0
   )]
   save_interval:          f64,
   #[setting(
      key = "lrclibUrl",
      title = "Lyrics server",
      description = "An LrcLib server to fetch synced lyrics from",
      default = "https://lrclib.net"
   )]
   lrclib_url:             String,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Sessions,
   Fetch,
   Run,
   Save,
   Cover,
   Bridge,
   Toggle,
   Earlier,
   Later,
   Switch,
}

/// The original's icon.
const NOTE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"><path fill="currentColor" d="M8.65 1.51A2 2 0 0 0 6 3.41v9.88A3.98 3.98 0 0 0 4.5 13C2.57 13 1 14.34 1 16s1.57 3 3.5 3S8 17.66 8 16V5.4l11 3.81v7.08a3.98 3.98 0 0 0-1.5-.29c-1.93 0-3.5 1.34-3.5 3s1.57 3 3.5 3 3.5-1.34 3.5-3V7.03c0-.74-.47-1.4-1.18-1.65L8.65 1.51Z"/></svg>"##;
/// [`NOTE`] struck through, as the original draws it while off.
const NOTE_OFF: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"><mask id="line"><rect width="24" height="24" fill="#ffffff"/><line x1="22" y1="2" x2="2" y2="22" stroke="#000000" stroke-width="6" stroke-linecap="round"/></mask><g mask="url(#line)"><path fill="currentColor" d="M8.65 1.51A2 2 0 0 0 6 3.41v9.88A3.98 3.98 0 0 0 4.5 13C2.57 13 1 14.34 1 16s1.57 3 3.5 3S8 17.66 8 16V5.4l11 3.81v7.08a3.98 3.98 0 0 0-1.5-.29c-1.93 0-3.5 1.34-3.5 3s1.57 3 3.5 3 3.5-1.34 3.5-3V7.03c0-.74-.47-1.4-1.18-1.65L8.65 1.51Z"/></g><line x1="22" y1="2" x2="2" y2="22" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg>"##;

/// The most songs whose lyrics are remembered; past it the list starts again.
const LYRICS_CAP: usize = 200;
/// The most covers remembered.
const COVERS_CAP: usize = 500;
/// The most per-song timing nudges kept in storage.
const DELAYS_CAP: usize = 500;
/// How long a failed lyrics fetch waits before trying again, and how many tries a song gets.
const RETRY_MS: u32 = 15_000;
const TRIES: u32 = 3;
/// How long a paused song is remembered, so it carries on from where it was.
const PAUSE_KEEP_MS: u64 = 30 * 60_000;
/// The farthest a timing nudge goes either way.
const DELAY_LIMIT: i64 = 60_000;
/// How often the Dopamine bridge is asked what plays, and how long its last answer counts.
const BRIDGE_MS: u32 = 3000;
const BRIDGE_KEEP_MS: u64 = 5000;
/// A song start that moved less than this is the same start read twice.
const SEEK_MS: u64 = 500;
/// Sent to LrcLib and iTunes, which ask clients to name themselves.
const AGENT: &str = "lyrics-status-plugin/0.1";

struct Track {
   key:     String,
   song:    String,
   artist:  String,
   started: u64,
   end:     Option<u64>,
   /// `None` while fetching, empty when the song has no synced lyrics.
   lines:   Option<Vec<Line>>,
   shown:   Option<Option<usize>>,
   tries:   u32,
}

#[derive(Default)]
struct State {
   hooks:      Vec<Subscription>,
   panel:      Option<UserPanel>,
   button:     Option<(Node, Mounted)>,
   /// Bumped on every song change or stop; a timer for an older one ends itself.
   generation: u64,
   track:      Option<Track>,
   /// What Discord last said the account is doing.
   activities: Vec<Activity>,
   /// What the Dopamine bridge last said, and when.
   bridge:     Option<(Bridge, u64)>,
   /// The song that stopped, and how far it had played, so a resume carries on.
   paused:     Option<(String, u64, u64)>,
   lyrics:     HashMap<String, Vec<Line>>,
   covers:     HashMap<String, Option<String>>,
   delays:     HashMap<String, i64>,
   /// The newest status body waiting to be saved.
   want:       Option<String>,
   saving:     bool,
   sent:       Option<String>,
   pacer:      Pacer,
   /// A lyric is in the status, so stopping should take it out.
   wrote:      bool,
   /// Read the status the person had before the first lyric goes in.
   capture:    bool,
   warned:     bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn log(text: &str) {
   write(Level::Info, text);
}

fn active() -> bool {
   storage::get("active").is_none_or(|v| v != "false")
}

fn source(player: Player) -> Source {
   match player {
      Player::Auto => Source::Auto,
      Player::Dopamine => Source::Dopamine,
      Player::Spotify => Source::Spotify,
      Player::Tidal => Source::Tidal,
      Player::AnyMusic => Source::AnyMusic,
   }
}

fn activity_of(value: &Value) -> Activity {
   let text = |key: &str| value.get(key).and_then(|v| v.text()).unwrap_or_default();
   let stamp = |key: &str| {
      value
         .get("timestamps")
         .and_then(|t| t.get(key))
         .and_then(|v| v.unsigned())
         .map(logic::stamp_ms)
   };
   Activity {
      app:     value.get("application_id").and_then(|v| v.unsigned()),
      name:    text("name"),
      kind:    value.get("type").and_then(|v| v.unsigned()).unwrap_or(0),
      details: text("details"),
      state:   text("state"),
      start:   stamp("start"),
      end:     stamp("end"),
   }
}

/// Every activity across the account's sessions.
fn activities(json: &Value) -> Vec<Activity> {
   let mut sessions = json.items();
   if sessions.is_empty() {
      sessions = json.get("sessions").map(|s| s.items()).unwrap_or_default();
   }
   sessions
      .iter()
      .flat_map(|session| session.get("activities").map(|a| a.items()).unwrap_or_default())
      .map(|a| activity_of(&a))
      .take(64)
      .collect()
}

fn delay_for(state: &State, key: &str) -> i64 {
   let global = logic::signed(Options::load().lyric_delay, DELAY_LIMIT);
   global + state.delays.get(key).copied().unwrap_or(0)
}

fn save_delays(delays: &HashMap<String, i64>) {
   let body = delays
      .iter()
      .map(|(key, ms)| format!("{}:{ms}", logic::quote(key)))
      .collect::<Vec<_>>()
      .join(",");
   if storage::set("delays", &format!("{{{body}}}")).is_err() {
      log("could not keep the timing nudges");
   }
}

fn load_delays() -> HashMap<String, i64> {
   storage::get("delays")
      .and_then(|text| Value::parse(&text))
      .map(|json| json.entries())
      .unwrap_or_default()
      .into_iter()
      .filter_map(|(key, value)| Some((key, value.integer()?.clamp(-DELAY_LIMIT, DELAY_LIMIT))))
      .take(DELAYS_CAP)
      .collect()
}

/// Queues `body` for the next save, replacing any older one still waiting.
fn queue(body: String) {
   let start = STATE.with_borrow_mut(|state| {
      state.want = Some(body);
      !std::mem::replace(&mut state.saving, true)
   });
   if start {
      defer(Hook::Save.into(), 0);
   }
}

/// Takes the lyric out of the status the way the settings say, once a lyric went in.
fn stopped() {
   if !STATE.with_borrow_mut(|state| std::mem::take(&mut state.wrote)) {
      return;
   }
   storage::delete("wrote");
   let options = Options::load();
   if options.last_status_on_stop
      && let Some(original) = storage::get("original")
   {
      storage::delete("original");
      queue(format!("{{\"custom_status\":{original}}}"));
      return;
   }
   if options.custom_message_on_stop {
      queue(logic::status_body(Some(&options.custom_message)));
   }
}

fn button(tag: Hook, label: String, on: bool) -> PanelButton {
   PanelButton { tag: tag.into(), label, icon: None, active: on }
}

/// The button by your name, as the original shows it.
fn look(on: bool) -> Component {
   Component::Button(Button {
      label:    if on { "Disable Lyrics Status" } else { "Enable Lyrics Status" }.to_owned(),
      icon:     Some(Icon::Svg(if on { NOTE } else { NOTE_OFF }.to_owned())),
      style:    if on { ButtonStyle::Icon } else { ButtonStyle::Danger },
      active:   on,
      disabled: false,
   })
}

/// Shows, updates or takes down the button to match the settings.
fn place_button(state: &mut State) {
   if !Options::load().show_panel_button {
      state.button = None;
      return;
   }
   let look = look(active());
   if let Some((node, _)) = &state.button {
      let _ = node.update(&look);
      return;
   }
   let placed = Node::create(Hook::Switch.into(), &look)
      .and_then(|node| mount(Slot::AccountActions.name(), &node).map(|mounted| (node, mounted)));
   match placed {
      Ok(held) => state.button = Some(held),
      Err(err) => log(&format!("no button by your name: {}", err.name())),
   }
}

fn draw(state: &mut State) {
   if state.panel.is_none() {
      state.panel = add_user_panel(None).ok();
   }
   let Some(panel) = &state.panel else { return };
   let options = Options::load();
   let Some(track) = state.track.as_ref().filter(|_| options.song_panel) else {
      panel.update(None);
      return;
   };
   let on = active();
   let line = match (&track.lines, track.shown) {
      _ if !on => "Lyrics paused".to_owned(),
      (None, _) => "Looking for lyrics\u{2026}".to_owned(),
      (Some(lines), _) if lines.is_empty() => "No synced lyrics for this song".to_owned(),
      (Some(lines), Some(Some(i))) => lines[i].text.clone(),
      _ => logic::BREAK.to_owned(),
   };
   let now = now();
   let played = logic::position(now, track.started, delay_for(state, &track.key));
   let progress = track.end.filter(|end| *end > track.started).map(|end| {
      let length = end - track.started;
      PanelProgress {
         value: logic::fraction(played, length),
         start: logic::clock(played),
         end:   logic::clock(length),
      }
   });
   let step = logic::whole(options.delay_step, 10, 10_000);
   let image = if options.dopamine_covers {
      state.covers.get(&track.key).cloned().flatten()
   } else {
      None
   };
   panel.update(Some(&Panel {
      image,
      title: logic::cut(&format!("{} \u{2013} {}", track.song, track.artist), 64),
      subtitle: logic::cut(&line, 64),
      progress,
      buttons: vec![
         button(Hook::Toggle, if on { "Lyrics on" } else { "Lyrics off" }.to_owned(), on),
         button(Hook::Earlier, format!("\u{2212}{step} ms"), false),
         button(Hook::Later, format!("+{step} ms"), false),
      ],
   }));
}

/// A new activity list came in: follow the song, start or stop.
fn follow(found: Option<Activity>) {
   let now = now();
   let options = Options::load();
   let mut stop = false;
   let mut fetch_for = None;
   let mut run_for = None;
   STATE.with_borrow_mut(|state| {
      let Some(found) = found else {
         if let Some(track) = state.track.take() {
            state.paused = Some((track.key, now.saturating_sub(track.started), now));
            state.generation += 1;
         }
         // A lyric left from before a switch-off or restart goes too.
         stop = state.wrote;
         return;
      };
      let key = found.key();
      if let Some(track) = state.track.as_mut().filter(|t| t.key == key) {
         // The same song: a seek moves its start.
         if let Some(start) = found.start
            && start.abs_diff(track.started) > SEEK_MS
         {
            track.started = start;
            track.end = found.end;
            track.shown = None;
            state.generation += 1;
            run_for = Some(state.generation);
         }
         return;
      }
      let started = found.start.unwrap_or_else(|| match &state.paused {
         Some((paused, played, at)) if *paused == key && now.saturating_sub(*at) < PAUSE_KEEP_MS => {
            now.saturating_sub(*played)
         },
         _ => now,
      });
      state.paused = None;
      state.generation += 1;
      let lines = state.lyrics.get(&key).cloned();
      let cached = lines.is_some();
      state.track = Some(Track {
         key: key.clone(),
         song: found.song().to_owned(),
         artist: found.artist().to_owned(),
         started,
         end: found.end,
         lines,
         shown: None,
         tries: 0,
      });
      if cached {
         run_for = Some(state.generation);
      } else {
         fetch_for = Some(state.generation);
      }
      if options.dopamine_covers && !state.covers.contains_key(&key) {
         defer(Hook::Cover.into(), state.generation);
      }
   });
   if stop {
      stopped();
   }
   if let Some(generation) = fetch_for {
      defer(Hook::Fetch.into(), generation);
   }
   if let Some(generation) = run_for {
      defer(Hook::Run.into(), generation);
   }
   STATE.with_borrow_mut(draw);
}

/// Picks the song to follow out of the bridge and Discord's own activities.
fn choose_song() {
   let options = Options::load();
   let dopamine = options.dopamine_app_id.trim().parse().ok();
   let found = STATE.with_borrow(|state| {
      let bridge = state.bridge.as_ref().map(|(bridge, _)| bridge);
      logic::choose(&state.activities, bridge, source(options.source), dopamine)
   });
   follow(found);
}

/// What a patched Dopamine says it plays, or none when nothing answers.
async fn ask_bridge() -> Option<Option<Bridge>> {
   let port = logic::port(Options::load().dopamine_bridge_port);
   let request = Request {
      method:  Method::Get,
      url:     format!("http://127.0.0.1:{port}/current"),
      headers: Vec::new(),
      body:    None,
   };
   let response = fetch(request).await.ok().filter(|response| response.status == 200)?;
   let json = Value::parse(&String::from_utf8_lossy(&response.body))?;
   let text = |key: &str| json.get(key).and_then(|v| v.text()).unwrap_or_default();
   let bridge = Bridge {
      title:   text("title"),
      artists: text("artists"),
      playing: json.get("playing").and_then(|v| v.boolean()).unwrap_or(false),
      start:   json.get("startTime").and_then(|v| v.number()).map_or(0, logic::millis),
   };
   Some((!bridge.title.is_empty() && !bridge.artists.is_empty()).then_some(bridge))
}

/// Keeps asking the bridge, and picks again when its answer changed.
async fn watch_bridge() {
   loop {
      if matches!(Options::load().source, Player::Auto | Player::Dopamine) {
         let answer = ask_bridge().await;
         let now = now();
         let changed = STATE.with_borrow_mut(|state| {
            let before = state.bridge.as_ref().map(|(bridge, _)| bridge.clone());
            let fresh = |(_, at): &(Bridge, u64)| now.saturating_sub(*at) < BRIDGE_KEEP_MS;
            state.bridge = match answer {
               Some(bridge) => bridge.map(|bridge| (bridge, now)),
               None => state.bridge.take().filter(fresh),
            };
            state.bridge.as_ref().map(|(bridge, _)| bridge) != before.as_ref()
         });
         if changed {
            choose_song();
         }
      }
      sleep(BRIDGE_MS).await;
   }
}

async fn get_text(url: String) -> Result<(u16, String), String> {
   let response = fetch(Request {
      method: Method::Get,
      url,
      headers: vec![("User-Agent".to_owned(), AGENT.to_owned())],
      body: None,
   })
   .await
   .map_err(|err| format!("{err:?}"))?;
   Ok((response.status, String::from_utf8_lossy(&response.body).into_owned()))
}

/// A GET that tries once more after a second when the server has a bad moment.
async fn get_twice(url: String) -> Result<(u16, String), String> {
   let first = get_text(url.clone()).await?;
   if first.0 < 500 {
      return Ok(first);
   }
   sleep(1000).await;
   get_text(url).await
}

fn synced(json: &Value) -> Vec<Line> {
   json.get("syncedLyrics")
      .and_then(|v| v.text())
      .map(|text| logic::parse_lrc(&text))
      .unwrap_or_default()
}

/// The song's synced lyrics, empty when LrcLib has none. An error means try again later.
async fn look_up(song: &str, artist: &str) -> Result<Vec<Line>, String> {
   let base = Options::load().lrclib_url;
   let guesses = logic::title_guesses(song);
   for title in guesses.iter().take(4) {
      let (status, body) = get_twice(logic::get_url(&base, title, artist)).await?;
      match status {
         200 => {
            let lines = Value::parse(&body).map(|json| synced(&json)).unwrap_or_default();
            if !lines.is_empty() {
               return Ok(lines);
            }
         },
         404 => {},
         other => return Err(format!("LrcLib said {other}")),
      }
   }
   let Some(first) = guesses.first() else { return Ok(Vec::new()) };
   let (status, body) = get_twice(logic::search_url(&base, first, artist)).await?;
   if status != 200 {
      return Err(format!("LrcLib search said {status}"));
   }
   let wanted: Vec<String> = guesses.iter().map(|t| logic::simplify(t)).collect();
   let found = Value::parse(&body)
      .map(|json| json.items())
      .unwrap_or_default()
      .into_iter()
      .take(20)
      .find(|item| {
         let name = item.get("trackName").and_then(|v| v.text()).unwrap_or_default();
         wanted.contains(&logic::simplify(&logic::clean_title(&name))) && !synced(item).is_empty()
      });
   Ok(found.map(|item| synced(&item)).unwrap_or_default())
}

/// The playing song's key, title and artist, while it is still `key` when one is given.
fn playing(key: Option<&str>) -> Option<(String, String, String)> {
   STATE.with_borrow(|state| {
      state
         .track
         .as_ref()
         .filter(|t| key.is_none_or(|k| k == t.key))
         .map(|t| (t.key.clone(), t.song.clone(), t.artist.clone()))
   })
}

/// Fetches the lyrics of the song playing when `generation` began. A seek or a nudge while it
/// runs does not lose the answer: it lands on the song by its key.
async fn fetch_lyrics(generation: u64) {
   if STATE.with_borrow(|state| state.generation != generation) {
      return;
   }
   let Some((key, song, artist)) = playing(None) else { return };
   let result = look_up(&song, &artist).await;
   let next = STATE.with_borrow_mut(|state| {
      let same = state.track.as_ref().is_some_and(|t| t.key == key);
      match result {
         Ok(lines) => {
            logic::cap(&mut state.lyrics, LYRICS_CAP);
            state.lyrics.insert(key.clone(), lines.clone());
            let track = state.track.as_mut().filter(|_| same)?;
            track.lines = Some(lines);
            Some((Hook::Run, 0))
         },
         Err(err) => {
            log(&format!("lyrics fetch failed: {err}"));
            let track = state.track.as_mut().filter(|_| same)?;
            track.tries += 1;
            if track.tries >= TRIES {
               track.lines = Some(Vec::new());
               return Some((Hook::Run, 0));
            }
            Some((Hook::Fetch, RETRY_MS))
         },
      }
   });
   let Some((hook, wait)) = next else { return };
   if wait > 0 {
      sleep(wait).await;
      if playing(Some(&key)).is_none() {
         return;
      }
   }
   let generation = STATE.with_borrow(|state| state.generation);
   defer(hook.into(), generation);
}

/// Shows each line as it comes, sleeping until the next one. Ends when the song changes.
async fn run(generation: u64) {
   loop {
      let step = STATE.with_borrow_mut(|state| {
         if state.generation != generation {
            return None;
         }
         let delay = state.track.as_ref().map(|t| delay_for(state, &t.key)).unwrap_or(0);
         let track = state.track.as_mut()?;
         let lines = track.lines.as_ref()?;
         if lines.is_empty() {
            return Some((None, None, true));
         }
         let played = logic::position(now(), track.started, delay);
         let index = logic::line_at(lines, played);
         let changed = track.shown != Some(index);
         track.shown = Some(index);
         let text = index.map_or("", |i| lines[i].text.as_str());
         let status = changed.then(|| {
            let options = Options::load();
            logic::render(&options.format, text, &track.song, &track.artist)
         });
         let wait = logic::next_at(lines, index).map(|at| at.saturating_sub(played) + 20);
         Some((status, wait, false))
      });
      let Some((status, wait, none)) = step else { return };
      if none {
         stopped();
         STATE.with_borrow_mut(draw);
         return;
      }
      if let Some(status) = status {
         if active() {
            STATE.with_borrow_mut(|state| {
               if !state.wrote {
                  state.capture = true;
                  // Remembered, so a lyric left by a switch-off is cleared on the next start.
                  let _ = storage::set("wrote", "true");
               }
               state.wrote = true;
            });
            queue(logic::status_body(Some(&status)));
         }
         STATE.with_borrow_mut(draw);
      }
      let Some(wait) = wait else { return };
      sleep(u32::try_from(wait.min(3_600_000)).unwrap_or(3_600_000)).await;
   }
}

/// Reads the status the person had, once, before a lyric replaces it.
async fn capture() {
   if !Options::load().last_status_on_stop || storage::get("original").is_some() {
      return;
   }
   match read("/users/@me/settings".to_owned()).await {
      Ok(response) if response.status == 200 => {
         let original = Value::parse(&response.body)
            .and_then(|json| json.get("custom_status"))
            .map_or_else(|| "null".to_owned(), |status| status.to_text());
         if storage::set("original", &original).is_err() {
            log("could not keep the old status");
         }
      },
      Ok(response) => log(&format!("reading the status said {}", response.status)),
      Err(err) => log(&format!("reading the status failed: {err:?}")),
   }
}

/// Saves the newest waiting status, paced, until none waits.
async fn save() {
   loop {
      let wait = STATE.with_borrow(|state| state.pacer.wait(now()));
      if wait > 0 {
         sleep(u32::try_from(wait).unwrap_or(60_000)).await;
         continue;
      }
      let Some((body, first)) = STATE.with_borrow_mut(|state| {
         let Some(body) = state.want.take() else {
            state.saving = false;
            return None;
         };
         Some((body, std::mem::take(&mut state.capture)))
      }) else {
         return;
      };
      if STATE.with_borrow(|state| state.sent.as_deref() == Some(body.as_str())) {
         continue;
      }
      if first {
         capture().await;
      }
      let interval = logic::whole(Options::load().save_interval, logic::MIN_SAVE_S, 3600);
      let result = send(Write {
         method: WriteMethod::Patch,
         path:   "/users/@me/settings".to_owned(),
         body:   Some(body.clone()),
      })
      .await;
      let now = now();
      let warn = STATE.with_borrow_mut(|state| match result {
         Ok(response) if (200..300).contains(&response.status) => {
            state.sent = Some(body);
            state.pacer.saved(now, interval);
            None
         },
         Ok(response) if response.status == 429 => {
            let retry = Value::parse(&response.body)
               .and_then(|json| json.get("retry_after"))
               .and_then(|v| v.number());
            state.pacer.limited(now, retry);
            if state.want.is_none() {
               state.want = Some(body);
            }
            None
         },
         Ok(response) => {
            state.pacer.saved(now, interval);
            (!std::mem::replace(&mut state.warned, true))
               .then(|| format!("Discord would not save the status ({})", response.status))
         },
         Err(err) => {
            state.pacer.saved(now, interval);
            log(&format!("saving the status failed: {err:?}"));
            None
         },
      });
      if let Some(warn) = warn {
         log(&warn);
         toast(&warn);
      }
   }
}

async fn find_cover() {
   sleep(1500).await;
   let Some((key, song, artist)) = playing(None) else { return };
   for attempt in 0..TRIES {
      if playing(Some(&key)).is_none() {
         return;
      }
      let url = logic::cover_search_url(&logic::clean_title(&song), &artist);
      match get_text(url).await {
         Ok((200, body)) => {
            let cover = Value::parse(&body)
               .and_then(|json| json.get("results"))
               .and_then(|r| r.items().into_iter().next())
               .and_then(|first| first.get("artworkUrl100"))
               .and_then(|v| v.text())
               .map(|small| logic::big_cover(&small));
            STATE.with_borrow_mut(|state| {
               logic::cap(&mut state.covers, COVERS_CAP);
               state.covers.insert(key, cover);
               draw(state);
            });
            return;
         },
         Ok((status, _)) => log(&format!("cover search said {status}")),
         Err(err) => log(&format!("cover search failed: {err}")),
      }
      if attempt + 1 < TRIES {
         sleep(RETRY_MS).await;
      }
   }
}

fn nudge(by: i64) {
   STATE.with_borrow_mut(|state| {
      let Some(key) = state.track.as_ref().map(|t| t.key.clone()) else { return };
      let ms = (state.delays.get(&key).copied().unwrap_or(0) + by).clamp(-DELAY_LIMIT, DELAY_LIMIT);
      if !state.delays.contains_key(&key) && state.delays.len() >= DELAYS_CAP {
         state.delays.clear();
      }
      if ms == 0 {
         state.delays.remove(&key);
      } else {
         state.delays.insert(key, ms);
      }
      save_delays(&state.delays);
      if let Some(track) = state.track.as_mut() {
         track.shown = None;
      }
      state.generation += 1;
      defer(Hook::Run.into(), state.generation);
      toast(&format!("Lyrics for this song moved to {ms:+} ms"));
   });
}

fn toggle() {
   let on = !active();
   if storage::set("active", if on { "true" } else { "false" }).is_err() {
      toast("Could not save that");
      return;
   }
   if on {
      STATE.with_borrow_mut(|state| {
         if let Some(track) = state.track.as_mut() {
            track.shown = None;
         }
         state.generation += 1;
         defer(Hook::Run.into(), state.generation);
      });
   } else {
      stopped();
   }
   STATE.with_borrow_mut(|state| {
      place_button(state);
      draw(state);
   });
}

struct LyricsStatus;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, http, discord_read, discord_write],
   enabled: false,
   warning: "Changes your custom status every few seconds while music plays",
   description: "Shows the line of the song you are playing in Dopamine, TIDAL or Spotify as your custom status, with synced lyrics from LrcLib",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for LyricsStatus {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let hooks = match subscribe(Hook::Sessions.into(), "SESSIONS_REPLACE", all) {
         Ok(hook) => vec![hook],
         Err(GatewayError::NotInThisBuild) => {
            log("SESSIONS_REPLACE is not in this Discord build; no song can be seen");
            toast("Lyrics Status can't see what you play in this Discord build");
            Vec::new()
         },
         Err(err) => return Err(format!("SESSIONS_REPLACE: {}", err.name())),
      };
      let panel = add_user_panel(None).ok();
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.panel = panel;
         state.delays = load_delays();
         state.wrote = storage::get("wrote").is_some();
         place_button(state);
      });
      defer(Hook::Bridge.into(), 0);
      Ok(())
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      let list = activities(&payload.json());
      STATE.with_borrow_mut(|state| state.activities = list);
      choose_song();
   }

   async fn deferred(tag: Hook, id: u64) {
      match tag {
         Hook::Fetch => fetch_lyrics(id).await,
         Hook::Run => run(id).await,
         Hook::Save => save().await,
         Hook::Cover => find_cover().await,
         Hook::Bridge => watch_bridge().await,
         Hook::Sessions | Hook::Toggle | Hook::Earlier | Hook::Later | Hook::Switch => {},
      }
   }

   async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
      if !matches!(event, UiEvent::Press) {
         return;
      }
      let step = i64::from(logic::whole(Options::load().delay_step, 10, 10_000));
      match tag {
         Hook::Toggle | Hook::Switch => toggle(),
         Hook::Earlier => nudge(-step),
         Hook::Later => nudge(step),
         _ => {},
      }
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {
      STATE.with_borrow_mut(|state| {
         if let Some(track) = state.track.as_mut() {
            track.shown = None;
         }
         state.generation += 1;
         defer(Hook::Run.into(), state.generation);
         place_button(state);
         draw(state);
      });
      choose_song();
   }

   async fn account_switched(_user: u64) {
      STATE.with_borrow_mut(|state| {
         state.generation += 1;
         state.track = None;
         state.activities.clear();
         state.bridge = None;
         state.paused = None;
         state.want = None;
         state.sent = None;
         state.wrote = false;
         state.capture = false;
         draw(state);
      });
      // The old status belongs to the other account.
      storage::delete("original");
      storage::delete("wrote");
   }
}
