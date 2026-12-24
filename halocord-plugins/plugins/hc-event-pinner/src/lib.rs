mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
   rc::Rc,
};

use exports::sunbird::plugin::ui_handler::Event;
use logic::{
   EXTERNAL,
   LOOP_LIMIT,
   REVERT_LIMIT,
   Snapshot,
   quoted,
};
use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      local_offset,
      now,
      sleep,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   storage,
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Dialog,
      DialogSize,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      Toggle,
      UiError,
      add_menu_action,
      choose,
      current_place,
      mount,
      open_dialog,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "enabled",
      title = "Guard pinned events",
      description = "Make pinned events again when they are deleted, and undo edits on protected ones. Off pauses all of it",
      default = true
   )]
   guard:     bool,
   #[setting(
      key = "shiftMinutes",
      title = "Minutes ahead when late",
      description = "When a deleted event's start has passed, the new one starts this many minutes from now, keeping its length",
      default = 15.0
   )]
   shift:     f64,
   #[setting(
      key = "protectByDefault",
      title = "Protect new pins",
      description = "Newly pinned events start with edit protection on, so changes made by others are undone",
      default = false
   )]
   protect:   bool,
   #[setting(
      key = "trackEdits",
      title = "Follow edits",
      description = "When an unprotected pinned event is edited, save the new version instead of the one from when you pinned it",
      default = true
   )]
   track:     bool,
   #[setting(
      key = "keepCovers",
      title = "Keep cover pictures",
      description = "Save each pinned event's cover picture so a recreated event gets it back",
      default = true
   )]
   covers:    bool,
   #[setting(
      key = "showToasts",
      title = "Show notices",
      description = "Show a notice when an event is made again, an edit is undone, or something fails",
      default = true
   )]
   toasts:    bool,
   #[setting(
      key = "maxLogEntries",
      title = "Log length",
      description = "How many recent actions the log keeps",
      default = 50.0
   )]
   log_size:  f64,
   #[setting(
      key = "deviceTimeZone",
      title = "Use this computer's time zone",
      description = "Show times in this computer's time zone, daylight saving included. Turn off to set one below",
      default = true
   )]
   device:    bool,
   #[setting(
      key = "utcOffset",
      title = "Time zone when not using the computer's",
      description = "Hours ahead of UTC. 11 for Sydney in summer, -5 for New York in winter",
      default = 0.0
   )]
   offset:    f64,
   #[setting(
      key = "headerButton",
      title = "Header bar button",
      description = "A button in the bar above the chat that opens the window for the server you are in",
      default = true
   )]
   header:    bool,
   #[setting(
      key = "menuLabel",
      title = "Menu row label",
      description = "The text of the row on a server's right-click menu",
      default = "Pinned Events"
   )]
   label:     String,
}

impl Options {
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to a small positive range")]
   fn shift(&self) -> u64 {
      self.shift.clamp(1.0, 10_080.0) as u64
   }

   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to a small positive range")]
   fn log_size(&self) -> usize {
      self.log_size.clamp(1.0, 1000.0) as usize
   }

   #[expect(clippy::cast_possible_truncation, reason = "clamped to real time zones")]
   fn offset_minutes(&self) -> i64 {
      let manual = (self.offset.clamp(-14.0, 14.0) * 60.0).round() as i64;
      if self.device { local_offset(now()).map_or(manual, |seconds| i64::from(seconds) / 60) } else { manual }
   }
}

const MENU: u32 = 0;
const DELETED: u32 = 1;
const UPDATED: u32 = 2;
const ROOT: u32 = 3;
const CLOSE: u32 = 4;
const REFRESH: u32 = 5;
const UNPIN_ALL: u32 = 6;
const HEADER: u32 = 7;
/// Row controls are tagged from here: eight per row, in list order.
const ROWS: u32 = 1000;
const PIN: u32 = 0;
const PROTECT: u32 = 1;
const RECREATE: u32 = 2;
const RESUME: u32 = 3;

#[derive(Clone, Debug)]
struct Pin {
   uid:         String,
   event:       u64,
   guild:       u64,
   snapshot:    Snapshot,
   pinned_at:   u64,
   recreations: u32,
   failures:    u32,
   reverts:     u32,
   last:        Option<u64>,
   paused:      bool,
   ended:       bool,
   protect:     bool,
}

#[derive(Clone, Debug)]
struct Entry {
   at:    u64,
   guild: u64,
   name:  String,
   ok:    bool,
   note:  String,
}

/// What a row in the window stands for.
#[derive(Clone, Debug)]
struct Row {
   event:  u64,
   pin:    Option<String>,
   live:   Option<Rc<Value>>,
}

