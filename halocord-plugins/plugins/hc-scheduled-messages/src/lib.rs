#[path = "../../shared/cache.rs"]
mod cache;
#[path = "../../shared/hold.rs"]
mod hold;
mod logic;
#[path = "../../shared/window.rs"]
mod window;

use std::{
   cell::{
      Cell,
      RefCell,
   },
   collections::BTreeMap,
};

use exports::sunbird::plugin::{
   discord_write_handler::RequestVerdict,
   ui_handler::Event as Press,
};
use hcs_logic::local::{
   self,
   Author,
   Local,
};
use logic::{
   Clock,
   Entry,
   Rules,
};
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value,
      declare,
   },
   discord::{
      Interceptor,
      Method,
      Request,
      Route,
      get,
   },
   discord_write::{
      Write,
      WriteMethod,
      intercept_requests,
      send,
   },
   entities::Body,
   gateway::Payload,
   host::{
      current_user,
      defer,
      local_offset,
      now,
      running_on,
      sleep,
   },
   json::Value as Json,
   log::{
      Level,
      write,
   },
   rewrite::{
      enqueue,
      mark_local,
      unmark_local,
   },
   storage,
   types::{
      Icon,
      Place,
      Platform,
   },
   ui::{
      Button,
      ButtonStyle,
      Choice as Row,
      Component,
      Decorator,
      DialogSize,
      Mounted,
      Node,
      Piece,
      Rendered,
      Shortcut,
      Space,
      TextStyle,
      UiError,
      add_shortcut,
      choose,
      copy,
      current_place,
      decorate,
      insert_composer,
      mount,
      notify,
      toast,
   },
};
use sunbird_sdk::{
   Api,
   Decoration,
   Event,
   Slot,
};
use window::Area;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Missed {
   #[choice(value = "send", label = "Send them late")]
   Send,
   #[choice(value = "hold", label = "Hold them for me")]
   Hold,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum DateOrder {
   #[choice(value = "day", label = "Day first (25/12)")]
   DayFirst,
   #[choice(value = "month", label = "Month first (12/25)")]
   MonthFirst,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "showButton",
      title = "Show the button",
      description = "A clock next to the message box that turns schedule mode on and off",
      default = true
   )]
   show_button:     bool,
   #[setting(
      key = "presets",
      title = "Times to pick from",
      description = "What schedule mode offers, split by commas. Like 5m, 1h30m, 9pm, tomorrow 9am or fri 8am",
      default = "5m, 15m, 30m, 1h, 3h, tonight 8pm, tomorrow 9am"
   )]
   presets:         String,
   #[setting(
      key = "stayOn",
      title = "Stay in schedule mode",
      description = "Keep schedule mode on after a message is scheduled, rather than going back to sending straight away",
      default = false
   )]
   stay_on:         bool,
   #[setting(
      key = "defaultTime",
      title = "Time for a day alone",
      description = "The time used when you name a day without one, like tomorrow or friday",
      default = "9am"
   )]
   default_time:    String,
   #[setting(
      key = "dateOrder",
      title = "Date order",
      description = "How to read a date written with slashes",
      default = DateOrder::DayFirst
   )]
   date_order:      DateOrder,
   #[setting(
      key = "maxMessagesPerMinute",
      title = "Messages per minute in one channel",
      description = "How many messages may be set for the same minute in one channel, 1 to 5",
      default = 3.0
   )]
   per_minute:      f64,
   #[setting(
      key = "maxQueued",
      title = "Most messages waiting",
      description = "How many messages may wait at once, 1 to 500",
      default = 100.0
   )]
   max_queued:      f64,
   #[setting(
      key = "checkIntervalSeconds",
      title = "Check every (seconds)",
      description = "How often to look for messages that are due, 5 to 60. A message due sooner is still sent on time",
      default = 10.0
   )]
   check_seconds:   f64,
   #[setting(
      key = "missed",
      title = "Messages missed while Discord was closed",
      description = "Send them as soon as Discord opens, or hold them until you send or drop them with /scheduled",
      default = Missed::Send
   )]
   missed:          Missed,
   #[setting(
      key = "silent",
      title = "Send without a ping sound",
      description = "Send scheduled messages like @silent, so nobody's phone buzzes",
      default = false
   )]
   silent:          bool,
   #[setting(
      key = "showNotifications",
      title = "Show notifications",
      description = "Say when a scheduled message is sent",
      default = true
   )]
   show_notifications: bool,
   #[setting(
      key = "showPhantomMessages",
      title = "Show them in the chat",
      description = "Show each scheduled message in its channel, only to you, with the time it goes out",
      default = true
   )]
   show_phantoms:   bool,
   #[setting(
      key = "commands",
      title = "Add the commands",
      description = "/schedule, /scheduled, /unschedule, /reschedule and /schedule-now",
      default = true
   )]
   commands:        bool,
   #[setting(
      key = "shortcutKey",
      title = "Schedule mode key",
      description = "Held with Ctrl+Shift to turn schedule mode on and off. Empty for none",
      default = ""
   )]
   shortcut_key:    String,
}

impl Options {
   fn rules(&self) -> Rules {
      Rules {
         default_clock: logic::clock(&self.default_time).unwrap_or(Clock { hour: 9, minute: 0 }),
         day_first:     self.date_order == DateOrder::DayFirst,
      }
   }

   fn per_minute(&self) -> usize {
      self.per_minute.clamp(1.0, 5.0) as usize
   }

   fn max_queued(&self) -> usize {
      self.max_queued.clamp(1.0, 500.0) as usize
   }

   fn check_ms(&self) -> u64 {
      (self.check_seconds.clamp(5.0, 60.0) * 1000.0) as u64
   }
}

