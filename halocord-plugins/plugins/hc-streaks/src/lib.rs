mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use hcs_logic::{
   json,
   time,
};
use jiff::{
   Timestamp,
   tz::TimeZone,
};
use logic::Streak;
use sunbird::plugin::{
   discord::get,
   discord_write::authorize,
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
   types::Place,
   ui::{
      Decorator,
      Glyph,
      GlyphArt,
      Piece,
      Rendered,
      current_place,
      decorate,
      toast,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

const ACCOUNT: &str = "account";
const ZONE: &str = "timezone";
const ON_SELF: &str = "showOnSelf";
const OUTSIDE_DMS: &str = "showOutsideDMs";
/// The colour settings, elite first and default last, as `logic::tier` reads
/// them.
const COLORS: [(&str, &str, &str); 7] = [
   ("eliteColor", "Elite Streak Color (100+ days)", "#9b39fe"),
   ("diamondColor", "Diamond Streak Color (60+ days)", "#f7409c"),
   (
      "platinumColor",
      "Platinum Streak Color (45+ days)",
      "#856bfe",
   ),
   ("goldColor", "Gold Streak Color (30+ days)", "#f75340"),
   ("silverColor", "Silver Streak Color (14+ days)", "#f57b0b"),
   ("bronzeColor", "Bronze Streak Color (7+ days)", "#b08d57"),
   ("defaultColor", "Default Streak Color (1+ days)", "#f59e0b"),
];

const API_URL: &str = "https://streaks.equicord.org/api";
const CLIENT_ID: u64 = 1_243_063_117_852_835_941;
/// The original's persisted store name, holding a token per signed-in account.
const AUTH: &str = "vc-streaks-auth";

const CREATED: u32 = 1;
const READY: u32 = 2;
const AUTHOR: u32 = 3;
const MEMBER: u32 = 4;
const START: u32 = 5;

const STREAKS_MAX: usize = 5_000;
const CHANNELS_MAX: usize = 2_000;
const ZONES_MAX: usize = 50;
const TOKENS_MAX: usize = 50;

const FIRE: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path \
                    fill=\"currentColor\" fill-rule=\"evenodd\" clip-rule=\"evenodd\" d=\"M3 14a9 \
                    9 0 1 0 18 0c0-2.63-.61-5.22-1.79-7.58L18.2 4.38a.7.7 0 0 0-1.3.18l-.78 \
                    3.9a.66.66 0 0 1-1.27.11L12.22 1.6a.9.9 0 0 0-1.48-.33l-4.2 4.2A12.07 12.07 0 \
                    0 0 3 14Zm9.26-.84a.57.57 0 0 0-1-.23L9.6 15a3.08 3.08 0 1 0 \
                    5.12.48c-.14-.26-.5-.28-.71-.06L13 16.5l-.74-3.34Z\"/></svg>";

/// What a badge needs to know of the channel it draws in.
#[derive(Clone, Copy, Default)]
struct Room {
   /// A DM or a group.
   private:   bool,
   /// A DM's other person, or none for any other channel.
   recipient: Option<u64>,
}

#[derive(Default)]
struct State {
   tokens:   HashMap<String, String>,
   token:    Option<String>,
   /// Streaks by the other person's id.
   streaks:  HashMap<u64, Streak>,
   channels: HashMap<u64, Room>,
   zones:    HashMap<String, TimeZone>,
   local:    Option<String>,
   hooks:    Vec<Subscription>,
   author:   Option<Decorator>,
   member:   Option<Decorator>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn text_setting(key: &str, default: &str) -> String {
   match settings::get(key) {
      settings::Value::Text(text) if !text.trim().is_empty() => text,
      _ => default.to_owned(),
   }
}

fn switched(key: &str, default: bool) -> bool {
   match settings::get(key) {
      settings::Value::Switch(on) => on,
      _ => default,
   }
}

fn switch(key: &str, title: &str, description: &str, default: bool) -> Spec {
   Spec {
      key:         key.to_owned(),
      title:       title.to_owned(),
      description: Some(description.to_owned()),
      kind:        SettingKind::Switch(SwitchSpec {
         default,
         holds: None,
      }),
   }
}

fn define() {
   let mut specs = vec![
      Spec {
         key:         ACCOUNT.to_owned(),
         title:       "Account".to_owned(),
         description: Some(
            "Log in or out of the Streaks API. Pressing it logs in when logged out, and out when \
             logged in"
               .to_owned(),
         ),
         kind:        SettingKind::Button(None),
      },
      Spec {
         key:         ZONE.to_owned(),
         title:       "Timezone".to_owned(),
         description: Some(
            "The zone your days count in, like Australia/Sydney. Blank works it out from this \
             device's clock"
               .to_owned(),
         ),
         kind:        SettingKind::Text(String::new()),
      },
      switch(
         ON_SELF,
         "Show on yourself",
         "Show the streak on your own messages in DMs",
         false,
      ),
      switch(
         OUTSIDE_DMS,
         "Show outside DMs",
         "Show streaks on messages outside DMs",
         true,
      ),
   ];
   specs.extend(COLORS.iter().map(|(key, title, default)| {
      Spec {
         key:         (*key).to_owned(),
         title:       (*title).to_owned(),
         description: Some((*title).to_owned()),
         kind:        SettingKind::Text((*default).to_owned()),
      }
   }));
   settings::define(&specs);
}

fn cell_text(cell: &Cell) -> Option<String> {
   match cell {
      Cell::Text(text) => Some(text.clone()),
      Cell::Integer(number) => Some(number.to_string()),
      _ => None,
   }
}

fn padded(id: u64) -> String {
   format!("{id:020}")
}

fn now_ms() -> i64 {
   i64::try_from(now()).unwrap_or_default()
}

// ---- days and zones
// ---------------------------------------------------------------------------

fn zone(name: &str) -> Option<TimeZone> {
   if let Some(found) = STATE.with_borrow(|state| state.zones.get(name).cloned()) {
      return Some(found);
   }
   let found = jiff::tz::db().get(name).ok()?;
   STATE.with_borrow_mut(|state| {
      if state.zones.len() >= ZONES_MAX {
         state.zones.clear();
      }
      state.zones.insert(name.to_owned(), found.clone());
   });
   Some(found)
}

fn offset(zone: &TimeZone, ms: i64) -> i32 {
   Timestamp::from_millisecond(ms).map_or(0, |at| zone.to_offset_info(at).offset().seconds())
}

/// The day at `ms` in the zone named `name`, as the API writes days.
fn day_in(name: &str, ms: i64) -> String {
   let seconds = zone(name).map_or(0, |found| offset(&found, ms));
   let civil = time::civil(ms, seconds);
   logic::day(civil.year, civil.month, civil.day)
}

/// This device's zone name. The host only reports offsets, so the first zone
/// keeping the same offsets now and at both solstices stands in for the
/// browser's zone name.
fn local_zone() -> String {
   let chosen = text_setting(ZONE, "");
   if !chosen.is_empty() && zone(&chosen).is_some() {
      return chosen;
   }
   if let Some(found) = STATE.with_borrow(|state| state.local.clone()) {
      return found;
   }
   let at = now_ms();
   let year = time::civil(at, 0).year;
   let moments = [
      at,
      time::to_days(year, 1, 15) * 86_400_000,
      time::to_days(year, 7, 15) * 86_400_000,
   ];
   let mut names: Vec<String> = jiff::tz::db()
      .available()
      .map(|name| name.as_str().to_owned())
      .filter(|name| name.contains('/') && !name.starts_with("Etc/"))
      .collect();
   names.sort();
   let found = names
      .into_iter()
      .find(|name| {
         jiff::tz::db().get(name).is_ok_and(|found| {
            moments.iter().all(|&ms| {
               local_offset(u64::try_from(ms).unwrap_or_default()) == Some(offset(&found, ms))
            })
         })
      })
      .unwrap_or_else(|| "UTC".to_owned());
   STATE.with_borrow_mut(|state| state.local = Some(found.clone()));
   found
}

fn today_in(name: Option<&str>) -> String {
   day_in(
      name.map_or_else(local_zone, str::to_owned).as_str(),
      now_ms(),
   )
}

fn sent_today(streak: &Streak, side_a: bool) -> bool {
   streak.sent_today(side_a, &today_in(streak.zone(side_a)))
}

// ---- sign-in
// ----------------------------------------------------------------------------------

fn load_tokens() -> HashMap<String, String> {
   let Some(value) = storage::get(AUTH).and_then(|raw| Value::parse(&raw)) else {
      return HashMap::new();
   };
   let Some(tokens) = value.get("tokens") else {
      return HashMap::new();
   };
   tokens
      .entries()
      .into_iter()
      .filter_map(|(user, token)| Some((user, token.text()?)))
      .take(TOKENS_MAX)
      .collect()
}

fn store_tokens(state: &State) {
   let tokens = json::object(
      state
         .tokens
         .iter()
         .map(|(user, token)| (user.as_str(), json::string(token))),
   );
   if let Err(err) = storage::set(AUTH, &json::object([("tokens", tokens)])) {
      toast(&format!(
         "Could not save the Streaks sign-in ({})",
         err.name()
      ));
   }
}

/// Picks the signed-in account's token, as the original's `init`.
fn pick_token() {
   STATE.with_borrow_mut(|state| {
      state.token = current_user().and_then(|me| state.tokens.get(&me.to_string()).cloned());
   });
}

fn authorized() -> bool {
   STATE.with_borrow(|state| state.token.is_some())
}

fn set_token(token: String) {
   let Some(me) = current_user() else {
      return;
   };
   STATE.with_borrow_mut(|state| {
      if state.tokens.len() >= TOKENS_MAX && !state.tokens.contains_key(&me.to_string()) {
         state.tokens.clear();
      }
      state.tokens.insert(me.to_string(), token.clone());
      state.token = Some(token);
      store_tokens(state);
   });
}

fn remove(user: u64) {
   STATE.with_borrow_mut(|state| {
      state.tokens.remove(&user.to_string());
      store_tokens(state);
   });
   pick_token();
}

fn expire(token: &str) {
   if STATE.with_borrow(|state| state.token.as_deref() != Some(token)) {
      return;
   }
   let Some(me) = current_user() else {
      return;
   };
   remove(me);
   STATE.with_borrow_mut(|state| state.streaks.clear());
   redraw();
   toast("Streaks authorization expired. Reauthorize in the Streaks plugin settings.");
}

async fn log_in() -> Result<(), String> {
   let redirect = format!("{API_URL}/authorize");
   let location = authorize(CLIENT_ID, redirect.clone(), vec!["identify".to_owned()])
      .await
      .map_err(|err| {
         if err.is_empty() {
            "Authorization cancelled".to_owned()
         } else {
            err
         }
      })?;
   let code = logic::code(&location).ok_or_else(|| "No code in redirect".to_owned())?;
   let response = fetch(Request {
      method:  Method::Get,
      url:     format!("{redirect}?code={code}"),
      headers: Vec::new(),
      body:    None,
   })
   .await
   .map_err(|err| format!("{err:?}"))?;
   if !(200..=299).contains(&response.status) {
      return Err(format!("Request not OK: {}", response.status));
   }
   let token = Value::parse(&String::from_utf8_lossy(&response.body))
      .and_then(|body| body.get("access_token"))
      .and_then(|token| token.text());
   if let Some(token) = token {
      set_token(token);
   }
   Ok(())
}

// ---- the Streaks API
// --------------------------------------------------------------------------

fn parse(value: &Value) -> Option<Streak> {
   let id = |key: &str| {
      let field = value.get(key)?;
      field
         .text()
         .and_then(|text| text.parse().ok())
         .or_else(|| field.unsigned())
   };
   let text = |key: &str| value.get(key).and_then(|field| field.text());
   let flag = |key: &str| {
      value
         .get(key)
         .and_then(|field| field.boolean())
         .unwrap_or(false)
   };
   Some(Streak {
      user_a:       id("user_a_id")?,
      user_b:       id("user_b_id")?,
      count:        value
         .get("count")
         .and_then(|count| count.unsigned())
         .unwrap_or(0),
      today_date:   text("today_date"),
      a_today:      flag("user_a_today"),
      b_today:      flag("user_b_today"),
      zone_a:       text("timezone_a"),
      zone_b:       text("timezone_b"),
      zone_a_known: flag("timezone_a_known"),
      zone_b_known: flag("timezone_b_known"),
      a_activity:   text("user_a_activity_date"),
      b_activity:   text("user_b_activity_date"),
      a_today_date: text("user_a_today_date"),
      b_today_date: text("user_b_today_date"),
   })
}

/// A call to the Streaks API with the account's token. A 401 expires the token.
async fn call(method: Method, path: &str, body: Option<String>) -> Option<Value> {
   let token = STATE.with_borrow(|state| state.token.clone())?;
   let mut headers = vec![("Authorization".to_owned(), format!("Bearer {token}"))];
   if body.is_some() {
      headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
   }
   let request = Request {
      method,
      url: format!("{API_URL}{path}"),
      headers,
      body: body.map(String::into_bytes),
   };
   match fetch(request).await {
      Ok(response) if response.status == 401 => {
         expire(&token);
         None
      },
      Ok(response) if (200..=299).contains(&response.status) => {
         Value::parse(&String::from_utf8_lossy(&response.body))
      },
      Ok(response) => {
         write(
            Level::Warn,
            &format!("Streaks API answered {}", response.status),
         );
         None
      },
      Err(err) => {
         write(Level::Warn, &format!("Streaks API: {err:?}"));
         None
      },
   }
}

fn keep(recipient: u64, value: &Value) {
   let Some(streak) = parse(value) else {
      return;
   };
   STATE.with_borrow_mut(|state| {
      if state.streaks.len() >= STREAKS_MAX && !state.streaks.contains_key(&recipient) {
         return;
      }
      state.streaks.insert(recipient, streak);
   });
   redraw();
}

async fn fetch_all() {
   let Some(list) = call(Method::Get, "/streaks", None).await else {
      return;
   };
   let me = current_user().unwrap_or_default();
   let fresh: HashMap<u64, Streak> = list
      .items()
      .iter()
      .filter_map(parse)
      .map(|streak| (streak.other(me), streak))
      .take(STREAKS_MAX)
      .collect();
   STATE.with_borrow_mut(|state| state.streaks = fresh);
   redraw();
}

async fn update(recipient: u64, sender: u64) {
   let body = json::object([
      ("sender_id", json::string(&sender.to_string())),
      ("timezone", json::string(&local_zone())),
   ]);
   if let Some(value) = call(Method::Post, &format!("/streaks/{recipient}"), Some(body)).await {
      keep(recipient, &value);
   }
}

async fn refresh(recipient: u64) {
   if let Some(value) = call(Method::Get, &format!("/streaks/{recipient}"), None).await {
      keep(recipient, &value);
   }
}

// ---- DMs --------------------------------------------------------------------------------------

/// What `channel` is, from the client's cache.
async fn room(channel: u64) -> Room {
   if let Some(known) = STATE.with_borrow(|state| state.channels.get(&channel).copied()) {
      return known;
   }
   let query = "SELECT json_extract(CAST(v AS TEXT), '$.type'), json_extract(CAST(v AS TEXT), \
                '$.recipient_ids[0]') FROM channels WHERE k = ?";
   let rows = sql(query.to_owned(), vec![format!(
      "{}:{}",
      padded(0),
      padded(channel)
   )])
   .await
   .map(|rows| rows.rows)
   .unwrap_or_default();
   let found = rows.first().map_or_else(Room::default, |row| {
      let parts: Vec<Option<u64>> = row
         .iter()
         .map(|cell| cell_text(cell).and_then(|text| text.parse().ok()))
         .collect();
      match parts[..] {
         [Some(1), recipient] => Room {
            private: true,
            recipient,
         },
         [Some(3), _] => Room {
            private:   true,
            recipient: None,
         },
         _ => Room::default(),
      }
   });
   STATE.with_borrow_mut(|state| {
      if state.channels.len() >= CHANNELS_MAX {
         state.channels.clear();
      }
      state.channels.insert(channel, found);
   });
   found
}

/// The DM channel with `user`, from the client's cache.
async fn dm_with(user: u64) -> Option<u64> {
   let query = "SELECT substr(k, 22) FROM channels WHERE json_extract(CAST(v AS TEXT), '$.type') \
                = 1 AND CAST(json_extract(CAST(v AS TEXT), '$.recipient_ids[0]') AS TEXT) = ? \
                LIMIT 1";
   let rows = sql(query.to_owned(), vec![user.to_string()])
      .await
      .ok()?
      .rows;
   rows
      .first()?
      .first()
      .and_then(cell_text)
      .and_then(|text| text.parse().ok())
}

/// Today's messages in each streak's DM that the API has not counted yet, as
/// the original's backfill after connecting.
async fn backfill() {
   let Some(me) = current_user() else {
      return;
   };
   let local = local_zone();
   let streaks: Vec<Streak> = STATE.with_borrow(|state| state.streaks.values().cloned().collect());
   for streak in streaks {
      let recipient = streak.other(me);
      let Some(channel) = dm_with(recipient).await else {
         continue;
      };
      let (zone_a, zone_b) = streak.backfill_zones(me, &local);
      let at = now_ms();
      let (today_a, today_b) = (day_in(zone_a, at), day_in(zone_b, at));
      let needs_a = !streak.has_activity(true, &today_a);
      let needs_b = !streak.has_activity(false, &today_b);
      if !needs_a && !needs_b {
         continue;
      }
      let Ok(response) = get(format!("/channels/{channel}/messages?limit=100")).await else {
         write(Level::Warn, "Failed to sync recent streak messages");
         continue;
      };
      let Some(list) = Value::parse(&response.body) else {
         continue;
      };
      let (mut sent_a, mut sent_b) = (false, false);
      for message in list.items() {
         let Some(author) = message
            .get("author")
            .and_then(|author| author.get("id"))
            .and_then(|id| id.text())
            .and_then(|id| id.parse::<u64>().ok())
         else {
            continue;
         };
         let Some(sent) = message
            .get("timestamp")
            .and_then(|stamp| stamp.text())
            .and_then(|stamp| stamp.parse::<Timestamp>().ok())
         else {
            continue;
         };
         let ms = sent.as_millisecond();
         if author == streak.user_a && day_in(zone_a, ms) == today_a {
            sent_a = true;
         } else if author == streak.user_b && day_in(zone_b, ms) == today_b {
            sent_b = true;
         }
      }
      if needs_a && sent_a {
         update(recipient, streak.user_a).await;
      }
      if needs_b && sent_b {
         update(recipient, streak.user_b).await;
      }
      if (needs_a && sent_a) || (needs_b && sent_b) {
         refresh(recipient).await;
      }
   }
}

async fn start() {
   pick_token();
   if let Some(channel) = current_place().channel {
      room(channel).await;
   }
   if authorized() {
      fetch_all().await;
      backfill().await;
   }
}

async fn on_message(payload: &Payload) {
   let Some(message) = payload.message() else {
      return;
   };
   let Some(author) = message.author() else {
      return;
   };
   let Some(author_id) = author.id() else {
      return;
   };
   if author.bot() || !authorized() {
      return;
   }
   let Some(channel) = payload.channel() else {
      return;
   };
   let Some(recipient) = room(channel).await.recipient else {
      return;
   };
   let me = current_user();
   let mine = local_zone();
   let cached = STATE.with_borrow(|state| state.streaks.get(&recipient).cloned());
   let (my_flag, their_flag, needs_zone) = match &cached {
      Some(streak) => {
         let me_a = Some(streak.user_a) == me;
         (
            sent_today(streak, me_a),
            sent_today(streak, !me_a),
            streak.needs_zone(me_a, &mine),
         )
      },
      None => (false, false, true),
   };
   if my_flag && their_flag && !needs_zone {
      return;
   }
   let mine_needs = Some(author_id) == me && (!my_flag || needs_zone);
   let theirs_needs = author_id == recipient && (!their_flag || needs_zone);
   if mine_needs || theirs_needs {
      update(recipient, author_id).await;
   }
}

// ---- the badge
// --------------------------------------------------------------------------------

fn redraw() {
   STATE.with_borrow(|state| {
      for decorator in [&state.author, &state.member].into_iter().flatten() {
         decorator.invalidate(None);
      }
   });
}

/// The room on screen, or none before it was looked up or with no channel open.
fn open_room() -> Option<Room> {
   let channel = current_place().channel?;
   STATE.with_borrow(|state| state.channels.get(&channel).copied())
}

/// The badge after `user`'s name on a message.
fn on_message_name(user: u64) -> Option<Rendered> {
   let other = open_room().and_then(|room| room.recipient);
   if current_user() == Some(user) {
      return badge(other.filter(|_| switched(ON_SELF, false))?);
   }
   if other.is_none() && !switched(OUTSIDE_DMS, true) {
      return None;
   }
   badge(user)
}

/// The badge after `user`'s name in the DM list. Server member lists draw through the same
/// place and have none, as in the original.
fn in_dm_list(user: u64) -> Option<Rendered> {
   if current_user() == Some(user) || open_room().is_some_and(|room| !room.private) {
      return None;
   }
   badge(user)
}

fn badge(user: u64) -> Option<Rendered> {
   let streak = STATE.with_borrow(|state| state.streaks.get(&user).cloned())?;
   if streak.count < 1 {
      return None;
   }
   let colors: Vec<String> = COLORS
      .iter()
      .map(|(key, _, default)| text_setting(key, default))
      .collect();
   let colors: [&str; 7] = std::array::from_fn(|at| colors[at].as_str());
   let active = sent_today(&streak, true) && sent_today(&streak, false);
   let color = if active {
      logic::tier(streak.count, &colors)
   } else {
      logic::IDLE
   };
   let argb = logic::argb(color).or_else(|| logic::argb(logic::IDLE));
   Some(Rendered {
      pieces: vec![Piece {
         text:  streak.count.to_string(),
         color: argb,
         icons: vec![Glyph {
            art:   GlyphArt::Svg(FIRE.to_owned()),
            color: argb,
            uri:   None,
         }],
      }],
      tint:   None,
   })
}

struct Streaks;

#[sunbird_sdk::plugin(
   grants: [gateway, discord_read, discord_write, http],
   enabled: false,
   warning: "Logs in to streaks.equicord.org with your Discord account and tells it on which days \
             you and the people you DM send each other messages",
   description: "Shows a streak next to a user when you exchange DMs with them on consecutive \
                 days",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for Streaks {
   async fn init() -> Result<(), String> {
      define();
      let filter = || {
         Filter {
            channel: None,
            guild:   None,
            author:  None,
         }
      };
      let created = subscribe(CREATED, Event::MessageCreate.name(), filter())
         .map_err(|err| err.name().to_owned())?;
      let ready =
         subscribe(READY, Event::Ready.name(), filter()).map_err(|err| err.name().to_owned())?;
      let author = decorate(AUTHOR, Decoration::AuthorName.name(), 0)
         .map_err(|err| write(Level::Warn, &format!("author badge: {}", err.name())))
         .ok();
      let member = decorate(MEMBER, Decoration::MemberName.name(), 0)
         .map_err(|err| write(Level::Warn, &format!("DM list badge: {}", err.name())))
         .ok();
      let tokens = load_tokens();
      STATE.with_borrow_mut(|state| {
         state.tokens = tokens;
         state.hooks = vec![created, ready];
         state.author = author;
         state.member = member;
      });
      defer(START, 0);
      Ok(())
   }

   async fn deferred(tag: u32, _id: u64) {
      if tag == START {
         start().await;
      }
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      match tag {
         CREATED => on_message(payload).await,
         READY => start().await,
         _ => {},
      }
   }

   fn render(tag: u32, id: u64) -> Option<Rendered> {
      match tag {
         AUTHOR => on_message_name(id),
         MEMBER => in_dm_list(id),
         _ => None,
      }
   }

   async fn place_changed(place: Place) {
      if let Some(channel) = place.channel {
         room(channel).await;
      }
      redraw();
   }

   async fn setting_changed(key: String, _value: settings::Value) {
      if key == ZONE {
         STATE.with_borrow_mut(|state| state.local = None);
      }
      redraw();
   }

   async fn setting_pressed(key: String) {
      if key != ACCOUNT {
         return;
      }
      if authorized() {
         if let Some(me) = current_user() {
            remove(me);
         }
         STATE.with_borrow_mut(|state| state.streaks.clear());
         redraw();
         toast("Logged out of the Streaks API");
         return;
      }
      match log_in().await {
         Ok(()) => {
            fetch_all().await;
            if authorized() {
               toast("Logged in to the Streaks API");
            }
         },
         Err(err) => {
            write(Level::Error, &format!("Failed to authorize: {err}"));
            toast(&format!("Failed to authorize: {err}"));
         },
      }
   }
}