#[derive(Default)]
struct State {
   pins:      Vec<Pin>,
   log:       Vec<Entry>,
   loaded:    bool,
   recent:    HashMap<String, Vec<u64>>,
   reverted:  HashMap<String, Vec<u64>>,
   busy:      HashSet<String>,
   /// The newest edit waiting to be undone, by pin, with a count so only the last one runs.
   waiting:   HashMap<String, (u64, Value)>,
   edits:     u64,
   menu:      Option<Action>,
   header:    Option<(Node, Mounted)>,
   feeds:     Vec<Subscription>,
   dialog:    Option<Mounted>,
   guild:     u64,
   summary:   Option<Node>,
   list:      Option<Node>,
   history:   Option<Node>,
   /// What redraw added, and whether it went in the log rather than the list.
   nodes:     Vec<(bool, Node)>,
   rows:      Vec<Row>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn notify(text: &str) {
   if Options::load().toasts {
      toast(text);
   }
}

fn short(text: &str) -> String {
   if text.chars().count() > 40 { format!("{}...", logic::clip(text, 39)) } else { text.to_owned() }
}

fn number(value: &Value, key: &str) -> Option<u64> {
   value.get(key).and_then(|v| v.unsigned())
}

fn text(value: &Value, key: &str) -> Option<String> {
   value.get(key).and_then(|v| v.text())
}

fn time(value: &Value, key: &str) -> Option<u64> {
   text(value, key).as_deref().and_then(logic::parse_iso)
}

/// A snapshot of a scheduled event as Discord sends it.
fn snapshot(event: &Value, before: Option<&Snapshot>) -> Snapshot {
   #[expect(clippy::cast_possible_truncation, reason = "Discord's small enum numbers")]
   let small = |key: &str| number(event, key).map(|n| n as u32);
   Snapshot {
      name:        text(event, "name").or_else(|| before.map(|s| s.name.clone())).unwrap_or_else(|| "Untitled".to_owned()),
      description: text(event, "description").filter(|d| !d.is_empty()),
      start:       time(event, "scheduled_start_time"),
      end:         time(event, "scheduled_end_time"),
      privacy:     small("privacy_level").unwrap_or(2),
      kind:        small("entity_type").or_else(|| before.map(|s| s.kind)).unwrap_or(EXTERNAL),
      channel:     number(event, "channel_id"),
      location:    event.get("entity_metadata").and_then(|meta| text(&meta, "location")),
      image:       text(event, "image"),
      recurrence:  event.get("recurrence_rule").filter(|rule| rule.text().is_none() && rule.number().is_none()).map(|rule| rule.to_text()).filter(|rule| rule != "null"),
   }
}

fn snapshot_json(s: &Snapshot) -> String {
   let some = |value: Option<String>| value.unwrap_or_else(|| "null".to_owned());
   logic::object(&[
      ("name", quoted(&s.name)),
      ("description", some(s.description.as_deref().map(quoted))),
      ("start", some(s.start.map(|n| n.to_string()))),
      ("end", some(s.end.map(|n| n.to_string()))),
      ("privacy", s.privacy.to_string()),
      ("kind", s.kind.to_string()),
      ("channel", some(s.channel.map(|n| quoted(&n.to_string())))),
      ("location", some(s.location.as_deref().map(quoted))),
      ("image", some(s.image.as_deref().map(quoted))),
      ("recurrence", some(s.recurrence.clone())),
   ])
}

#[expect(clippy::cast_possible_truncation, reason = "Discord's small enum numbers")]
fn snapshot_read(value: &Value) -> Snapshot {
   Snapshot {
      name:        text(value, "name").unwrap_or_default(),
      description: text(value, "description"),
      start:       number(value, "start"),
      end:         number(value, "end"),
      privacy:     number(value, "privacy").unwrap_or(2) as u32,
      kind:        number(value, "kind").unwrap_or(u64::from(EXTERNAL)) as u32,
      channel:     number(value, "channel"),
      location:    text(value, "location"),
      image:       text(value, "image"),
      recurrence:  value.get("recurrence").map(|rule| rule.to_text()).filter(|rule| rule != "null"),
   }
}

fn pin_json(p: &Pin) -> String {
   logic::object(&[
      ("uid", quoted(&p.uid)),
      ("event", quoted(&p.event.to_string())),
      ("guild", quoted(&p.guild.to_string())),
      ("snapshot", snapshot_json(&p.snapshot)),
      ("pinnedAt", p.pinned_at.to_string()),
      ("recreations", p.recreations.to_string()),
      ("failures", p.failures.to_string()),
      ("reverts", p.reverts.to_string()),
      ("last", p.last.map_or_else(|| "null".to_owned(), |n| n.to_string())),
      ("paused", p.paused.to_string()),
      ("ended", p.ended.to_string()),
      ("protect", p.protect.to_string()),
   ])
}

#[expect(clippy::cast_possible_truncation, reason = "counters stay small")]
fn pin_read(value: &Value) -> Option<Pin> {
   let flag = |key: &str| value.get(key).and_then(|v| v.boolean()).unwrap_or(false);
   let count = |key: &str| number(value, key).unwrap_or(0) as u32;
   Some(Pin {
      uid:         text(value, "uid")?,
      event:       number(value, "event")?,
      guild:       number(value, "guild")?,
      snapshot:    snapshot_read(&value.get("snapshot")?),
      pinned_at:   number(value, "pinnedAt").unwrap_or(0),
      recreations: count("recreations"),
      failures:    count("failures"),
      reverts:     count("reverts"),
      last:        number(value, "last"),
      paused:      flag("paused"),
      ended:       flag("ended"),
      protect:     flag("protect"),
   })
}

fn entry_json(e: &Entry) -> String {
   logic::object(&[
      ("at", e.at.to_string()),
      ("guild", quoted(&e.guild.to_string())),
      ("name", quoted(&e.name)),
      ("ok", e.ok.to_string()),
      ("note", quoted(&e.note)),
   ])
}

fn load() {
   if STATE.with_borrow(|state| state.loaded) {
      return;
   }
   let list = |key: &str| storage::get(key).and_then(|json| Value::parse(&json)).map(|v| v.items()).unwrap_or_default();
   let pins = list("pins").iter().filter_map(pin_read).collect();
   let log = list("log")
      .iter()
      .filter_map(|v| {
         Some(Entry {
            at:    number(v, "at")?,
            guild: number(v, "guild")?,
            name:  text(v, "name").unwrap_or_default(),
            ok:    v.get("ok").and_then(|ok| ok.boolean()).unwrap_or(false),
            note:  text(v, "note").unwrap_or_default(),
         })
      })
      .collect();
   STATE.with_borrow_mut(|state| {
      state.pins = pins;
      state.log = log;
      state.loaded = true;
   });
}

fn save() {
   let (pins, log) = STATE.with_borrow(|state| {
      let pins: Vec<String> = state.pins.iter().map(pin_json).collect();
      let log: Vec<String> = state.log.iter().map(entry_json).collect();
      (format!("[{}]", pins.join(",")), format!("[{}]", log.join(",")))
   });
   if storage::set("pins", &pins).is_err() || storage::set("log", &log).is_err() {
      toast("Event Pinner: couldn't save the pins");
   }
}

fn with_pin<T>(uid: &str, f: impl FnOnce(&mut Pin) -> T) -> Option<T> {
   let out = STATE.with_borrow_mut(|state| state.pins.iter_mut().find(|p| p.uid == uid).map(f));
   save();
   out
}

fn find(uid: &str) -> Option<Pin> {
   STATE.with_borrow(|state| state.pins.iter().find(|p| p.uid == uid).cloned())
}

fn by_event(event: u64) -> Option<Pin> {
   STATE.with_borrow(|state| state.pins.iter().find(|p| p.event == event).cloned())
}

fn record(pin: &Pin, ok: bool, note: String) {
   let size = Options::load().log_size();
   STATE.with_borrow_mut(|state| {
      state.log.push(Entry {
         at: now(),
         guild: pin.guild,
         name: pin.snapshot.name.clone(),
         ok,
         note,
      });
      let extra = state.log.len().saturating_sub(size);
      state.log.drain(..extra);
   });
   save();
   redraw();
}

fn failed(pin: &Pin, note: String) {
   with_pin(&pin.uid, |p| p.failures += 1);
   notify(&format!("Couldn't make \"{}\" again: {note}", short(&pin.snapshot.name)));
   record(pin, false, note);
}

fn describe(status: u16, body: &str) -> String {
   let code = Value::parse(body).and_then(|v| number(&v, "code"));
   match (status, code) {
      (403, _) | (_, Some(50_013)) => "you don't have Manage Events there".to_owned(),
      (429, _) => "Discord is rate limiting, try again soon".to_owned(),
      _ => {
         let message = Value::parse(body).and_then(|v| text(&v, "message")).unwrap_or_default();
         format!("HTTP {status} {message}").trim().to_owned()
      },
   }
}

async fn write(method: WriteMethod, path: String, body: Option<String>) -> Result<String, String> {
   match send(Write {
      method,
      path,
      body,
   })
   .await
   {
      Ok(response) if (200..300).contains(&response.status) => Ok(response.body),
      Ok(response) => Err(describe(response.status, &response.body)),
      Err(err) => Err(err.name().to_owned()),
   }
}

async fn events(guild: u64) -> Option<Vec<Value>> {
   let response = get(format!("/guilds/{guild}/scheduled-events")).await.ok()?;
   ((200..300).contains(&response.status)).then(|| Value::parse(&response.body).map(|v| v.items()).unwrap_or_default())
}

/// Saves a cover picture as a data link, so a recreated event gets it back after Discord drops it.
async fn keep_cover(uid: String, event: u64, hash: String) {
   if !Options::load().covers {
      return;
   }
   let request = Request {
      method:  Method::Get,
      url:     format!("https://cdn.discordapp.com/guild-events/{event}/{hash}.png?size=1024"),
      headers: Vec::new(),
      body:    None,
   };
   let Ok(response) = fetch(request).await else {
      return;
   };
   if !(200..300).contains(&response.status) || response.body.is_empty() || response.body.len() > 8 << 20 {
      return;
   }
   let data = format!("data:image/png;base64,{}", logic::base64(&response.body));
   if find(&uid).is_some_and(|p| p.snapshot.image.as_deref() == Some(hash.as_str())) {
      let _ = storage::set(&format!("cover:{uid}"), &quoted(&data));
   }
}

fn cover(uid: &str) -> Option<String> {
   storage::get(&format!("cover:{uid}")).and_then(|json| Value::parse(&json)).and_then(|v| v.text())
}

/// Makes a pinned event again. `by_hand` skips the pause and loop guards.
async fn recreate(uid: String, by_hand: bool) {
   let options = Options::load();
   let go_on = |uid: &str| find(uid).is_some_and(|p| by_hand || (Options::load().guard && !p.paused && !p.ended));
   if !go_on(&uid) || !STATE.with_borrow_mut(|state| state.busy.insert(uid.clone())) {
      return;
   }
   // Another client of yours may be doing the same: a short wait lets one of you adopt the other's.
   sleep(120 + u32::try_from(now() % 600).unwrap_or(0)).await;
   recreate_now(&uid, by_hand, &options, go_on).await;
   STATE.with_borrow_mut(|state| state.busy.remove(&uid));
   redraw();
}

async fn recreate_now(uid: &str, by_hand: bool, options: &Options, go_on: impl Fn(&str) -> bool) {
   let Some(pin) = find(uid).filter(|_| go_on(uid)) else {
      return;
   };
   let check = get(format!("/guilds/{}/scheduled-events/{}", pin.guild, pin.event)).await;
   match check {
      Ok(response) if (200..300).contains(&response.status) => {
         #[expect(clippy::cast_possible_truncation, reason = "Discord's small enum numbers")]
         let status = Value::parse(&response.body).and_then(|v| number(&v, "status")).unwrap_or(0) as u32;
         if logic::ended(status) {
            with_pin(uid, |p| p.ended = true);
         }
         if by_hand {
            notify(&format!("\"{}\" still exists, nothing to make again", short(&pin.snapshot.name)));
         }
         return;
      },
      Ok(response) if response.status == 404 => {},
      _ if by_hand => {},
      _ => {
         failed(&pin, "couldn't check the event was deleted (no access or no connection)".to_owned());
         return;
      },
   }
   if by_hand {
      STATE.with_borrow_mut(|state| state.recent.remove(uid));
      with_pin(uid, |p| {
         p.paused = false;
         p.ended = false;
      });
   } else if !STATE.with_borrow_mut(|state| logic::allow(state.recent.entry(uid.to_owned()).or_default(), now(), LOOP_LIMIT)) {
      with_pin(uid, |p| p.paused = true);
      notify(&format!("\"{}\" paused: it keeps being deleted", short(&pin.snapshot.name)));
      record(&pin, false, "Paused: the event is being deleted too often".to_owned());
      return;
   }
   // Adopt an event another of your clients made in the last minute.
   let taken: HashSet<u64> = STATE.with_borrow(|state| state.pins.iter().map(|p| p.event).collect());
   let at = now();
   let adopted = events(pin.guild).await.unwrap_or_default().into_iter().find(|ev| {
      let id = number(ev, "id").unwrap_or(0);
      !taken.contains(&id)
         && text(ev, "name").as_deref() == Some(pin.snapshot.name.as_str())
         && number(ev, "entity_type") == Some(u64::from(pin.snapshot.kind))
         && at.saturating_sub(logic::snowflake_time(id)) < 60_000
   });
   if !go_on(uid) {
      return;
   }
   let mut notes = Vec::new();
   let (made, start, end, shifted) = if let Some(event) = adopted {
      notes.push("took over a copy already made".to_owned());
      let start = time(&event, "scheduled_start_time").unwrap_or(at);
      (event.to_text(), start, time(&event, "scheduled_end_time"), false)
   } else {
      let plan = logic::schedule(&pin.snapshot, now(), options.shift());
      let picture = cover(uid);
      let rule = pin.snapshot.recurrence.as_deref().and_then(Value::parse).map(|rule| {
         let _ = rule.set("start", &quoted(&logic::iso(plan.start)));
         rule.to_text()
      });
      let path = format!("/guilds/{}/scheduled-events", pin.guild);
      let full = logic::create_body(&pin.snapshot, plan, picture.as_deref(), rule.as_deref(), true);
      let made = match write(WriteMethod::Post, path.clone(), Some(full)).await {
         Ok(body) => body,
         Err(_) if picture.is_some() || rule.is_some() => {
            let lean = logic::create_body(&pin.snapshot, plan, None, None, false);
            match write(WriteMethod::Post, path, Some(lean)).await {
               Ok(body) => {
                  notes.push("made without its cover or repeat".to_owned());
                  body
               },
               Err(err) => return failed(&pin, err),
            }
         },
         Err(err) => return failed(&pin, err),
      };
      if plan.shifted {
         notes.push(format!("start had passed, moved {} min ahead", options.shift()));
      }
      (made, plan.start, plan.end, plan.shifted)
   };
   let made = Value::parse(&made);
   let Some(id) = made.as_ref().and_then(|v| number(v, "id")) else {
      return failed(&pin, "Discord sent back nothing".to_owned());
   };
   let image = made.as_ref().and_then(|v| text(v, "image"));
   let count = with_pin(uid, |p| {
      p.event = id;
      p.recreations += 1;
      p.last = Some(now());
      p.paused = false;
      p.ended = false;
      p.snapshot.start = Some(start);
      p.snapshot.end = end;
      if image.is_some() {
         p.snapshot.image.clone_from(&image);
      }
      p.recreations
   })
   .unwrap_or(1);
   let _ = shifted;
   notify(&format!("Made \"{}\" again (x{count})", short(&pin.snapshot.name)));
   let note = if notes.is_empty() { "Made again".to_owned() } else { format!("Made again: {}", notes.join(", ")) };
   record(&pin, true, note);
}

async fn on_deleted(event: &Value) {
   let Some(pin) = number(event, "id").and_then(by_event) else {
      return;
   };
   #[expect(clippy::cast_possible_truncation, reason = "Discord's small enum numbers")]
   let status = number(event, "status").unwrap_or(0) as u32;
   if logic::ended(status) {
      with_pin(&pin.uid, |p| p.ended = true);
      redraw();
      return;
   }
   recreate(pin.uid, false).await;
}

async fn on_updated(event: Value) {
   let Some(pin) = number(&event, "id").and_then(by_event) else {
      return;
   };
   let options = Options::load();
   #[expect(clippy::cast_possible_truncation, reason = "Discord's small enum numbers")]
   let status = number(&event, "status").unwrap_or(0) as u32;
   if logic::ended(status) {
      with_pin(&pin.uid, |p| p.ended = true);
      redraw();
      return;
   }
   if pin.ended {
      with_pin(&pin.uid, |p| p.ended = false);
   }
   if pin.protect {
      if options.guard {
         undo_later(pin.uid, event).await;
      }
      return;
   }
   if !options.track {
      return;
   }
   let next = snapshot(&event, Some(&pin.snapshot));
   if next == pin.snapshot {
      return;
   }
   let new_cover = next.image.clone().filter(|hash| pin.snapshot.image.as_ref() != Some(hash));
   with_pin(&pin.uid, |p| p.snapshot = next);
   redraw();
   if let Some(hash) = new_cover {
      keep_cover(pin.uid, pin.event, hash).await;
   }
}

/// Undoes an edit after a short wait, so a burst of edits becomes one undo.
async fn undo_later(uid: String, event: Value) {
   let ticket = STATE.with_borrow_mut(|state| {
      state.edits += 1;
      state.waiting.insert(uid.clone(), (state.edits, event));
      state.edits
   });
   sleep(600 + u32::try_from(now() % 400).unwrap_or(0)).await;
   while STATE.with_borrow(|state| state.busy.contains(&uid)) {
      sleep(800).await;
   }
   let Some(event) = STATE.with_borrow_mut(|state| {
      if state.waiting.get(&uid).is_some_and(|(at, _)| *at == ticket) {
         state.waiting.remove(&uid).map(|(_, event)| event)
      } else {
         None
      }
   }) else {
      return;
   };
   let Some(pin) = find(&uid).filter(|p| p.protect && !p.ended && Options::load().guard) else {
      return;
   };
   if number(&event, "id") != Some(pin.event) {
      return;
   }
   #[expect(clippy::cast_possible_truncation, reason = "Discord's small enum numbers")]
   let status = number(&event, "status").unwrap_or(0) as u32;
   let seen = snapshot(&event, Some(&pin.snapshot));
   let Some(plan) = logic::plan_revert(&seen, status, &pin.snapshot, cover(&uid).as_deref(), now()) else {
      return;
   };
   if !STATE.with_borrow_mut(|state| logic::allow(state.reverted.entry(uid.clone()).or_default(), now(), REVERT_LIMIT)) {
      with_pin(&uid, |p| p.protect = false);
      notify(&format!("Protection turned off for \"{}\": it keeps being edited", short(&pin.snapshot.name)));
      record(&pin, false, "Protection turned off: edits are being undone too often".to_owned());
      return;
   }
   STATE.with_borrow_mut(|state| state.busy.insert(uid.clone()));
   let path = format!("/guilds/{}/scheduled-events/{}", pin.guild, pin.event);
   let fields = plan.fields.join(", ");
   match write(WriteMethod::Patch, path, Some(plan.patch)).await {
      Ok(body) => {
         let image = Value::parse(&body).and_then(|v| text(&v, "image"));
         with_pin(&uid, |p| {
            p.reverts += 1;
            if image.is_some() {
               p.snapshot.image = image;
            }
         });
         notify(&format!("Undid an edit on \"{}\" ({fields})", short(&pin.snapshot.name)));
         record(&pin, true, format!("Undid an edit: {fields}"));
      },
      Err(err) => {
         with_pin(&uid, |p| p.failures += 1);
         notify(&format!("Couldn't undo the edit on \"{}\": {err}", short(&pin.snapshot.name)));
         record(&pin, false, format!("Couldn't undo ({fields}): {err}"));
      },
   }
   STATE.with_borrow_mut(|state| state.busy.remove(&uid));
}

fn pin_event(event: &Value, guild: u64) -> Option<(String, u64, String)> {
   let id = number(event, "id")?;
   if by_event(id).is_some() {
      return None;
   }
   #[expect(clippy::cast_possible_truncation, reason = "Discord's small enum numbers")]
   let status = number(event, "status").unwrap_or(0) as u32;
   let snap = snapshot(event, None);
   let hash = snap.image.clone();
   let uid = format!("{id:x}{:x}", now());
   STATE.with_borrow_mut(|state| {
      state.pins.push(Pin {
         uid: uid.clone(),
         event: id,
         guild,
         snapshot: snap,
         pinned_at: now(),
         recreations: 0,
         failures: 0,
         reverts: 0,
         last: None,
         paused: false,
         ended: logic::ended(status),
         protect: Options::load().protect,
      });
   });
   save();
   hash.map(|hash| (uid, id, hash))
}

fn unpin(uid: &str) {
   STATE.with_borrow_mut(|state| {
      state.pins.retain(|p| p.uid != uid);
      state.recent.remove(uid);
      state.reverted.remove(uid);
      state.waiting.remove(uid);
   });
   storage::delete(&format!("cover:{uid}"));
   save();
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn words(value: String, style: TextStyle) -> Component {
   Component::Text(Text {
      value,
      style,
      color: None,
   })
}

fn button(label: &str, style: ButtonStyle) -> Component {
   Component::Button(Button {
      label: label.to_owned(),
      icon: None,
      style,
      active: false,
      disabled: false,
   })
}

fn status_name(status: u64) -> &'static str {
   match status {
      1 => "scheduled",
      2 => "on now",
      3 => "finished",
      4 => "cancelled",
      _ => "deleted",
   }
}

fn row_node(at: usize, row: &Row, pin: Option<&Pin>, options: &Options) -> Result<Node, UiError> {
   #[expect(clippy::cast_possible_truncation, reason = "a server has at most a few hundred events")]
   let tag = |what: u32| ROWS + at as u32 * 8 + what;
   let card = Node::create(ROOT, &Component::Column(stack(Space::Xs, Align::Stretch)))?;
   let snap = row.live.as_ref().map(|ev| snapshot(ev, None)).or_else(|| pin.map(|p| p.snapshot.clone())).unwrap_or_default();
   card.insert(&Node::create(ROOT, &words(snap.name.clone(), TextStyle::Label))?, None);
   let status = row.live.as_ref().and_then(|ev| number(ev, "status")).unwrap_or(0);
   let mut line = vec![status_name(status).to_owned()];
   if let Some(start) = snap.start {
      line.push(format!("starts {}", logic::readable(start, options.offset_minutes())));
   }
   if let Some(p) = pin {
      line.push(format!("made again {} times, {} edits undone", p.recreations, p.reverts));
      if p.failures > 0 {
         line.push(format!("{} failed", p.failures));
      }
      if p.paused {
         line.push("paused".to_owned());
      }
   }
   card.insert(&Node::create(ROOT, &words(line.join(", "), TextStyle::Muted))?, None);
   let controls = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::Center)))?;
   if let Some(p) = pin {
      controls.insert(&Node::create(tag(PIN), &button("Unpin", ButtonStyle::Secondary))?, None);
      controls.insert(
         &Node::create(tag(PROTECT), &Component::Toggle(Toggle {
            label: "Undo edits".to_owned(),
            on:    p.protect,
         }))?,
         None,
      );
      if row.live.is_none() || p.paused {
         controls.insert(&Node::create(tag(RECREATE), &button("Make again now", ButtonStyle::Primary))?, None);
      }
      if p.paused {
         controls.insert(&Node::create(tag(RESUME), &button("Resume", ButtonStyle::Ghost))?, None);
      }
   } else {
      controls.insert(&Node::create(tag(PIN), &button("Pin", ButtonStyle::Primary))?, None);
   }
   card.insert(&controls, None);
   Ok(card)
}