const BUTTON: u32 = 0;
const SENDS: u32 = 1;
const PICK: u32 = 2;
const TICK_LOOP: u32 = 3;
const SCHEDULE: u32 = 4;
const LIST: u32 = 5;
const REMOVE: u32 = 6;
const RESCHEDULE: u32 = 7;
const SEND_NOW: u32 = 8;
const SHORTCUT: u32 = 9;
const CREATED: u32 = 10;
const REACTIONS: u32 = 11;
const PHANTOMS: u32 = 12;
const LINE: u32 = 13;
const WINDOW: u32 = 14;
const BY_DELAY: u32 = 15;
const BY_TIME: u32 = 16;
const DELAY: u32 = 17;
const TIME: u32 = 18;
const PRESET: u32 = 19;
const CONFIRM: u32 = 20;
const CANCEL: u32 = 21;
const VIEW: u32 = 22;
const CLEAR: u32 = 23;
const CLOSE: u32 = 24;
/// Tags from here are the list's Delete buttons, one per row.
const DELETE_ROW: u32 = 10_000;
/// Tags from here are the list's Send Now buttons, one per row.
const SEND_ROW: u32 = 20_000;

const SAVED: &str = "queue";
const RETRIES: u32 = 3;
const RETRY_MS: u64 = 30 * logic::SECOND;
/// A message this late when Discord opens was missed while it was closed.
const GRACE_MS: u64 = logic::MINUTE;
const LABELS_KEPT: usize = 200;
const RED: u32 = 0xFFF3_8BA8;
/// The colour of a message that has not been sent yet.
const FADED: u32 = 0xFF7F_849C;
/// How long to wait for Discord to sign in before the copies in chat are drawn.
const SIGN_IN_TRIES: u32 = 60;

const CLOCK_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" d="M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Zm0 18a8 8 0 1 1 0-16 8 8 0 0 1 0 16Zm1-13h-2v6l5.2 3.1 1-1.6-4.2-2.5V7Z"/></svg>"##;

#[derive(sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct Stored {
   id:      u64,
   /// Text, so the host never rounds a snowflake.
   channel: String,
   content: String,
   at:      u64,
   #[json(default)]
   held:    bool,
   #[json(default)]
   tries:   u32,
   #[json(default)]
   guild:   String,
   #[json(default)]
   body:    String,
   #[json(default)]
   phantom: String,
   #[json(default)]
   reactions: Vec<String>,
}

#[derive(sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct Queue {
   items: Vec<Stored>,
}

#[derive(Clone)]
struct Pending {
   channel: u64,
   guild:   Option<u64>,
   text:    String,
   body:    String,
}

/// The open "Schedule Message" window.
struct Asking {
   _window: Mounted,
   form:    Area,
   pending: Pending,
   to:      String,
   by_time: bool,
   delay:   String,
   time:    String,
   error:   String,
}

/// The open "Scheduled Messages" window.
struct Viewing {
   _window: Mounted,
   list:    Area,
   /// The message each row stands for.
   rows:    Vec<u64>,
}

#[derive(Default)]
struct State {
   entries:  Vec<Entry>,
   mode:     bool,
   button:   Option<(Node, Mounted)>,
   shortcut: Option<Mounted>,
   commands: Vec<Command>,
   hooks:    Vec<Interceptor>,
   line:     Option<Decorator>,
   asking:   Option<Asking>,
   viewing:  Option<Viewing>,
   sequence: u64,
   pending:  BTreeMap<u64, Pending>,
   labels:   BTreeMap<u64, String>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   /// Bumped to stop an older check loop.
   static TICK: Cell<u64> = const { Cell::new(0) };
   static TICKING: Cell<bool> = const { Cell::new(false) };
   static NEXT_PENDING: Cell<u64> = const { Cell::new(0) };
}

fn offset(at: u64) -> i32 {
   local_offset(at).unwrap_or(0)
}

fn save() {
   let items = STATE.with_borrow(|state| {
      state
         .entries
         .iter()
         .map(|entry| {
            Stored {
               id:      entry.id,
               channel: entry.channel.to_string(),
               content: entry.content.clone(),
               at:      entry.at,
               held:    entry.held,
               tries:   entry.tries,
               guild:   entry.guild.map(|guild| guild.to_string()).unwrap_or_default(),
               body:    entry.body.clone(),
               phantom: entry.phantom.to_string(),
               reactions: entry.reactions.clone(),
            }
         })
         .collect()
   });
   if let Err(err) = storage::set(SAVED, &Queue { items }.to_json()) {
      write(Level::Warn, &format!("saving the queue: {}", err.name()));
   }
}

fn load() -> Vec<Entry> {
   let Some(queue) = storage::get(SAVED).and_then(|json| Queue::parse(&json)) else {
      return Vec::new();
   };
   let mut entries: Vec<Entry> = queue
      .items
      .into_iter()
      .filter_map(|stored| {
         Some(Entry {
            id:      stored.id,
            channel: stored.channel.parse().ok()?,
            content: stored.content,
            at:      stored.at,
            held:    stored.held,
            tries:   stored.tries,
            guild:   stored.guild.parse().ok(),
            body:    stored.body,
            phantom: stored.phantom.parse().unwrap_or(0),
            reactions: stored.reactions,
         })
      })
      .collect();
   entries.sort_by_key(|entry| entry.at);
   entries
}

fn when_text(at: u64) -> String {
   let now = now();
   let span = if at > now { format!(" (in {})", logic::span(at - now)) } else { String::new() };
   format!("{}{span}", logic::describe(at, now, offset))
}

/// Who a channel reaches, like `#general` or `Sam`, from a small cache.
async fn label(channel: u64) -> String {
   if let Some(known) = STATE.with_borrow(|state| state.labels.get(&channel).cloned()) {
      return known;
   }
   let found = match get(format!("/channels/{channel}")).await {
      Ok(response) if response.status == 200 => Json::parse(&response.body).and_then(|json| name(&json)),
      _ => None,
   };
   let Some(found) = found else {
      return format!("<#{channel}>");
   };
   STATE.with_borrow_mut(|state| {
      if state.labels.len() >= LABELS_KEPT {
         state.labels.pop_first();
      }
      state.labels.insert(channel, found.clone());
   });
   found
}

