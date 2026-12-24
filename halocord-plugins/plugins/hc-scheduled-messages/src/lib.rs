mod logic;

use std::{
   cell::{
      Cell,
      RefCell,
   },
   collections::BTreeMap,
};

use exports::sunbird::plugin::{
   messages_handler,
   ui_handler,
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
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::{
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
   messages::{
      SendHook,
      hook_send,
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
      Mounted,
      Node,
      Shortcut,
      add_shortcut,
      choose,
      copy,
      current_place,
      insert_composer,
      mount,
      notify,
      toast,
   },
};
use sunbird_sdk::Slot;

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

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Button,
   Send,
   Pick,
   Tick,
   Schedule,
   List,
   Remove,
   Reschedule,
   SendNow,
   Shortcut,
}

const SAVED: &str = "queue";
const RETRIES: u32 = 3;
const RETRY_MS: u64 = 30 * logic::SECOND;
/// A message this late when Discord opens was missed while it was closed.
const GRACE_MS: u64 = logic::MINUTE;
const LABELS_KEPT: usize = 200;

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
}

#[derive(sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct Queue {
   items: Vec<Stored>,
}

struct Pending {
   channel: u64,
   text:    String,
}

#[derive(Default)]
struct State {
   entries:  Vec<Entry>,
   mode:     bool,
   button:   Option<(Node, Mounted)>,
   shortcut: Option<Mounted>,
   commands: Vec<Command>,
   send:     Option<SendHook>,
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

/// Puts a message in the queue and returns what to tell the user.
fn schedule(channel: u64, content: String, at: u64) -> Result<String, String> {
   let options = Options::load();
   let content = content.trim().to_owned();
   if content.is_empty() {
      return Err("There's no message to schedule".to_owned());
   }
   if logic::length(&content) > logic::LIMIT {
      return Err(format!("That message is over Discord's {} character limit", logic::LIMIT));
   }
   STATE.with_borrow_mut(|state| {
      if state.entries.len() >= options.max_queued() {
         return Err(format!(
            "{} messages are already waiting. Send or remove some with /scheduled first",
            state.entries.len()
         ));
      }
      if logic::crowded(&state.entries, channel, at, options.per_minute(), None) {
         return Err(format!(
            "That channel already has {} messages set for that minute. Pick another time",
            options.per_minute()
         ));
      }
      let id = logic::next_id(&state.entries, now());
      logic::add(&mut state.entries, Entry { id, channel, content, at, held: false, tries: 0 });
      Ok(())
   })?;
   save();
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
   defer(Hook::Tick.into(), generation);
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
      defer(Hook::Tick.into(), generation);
   }
}