/// Rebuilds the window's lists from the pins and the last fetched events.
fn redraw() {
   let options = Options::load();
   let offset = options.offset_minutes();
   STATE.with_borrow_mut(|state| {
      let (Some(list), Some(history)) = (state.list.as_ref(), state.history.as_ref()) else {
         return;
      };
      for (in_log, node) in state.nodes.drain(..) {
         if in_log { history.remove(&node) } else { list.remove(&node) }
      }
      let guild = state.guild;
      for row in &mut state.rows {
         row.pin = state.pins.iter().find(|p| p.event == row.event).map(|p| p.uid.clone());
      }
      // Pins whose event is gone show too, so they can be made again by hand.
      for pin in state.pins.iter().filter(|p| p.guild == guild) {
         if !state.rows.iter().any(|row| row.pin.as_deref() == Some(pin.uid.as_str())) {
            state.rows.push(Row {
               event: pin.event,
               pin:   Some(pin.uid.clone()),
               live:  None,
            });
         }
      }
      for (at, row) in state.rows.iter().enumerate() {
         let pin = row.pin.as_ref().and_then(|uid| state.pins.iter().find(|p| &p.uid == uid));
         if let Ok(node) = row_node(at, row, pin, &options) {
            list.insert(&node, None);
            state.nodes.push((false, node));
         }
      }
      if state.rows.is_empty()
         && let Ok(node) = Node::create(ROOT, &words("This server has no events.".to_owned(), TextStyle::Muted))
      {
         list.insert(&node, None);
         state.nodes.push((false, node));
      }
      let mine: Vec<&Entry> = state.log.iter().rev().filter(|e| e.guild == guild).take(30).collect();
      let lines = if mine.is_empty() {
         "Nothing has happened here yet.".to_owned()
      } else {
         mine
            .iter()
            .map(|e| format!("{} {} {}: {}", logic::readable(e.at, offset), if e.ok { "ok" } else { "failed" }, e.name, e.note))
            .collect::<Vec<_>>()
            .join("\n")
      };
      if let Ok(node) = Node::create(ROOT, &words(lines, TextStyle::Muted)) {
         history.insert(&node, None);
         state.nodes.push((true, node));
      }
      let pins: Vec<&Pin> = state.pins.iter().filter(|p| p.guild == guild).collect();
      let summary = format!(
         "{} pinned here. Made again {} times, {} edits undone, {} failures. Times in {}.{}",
         pins.len(),
         pins.iter().map(|p| p.recreations).sum::<u32>(),
         pins.iter().map(|p| p.reverts).sum::<u32>(),
         pins.iter().map(|p| p.failures).sum::<u32>(),
         logic::zone(offset),
         if options.guard { "" } else { " Guarding is off in settings." }
      );
      if let Some(node) = state.summary.as_ref() {
         let _ = node.update(&words(summary, TextStyle::Muted));
      }
   });
}