fn name(json: &Json) -> Option<String> {
   let kind = json.get("type").and_then(|kind| kind.integer()).unwrap_or(0);
   let own = json.get("name").and_then(|name| name.text()).filter(|name| !name.is_empty());
   match kind {
      1 | 3 => {
         let people: Vec<String> = json
            .get("recipients")
            .map(|list| list.items())
            .unwrap_or_default()
            .iter()
            .filter_map(|user| {
               user.get("global_name")
                  .and_then(|name| name.text())
                  .or_else(|| user.get("username").and_then(|name| name.text()))
            })
            .collect();
         own.or_else(|| (!people.is_empty()).then(|| people.join(", ")))
      },
      _ => own.map(|name| format!("#{name}")),
   }
}

/// How many files and stickers a held request carries.
fn extras(body: &str) -> usize {
   let Some(json) = Json::parse(body) else {
      return 0;
   };
   ["attachments", "sticker_ids"]
      .iter()
      .filter_map(|key| json.get(key))
      .map(|list| list.items().len())
      .sum()
}

/// The message a held request answers.
fn answers(body: &str) -> Option<u64> {
   Json::parse(body)?.get("message_reference")?.get("message_id")?.text()?.parse().ok()
}

/// Shows entry `id` in its channel, on this device only, in place of any earlier copy.
async fn show_phantom(id: u64) {
   let Some(entry) = find(id) else {
      return;
   };
   take_phantom(&entry);
   if !Options::load().show_phantoms {
      return;
   }
   let Some(me) = current_user() else {
      return;
   };
   let account = cache::account(me).await;
   let field = |key: &str| account.as_ref().and_then(|json| json.get(key)?.text());
   let at = now();
   let phantom = STATE.with_borrow_mut(|state| {
      state.sequence += 1;
      local::snowflake(at, state.sequence)
   });
   // Sent or removed while the account was being read.
   if find(id).is_none() || !mark_local(entry.channel, phantom) {
      return;
   }
   let username = field("username").unwrap_or_else(|| "You".to_owned());
   let json = local::message_create(&Local {
      id:       phantom,
      channel:  entry.channel,
      guild:    entry.guild,
      author:   Author {
         id:          me,
         username:    &username,
         global_name: field("global_name").as_deref(),
         avatar:      field("avatar").as_deref(),
         bot:         false,
      },
      content:  &entry.content,
      flags:    0,
      now_ms:   at,
      reply_to: answers(&entry.body),
   });
   if let Err(err) = enqueue(Event::MessageCreate.name(), &json) {
      write(Level::Info, &format!("a scheduled message can't show in chat: {}", err.name()));
      unmark_local(phantom);
      return;
   }
   change(id, |entry| entry.phantom = phantom);
   save();
}

/// Takes the copy of `entry` out of the chat.
fn take_phantom(entry: &Entry) {
   if entry.phantom == 0 {
      return;
   }
   hold::take_off(entry.channel, entry.phantom);
   unmark_local(entry.phantom);
   change(entry.id, |entry| entry.phantom = 0);
}

fn find(id: u64) -> Option<Entry> {
   STATE.with_borrow(|state| state.entries.iter().find(|entry| entry.id == id).cloned())
}

fn change(id: u64, edit: impl FnOnce(&mut Entry)) {
   STATE.with_borrow_mut(|state| {
      if let Some(entry) = state.entries.iter_mut().find(|entry| entry.id == id) {
         edit(entry);
      }
   });
}

/// Draws every copy anew, or takes them all away when the setting is off.
async fn sync_phantoms() {
   let ids: Vec<u64> =
      STATE.with_borrow(|state| state.entries.iter().map(|entry| entry.id).collect());
   for id in ids {
      show_phantom(id).await;
   }
   save();
}

fn redraw_lines() {
   STATE.with_borrow(|state| {
      if let Some(line) = &state.line {
         line.invalidate(None);
      }
   });
}

/// Puts a message in the queue and returns what to tell the user.
fn schedule(pending: &Pending, at: u64) -> Result<String, String> {
   let options = Options::load();
   let channel = pending.channel;
   let content = pending.text.trim().to_owned();
   if content.is_empty() && extras(&pending.body) == 0 {
      return Err("There's no message to schedule".to_owned());
   }
   if logic::length(&content) > logic::LIMIT {
      return Err(format!("That message is over Discord's {} character limit", logic::LIMIT));
   }
   let id = STATE.with_borrow_mut(|state| {
      if state.entries.len() >= options.max_queued() {
         return Err(format!(
            "{} messages are already waiting. Send or remove some with /scheduled first",
            state.entries.len()
         ));
      }
      if logic::crowded(&state.entries, channel, at, options.per_minute(), None) {
         return Err(format!(
            "Maximum of {} messages per channel per minute reached",
            options.per_minute()
         ));
      }
      let id = logic::next_id(&state.entries, now());
      logic::add(&mut state.entries, Entry {
         id,
         channel,
         guild: pending.guild,
         content,
         at,
         body: pending.body.clone(),
         ..Entry::default()
      });
      Ok(id)
   })?;
   save();
   defer(PHANTOMS, id);
   start_ticking();
   Ok(format!("Scheduled for {}", when_text(at)))
}

fn start_ticking() {
   if TICKING.get() {
      return;
   }
   TICKING.set(true);
   let generation = TICK.get() + 1;
   TICK.set(generation);
   defer(TICK_LOOP, generation);
}

