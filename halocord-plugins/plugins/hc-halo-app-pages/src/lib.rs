//! Performance and Caches: Yapfast's Performance page and HaloCord's CacheResetButton, as pages
//! opened with `/performance` and `/caches`.
//!
//! - Performance: Sunbird's version, how long Discord's API takes to answer, how many gateway
//!   events arrived in the last minute (updated every 2 s while the page is open), and how much
//!   Discord keeps in its cache.
//! - Caches: each of Discord's cache tables with its rows and size.
//!
//! A plugin can't read Phoenix's own memory or processor use, nor clear its caches. "Ask Phoenix
//! for its own numbers" (off) adds what Phoenix's client commands `store_memory_report`,
//! `store_disk_usage`, `media_cache_budgets` and, in a call, `voice_media_stats` report; they
//! haven't yet been seen to answer from a plugin on Linux, so they're asked only when that is on.
mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::Minute;
use sunbird::plugin::{
   commands::{
      Command,
      Outcome,
      register,
   },
   discord::get,
   discord_write::command,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      defer,
      now,
      running_on,
      sleep,
      sunbird_version,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   stores::{
      Cell,
      sql,
   },
   types::Place,
   ui::{
      Align,
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      open_page,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "performancePage",
      title = "Performance page",
      description = "/performance opens a page of HaloCord's version, Discord's answer time, gateway events and cache size",
      default = true
   )]
   performance: bool,
   #[setting(
      key = "cachesPage",
      title = "Caches page",
      description = "/caches opens a page of Discord's cache tables, their rows and sizes",
      default = true
   )]
   caches:      bool,
   #[setting(
      key = "phoenixNumbers",
      title = "Include Discord diagnostics",
      description = "Also show Discord's memory, disk and call reports when the running build supports them",
      default = false
   )]
   phoenix:     bool,
}

const PERFORMANCE: u32 = 1;
const CACHES: u32 = 2;
const EVENTS: u32 = 3;
const TICK: u32 = 4;
const STATIC: u32 = 10;
const REFRESH: u32 = 11;

/// The gateway events counted, each with its plain name.
const COUNTED: [(&str, &str); 7] = [
   ("MESSAGE_CREATE", "new messages"),
   ("MESSAGE_UPDATE", "edits"),
   ("MESSAGE_DELETE", "deletes"),
   ("TYPING_START", "typing"),
   ("PRESENCE_UPDATE", "presence changes"),
   ("PASSIVE_UPDATE_V2", "server updates"),
   ("VOICE_STATE_UPDATE", "voice changes"),
];

#[derive(Default)]
struct State {
   commands: Vec<Command>,
   hooks:    Vec<Subscription>,
   minutes:  Vec<Minute>,
   page:     Option<Mounted>,
   /// The page's live text and what it shows: true for Performance, false for Caches.
   live:     Option<(Node, bool)>,
   /// The lines measured on open or Refresh, kept while the live part ticks.
   measured: Vec<String>,
   ticking:  bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Whether this Sunbird runs Discord's commands inside Discord's runtime, where one that waits on
/// the network can't crash it: Halo's private build (its version ends in `-halo`), or any build
/// whose command runner grants the `commands-in-runtime` capability tweak, which changes nothing
/// and is let go at once. Asked once per start.
fn commands_safe() -> bool {
   capable(&["commands-in-runtime"])
}

/// Halo's build, or one that grants every capability tweak in `names`, cached for the plugin's
/// life. A build without one refuses its name without asking Discord anything.
fn capable(names: &[&str]) -> bool {
   thread_local! {
      static KNOWN: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
   }
   KNOWN.with(|known| {
      if let Some(capable) = known.get() {
         return capable;
      }
      let capable = logic::private_build(&sunbird_version())
         || names.iter().all(|name| sunbird::plugin::tweaks::take(name).is_ok());
      known.set(Some(capable));
      capable
   })
}

fn cell_u64(cell: Option<&Cell>) -> u64 {
   match cell {
      Some(Cell::Integer(number)) => u64::try_from(*number).unwrap_or(0),
      Some(Cell::Text(text)) => text.parse().unwrap_or(0),
      _ => 0,
   }
}

/// Each cache table's rows and bytes, biggest first.
async fn tables() -> Vec<(String, u64, u64)> {
   let names = sql("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'".to_owned(), Vec::new())
      .await
      .map(|rows| rows.rows)
      .unwrap_or_default();
   let mut found = Vec::new();
   for row in names {
      let Some(Cell::Text(table)) = row.into_iter().next() else { continue };
      // Table names come from the cache itself, never from input; still, only plain names.
      if !table.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
         continue;
      }
      let query = format!("SELECT count(*), coalesce(sum(length(k) + length(v)), 0) FROM {table}");
      let Ok(rows) = sql(query, Vec::new()).await else { continue };
      let Some(row) = rows.rows.first() else { continue };
      found.push((table, cell_u64(row.first()), cell_u64(row.get(1))));
   }
   found.sort_by_key(|table| std::cmp::Reverse(table.2));
   found
}