async fn refresh_events() {
   let guild = STATE.with_borrow(|state| state.guild);
   let Some(list) = events(guild).await else {
      toast("Event Pinner: couldn't load this server's events");
      return;
   };
   let mut rows: Vec<Row> = list
      .into_iter()
      .filter_map(|ev| {
         Some(Row {
            event: number(&ev, "id")?,
            pin:   None,
            live:  Some(Rc::new(ev)),
         })
      })
      .collect();
   rows.sort_by_key(|row| row.live.as_ref().and_then(|ev| time(ev, "scheduled_start_time")).unwrap_or(u64::MAX));
   STATE.with_borrow_mut(|state| state.rows = rows);
   redraw();
}

fn build() -> Result<(Node, Node, Node, Node, Node), UiError> {
   let root = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
   let summary = Node::create(ROOT, &words(String::new(), TextStyle::Muted))?;
   root.insert(&summary, None);
   let list = Node::create(ROOT, &Component::Scroll(Scroll {
      max_height: Some(360),
      columns:    1,
   }))?;
   root.insert(&list, None);
   root.insert(&Node::create(ROOT, &words("Log".to_owned(), TextStyle::Heading))?, None);
   let history = Node::create(ROOT, &Component::Scroll(Scroll {
      max_height: Some(160),
      columns:    1,
   }))?;
   root.insert(&history, None);
   let footer = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::End)))?;
   footer.insert(&Node::create(UNPIN_ALL, &button("Unpin all here", ButtonStyle::Danger))?, None);
   footer.insert(&Node::create(REFRESH, &button("Refresh", ButtonStyle::Secondary))?, None);
   footer.insert(&Node::create(CLOSE, &button("Close", ButtonStyle::Primary))?, None);
   Ok((root, footer, summary, list, history))
}