fn stop_ticking() {
   TICKING.set(false);
   TICK.set(TICK.get() + 1);
}

/// Waits until the next message is due or the check interval passes, sends what is due, then
/// schedules the next round while anything still waits.
async fn tick(generation: u64) {
   let options = Options::load();
   let next = STATE.with_borrow(|state| {
      state.entries.iter().filter(|entry| !entry.held).map(|entry| entry.at).min()
   });
   let Some(next) = next else {
      if TICK.get() == generation {
         TICKING.set(false);
      }
      return;
   };
   let wait = next.saturating_sub(now()).clamp(logic::SECOND, options.check_ms());
   sleep(wait as u32).await;
   if TICK.get() != generation {
      return;
   }
   let due = STATE.with_borrow(|state| logic::due(&state.entries, now()));
   for (index, id) in due.into_iter().enumerate() {
      if index > 0 {
         sleep(logic::SECOND as u32).await;
      }
      // A failure is already kept and reported by `deliver`.
      let _ = deliver(id, &options).await;
   }
   if TICK.get() == generation {
      redraw_lines();
      defer(TICK_LOOP, generation);
   }
}

/// The request for `entry`, with the reply, files and stickers it was written with.
fn outgoing(entry: &Entry, silent: bool) -> String {
   let plain = logic::body(&entry.content, now(), silent);
   let (Some(json), Some(fresh)) = (Json::parse(&entry.body), Json::parse(&plain)) else {
      return plain;
   };
   for key in ["nonce", "flags"] {
      if let Some(value) = fresh.get(key) {
         json.set(key, &value.to_text());
      }
   }
   json.to_text()
}

/// Puts the reactions the copy in chat was given on the message that was sent.
async fn react(channel: u64, message: u64, reactions: &[String]) {
   for emoji in reactions {
      let request = || Write {
         method: WriteMethod::Put,
         path:   format!("/channels/{channel}/messages/{message}/reactions/{emoji}/@me"),
         body:   None,
      };
      for attempt in 1..=5 {
         match send(request()).await {
            Ok(response) if response.status == 429 => {
               let wait = Json::parse(&response.body)
                  .and_then(|json| json.get("retry_after")?.number())
                  .unwrap_or(1.0);
               sleep((wait.clamp(0.0, 60.0) * 1000.0) as u32 + 100).await;
            },
            Ok(response) if response.status == 404 => sleep(1000 * attempt).await,
            _ => break,
         }
      }
      sleep(350).await;
   }
}

/// Sends one queued message. A failure retries a few times, then holds the message so its text
/// is never lost.
async fn deliver(id: u64, options: &Options) -> Result<(), String> {
   let Some(entry) = find(id) else {
      return Err("That message is no longer waiting".to_owned());
   };
   let request = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{}/messages", entry.channel),
      body:   Some(outgoing(&entry, options.silent)),
   };
   let mut sent = None;
   let failure = match send(request).await {
      Ok(response) if (200..300).contains(&response.status) => {
         sent = Json::parse(&response.body)
            .and_then(|json| json.get("id")?.text()?.parse::<u64>().ok());
         None
      },
      Ok(response) => Some(format!("Discord refused it ({})", response.status)),
      Err(err) => Some(err.name().to_owned()),
   };
   let Some(why) = failure else {
      // The copy may have changed while the message was on its way.
      let entry = find(id).unwrap_or(entry);
      take_phantom(&entry);
      STATE.with_borrow_mut(|state| state.entries.retain(|entry| entry.id != id));
      save();
      if options.show_notifications {
         toast(&format!("Scheduled message sent to {}", label(entry.channel).await));
      }
      redraw_view().await;
      if let Some(sent) = sent {
         react(entry.channel, sent, &entry.reactions).await;
      }
      return Ok(());
   };
   write(Level::Warn, &format!("scheduled message {id}: {why}"));
   let held = STATE.with_borrow_mut(|state| {
      let found = state.entries.iter_mut().find(|entry| entry.id == id)?;
      found.tries += 1;
      if found.tries >= RETRIES {
         found.held = true;
      } else {
         found.at = now() + RETRY_MS;
      }
      Some(found.held)
   });
   state_sorted();
   save();
   redraw_lines();
   if held == Some(true) {
      let body = format!(
         "To {}: {}. It's kept in /scheduled to send or remove",
         label(entry.channel).await,
         logic::preview(&entry.content, 60)
      );
      notify("A scheduled message couldn't be sent", Some(body.as_str()), true);
   }
   Err(why)
}

fn state_sorted() {
   STATE.with_borrow_mut(|state| state.entries.sort_by_key(|entry| entry.at));
}

fn look(on: bool) -> Component {
   let desktop = matches!(running_on(), Platform::Windows | Platform::Linux | Platform::Macos);
   Component::Button(Button {
      label:    if on { "Schedule Mode ON (click to disable)" } else { "Schedule Mode OFF (click to enable)" }
         .to_owned(),
      icon:     Some(if desktop { Icon::Svg(CLOCK_SVG.to_owned()) } else { Icon::Mana("Clock".to_owned()) }),
      style:    ButtonStyle::Icon,
      active:   on,
      disabled: false,
   })
}

fn set_mode(on: bool, announce: bool) {
   STATE.with_borrow_mut(|state| {
      state.mode = on;
      if let Some((node, _)) = &state.button {
         let _ = node.update(&look(on));
      }
   });
   if announce {
      toast(if on {
         "Schedule mode on. Your next message waits for a time you pick"
      } else {
         "Schedule mode off"
      });
   }
}

fn sync_button(wanted: bool) {
   STATE.with_borrow_mut(|state| {
      if !wanted {
         state.button = None;
         return;
      }
      if state.button.is_some() {
         return;
      }
      let made = Node::create(BUTTON, &look(state.mode)).and_then(|node| {
         mount(Slot::ComposerActions.name(), &node)
            .map(|mounted| (node, mounted))
      });
      match made {
         Ok(button) => state.button = Some(button),
         Err(err) => write(Level::Info, &format!("no composer button: {}", err.name())),
      }
   });
}