/// A report from one of Phoenix's commands as lines, numbers and one level of nesting.
fn report_lines(title: &str, reply: &str) -> Vec<String> {
   let mut lines = vec![format!("{title}:")];
   let Some(json) = Value::parse(reply) else {
      lines.push(format!("  {}", reply.chars().take(200).collect::<String>()));
      return lines;
   };
   let mut add = |key: &str, value: &Value| match value.kind() {
      Kind::Number => lines.push(format!("  {}", logic::report_line(key, value.number().unwrap_or(0.0)))),
      Kind::Boolean => lines.push(format!("  {key}: {}", value.boolean().unwrap_or(false))),
      Kind::Text => lines.push(format!("  {key}: {}", value.text().unwrap_or_default().chars().take(80).collect::<String>())),
      Kind::Array => lines.push(format!("  {key}: {} items", value.items().len())),
      _ => {},
   };
   match json.kind() {
      Kind::Object => {
         for (key, value) in json.entries() {
            if value.kind() == Kind::Object {
               for (inner, nested) in value.entries() {
                  add(&format!("{key}.{inner}"), &nested);
               }
            } else {
               add(&key, &value);
            }
         }
      },
      _ => add("answer", &json),
   }
   lines.truncate(60);
   lines
}

async fn ask_phoenix(name: &str, args: &str) -> Vec<String> {
   match command(name.to_owned(), args.to_owned()).await {
      Ok(reply) => report_lines(name, &reply),
      Err(err) => vec![format!("{name}: no answer ({err})")],
   }
}

/// The lines measured once per open or Refresh.
async fn measure(performance: bool) -> Vec<String> {
   let options = Options::load();
   let mut lines = Vec::new();
   let found = tables().await;
   let rows: u64 = found.iter().map(|table| table.1).sum();
   let size: u64 = found.iter().map(|table| table.2).sum();
   if performance {
      lines.push(format!("HaloCord {} on {:?}", sunbird_version(), running_on()));
      let started = now();
      let answer = get("/users/@me".to_owned()).await;
      let took = now().saturating_sub(started);
      lines.push(match answer {
         Ok(response) if response.status == 200 => format!("Discord's API answered in {took} ms"),
         Ok(response) => format!("Discord's API answered {} in {took} ms", response.status),
         Err(err) => format!("Discord's API didn't answer: {}", err.name()),
      });
      lines.push(format!("Discord's cache: {} rows, {}", logic::count(rows), logic::bytes(size)));
      for (table, count, bytes) in found.iter().take(4) {
         lines.push(format!("  {}: {} rows, {}", logic::table_name(table), logic::count(*count), logic::bytes(*bytes)));
      }
      if options.phoenix && !commands_safe() {
         lines.push("This HaloCord build cannot read Discord's diagnostics.".to_owned());
      } else if options.phoenix {
         lines.extend(ask_phoenix("store_memory_report", "{}").await);
         if let Ok(reply) = command("voice_state".to_owned(), "{}".to_owned()).await
            && Value::parse(&reply).and_then(|state| state.get("channel_id")).is_some_and(|channel| channel.kind() == Kind::Text)
         {
            lines.extend(ask_phoenix("voice_media_stats", "{}").await);
         }
      }
   } else {
      lines.push(format!("Discord's cache: {} rows, {} in all", logic::count(rows), logic::bytes(size)));
      for (table, count, bytes) in &found {
         lines.push(format!("  {}: {} rows, {}", logic::table_name(table), logic::count(*count), logic::bytes(*bytes)));
      }
      lines.push(String::new());
      lines.push("Pictures, avatars and videos sit in Discord's image caches, which a plugin can't read or clear.".to_owned());
      lines.push("HaloCord's \"Small image caches\" setting keeps a quarter as much.".to_owned());
      if options.phoenix && !commands_safe() {
         lines.push("This HaloCord build cannot read Discord's diagnostics.".to_owned());
      } else if options.phoenix {
         lines.extend(ask_phoenix("store_disk_usage", "{}").await);
         lines.extend(ask_phoenix("media_cache_budgets", "{}").await);
      }
   }
   lines
}

/// The live lines: gateway events in the last minute.
fn live_lines() -> Vec<String> {
   let at = now();
   STATE.with_borrow_mut(|state| {
      let counts: Vec<(usize, &str)> =
         state.minutes.iter_mut().zip(COUNTED).map(|(minute, (_, words))| (minute.count(at), words)).collect();
      let total: usize = counts.iter().map(|(count, _)| count).sum();
      let mut lines = vec![format!("Gateway events in the last minute: {}", logic::count(total as u64))];
      for (count, words) in counts {
         lines.push(format!("  {words}: {}", logic::count(count as u64)));
      }
      lines
   })
}

