mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
      VecDeque,
   },
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use hcs_logic::{
   json,
   time,
};
use jiff::{
   Timestamp,
   tz::TimeZone,
};
use logic::Kind;
use sunbird::plugin::{
   discord::get,
   discord_write::authorize,
   entities::Message,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
      local_offset,
      now,
      running_on,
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
      self,
      Kind as SettingKind,
      Spec,
      SwitchSpec,
   },
   storage,
   stores::{
      Cell,
      sql,
   },
   types::{
      Place,
      Platform,
   },
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Decorator,
      Dialog,
      DialogSize,
      Input,
      InputStyle,
      MenuTarget,
      MessageAction,
      Mounted,
      Node,
      Piece,
      ProfileTab,
      Rendered,
      Select,
      SelectEntry,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_menu_action,
      add_message_action,
      add_profile_section,
      add_profile_tab,
      choose,
      decorate,
      open_dialog,
      open_page,
      toast,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

const OWN: &str = "showOwnTimezone";
const H24: &str = "twentyFourHourFormat";
const INFO: &str = "showTimezoneInfo";
const HEADER: &str = "showMessageHeaderTime";
const RECIPIENT: &str = "recipientTimezoneInDms";
const PROFILE: &str = "showProfileTime";
const USE_DB: &str = "useDatabase";
const PREFER_DB: &str = "preferDatabaseOverLocal";
const SHOW_LOCAL: &str = "showLocalTimezone";
const DB_URL: &str = "databaseUrl";
const SET_DB: &str = "setDatabaseTimezone";
const RESET_DB: &str = "resetDatabaseTimezone";
const REFRESH_DB: &str = "refreshDatabaseTimezones";

/// The original's DataStore key, so a saved list reads the same.
const SAVED: &str = "vencord-timezones";
const ASKED: &str = "askedTimezone";
const CLIENT_ID: u64 = 1_377_021_506_810_417_173;

const CREATED: u32 = 1;
const HEADER_TIME: u32 = 2;
const SECTION: u32 = 3;
const TAB: u32 = 4;
const MENU: u32 = 5;
const LOOKUP: u32 = 6;
const TICK: u32 = 7;
const ASK: u32 = 8;
const LOAD: u32 = 9;
const LOCAL_ROW: u32 = 10;
const DIALOG: u32 = 20;
const SEARCH: u32 = 21;
const PICK: u32 = 22;
const SAVE: u32 = 23;
const DELETE: u32 = 24;

const SAVED_MAX: usize = 10_000;
const DATABASE_MAX: usize = 200_000;
const AUTHORS_MAX: usize = 20_000;
const CHANNELS_MAX: usize = 2_000;
const ZONES_MAX: usize = 100;
/// Message ids looked up in one cache query.
const BATCH: usize = 200;

struct Picker {
   _dialog:  Mounted,
   select:   Node,
   save:     Node,
   user:     u64,
   database: bool,
   pick:     Option<String>,
   query:    String,
}

struct Page {
   _page: Mounted,
   text:  Node,
   user:  u64,
}