fn sync_shortcut(key: &str) {
   STATE.with_borrow_mut(|state| {
      state.shortcut = None;
      let key = key.trim();
      if key.is_empty() {
         return;
      }
      let shortcut = Shortcut { key: key.to_owned(), ctrl: true, shift: true, alt: false };
      match add_shortcut(SHORTCUT, &shortcut) {
         Ok(mounted) => state.shortcut = Some(mounted),
         Err(err) => write(Level::Info, &format!("no shortcut for {key}: {}", err.name())),
      }
   });
}

fn text_parameter(name: &str, description: &str) -> Parameter {
   Parameter {
      name:        name.to_owned(),
      description: description.to_owned(),
      kind:        ParameterKind::Text,
      required:    true,
   }
}

fn sync_commands(wanted: bool) {
   STATE.with_borrow_mut(|state| {
      state.commands.clear();
      if !wanted {
         return;
      }
      let when = || text_parameter("when", "Like 10m, 1h30m, 9:30pm, tomorrow@9am or 2026-12-25@8am");
      let which = || text_parameter("which", "The number /scheduled shows");
      let rows = [
         (SCHEDULE, "schedule", "Send a message here later", vec![
            when(),
            text_parameter("message", "What to send"),
         ]),
         (LIST, "scheduled", "View the scheduled messages", vec![]),
         (REMOVE, "unschedule", "Stop a scheduled message from being sent", vec![text_parameter(
            "which",
            "The number /scheduled shows, or all",
         )]),
         (RESCHEDULE, "reschedule", "Change when a scheduled message is sent", vec![
            which(),
            when(),
         ]),
         (SEND_NOW, "schedule-now", "Send a scheduled message straight away", vec![which()]),
      ];
      for (hook, name, description, parameters) in rows {
         match declare(hook, name, description, None, &parameters) {
            Ok(command) => state.commands.push(command),
            Err(err) => write(Level::Info, &format!("no /{name}: {err:?}")),
         }
      }
   });
}

fn argument(arguments: &[Argument], name: &str) -> String {
   arguments
      .iter()
      .find(|argument| argument.name == name)
      .and_then(|argument| match &argument.value {
         Value::Text(text) => Some(text.trim().to_owned()),
         Value::Integer(number) => Some(number.to_string()),
         _ => None,
      })
      .unwrap_or_default()
}

/// The queued message `which` names, as its id.
fn pick(which: &str) -> Result<u64, String> {
   STATE.with_borrow(|state| {
      let index = logic::number(which, state.entries.len()).ok_or_else(|| {
         if state.entries.is_empty() {
            "No messages are waiting".to_owned()
         } else {
            format!("Pick a number from 1 to {}, as /scheduled shows", state.entries.len())
         }
      })?;
      Ok(state.entries[index].id)
   })
}

/// The rows of the "Scheduled Messages" window, and the messages they stand for.
async fn view_rows() -> Result<(Node, Vec<u64>), UiError> {
   let entries = STATE.with_borrow(|state| state.entries.clone());
   if entries.is_empty() {
      let empty = window::text("No scheduled messages", TextStyle::Muted)?;
      return Ok((empty, Vec::new()));
   }
   let mut rows = Vec::new();
   for (index, entry) in (0u32..).zip(&entries) {
      let mut time = when_text(entry.at);
      if entry.held {
         time = format!("Held, it was due {}", logic::describe(entry.at, now(), offset));
      }
      let mut about = vec![
         window::text(&label(entry.channel).await, TextStyle::Label)?,
         window::text(&time, TextStyle::Muted)?,
      ];
      if !entry.content.is_empty() {
         about.push(window::text(&logic::shown(&entry.content), TextStyle::Body)?);
      }
      let extras = extras(&entry.body);
      if extras > 0 {
         about.push(window::text(&with_files(extras), TextStyle::Muted)?);
      }
      about.push(window::row(Space::Sm, vec![
         window::button(DELETE_ROW + index, "Delete", ButtonStyle::Danger)?,
         window::button(SEND_ROW + index, "Send Now", ButtonStyle::Secondary)?,
      ])?);
      if index > 0 {
         rows.push(window::divider()?);
      }
      rows.push(window::column(Space::Xs, about)?);
   }
   let ids = entries.iter().map(|entry| entry.id).collect();
   Ok((window::scroll(420, rows)?, ids))
}

fn with_files(count: usize) -> String {
   if count == 1 { "With 1 file or sticker".to_owned() } else { format!("With {count} files or stickers") }
}

async fn open_view() -> Result<(), UiError> {
   let (body, rows) = view_rows().await?;
   let list = Area::new(body)?;
   let root = window::tagged_column(VIEW, Space::Md, Vec::new())?;
   root.insert(list.node(), None);
   let mut buttons = vec![window::button(CLOSE, "Close", ButtonStyle::Secondary)?];
   if !rows.is_empty() {
      buttons.push(window::button(CLEAR, "Clear All", ButtonStyle::Danger)?);
   }
   let footer = window::row(Space::Sm, buttons)?;
   let window = window::open("Scheduled Messages", DialogSize::Medium, &root, Some(&footer))?;
   STATE.with_borrow_mut(|state| {
      state.viewing = Some(Viewing { _window: window, list, rows });
   });
   Ok(())
}

/// Draws the list again when its window is open.
async fn redraw_view() {
   if STATE.with_borrow(|state| state.viewing.is_none()) {
      return;
   }
   let Ok((body, rows)) = view_rows().await else {
      return;
   };
   STATE.with_borrow_mut(|state| {
      if let Some(viewing) = &mut state.viewing {
         viewing.list.swap(body);
         viewing.rows = rows;
      }
   });
}