fn redraw() {
   let (live, measured) = STATE.with_borrow(|state| (state.live.as_ref().map(|(_, performance)| *performance), state.measured.clone()));
   let Some(performance) = live else { return };
   let mut lines = measured;
   if performance {
      lines.push(String::new());
      lines.extend(live_lines());
   }
   STATE.with_borrow(|state| {
      if let Some((node, _)) = &state.live {
         let _ = node.update(&Component::Text(Text { value: lines.join("\n"), style: TextStyle::Code, color: None }));
      }
   });
}

fn node(tag: u32, component: &Component) -> Result<Node, String> {
   Node::create(tag, component).map_err(|err| format!("{err:?}"))
}

async fn open(performance: bool) -> Result<(), String> {
   let measured = measure(performance).await;
   let root = node(STATIC, &Component::Column(Stack { gap: Space::Md, align: Align::Stretch, wrap: false }))?;
   root.insert(
      &node(REFRESH, &Component::Button(Button {
         label:    "Refresh".to_owned(),
         icon:     None,
         style:    ButtonStyle::Secondary,
         active:   false,
         disabled: false,
      }))?,
      None,
   );
   let live = node(STATIC, &Component::Text(Text { value: String::new(), style: TextStyle::Code, color: None }))?;
   root.insert(&live, None);
   let page = open_page(if performance { "Performance" } else { "Caches" }, &root).map_err(|err| format!("{err:?}"))?;
   let start = STATE.with_borrow_mut(|state| {
      state.page = Some(page);
      state.live = Some((live, performance));
      state.measured = measured;
      !std::mem::replace(&mut state.ticking, true)
   });
   redraw();
   if start {
      defer(TICK, 0);
   }
   Ok(())
}

fn close() {
   STATE.with_borrow_mut(|state| {
      state.page = None;
      state.live = None;
      state.measured.clear();
   });
}

fn sync(options: &Options) {
   STATE.with_borrow_mut(|state| {
      state.commands.clear();
      for (on, tag, name, about) in [
         (options.performance, PERFORMANCE, "performance", "Opens a page of HaloCord's and Discord's numbers"),
         (options.caches, CACHES, "caches", "Opens a page of Discord's cache tables and their sizes"),
      ] {
         if !on {
            continue;
         }
         match register(tag, name, about, None) {
            Ok(command) => state.commands.push(command),
            Err(err) => write(Level::Warn, &format!("hc-halo-app-pages: /{name}: {err:?}")),
         }
      }
   });
}

struct AppPages;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_write],
   enabled: false,
   description: "Performance and Caches: /performance and /caches pages of HaloCord's and Discord's numbers",
   version: "0.1.1",
   author: "Halo",
)]
impl Plugin for AppPages {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::new();
      for (event, _) in COUNTED {
         let none = Filter { channel: None, guild: None, author: None };
         match subscribe(EVENTS, event, none) {
            Ok(hook) => hooks.push(hook),
            Err(err) => write(Level::Info, &format!("hc-halo-app-pages: {event} not counted: {}", err.name())),
         }
      }
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.minutes = COUNTED.iter().map(|_| Minute::default()).collect();
      });
      sync(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      sync(&settings);
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let event = payload.event();
      let at = now();
      STATE.with_borrow_mut(|state| {
         if let Some(index) = COUNTED.iter().position(|(name, _)| *name == event)
            && let Some(minute) = state.minutes.get_mut(index)
         {
            minute.add(at);
         }
      });
   }

   async fn deferred(tag: u32, _id: u64) {
      if tag != TICK {
         return;
      }
      sleep(2_000).await;
      if STATE.with_borrow(|state| state.live.is_none()) {
         STATE.with_borrow_mut(|state| state.ticking = false);
         return;
      }
      redraw();
      defer(TICK, 0);
   }

   async fn command(tag: u32, _args: String, _place: Place) -> Outcome {
      let performance = tag == PERFORMANCE;
      match open(performance).await {
         Ok(()) => Outcome::None,
         Err(err) => Outcome::Reply(format!("Could not open the page: {err}")),
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match event {
         UiEvent::Press if tag == REFRESH => {
            let Some(performance) = STATE.with_borrow(|state| state.live.as_ref().map(|(_, performance)| *performance)) else {
               return;
            };
            let measured = measure(performance).await;
            STATE.with_borrow_mut(|state| state.measured = measured);
            redraw();
            toast("Refreshed");
         },
         UiEvent::Dismissed => close(),
         _ => {},
      }
   }
}