fn close() {
   STATE.with_borrow_mut(|state| {
      state.dialog = None;
      state.summary = None;
      state.list = None;
      state.history = None;
      state.nodes.clear();
      state.rows.clear();
   });
}

fn add_row(label: String) -> Result<(), String> {
   STATE.with_borrow_mut(|state| state.menu = None);
   let row = MenuAction {
      row:         Choice {
         label,
         icon: None,
         danger: false,
      },
      priority:    0,
      conditional: false,
      children:    Vec::new(),
   };
   let action = add_menu_action(MENU, MenuTarget::Guild, &row).map_err(|err| format!("menu row: {}", err.name()))?;
   STATE.with_borrow_mut(|state| state.menu = Some(action));
   Ok(())
}

fn set_header(on: bool) -> Result<(), String> {
   STATE.with_borrow_mut(|state| state.header = None);
   if !on {
      return Ok(());
   }
   let node = Node::create(HEADER, &Component::Button(Button {
      label:    "Pinned Events".to_owned(),
      icon:     Some(Icon::Mana("Calendar".to_owned())),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   }))
   .map_err(|err| format!("header button: {}", err.name()))?;
   let mounted = mount(sunbird_sdk::Slot::HeaderActions.name(), &node).map_err(|err| format!("header button: {}", err.name()))?;
   STATE.with_borrow_mut(|state| state.header = Some((node, mounted)));
   Ok(())
}