/// The message on row `index` of the open list.
fn viewed(index: u32) -> Option<u64> {
   STATE.with_borrow(|state| state.viewing.as_ref()?.rows.get(index as usize).copied())
}

fn drop_entry(id: u64) -> Option<Entry> {
   let gone = find(id)?;
   take_phantom(&gone);
   STATE.with_borrow_mut(|state| state.entries.retain(|entry| entry.id != id));
   save();
   Some(gone)
}

fn clear_all() {
   let gone = STATE.with_borrow(|state| state.entries.clone());
   for entry in &gone {
      take_phantom(entry);
   }
   STATE.with_borrow_mut(|state| state.entries.clear());
   save();
}

async fn remove(which: &str) -> String {
   if which.eq_ignore_ascii_case("all") {
      let count = STATE.with_borrow(|state| state.entries.len());
      if count == 0 {
         return "No messages are waiting".to_owned();
      }
      let rows = vec![
         Row { label: format!("Remove all {count}"), icon: None, danger: true },
         Row { label: "Keep them".to_owned(), icon: None, danger: false },
      ];
      let asked = format!("{count} scheduled messages will never be sent. This can't be undone.");
      if choose(Some("Remove every scheduled message?".to_owned()), Some(asked), rows).await != Some(0) {
         return "Kept them all".to_owned();
      }
      clear_all();
      return format!("Removed all {count}");
   }
   let id = match pick(which) {
      Ok(id) => id,
      Err(why) => return why,
   };
   let gone = drop_entry(id);
   match gone {
      Some(entry) => format!("Removed. It said: {}", logic::preview(&entry.content, 200)),
      None => "That message is no longer waiting".to_owned(),
   }
}

fn reschedule(which: &str, when: &str) -> String {
   let options = Options::load();
   let id = match pick(which) {
      Ok(id) => id,
      Err(why) => return why,
   };
   let at = match logic::when(when, now(), &options.rules(), offset) {
      Ok(at) => at,
      Err(why) => return why,
   };
   let moved = STATE.with_borrow_mut(|state| {
      let channel = state.entries.iter().find(|entry| entry.id == id)?.channel;
      if logic::crowded(&state.entries, channel, at, options.per_minute(), Some(id)) {
         return Some(Err(format!(
            "That channel already has {} messages set for that minute",
            options.per_minute()
         )));
      }
      let entry = state.entries.iter_mut().find(|entry| entry.id == id)?;
      entry.at = at;
      entry.held = false;
      entry.tries = 0;
      Some(Ok(()))
   });
   match moved {
      Some(Ok(())) => {
         state_sorted();
         save();
         redraw_lines();
         start_ticking();
         format!("Moved to {}", when_text(at))
      },
      Some(Err(why)) => why,
      None => "That message is no longer waiting".to_owned(),
   }
}

async fn send_now(which: &str) -> String {
   let id = match pick(which) {
      Ok(id) => id,
      Err(why) => return why,
   };
   match deliver(id, &Options::load()).await {
      Ok(()) => "Sent".to_owned(),
      Err(why) => format!("Not sent: {why}. It stays in the list"),
   }
}

/// The preset times that can be read, with when each one is.
fn quick_times(options: &Options) -> Vec<(String, u64)> {
   let now = now();
   logic::presets(&options.presets)
      .into_iter()
      .filter_map(|preset| {
         let at = logic::when(&preset, now, &options.rules(), offset).ok()?;
         Some((preset, at))
      })
      .collect()
}

fn draw_form(asking: &FormState<'_>) -> Result<Node, UiError> {
   let mut parts = vec![
      window::text(&format!("Scheduling for: {}", asking.to), TextStyle::Body)?,
      window::text("Schedule Type", TextStyle::Label)?,
      window::row(Space::Sm, vec![
         window::pick(BY_DELAY, "Delay", !asking.by_time)?,
         window::pick(BY_TIME, "Specific Time", asking.by_time)?,
      ])?,
   ];
   if asking.by_time {
      parts.push(window::text("Date & Time", TextStyle::Label)?);
      parts.push(window::input(TIME, asking.time, "tomorrow 9am, or 2026-12-25 18:30", false)?);
   } else {
      parts.push(window::text("Delay (minutes)", TextStyle::Label)?);
      parts.push(window::input(DELAY, asking.delay, "5", false)?);
   }
   let times = quick_times(&Options::load());
   if !times.is_empty() {
      let now = now();
      let labels: Vec<(String, String)> = times
         .into_iter()
         .map(|(preset, at)| {
            let label = format!("{preset} ({})", logic::describe(at, now, offset));
            (preset, label)
         })
         .collect();
      let mut entries = vec![("", "Use the time above")];
      entries.extend(labels.iter().map(|(preset, label)| (preset.as_str(), label.as_str())));
      parts.push(window::text("Or a time you use often", TextStyle::Label)?);
      parts.push(window::select(PRESET, &entries, "")?);
   }
   if !asking.error.is_empty() {
      parts.push(window::coloured(asking.error, TextStyle::Body, RED)?);
   }
   window::column(Space::Sm, parts)
}

/// What the window's form is drawn from.
struct FormState<'a> {
   to:      &'a str,
   by_time: bool,
   delay:   &'a str,
   time:    &'a str,
   error:   &'a str,
}