/// Sends one queued message. A failure retries a few times, then holds the message so its text
/// is never lost.
async fn deliver(id: u64, options: &Options) -> Result<(), String> {
   let Some(entry) = STATE.with_borrow(|state| state.entries.iter().find(|entry| entry.id == id).cloned())
   else {
      return Err("That message is no longer waiting".to_owned());
   };
   let request = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{}/messages", entry.channel),
      body:   Some(logic::body(&entry.content, now(), options.silent)),
   };
   let failure = match send(request).await {
      Ok(response) if (200..300).contains(&response.status) => None,
      Ok(response) => Some(format!("Discord refused it ({})", response.status)),
      Err(err) => Some(err.name().to_owned()),
   };
   let Some(why) = failure else {
      STATE.with_borrow_mut(|state| state.entries.retain(|entry| entry.id != id));
      save();
      if options.show_notifications {
         toast(&format!("Scheduled message sent to {}", label(entry.channel).await));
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
      label:    if on { "Schedule mode (on)" } else { "Schedule mode (off)" }.to_owned(),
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
      let made = Node::create(Hook::Button.into(), &look(state.mode)).and_then(|node| {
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
      match add_shortcut(Hook::Shortcut.into(), &shortcut) {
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
         (Hook::Schedule, "schedule", "Send a message here later", vec![
            when(),
            text_parameter("message", "What to send"),
         ]),
         (Hook::List, "scheduled", "List the messages waiting to be sent", vec![]),
         (Hook::Remove, "unschedule", "Stop a scheduled message from being sent", vec![text_parameter(
            "which",
            "The number /scheduled shows, or all",
         )]),
         (Hook::Reschedule, "reschedule", "Change when a scheduled message is sent", vec![
            which(),
            when(),
         ]),
         (Hook::SendNow, "schedule-now", "Send a scheduled message straight away", vec![which()]),
      ];
      for (hook, name, description, parameters) in rows {
         match declare(hook.into(), name, description, None, &parameters) {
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

async fn listing() -> String {
   let entries = STATE.with_borrow(|state| state.entries.clone());
   if entries.is_empty() {
      return "No messages are waiting. Use /schedule or the clock button to add one".to_owned();
   }
   let mut out = format!("{} waiting:", entries.len());
   for (at, entry) in entries.iter().enumerate() {
      let held = if entry.held { " (held, send it with /schedule-now)" } else { "" };
      out.push_str(&format!(
         "\n{}. {} to {}{held}: {}",
         at + 1,
         when_text(entry.at),
         label(entry.channel).await,
         logic::preview(&entry.content, 80)
      ));
   }
   out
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
      STATE.with_borrow_mut(|state| state.entries.clear());
      save();
      return format!("Removed all {count}");
   }
   let id = match pick(which) {
      Ok(id) => id,
      Err(why) => return why,
   };
   let gone = STATE.with_borrow_mut(|state| {
      let at = state.entries.iter().position(|entry| entry.id == id)?;
      Some(state.entries.remove(at))
   });
   save();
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

/// Offers the preset times for a message held back by schedule mode.
async fn offer(pending_id: u64) {
   let Some(pending) = STATE.with_borrow_mut(|state| state.pending.remove(&pending_id)) else {
      return;
   };
   let options = Options::load();
   let now = now();
   let times: Vec<(String, u64)> = logic::presets(&options.presets)
      .into_iter()
      .filter_map(|preset| {
         let at = logic::when(&preset, now, &options.rules(), offset).ok()?;
         Some((preset, at))
      })
      .collect();
   let mut rows: Vec<Row> = times
      .iter()
      .map(|(preset, at)| {
         Row {
            label:  format!("{preset} ({})", logic::describe(*at, now, offset)),
            icon:   None,
            danger: false,
         }
      })
      .collect();
   rows.push(Row { label: "Don't schedule it".to_owned(), icon: None, danger: false });
   let picked = choose(Some("Send this message when?".to_owned()), None, rows).await;
   let chosen = picked.and_then(|index| times.get(index as usize));
   let Some((_, at)) = chosen else {
      put_back(&pending);
      return;
   };
   match schedule(pending.channel, pending.text.clone(), *at) {
      Ok(note) => {
         toast(&note);
         if !options.stay_on {
            set_mode(false, false);
         }
      },
      Err(why) => {
         toast(&why);
         put_back(&pending);
      },
   }
}

/// Hands back a message that was not scheduled, so its text is never lost.
fn put_back(pending: &Pending) {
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
   tags: Hook,
   settings: Options,
   grants: [messages, discord_read, discord_write],
   description: "Write a message now and have it sent later, from the clock button or /schedule",
   version: "0.1.0",
   author: "HaloCord (from Equicord's ScheduledMessages by mmeta and prism)",
   enabled: false,
)]
impl Plugin for ScheduledMessages {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      STATE.with_borrow_mut(|state| {
         state.entries = load();
         state.send = Some(hook_send(Hook::Send.into()));
      });
      catch_up(&options);
      sync_button(options.show_button);
      sync_shortcut(&options.shortcut_key);
      sync_commands(options.commands);
      start_ticking();
      Ok(())
   }

   fn send(_tag: Hook, text: String, place: Place) -> messages_handler::Verdict {
      let Some(channel) = place.channel else {
         return messages_handler::Verdict::Keep;
      };
      if text.trim().is_empty() || !STATE.with_borrow(|state| state.mode) {
         return messages_handler::Verdict::Keep;
      }
      let id = NEXT_PENDING.get() + 1;
      NEXT_PENDING.set(id);
      STATE.with_borrow_mut(|state| state.pending.insert(id, Pending { channel, text }));
      defer(Hook::Pick.into(), id);
      messages_handler::Verdict::Drop
   }

   async fn deferred(tag: Hook, id: u64) {
      match tag {
         Hook::Pick => offer(id).await,
         Hook::Tick => tick(id).await,
         _ => {},
      }
   }

   async fn command_with(tag: Hook, arguments: Vec<Argument>, place: Place) -> Outcome {
      let reply = match tag {
         Hook::Schedule => {
            let Some(channel) = place.channel else {
               return Outcome::Reply("Open a channel first".to_owned());
            };
            let options = Options::load();
            match logic::when(&argument(&arguments, "when"), now(), &options.rules(), offset) {
               Ok(at) => schedule(channel, argument(&arguments, "message"), at).unwrap_or_else(|why| why),
               Err(why) => why,
            }
         },
         Hook::List => listing().await,
         Hook::Remove => remove(&argument(&arguments, "which")).await,
         Hook::Reschedule => reschedule(&argument(&arguments, "which"), &argument(&arguments, "when")),
         Hook::SendNow => send_now(&argument(&arguments, "which")).await,
         _ => return Outcome::None,
      };
      Outcome::Reply(reply)
   }

   async fn ui_event(tag: Hook, event: ui_handler::Event, _place: Place) {
      if !matches!(event, ui_handler::Event::Press) {
         return;
      }
      if matches!(tag, Hook::Button | Hook::Shortcut) {
         let on = !STATE.with_borrow(|state| state.mode);
         set_mode(on, true);
      }
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::ShowButton => sync_button(options.show_button),
         OptionsKey::ShortcutKey => sync_shortcut(&options.shortcut_key),
         OptionsKey::Commands => sync_commands(options.commands),
         OptionsKey::CheckSeconds => {
            stop_ticking();
            start_ticking();
         },
         _ => {},
      }
   }
}