async fn open_window(guild: u64) {
   load();
   let name = events(guild).await.map(|list| format!("{} events", list.len()));
   let opened = build().and_then(|(root, footer, summary, list, history)| {
      let dialog = open_dialog(
         &Dialog {
            title:    "Pinned Events".to_owned(),
            subtitle: name,
            size:     DialogSize::Medium,
         },
         &root,
         Some(&footer),
      )?;
      Ok((dialog, summary, list, history))
   });
   match opened {
      Ok((dialog, summary, list, history)) => {
         STATE.with_borrow_mut(|state| {
            state.dialog = Some(dialog);
            state.guild = guild;
            state.summary = Some(summary);
            state.list = Some(list);
            state.history = Some(history);
            state.nodes.clear();
            state.rows.clear();
         });
         refresh_events().await;
      },
      Err(err) => toast(&format!("Event Pinner: couldn't open the window ({})", err.name())),
   }
}

async fn row_action(at: usize, what: u32, on: Option<bool>) {
   let Some(row) = STATE.with_borrow(|state| state.rows.get(at).cloned()) else {
      return;
   };
   match (what, row.pin) {
      (PIN, Some(uid)) => unpin(&uid),
      (PIN, None) => {
         let guild = STATE.with_borrow(|state| state.guild);
         let cover = row.live.as_ref().and_then(|ev| pin_event(ev, guild));
         redraw();
         if let Some((uid, event, hash)) = cover {
            keep_cover(uid, event, hash).await;
         }
         return;
      },
      (PROTECT, Some(uid)) => {
         let on = on.unwrap_or(false);
         STATE.with_borrow_mut(|state| {
            state.reverted.remove(&uid);
            if !on {
               state.waiting.remove(&uid);
            }
         });
         with_pin(&uid, |p| p.protect = on);
      },
      (RECREATE, Some(uid)) => {
         recreate(uid, true).await;
         refresh_events().await;
         return;
      },
      (RESUME, Some(uid)) => {
         STATE.with_borrow_mut(|state| state.recent.remove(&uid));
         with_pin(&uid, |p| p.paused = false);
      },
      _ => return,
   }
   redraw();
}