/// Asks when to send a message held back by schedule mode.
async fn offer(pending: Pending) -> Result<(), UiError> {
   let to = label(pending.channel).await;
   let delay = "5".to_owned();
   let form = Area::new(draw_form(&FormState {
      to:      &to,
      by_time: false,
      delay:   &delay,
      time:    "",
      error:   "",
   })?)?;
   let root = window::tagged_column(WINDOW, Space::Md, Vec::new())?;
   root.insert(form.node(), None);
   let footer = window::row(Space::Sm, vec![
      window::button(CANCEL, "Cancel", ButtonStyle::Secondary)?,
      window::button(CONFIRM, "Schedule", ButtonStyle::Primary)?,
   ])?;
   let window = window::open("Schedule Message", DialogSize::Small, &root, Some(&footer))?;
   let earlier = STATE.with_borrow_mut(|state| {
      state.asking.replace(Asking {
         _window: window,
         form,
         pending,
         to,
         by_time: false,
         delay,
         time: String::new(),
         error: String::new(),
      })
   });
   if let Some(earlier) = earlier {
      put_back(&earlier.pending);
   }
   Ok(())
}

/// Changes the open window, then draws its form again.
fn edit_form(edit: impl FnOnce(&mut Asking)) {
   STATE.with_borrow_mut(|state| {
      let Some(asking) = &mut state.asking else {
         return;
      };
      edit(asking);
      let drawn = draw_form(&FormState {
         to:      &asking.to,
         by_time: asking.by_time,
         delay:   &asking.delay,
         time:    &asking.time,
         error:   &asking.error,
      });
      match drawn {
         Ok(body) => asking.form.swap(body),
         Err(err) => write(Level::Warn, &format!("drawing the window: {}", err.name())),
      }
   });
}

/// Keeps what is typed without drawing the form again, so the typing cursor stays put.
fn typed(edit: impl FnOnce(&mut Asking)) {
   STATE.with_borrow_mut(|state| {
      if let Some(asking) = &mut state.asking {
         edit(asking);
      }
   });
}

/// Schedules the window's message for `preset`, or for what its boxes say.
fn confirm(preset: Option<&str>) {
   let Some((pending, by_time, delay, time)) = STATE.with_borrow(|state| {
      let asking = state.asking.as_ref()?;
      Some((asking.pending.clone(), asking.by_time, asking.delay.clone(), asking.time.clone()))
   }) else {
      return;
   };
   let rules = Options::load().rules();
   let now = now();
   let at = match preset {
      Some(preset) => logic::when(preset, now, &rules, offset),
      None if by_time => logic::when(&time, now, &rules, offset),
      None => logic::delay(&delay)
         .map(|ms| now.saturating_add(ms))
         .ok_or_else(|| "Please enter a valid delay (minimum 1 minute)".to_owned()),
   };
   match at.and_then(|at| schedule(&pending, at)) {
      Ok(_) => {
         drop(STATE.with_borrow_mut(|state| state.asking.take()));
         toast("Message scheduled!");
      },
      Err(why) => edit_form(|asking| asking.error = why),
   }
}

/// Closes the window without scheduling.
fn cancel() {
   if let Some(asking) = STATE.with_borrow_mut(|state| state.asking.take()) {
      put_back(&asking.pending);
   }
}

/// Hands back a message that was not scheduled, so its text is never lost.
fn put_back(pending: &Pending) {
   if pending.text.is_empty() {
      return;
   }
   let here = current_place().channel == Some(pending.channel);
   if here && insert_composer(&pending.text).is_ok() {
      return;
   }
   copy(&pending.text);
   toast("Not scheduled. The message is on your clipboard");
}

/// Messages that came due while Discord was closed.
fn catch_up(options: &Options) {
   let now = now();
   let missed = STATE.with_borrow_mut(|state| {
      let mut missed = 0;
      for entry in state.entries.iter_mut().filter(|entry| !entry.held && entry.at + GRACE_MS < now) {
         missed += 1;
         if options.missed == Missed::Hold {
            entry.held = true;
         }
      }
      missed
   });
   if missed == 0 {
      return;
   }
   let plural = if missed == 1 { "message was" } else { "messages were" };
   match options.missed {
      Missed::Hold => {
         save();
         notify(
            &format!("{missed} scheduled {plural} missed while Discord was closed"),
            Some("They're held. Use /scheduled to see them, /schedule-now to send or /unschedule to drop"),
            true,
         );
      },
      Missed::Send => {
         if options.show_notifications {
            toast(&format!("Sending {missed} scheduled {plural} missed while Discord was closed"));
         }
      },
   }
}