#[derive(Default)]
struct State {
   saved:     HashMap<String, String>,
   database:  HashMap<String, String>,
   /// Each message's author and channel, the oldest dropped first.
   authors:   HashMap<u64, (u64, u64)>,
   order:     VecDeque<u64>,
   /// A DM channel's other person, or none for any other channel.
   channels:  HashMap<u64, Option<u64>>,
   pending:   HashSet<u64>,
   tried:     HashSet<u64>,
   looking:   bool,
   zones:     HashMap<String, TimeZone>,
   cookie:    Option<String>,
   ticking:   u64,
   hooks:     Vec<Subscription>,
   header:    Option<Decorator>,
   section:   Option<Decorator>,
   tab:       Option<ProfileTab>,
   page:      Option<Page>,
   row:       Option<Action>,
   local_row: Option<Action>,
   picker:    Option<Picker>,
   zone_list: Vec<(String, String)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn switch(key: &str, default: bool) -> bool {
   match settings::get(key) {
      settings::Value::Switch(on) => on,
      _ => default,
   }
}

fn database_url() -> String {
   match settings::get(DB_URL) {
      settings::Value::Text(url) => logic::domain(&url),
      _ => logic::domain(""),
   }
}

fn define() {
   let toggle = |key: &str, title: &str, description: &str, default: bool| {
      Spec {
         key:         key.to_owned(),
         title:       title.to_owned(),
         description: Some(description.to_owned()),
         kind:        SettingKind::Switch(SwitchSpec {
            default,
            holds: None,
         }),
      }
   };
   let button = |key: &str, title: &str, description: &str| {
      Spec {
         key:         key.to_owned(),
         title:       title.to_owned(),
         description: Some(description.to_owned()),
         kind:        SettingKind::Button(None),
      }
   };
   settings::define(&[
      toggle(
         OWN,
         "Show Own Timezone",
         "Show own timezone in profiles and message headers",
         true,
      ),
      toggle(H24, "24h Time", "Show time in 24h format", false),
      toggle(
         INFO,
         "Show timezone info",
         "Show timezone info next to time",
         true,
      ),
      toggle(
         HEADER,
         "Show message header time",
         "Show time in message headers",
         true,
      ),
      toggle(
         RECIPIENT,
         "Recipient timezone in DMs",
         "In DMs, show the recipient's timezone on your messages",
         false,
      ),
      toggle(PROFILE, "Show profile time", "Show time in profiles", true),
      toggle(
         USE_DB,
         "Use database",
         "Enable database for getting user timezones",
         true,
      ),
      toggle(
         PREFER_DB,
         "Prefer database over local",
         "Prefer database over local storage for timezones",
         true,
      ),
      toggle(
         SHOW_LOCAL,
         "Show local timezone",
         "Show Local Timezone instead of just local",
         false,
      ),
      Spec {
         key:         DB_URL.to_owned(),
         title:       "Database URL".to_owned(),
         description: Some("Database URL for timezone storage".to_owned()),
         kind:        SettingKind::Text("https://timezone.creations.works".to_owned()),
      },
      button(
         SET_DB,
         "Set Timezone on Database",
         "Set your timezone on the database",
      ),
      button(
         RESET_DB,
         "Reset Database Timezone",
         "Reset your timezone on the database",
      ),
      button(
         REFRESH_DB,
         "Refresh Database Timezones",
         "Load everyone's timezones from the database again",
      ),
   ]);
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value
      .text()
      .and_then(|text| text.parse().ok())
      .or_else(|| value.unsigned())
}

fn cell_text(cell: &Cell) -> Option<String> {
   match cell {
      Cell::Text(text) => Some(text.clone()),
      Cell::Integer(number) => Some(number.to_string()),
      _ => None,
   }
}

// ---- zones
// ------------------------------------------------------------------------------------

fn zone(state: &mut State, name: &str) -> Option<TimeZone> {
   if let Some(found) = state.zones.get(name) {
      return Some(found.clone());
   }
   let found = jiff::tz::db().get(name).ok()?;
   if state.zones.len() >= ZONES_MAX {
      state.zones.clear();
   }
   state.zones.insert(name.to_owned(), found.clone());
   Some(found)
}

/// Seconds east of UTC in `zone` at `ms`, and its tzdb abbreviation.
fn offset(zone: &TimeZone, ms: i64) -> (i32, String) {
   let Ok(at) = Timestamp::from_millisecond(ms) else {
      return (0, String::new());
   };
   let info = zone.to_offset_info(at);
   (info.offset().seconds(), info.abbreviation().to_owned())
}

/// Whether `zone` keeps the same clock as this device. The host names no zone,
/// so the offsets now and at both solstices stand in for the original's zone
/// name match.
fn is_system(zone: &TimeZone, ms: i64) -> bool {
   let year = time::civil(ms, 0).year;
   let moments = [
      ms,
      time::to_days(year, 1, 15) * 86_400_000,
      time::to_days(year, 7, 15) * 86_400_000,
   ];
   moments
      .iter()
      .all(|&at| local_offset(u64::try_from(at).unwrap_or_default()) == Some(offset(zone, at).0))
}

/// The original's display for `user` at `ms`, or none without a known zone.
fn shown(state: &mut State, user: u64, ms: i64, kind: Kind) -> Option<String> {
   let key = user.to_string();
   let name = logic::resolve(
      state.saved.get(&key).map(String::as_str),
      state.database.get(&key).map(String::as_str),
      switch(USE_DB, true),
      switch(PREFER_DB, true),
   )?
   .to_owned();
   let found = zone(state, &name)?;
   let (seconds, abbreviation) = offset(&found, ms);
   let short = time::clock(&time::civil(ms, seconds), switch(H24, false));
   let info = switch(INFO, true);
   let local = info && !switch(SHOW_LOCAL, false) && is_system(&found, ms);
   let label = logic::short_name(&name, &abbreviation, seconds);
   Some(logic::display(&short, &label, info, local, kind))
}

fn piece(text: String) -> Rendered {
   Rendered {
      pieces: vec![Piece {
         text,
         color: None,
         icons: Vec::new(),
      }],
      tint:   None,
   }
}

fn now_ms() -> i64 {
   i64::try_from(now()).unwrap_or_default()
}

// ---- saved zones
// ------------------------------------------------------------------------------

fn load_saved() -> HashMap<String, String> {
   let Some(raw) = storage::get(SAVED) else {
      return HashMap::new();
   };
   let Some(value) = Value::parse(&raw) else {
      return HashMap::new();
   };
   value
      .entries()
      .into_iter()
      .filter_map(|(user, zone)| Some((user, zone.text()?)))
      .take(SAVED_MAX)
      .collect()
}

fn store_saved(state: &State) {
   let body = json::object(
      state
         .saved
         .iter()
         .map(|(user, zone)| (user.as_str(), json::string(zone))),
   );
   if let Err(err) = storage::set(SAVED, &body) {
      toast(&format!("Could not save the timezone ({})", err.name()));
   }
}

fn set_saved(user: u64, zone: Option<String>) {
   STATE.with_borrow_mut(|state| {
      let key = user.to_string();
      match zone {
         Some(zone) if state.saved.len() < SAVED_MAX || state.saved.contains_key(&key) => {
            state.saved.insert(key, zone);
         },
         Some(_) => {
            toast("Too many saved timezones; delete some first");
            return;
         },
         None => {
            state.saved.remove(&key);
         },
      }
      store_saved(state);
   });
   redraw();
}

fn redraw() {
   STATE.with_borrow(|state| {
      if let Some(header) = &state.header {
         header.invalidate(None);
      }
      if let Some(section) = &state.section {
         section.invalidate(None);
      }
   });
   refresh_page();
}

// ---- database
// ---------------------------------------------------------------------------------

async fn request(
   method: Method,
   path: &str,
   body: Option<String>,
) -> Result<(u16, Option<Value>), String> {
   let cookie = STATE.with_borrow(|state| state.cookie.clone());
   let mut headers = vec![("Accept".to_owned(), "application/json".to_owned())];
   if let Some(cookie) = cookie {
      headers.push(("Cookie".to_owned(), cookie));
   }
   if body.is_some() {
      headers.push((
         "Content-Type".to_owned(),
         "application/x-www-form-urlencoded".to_owned(),
      ));
   }
   let url = format!("{}{path}", database_url());
   let response = fetch(Request {
      method,
      url,
      headers,
      body: body.map(String::into_bytes),
   })
   .await
   .map_err(|err| format!("{err:?}"))?;
   Ok((
      response.status,
      Value::parse(&String::from_utf8_lossy(&response.body)),
   ))
}

fn message(json: Option<&Value>, fallback: &str) -> String {
   json
      .and_then(|json| json.get("message"))
      .and_then(|text| text.text())
      .unwrap_or_else(|| fallback.to_owned())
}

async fn load_database() -> bool {
   let Ok((200..=299, Some(list))) = request(Method::Get, "/list", None).await else {
      return false;
   };
   let fresh: HashMap<String, String> = list
      .entries()
      .into_iter()
      .filter_map(|(user, entry)| Some((user, entry.get("timezone")?.text()?)))
      .take(DATABASE_MAX)
      .collect();
   STATE.with_borrow_mut(|state| state.database = fresh);
   redraw();
   true
}

async fn signed_in() -> bool {
   if STATE.with_borrow(|state| state.cookie.is_none()) {
      return false;
   }
   matches!(request(Method::Get, "/me", None).await, Ok((200..=299, _)))
}

/// Discord's own authorize screen for the database's app, then its callback for
/// a session.
async fn sign_in() -> bool {
   let redirect = format!("{}/auth/discord/callback", database_url());
   let location = match authorize(CLIENT_ID, redirect, vec!["identify".to_owned()]).await {
      Ok(location) => location,
      Err(err) => {
         write(Level::Warn, &format!("authorize: {err}"));
         return false;
      },
   };
   let headers = vec![("Accept".to_owned(), "application/json".to_owned())];
   let response = match fetch(Request {
      method: Method::Get,
      url: location,
      headers,
      body: None,
   })
   .await
   {
      Ok(response) => response,
      Err(err) => {
         toast(&format!("Unexpected error during authorization ({err:?})"));
         return false;
      },
   };
   if !(200..=299).contains(&response.status) {
      let json = Value::parse(&String::from_utf8_lossy(&response.body));
      toast(&message(json.as_ref(), "Authorization failed"));
      return false;
   }
   let cookie = logic::cookies(
      response
         .headers
         .iter()
         .map(|(name, value)| (name.as_str(), value.as_str())),
   );
   STATE.with_borrow_mut(|state| state.cookie = cookie);
   toast("Authorization successful!");
   true
}

async fn ensure_signed_in() -> bool {
   signed_in().await || sign_in().await
}

async fn database_set(zone: &str) -> bool {
   if !ensure_signed_in().await {
      return false;
   }
   let body = format!("timezone={}", logic::form(zone));
   match request(Method::Post, "/set", Some(body)).await {
      Ok((200..=299, _)) => {
         toast("Timezone updated successfully!");
         true
      },
      Ok((_, json)) => {
         toast(&message(json.as_ref(), "Failed to set timezone"));
         false
      },
      Err(_) => {
         toast("Failed to set timezone");
         false
      },
   }
}

async fn database_delete() -> bool {
   if !ensure_signed_in().await {
      return false;
   }
   match request(Method::Delete, "/delete", None).await {
      Ok((200..=299, _)) => {
         toast("Timezone deleted successfully!");
         true
      },
      Ok((_, json)) => {
         toast(&message(json.as_ref(), "Failed to delete timezone"));
         false
      },
      Err(_) => {
         toast("Failed to delete timezone");
         false
      },
   }
}

// ---- message authors
// --------------------------------------------------------------------------

fn learn(state: &mut State, message: u64, author: u64, channel: u64) {
   if state.authors.insert(message, (author, channel)).is_none() {
      state.order.push_back(message);
   }
   while state.order.len() > AUTHORS_MAX {
      if let Some(old) = state.order.pop_front() {
         state.authors.remove(&old);
      }
   }
}

fn want(state: &mut State, message: u64) {
   if state.tried.contains(&message) || !state.pending.insert(message) || state.looking {
      return;
   }
   state.looking = true;
   defer(LOOKUP, 0);
}

/// Authors of messages drawn before this plugin saw them, from the client's
/// cache and then the open channel's history.
async fn look_up() {
   loop {
      let batch: Vec<u64> = STATE.with_borrow_mut(|state| {
         let batch: Vec<u64> = state.pending.iter().copied().take(BATCH).collect();
         for message in &batch {
            state.pending.remove(message);
            state.tried.insert(*message);
         }
         if state.tried.len() > AUTHORS_MAX {
            state.tried.clear();
         }
         batch
      });
      if batch.is_empty() {
         break;
      }
      let marks = vec!["?"; batch.len()].join(",");
      let query = format!(
         "SELECT substr(k, 22), json_extract(CAST(v AS TEXT), '$.author.id'), substr(k, 1, 20) \
          FROM messages WHERE substr(k, 22) IN ({marks})"
      );
      let args = batch
         .iter()
         .map(|message| logic::padded(*message))
         .collect();
      let rows = match sql(query, args).await {
         Ok(rows) => rows.rows,
         Err(err) => {
            write(Level::Warn, &format!("message cache: {err}"));
            Vec::new()
         },
      };
      let mut found = HashSet::new();
      STATE.with_borrow_mut(|state| {
         for row in rows {
            let parts: Vec<Option<u64>> = row
               .iter()
               .map(|cell| cell_text(cell).and_then(|text| text.parse().ok()))
               .collect();
            if let [Some(message), Some(author), Some(channel)] = parts[..] {
               learn(state, message, author, channel);
               found.insert(message);
            }
         }
      });
      let missing: Vec<u64> = batch
         .iter()
         .copied()
         .filter(|m| !found.contains(m))
         .collect();
      if let Some(&first) = missing.first() {
         history(first).await;
      }
      let channels: Vec<u64> = STATE.with_borrow(|state| {
         batch
            .iter()
            .filter_map(|message| state.authors.get(message).map(|(_, channel)| *channel))
            .filter(|channel| !state.channels.contains_key(channel))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect()
      });
      dm_channels(&channels).await;
      STATE.with_borrow(|state| {
         if let Some(header) = &state.header {
            for message in &batch {
               header.invalidate(Some(*message));
            }
         }
      });
   }
   STATE.with_borrow_mut(|state| state.looking = false);
}

/// The open channel's messages around `message`, for authors the cache does not
/// hold.
async fn history(message: u64) {
   let Some(channel) = sunbird::plugin::ui::current_place().channel else {
      return;
   };
   let path = format!("/channels/{channel}/messages?around={message}&limit=50");
   let Ok(response) = get(path).await else {
      return;
   };
   let Some(list) = Value::parse(&response.body) else {
      return;
   };
   STATE.with_borrow_mut(|state| {
      for each in list.items() {
         let author = each.get("author").and_then(|author| id(&author, "id"));
         if let (Some(message), Some(author)) = (id(&each, "id"), author) {
            learn(state, message, author, channel);
         }
      }
   });
}

/// Which of `channels` are DMs, and with whom, from the client's cache.
async fn dm_channels(channels: &[u64]) {
   if channels.is_empty() {
      return;
   }
   let marks = vec!["?"; channels.len()].join(",");
   let query = format!(
      "SELECT substr(k, 22), json_extract(CAST(v AS TEXT), '$.type'), json_extract(CAST(v AS \
       TEXT), '$.recipient_ids[0]') FROM channels WHERE k IN ({marks})"
   );
   let args = channels
      .iter()
      .map(|channel| format!("{}:{}", logic::padded(0), logic::padded(*channel)));
   let rows = sql(query, args.collect())
      .await
      .map(|rows| rows.rows)
      .unwrap_or_default();
   STATE.with_borrow_mut(|state| {
      if state.channels.len() + channels.len() > CHANNELS_MAX {
         state.channels.clear();
      }
      for channel in channels {
         state.channels.insert(*channel, None);
      }
      for row in rows {
         let parts: Vec<Option<u64>> = row
            .iter()
            .map(|cell| cell_text(cell).and_then(|text| text.parse().ok()))
            .collect();
         if let [Some(channel), Some(1), recipient] = parts[..] {
            state.channels.insert(channel, recipient);
         }
      }
   });
}

fn header_text(message: u64) -> Option<String> {
   if !switch(HEADER, true) {
      return None;
   }
   STATE.with_borrow_mut(|state| {
      let Some(&(author, channel)) = state.authors.get(&message) else {
         want(state, message);
         return None;
      };
      let recipient = state.channels.get(&channel).copied().flatten();
      let user = logic::whose(
         author,
         current_user(),
         recipient,
         switch(RECIPIENT, false),
         switch(OWN, true),
      )?;
      shown(state, user, logic::sent_at(message), Kind::Message)
   })
}

fn profile_text(user: u64) -> Option<String> {
   if !switch(PROFILE, true) || (current_user() == Some(user) && !switch(OWN, true)) {
      return None;
   }
   STATE.with_borrow_mut(|state| shown(state, user, now_ms(), Kind::Profile))
}

// ---- profile
// ----------------------------------------------------------------------------------

fn refresh_page() {
   let selected = STATE.with_borrow(|s| s.page.as_ref().map(|p| p.user));
   if let Some(id) = selected {
      let heading = text(profile_text(id).unwrap_or_else(|| String::from("No timezone set")), TextStyle::Heading);
      STATE.with_borrow(|s| {
         if let Some(p) = s.page.as_ref().filter(|p| p.user == id) {
            let _ = p.text.update(&heading);
         }
      });
   }
}

fn text(value: String, style: TextStyle) -> Component {
   Component::Text(Text {
      value,
      style,
      color: None,
   })
}

/// The profile tab's page, or on Desktop, which has no profile tabs, a page of
/// its own.
fn show_tab(user: u64, own_page: bool) -> Result<(), UiError> {
   let root = Node::create(TAB, &column())?;
   let value = profile_text(user).unwrap_or_else(|| "No timezone set".to_owned());
   let line = Node::create(TAB, &text(value, TextStyle::Heading))?;
   root.insert(&line, None);
   let set = Node::create(
      MENU,
      &Component::Button(Button {
         label:    "Set Local Timezone".to_owned(),
         icon:     None,
         style:    ButtonStyle::Secondary,
         active:   false,
         disabled: false,
      }),
   )?;
   root.insert(&set, None);
   let mounted = if own_page {
      open_page("Local Time", &root)?
   } else {
      let mounted = STATE.with_borrow(|state| state.tab.as_ref().map(|tab| tab.show(user, &root)));
      let Some(mounted) = mounted else {
         return Ok(());
      };
      mounted?
   };
   STATE.with_borrow_mut(|state| {
      state.page = Some(Page {
         _page: mounted,
         text: line,
         user,
      })
   });
   Ok(())
}

/// Redraws profile times each minute, as the original's clock does, until
/// turned off.
async fn tick(turn: u64) {
   loop {
      sleep(logic::next_minute(now())).await;
      if STATE.with_borrow(|state| state.ticking != turn) {
         return;
      }
      STATE.with_borrow(|state| {
         if let Some(section) = &state.section {
            section.invalidate(None);
         }
      });
      refresh_page();
   }
}

fn start_ticking() {
   STATE.with_borrow_mut(|state| state.ticking += 1);
   if switch(PROFILE, true) {
      let turn = STATE.with_borrow(|state| state.ticking);
      defer(TICK, turn);
   }
}

// ---- picker
// -----------------------------------------------------------------------------------

fn column() -> Component {
   Component::Column(Stack {
      gap:   Space::Md,
      align: Align::Stretch,
      wrap:  false,
   })
}

/// Every zone with its offset now, as the original's list reads.
fn zone_list() -> Vec<(String, String)> {
   let cached = STATE.with_borrow(|state| state.zone_list.clone());
   if !cached.is_empty() {
      return cached;
   }
   let at = now_ms();
   let mut list: Vec<(String, String)> = jiff::tz::db()
      .available()
      .filter_map(|name| {
         let name = name.as_str().to_owned();
         let found = jiff::tz::db().get(&name).ok()?;
         let (seconds, abbreviation) = offset(&found, at);
         let label = format!(
            "{name} ({})",
            logic::short_name(&name, &abbreviation, seconds)
         );
         Some((name, label))
      })
      .collect();
   list.sort();
   STATE.with_borrow_mut(|state| state.zone_list = list.clone());
   list
}

fn select(list: &[(String, String)], query: &str, pick: Option<&str>) -> Select {
   let entries = list
      .iter()
      .filter(|(name, label)| pick == Some(name.as_str()) || logic::matches(label, query))
      .map(|(name, label)| {
         SelectEntry {
            value: name.clone(),
            label: label.clone(),
         }
      })
      .collect();
   Select {
      entries,
      selected: pick.map(str::to_owned),
   }
}

fn save_button(disabled: bool) -> Component {
   Component::Button(Button {
      label: "Save".to_owned(),
      icon: None,
      style: ButtonStyle::Primary,
      active: false,
      disabled,
   })
}

fn system_zone(list: &[(String, String)], at: i64) -> Option<String> {
   let mut state = State::default();
   list
      .iter()
      .map(|(name, _)| name)
      .filter(|name| name.contains('/') && !name.starts_with("Etc/"))
      .find(|name| zone(&mut state, name).is_some_and(|found| is_system(&found, at)))
      .cloned()
}

fn open_picker(user: u64, database: bool) -> Result<(), UiError> {
   let list = zone_list();
   let current = STATE.with_borrow(|state| {
      let key = user.to_string();
      logic::resolve(
         state.saved.get(&key).map(String::as_str),
         state.database.get(&key).map(String::as_str),
         switch(USE_DB, true),
         switch(PREFER_DB, true),
      )
      .map(str::to_owned)
   });
   let pick = current.or_else(|| system_zone(&list, now_ms()));
   let root = Node::create(DIALOG, &column())?;
   root.insert(
      &Node::create(
         DIALOG,
         &text("Select Timezone".to_owned(), TextStyle::Label),
      )?,
      None,
   );
   let search = Node::create(
      SEARCH,
      &Component::Input(Input {
         initial:     String::new(),
         placeholder: "Select a Timezone".to_owned(),
         style:       InputStyle::Search,
         multiline:   false,
      }),
   )?;
   root.insert(&search, None);
   let picker = Node::create_select(PICK, &select(&list, "", pick.as_deref()))?;
   root.insert(&picker, None);
   let footer = Node::create(
      DIALOG,
      &Component::Row(Stack {
         gap:   Space::Sm,
         align: Align::End,
         wrap:  false,
      }),
   )?;
   if !database {
      footer.insert(
         &Node::create(
            DELETE,
            &Component::Button(Button {
               label:    "Delete Timezone".to_owned(),
               icon:     None,
               style:    ButtonStyle::Danger,
               active:   false,
               disabled: false,
            }),
         )?,
         None,
      );
   }
   let save = Node::create(SAVE, &save_button(pick.is_none()))?;
   footer.insert(&save, None);
   let dialog = Dialog {
      title:    "Timezones".to_owned(),
      subtitle: None,
      size:     DialogSize::Small,
   };
   let mounted = open_dialog(&dialog, &root, Some(&footer))?;
   STATE.with_borrow_mut(|state| {
      state.picker = Some(Picker {
         _dialog: mounted,
         select: picker,
         save,
         user,
         database,
         pick,
         query: String::new(),
      });
   });
   Ok(())
}

async fn picker_event(tag: u32, event: UiEvent) {
   match (tag, event) {
      (SEARCH, UiEvent::Input(query) | UiEvent::Submit(query)) => {
         let list = zone_list();
         STATE.with_borrow_mut(|state| {
            if let Some(picker) = &mut state.picker {
               picker.query = query;
               let entries = select(&list, &picker.query, picker.pick.as_deref());
               let _ = picker.select.update_select(&entries);
            }
         });
      },
      (PICK, UiEvent::Input(value)) => {
         STATE.with_borrow_mut(|state| {
            if let Some(picker) = &mut state.picker {
               picker.pick = Some(value);
               let _ = picker.save.update(&save_button(false));
            }
         });
      },
      (SAVE, UiEvent::Press) => {
         let Some((user, database, Some(pick))) = STATE.with_borrow(|state| {
            state
               .picker
               .as_ref()
               .map(|picker| (picker.user, picker.database, picker.pick.clone()))
         }) else {
            return;
         };
         if database {
            if database_set(&pick).await {
               STATE.with_borrow_mut(|state| {
                  state.database.insert(user.to_string(), pick);
               });
               redraw();
            }
         } else {
            set_saved(user, Some(pick));
         }
         STATE.with_borrow_mut(|state| state.picker = None);
      },
      (DELETE, UiEvent::Press) => {
         let user = STATE.with_borrow_mut(|state| state.picker.take().map(|picker| picker.user));
         if let Some(user) = user {
            set_saved(user, None);
         }
      },
      (DIALOG, UiEvent::Dismissed) => STATE.with_borrow_mut(|state| state.picker = None),
      _ => {},
   }
}

// ---- wiring
// -----------------------------------------------------------------------------------

fn mount() {
   let header = decorate(HEADER_TIME, Decoration::MessageHeader.name(), 0)
      .map_err(|err| write(Level::Warn, &format!("message header: {}", err.name())))
      .ok();
   let section = add_profile_section(SECTION, "Local Time", 0).ok();
   let tab = add_profile_tab(TAB, "Local Time", 0).ok();
   let row = add_menu_action(MENU, MenuTarget::User, &MessageAction {
      row:         Choice {
         label:  "Set Local Timezone".to_owned(),
         icon:   None,
         danger: false,
      },
      priority:    0,
      conditional: false,
      children:    Vec::new(),
   })
   .ok();
   let desktop = matches!(
      running_on(),
      Platform::Windows | Platform::Linux | Platform::Macos
   );
   let local_row = desktop
      .then(|| {
         add_message_action(LOCAL_ROW, &MessageAction {
            row:         Choice {
               label:  "Local Time".to_owned(),
               icon:   None,
               danger: false,
            },
            priority:    0,
            conditional: true,
            children:    Vec::new(),
         })
         .ok()
      })
      .flatten();
   STATE.with_borrow_mut(|state| {
      state.local_row = local_row;
      state.header = header;
      state.section = section;
      state.tab = tab;
      state.row = row;
   });
}

struct Timezones;

#[sunbird_sdk::plugin(
   grants: [gateway, discord_read, discord_write, http],
   enabled: false,
   warning: "Loads everyone's saved timezones from timezone.creations.works, and signs in there \
             with your Discord account when you set yours on the database",
   description: "Shows the local time of users in profiles and message headers",
   version: "0.1.2",
   author: "DavidHiFi",
)]
impl Plugin for Timezones {
   async fn init() -> Result<(), String> {
      define();
      let saved = load_saved();
      let created = subscribe(CREATED, Event::MessageCreate.name(), Filter {
         channel: None,
         guild:   None,
         author:  None,
      })
      .map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| {
         state.saved = saved;
         state.hooks = vec![created];
      });
      mount();
      start_ticking();
      if switch(USE_DB, true) {
         defer(LOAD, 0);
      }
      Ok(())
   }

   async fn deferred(tag: u32, id: u64) {
      match tag {
         LOOKUP => look_up().await,
         TICK => tick(id).await,
         LOAD => {
            load_database().await;
            if storage::get(ASKED).is_none() {
               defer(ASK, 0);
            }
         },
         ASK => {
            let _ = storage::set(ASKED, "true");
            let rows = vec![
               Choice {
                  label:  "Set it".to_owned(),
                  icon:   None,
                  danger: false,
               },
               Choice {
                  label:  "Not now".to_owned(),
                  icon:   None,
                  danger: false,
               },
            ];
            let picked = choose(
               Some("Timezones".to_owned()),
               Some("Want to save your timezone to the database?".to_owned()),
               rows,
            )
            .await;
            if picked == Some(0)
               && let Some(me) = current_user()
               && let Err(err) = open_picker(me, true)
            {
               toast(&format!(
                  "Could not open the timezone picker ({})",
                  err.name()
               ));
            }
         },
         _ => {},
      }
   }

   async fn setting_changed(key: String, _value: settings::Value) {
      match key.as_str() {
         PROFILE => start_ticking(),
         USE_DB => {
            if switch(USE_DB, true) {
               load_database().await;
            } else {
               redraw();
            }
         },
         DB_URL => {
            STATE.with_borrow_mut(|state| state.cookie = None);
            if switch(USE_DB, true) {
               load_database().await;
            }
         },
         _ => redraw(),
      }
   }

   async fn setting_pressed(key: String) {
      let Some(me) = current_user() else {
         toast("Not signed in yet");
         return;
      };
      match key.as_str() {
         SET_DB => {
            if let Err(err) = open_picker(me, true) {
               toast(&format!(
                  "Could not open the timezone picker ({})",
                  err.name()
               ));
            }
         },
         RESET_DB => {
            STATE.with_borrow_mut(|state| state.database.remove(&me.to_string()));
            redraw();
            if !database_delete().await {
               toast("Failed to reset database timezone");
            }
         },
         REFRESH_DB => {
            if load_database().await {
               toast("Timezones refreshed successfully!");
            } else {
               toast("Timezones Failed to refresh!");
            }
         },
         _ => {},
      }
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      if let (Some(message), Some(author), Some(channel)) =
         (payload.id(), payload.author(), payload.channel())
      {
         STATE.with_borrow_mut(|state| learn(state, message, author, channel));
      }
   }

   fn render(tag: u32, id: u64) -> Option<Rendered> {
      match tag {
         HEADER_TIME => header_text(id).map(piece),
         SECTION => profile_text(id).map(piece),
         _ => None,
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match (tag, event) {
         (TAB, UiEvent::Opened(user)) => {
            if let Err(err) = show_tab(user, false) {
               write(Level::Warn, &format!("profile tab: {}", err.name()));
            }
         },
         (TAB, UiEvent::Dismissed) => STATE.with_borrow_mut(|state| state.page = None),
         (MENU, UiEvent::Press) => {
            let user = STATE.with_borrow(|state| state.page.as_ref().map(|page| page.user));
            if let Some(user) = user
               && let Err(err) = open_picker(user, false)
            {
               toast(&format!(
                  "Could not open the timezone picker ({})",
                  err.name()
               ));
            }
         },
         (tag, event) => picker_event(tag, event).await,
      }
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      switch(PROFILE, true) && message.author().and_then(|author| author.id()).is_some()
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let Some(user) = message.author().and_then(|author| author.id()) else {
         return;
      };
      if let Err(err) = show_tab(user, true) {
         toast(&format!("Could not open the local time ({})", err.name()));
      }
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, user: u64) {
      if let Err(err) = open_picker(user, false) {
         toast(&format!(
            "Could not open the timezone picker ({})",
            err.name()
         ));
      }
   }
}