struct EventPinner;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read, discord_write, http],
   description: "Pin server events so deleted ones are made again with the same details, and edits on protected ones are undone",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for EventPinner {
   async fn init() -> Result<(), String> {
      load();
      let all = || Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let mut feeds = Vec::new();
      for (tag, name) in [(DELETED, "GUILD_SCHEDULED_EVENT_DELETE"), (UPDATED, "GUILD_SCHEDULED_EVENT_UPDATE")] {
         feeds.push(subscribe(tag, name, all()).map_err(|err| err.name().to_owned())?);
      }
      STATE.with_borrow_mut(|state| state.feeds = feeds);
      let options = Options::load();
      // A build without the header bar still gets the menu row.
      let _ = set_header(options.header);
      add_row(options.label)
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Label) {
         let _ = add_row(settings.label);
      } else if matches!(key, OptionsKey::Header) {
         if let Err(err) = set_header(settings.header) {
            toast(&format!("Event Pinner: {err}"));
         }
      } else {
         redraw();
      }
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let event = payload.json();
      match tag {
         DELETED => on_deleted(&event).await,
         UPDATED => on_updated(event).await,
         _ => {},
      }
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      open_window(id).await;
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (ROOT, Event::Dismissed) | (CLOSE, Event::Press) => close(),
         (REFRESH, Event::Press) => refresh_events().await,
         (HEADER, Event::Press) => match current_place().guild {
            Some(guild) => open_window(guild).await,
            None => toast("Open a server first to see its pinned events"),
         },
         (UNPIN_ALL, Event::Press) => {
            let guild = STATE.with_borrow(|state| state.guild);
            let options = vec![
               Choice {
                  label:  "Unpin all".to_owned(),
                  icon:   None,
                  danger: true,
               },
               Choice {
                  label:  "Keep them".to_owned(),
                  icon:   None,
                  danger: false,
               },
            ];
            let message = "Every event pinned in this server stops being guarded. The events themselves stay.";
            if choose(Some("Unpin all here?".to_owned()), Some(message.to_owned()), options).await == Some(0) {
               let uids: Vec<String> =
                  STATE.with_borrow(|state| state.pins.iter().filter(|p| p.guild == guild).map(|p| p.uid.clone()).collect());
               for uid in uids {
                  unpin(&uid);
               }
               redraw();
            }
         },
         (at, Event::Press) if at >= ROWS => row_action(((at - ROWS) / 8) as usize, (at - ROWS) % 8, None).await,
         (at, Event::Toggled(on)) if at >= ROWS => row_action(((at - ROWS) / 8) as usize, (at - ROWS) % 8, Some(on)).await,
         _ => {},
      }
   }
}