struct ScheduledMessages;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [messages, discord_read, discord_write, gateway, rewrite],
   description: "Write a message now and have it sent later, from the clock button or /schedule",
   version: "0.2.0",
   author: "HaloCord (from Equicord's ScheduledMessages by mmeta and prism)",
   enabled: false,
)]
impl Plugin for ScheduledMessages {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      STATE.with_borrow_mut(|state| {
         state.entries = load();
         let reactions = Route {
            method:   None,
            endpoint: Api::Reaction.into(),
         };
         state.hooks = vec![intercept_requests(REACTIONS, &reactions)];
         state.line = decorate(LINE, Decoration::MessageContent.name(), 0)
            .inspect_err(|err| write(Level::Info, &format!("no line in chat: {}", err.name())))
            .ok();
      });
      hold::start(SENDS, CREATED)?;
      defer(PHANTOMS, 0);
      catch_up(&options);
      sync_button(options.show_button);
      sync_shortcut(&options.shortcut_key);
      sync_commands(options.commands);
      start_ticking();
      Ok(())
   }

   fn discord_request(tag: u32, request: Request, body: &Body) -> RequestVerdict {
      if tag == REACTIONS {
         let (Some(message), Some(emoji)) = (request.message, logic::reaction(&request.path)) else {
            return RequestVerdict::Keep;
         };
         let ours = STATE.with_borrow_mut(|state| {
            let Some(entry) = state.entries.iter_mut().find(|entry| entry.phantom == message)
            else {
               return false;
            };
            entry.reactions.retain(|had| had != emoji);
            if request.method == Method::Put {
               entry.reactions.push(emoji.to_owned());
            }
            true
         });
         if ours {
            save();
         }
         // Discord never gets it: the copy is marked as being on this device only.
         return RequestVerdict::Keep;
      }
      if tag != SENDS || !STATE.with_borrow(|state| state.mode) {
         return RequestVerdict::Keep;
      }
      let (Some(channel), Some(json)) = (request.channel, body.json()) else {
         return RequestVerdict::Keep;
      };
      let text = json.get("content").and_then(|text| text.text()).unwrap_or_default();
      let body = json.to_text();
      if text.trim().is_empty() && extras(&body) == 0 {
         return RequestVerdict::Keep;
      }
      let id = NEXT_PENDING.get() + 1;
      NEXT_PENDING.set(id);
      STATE.with_borrow_mut(|state| {
         state.pending.insert(id, Pending { channel, guild: request.guild, text, body });
      });
      if !Options::load().stay_on {
         set_mode(false, false);
      }
      hold::swallow(channel, &json);
      defer(PICK, id);
      RequestVerdict::Drop
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      if tag == CREATED {
         hold::created(payload);
      }
   }

   fn render(_tag: u32, id: u64) -> Option<Rendered> {
      STATE.with_borrow(|state| {
         let entry = state.entries.iter().find(|entry| entry.phantom == id)?;
         let now = now();
         let mut text = if entry.held {
            "Held. Send or remove it from /scheduled".to_owned()
         } else {
            format!(
               "Scheduled for {}{}",
               logic::describe(entry.at, now, offset),
               logic::remaining(entry.at, now)
            )
         };
         let extras = extras(&entry.body);
         if extras > 0 {
            text.push_str(&format!(". {}", with_files(extras)));
         }
         Some(Rendered {
            pieces: vec![Piece { text, color: None, icons: Vec::new() }],
            tint:   Some(FADED),
         })
      })
   }

   async fn deferred(tag: u32, id: u64) {
      match tag {
         PICK => {
            let pending = STATE.with_borrow_mut(|state| state.pending.remove(&id));
            if let Some(pending) = pending
               && let Err(err) = offer(pending.clone()).await
            {
               write(Level::Warn, &format!("opening the window: {}", err.name()));
               put_back(&pending);
            }
         },
         PHANTOMS if id == 0 => {
            for _ in 0..SIGN_IN_TRIES {
               if current_user().is_some() {
                  break;
               }
               sleep(logic::SECOND as u32).await;
            }
            sync_phantoms().await;
         },
         PHANTOMS => show_phantom(id).await,
         TICK_LOOP => tick(id).await,
         _ => {},
      }
   }

   async fn command_with(tag: u32, arguments: Vec<Argument>, place: Place) -> Outcome {
      let reply = match tag {
         SCHEDULE => {
            let Some(channel) = place.channel else {
               return Outcome::Reply("Open a channel first".to_owned());
            };
            let options = Options::load();
            match logic::when(&argument(&arguments, "when"), now(), &options.rules(), offset) {
               Ok(at) => {
                  let pending = Pending {
                     channel,
                     guild: place.guild,
                     text: argument(&arguments, "message"),
                     body: String::new(),
                  };
                  schedule(&pending, at).unwrap_or_else(|why| why)
               },
               Err(why) => why,
            }
         },
         LIST => match open_view().await {
            Ok(()) => return Outcome::None,
            Err(err) => format!("Could not open the list: {}", err.name()),
         },
         REMOVE => remove(&argument(&arguments, "which")).await,
         RESCHEDULE => reschedule(&argument(&arguments, "which"), &argument(&arguments, "when")),
         SEND_NOW => send_now(&argument(&arguments, "which")).await,
         _ => return Outcome::None,
      };
      Outcome::Reply(reply)
   }

   async fn ui_event(tag: u32, event: Press, _place: Place) {
      match (tag, event) {
         (BUTTON | SHORTCUT, Press::Press) => {
            let on = !STATE.with_borrow(|state| state.mode);
            set_mode(on, tag == SHORTCUT);
         },
         (BY_DELAY | BY_TIME, Press::Press) => edit_form(|asking| {
            asking.by_time = tag == BY_TIME;
            asking.error.clear();
         }),
         (DELAY, Press::Input(text)) => typed(|asking| asking.delay = text),
         (TIME, Press::Input(text)) => typed(|asking| asking.time = text),
         (PRESET, Press::Input(preset)) if !preset.is_empty() => confirm(Some(&preset)),
         (CONFIRM, Press::Press) | (DELAY | TIME, Press::Submit(_)) => confirm(None),
         (CANCEL, Press::Press) | (WINDOW, Press::Dismissed) => cancel(),
         (CLOSE, Press::Press) | (VIEW, Press::Dismissed) => {
            drop(STATE.with_borrow_mut(|state| state.viewing.take()));
         },
         (CLEAR, Press::Press) => {
            clear_all();
            redraw_view().await;
            toast("All scheduled messages cleared");
         },
         (SEND_ROW.., Press::Press) => {
            if let Some(id) = viewed(tag - SEND_ROW)
               && let Err(why) = deliver(id, &Options::load()).await
            {
               toast(&format!("Failed to send scheduled message: {why}"));
               redraw_view().await;
            }
         },
         (DELETE_ROW.., Press::Press) => {
            if let Some(id) = viewed(tag - DELETE_ROW) {
               drop_entry(id);
               redraw_view().await;
               toast("Scheduled message removed");
            }
         },
         _ => {},
      }
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::ShowButton => sync_button(options.show_button),
         OptionsKey::ShortcutKey => sync_shortcut(&options.shortcut_key),
         OptionsKey::Commands => sync_commands(options.commands),
         OptionsKey::ShowPhantoms => sync_phantoms().await,
         OptionsKey::CheckSeconds => {
            stop_ticking();
            start_ticking();
         },
         _ => {},
      }
   }
}
