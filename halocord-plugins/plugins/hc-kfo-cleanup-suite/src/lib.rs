//! Smart Cleanup Suite (TestCord's KFOCleanupSuite): bulk message deletion by
//! search.
//!
//! `/delete` deletes your own messages in the channel, `/delete-all` deletes
//! everyone's (Discord only allows it with the manage-messages permission),
//! `/clean-spam`, `/clean-media` and `/clean-between` delete by the filters in
//! the settings, and `/stop-delete` stops a delete run. Long runs start in the
//! background and report by toast, since a command answer cannot stay open for
//! thousands of deletes. One change from the original: runs ask first by
//! default (the Ask first setting), because deleting other people's messages
//! cannot be undone.

mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use logic::Seen;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value as CommandValue,
      declare,
   },
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::{
      current_user,
      defer,
      now,
      sleep,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   types::Place,
   ui::{
      Choice,
      choose,
      toast,
   },
};

const DAY_MS: u64 = 86_400_000;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "searchDelay",
      title = "Delay between searches (ms)",
      description = "How long to wait before each search page",
      default = 800.0
   )]
   search_delay:    f64,
   #[setting(
      key = "deleteDelay",
      title = "Delay between deletes (ms)",
      description = "How long to wait before deleting each message",
      default = 800.0
   )]
   delete_delay:    f64,
   #[setting(
      key = "maxBatch",
      title = "Messages per batch",
      description = "How many messages from one search page are considered at once (1 to 100)",
      default = 25.0
   )]
   max_batch:       f64,
   #[setting(
      key = "progressStep",
      title = "Progress every N deletes",
      description = "Say how it is going every N deleted messages. 0 means no progress notes",
      default = 50.0
   )]
   progress_step:   f64,
   #[setting(
      key = "maxSearchRounds",
      title = "Empty rounds before stopping",
      description = "How many searches in a row may come back empty before a run stops (1 to 50)",
      default = 5.0
   )]
   max_rounds:      f64,
   #[setting(
      key = "maxTotalDeletes",
      title = "Most deletes in one run",
      description = "The most messages one run deletes. 0 means no limit",
      default = 2000.0
   )]
   max_total:       f64,
   #[setting(
      key = "spamMaxLength",
      title = "Spam message length",
      description = "Messages this many characters long or shorter count as spam",
      default = 3.0
   )]
   spam_len:        f64,
   #[setting(
      key = "trackedDays",
      title = "Oldest message age (days)",
      description = "Cleanup runs skip messages older than this many days",
      default = 7.0
   )]
   tracked_days:    f64,
   #[setting(
      key = "protectedUsers",
      title = "People never deleted",
      description = "User IDs whose messages are never deleted, split by commas",
      default = ""
   )]
   protected_users: String,
   #[setting(
      key = "ignoredBots",
      title = "Bots left alone",
      description = "Bot user IDs whose messages are never deleted, split by commas",
      default = ""
   )]
   ignored_bots:    String,
   #[setting(
      key = "confirm",
      title = "Ask first",
      description = "Ask before a run deletes anything",
      default = true
   )]
   confirm:         bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Delete,
   DeleteAll,
   StopDelete,
   CleanSpam,
   CleanMedia,
   CleanBetween,
   Run,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
   Mine,
   All,
   Spam,
   Media,
   Between,
}

struct Pending {
   mode:    Mode,
   channel: u64,
   guild:   Option<u64>,
   from:    u64,
   to:      u64,
}

#[derive(Clone, Copy)]
struct ChannelRun {
   running: bool,
   count:   u64,
   start:   u64,
}

#[derive(Default)]
struct State {
   commands: Vec<Command>,
   pending:  Option<Pending>,
   runs:     HashMap<u64, ChannelRun>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn snowflake(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn retry_after_ms(body: &str) -> u32 {
   let text = body;
   let Some(start) = text.find("\"retry_after\"") else {
      return 1000;
   };
   let rest = text[start..].trim_start_matches("\"retry_after\"").trim_start_matches([':', ' ']);
   let number: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
   number.parse::<f64>().map_or(1000, |secs| ((secs * 1000.0) as u32).clamp(250, 120_000))
}

async fn read(path: &str) -> Result<Value, String> {
   for attempt in 0..3 {
      let reply = get(path.to_owned()).await.map_err(|err| format!("{err:?}"))?;
      match reply.status {
         200..300 => {
            return Value::parse(&reply.body).ok_or_else(|| "Discord's answer is not JSON".to_owned());
         },
         429 if attempt < 2 => sleep(retry_after_ms(&reply.body)).await,
         status => return Err(format!("Discord returned HTTP {status}")),
      }
   }
   Err("Discord kept saying slow down".to_owned())
}

async fn my_id() -> Option<u64> {
   if let Some(id) = current_user() {
      return Some(id);
   }
   read("/users/@me").await.ok()?.get("id").and_then(|id| snowflake(&id))
}

fn seen(message: &Value) -> Option<Seen> {
   let id = message.get("id").and_then(|value| snowflake(&value))?;
   let author = message.get("author");
   let author_id = author.as_ref().and_then(|a| a.get("id")).and_then(|value| snowflake(&value)).unwrap_or(0);
   let author_bot = author.as_ref().and_then(|a| a.get("bot")).and_then(|value| value.boolean()).unwrap_or(false);
   let at = message
      .get("timestamp")
      .and_then(|stamp| stamp.text())
      .and_then(|stamp| parse_rfc3339_ms(&stamp));
   let media = message
      .get("attachments")
      .map(|list| !list.items().is_empty())
      .unwrap_or(false)
      || message.get("embeds").map(|list| !list.items().is_empty()).unwrap_or(false);
   Some(Seen {
      id,
      author: author_id,
      bot: author_bot,
      channel: message.get("channel_id").and_then(|value| snowflake(&value)).unwrap_or(0),
      content: message.get("content").and_then(|c| c.text()).unwrap_or_default(),
      at_ms: at,
      has_media: media,
   })
}

/// Milliseconds for an RFC3339 stamp like `2026-01-02T03:04:05.123456+00:00`.
/// A small hand parser: dates only, no names.
fn parse_rfc3339_ms(stamp: &str) -> Option<u64> {
   let stamp = stamp.trim();
   let date = stamp.get(0..10)?;
   let mut parts = date.split('-');
   let year: i64 = parts.next()?.parse().ok()?;
   let month: u32 = parts.next()?.parse().ok()?;
   let day: u32 = parts.next()?.parse().ok()?;
   if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
      return None;
   }
   // Days since 1970-01-01 by the civil calendar algorithm.
   let y = if month <= 2 { year - 1 } else { year };
   let era = if y >= 0 { y } else { y - 399 } / 400;
   let yoe = (y - era * 400) as u64;
   let mp = (month + 9) % 12;
   let doy = (153 * u64::from(mp) + 2) / 5 + u64::from(day) - 1;
   let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
   let days = era * 146_097 + i64::try_from(doe).ok()? - 719_468;
   if days < 0 {
      return None;
   }
   let time = stamp.get(11..19)?;
   let mut clock = time.split(':');
   let hour: u64 = clock.next()?.parse().ok()?;
   let minute: u64 = clock.next()?.parse().ok()?;
   let second: u64 = clock.next()?.parse().ok()?;
   let mut ms = u64::try_from(days).ok()? * DAY_MS + (hour * 3600 + minute * 60 + second) * 1000;
   if stamp.len() > 19 && stamp.as_bytes()[19] == b'.' {
      let frac: String = stamp[20..].chars().take_while(|c| c.is_ascii_digit()).collect();
      let scaled = format!("{frac:0<3}").get(0..3)?.to_owned();
      ms += scaled.parse::<u64>().ok()?;
   }
   Some(ms)
}

async fn search(channel: u64, guild: Option<u64>, author: Option<u64>, offset: u64) -> Result<Vec<Seen>, String> {
   let page = read(&logic::search_path(channel, guild, author, offset)).await?;
   let mut found = Vec::new();
   for group in page.get("messages").map(|list| list.items()).unwrap_or_default() {
      for message in group.items() {
         if let Some(seen) = seen(&message) {
            found.push(seen);
         }
      }
   }
   Ok(found)
}

enum Deleted {
   Yes,
   Slow,
   No(u16),
}

async fn delete_one(channel: u64, message: u64) -> Deleted {
   let request = Write {
      method: WriteMethod::Delete,
      path:   format!("/channels/{channel}/messages/{message}"),
      body:   None,
   };
   match send(request).await {
      Ok(reply) if (200..300).contains(&reply.status) || reply.status == 404 => Deleted::Yes,
      Ok(reply) if reply.status == 429 => {
         sleep(retry_after_ms(&reply.body)).await;
         Deleted::Slow
      },
      Ok(reply) => Deleted::No(reply.status),
      Err(_) => Deleted::No(0),
   }
}

fn limits(options: &Options) -> (u64, u64, usize, u64, u64, u64) {
   (
      logic::held(options.search_delay, 0.0, 60_000.0),
      logic::held(options.delete_delay, 0.0, 60_000.0),
      usize::try_from(logic::held(options.max_batch, 1.0, 100.0)).unwrap_or(25),
      logic::held(options.progress_step, 0.0, 1_000_000.0),
      logic::held(options.max_rounds, 1.0, 50.0),
      logic::held(options.max_total, 0.0, 1_000_000.0),
   )
}

async fn run_delete(pending: &Pending) {
   let options = Options::load();
   let (search_delay, delete_delay, batch, step, max_rounds, max_total) = limits(&options);
   STATE.with_borrow_mut(|state| {
      state.runs.insert(pending.channel, ChannelRun { running: true, count: 0, start: now() });
   });
   let finish = |text: String| {
      STATE.with_borrow_mut(|state| {
         if let Some(run) = state.runs.get_mut(&pending.channel) {
            run.running = false;
         }
      });
      toast(&text);
   };
   let author = if pending.mode == Mode::Mine { my_id().await } else { None };
   let mut offset = 0u64;
   let mut empty = 0u64;
   loop {
      let (running, count) = STATE.with_borrow(|state| {
         state.runs.get(&pending.channel).map_or((false, 0), |run| (run.running, run.count))
      });
      if !running || empty >= max_rounds || (max_total > 0 && count >= max_total) {
         break;
      }
      sleep(u32::try_from(search_delay).unwrap_or(800)).await;
      let page = match search(pending.channel, pending.guild, author, offset).await {
         Ok(page) => page,
         Err(err) => {
            finish(format!("Cleanup search failed: {err}"));
            return;
         },
      };
      if page.is_empty() {
         empty += 1;
         offset = 0;
         continue;
      }
      empty = 0;
      for msg in page.into_iter().take(batch) {
         let running = STATE.with_borrow(|state| state.runs.get(&pending.channel).is_some_and(|run| run.running));
         let count = STATE.with_borrow(|state| state.runs.get(&pending.channel).map_or(0, |run| run.count));
         if !running || (max_total > 0 && count >= max_total) {
            break;
         }
         if msg.channel != pending.channel {
            continue;
         }
         if pending.mode == Mode::Mine && Some(msg.author) != author {
            continue;
         }
         sleep(u32::try_from(delete_delay).unwrap_or(800)).await;
         match delete_one(pending.channel, msg.id).await {
            Deleted::Yes => {
               let count = STATE.with_borrow_mut(|state| {
                  let run = state.runs.entry(pending.channel).or_insert(ChannelRun { running: true, count: 0, start: now() });
                  run.count += 1;
                  run.count
               });
               if logic::progress_due(count, step) {
                  STATE.with_borrow(|state| {
                     let started = state.runs.get(&pending.channel).map_or(0, |run| run.start);
                     toast(&format!("Deleted {count} so far | {}s", now().saturating_sub(started) / 1000));
                  });
               }
            },
            Deleted::Slow => {},
            Deleted::No(status) => {
               toast(&format!("Delete failed ({status})"));
               write(Level::Warn, &format!("kfo-cleanup: delete of {} failed with {status}", msg.id));
            },
         }
      }
      offset += 25;
   }
   let (count, start) = STATE.with_borrow(|state| {
      state.runs.get(&pending.channel).map_or((0, 0), |run| (run.count, run.start))
   });
   finish(format!("Delete finished | Messages: {count} | Time: {}s", now().saturating_sub(start) / 1000));
}

async fn run_cleanup(pending: &Pending) {
   let options = Options::load();
   let (search_delay, delete_delay, batch, step, max_rounds, max_total) = limits(&options);
   let tracked = logic::held(options.tracked_days, 0.0, 3650.0);
   let spam_len = logic::held(options.spam_len, 0.0, 1000.0);
   let kept_people = logic::parse_ids(&options.protected_users);
   let kept_bots = logic::parse_ids(&options.ignored_bots);
   let start = now();
   let mut count = 0u64;
   let mut offset = 0u64;
   let mut empty = 0u64;
   loop {
      if empty >= max_rounds || (max_total > 0 && count >= max_total) {
         break;
      }
      sleep(u32::try_from(search_delay).unwrap_or(800)).await;
      let page = match search(pending.channel, None, None, offset).await {
         Ok(page) => page,
         Err(err) => {
            toast(&format!("Cleanup search failed: {err}"));
            return;
         },
      };
      if page.is_empty() {
         empty += 1;
         offset = 0;
         continue;
      }
      empty = 0;
      for msg in page.into_iter().take(batch) {
         if max_total > 0 && count >= max_total {
            break;
         }
         if logic::is_old(&msg, tracked, now()) || logic::protected(&msg, &kept_people) || logic::ignored_bot(&msg, &kept_bots) {
            continue;
         }
         let wanted = match pending.mode {
            Mode::Spam => logic::short_spam(&msg, spam_len),
            Mode::Media => msg.has_media,
            Mode::Between => logic::between(&msg, pending.from, pending.to),
            Mode::Mine | Mode::All => false,
         };
         if !wanted {
            continue;
         }
         sleep(u32::try_from(delete_delay).unwrap_or(800)).await;
         match delete_one(pending.channel, msg.id).await {
            Deleted::Yes => {
               count += 1;
               if logic::progress_due(count, step) {
                  toast(&format!("Deleted {count} so far | {}s", now().saturating_sub(start) / 1000));
               }
            },
            Deleted::Slow => {},
            Deleted::No(status) => {
               toast(&format!("Delete failed ({status})"));
               write(Level::Warn, &format!("kfo-cleanup: delete of {} failed with {status}", msg.id));
            },
         }
      }
      offset += 25;
   }
   toast(&format!("Cleanup finished | Messages: {count} | Time: {}s", now().saturating_sub(start) / 1000));
}

fn row(label: &str, danger: bool) -> Choice {
   Choice { label: label.to_owned(), icon: None, danger }
}

async fn confirm(options: &Options, what: &str) -> bool {
   if !options.confirm {
      return true;
   }
   let picked = choose(
      Some("Delete messages?".to_owned()),
      Some(format!("This deletes {what}. It can't be undone.")),
      vec![row("Delete", true), row("Cancel", false)],
   )
   .await;
   picked == Some(0)
}

fn parameter(name: &str, description: &str, kind: ParameterKind, required: bool) -> Parameter {
   Parameter { name: name.to_owned(), description: description.to_owned(), kind, required }
}

fn stop_delete(channel: Option<u64>) -> String {
   let Some(channel) = channel else {
      return "No delete operation currently running.".to_owned();
   };
   let stopped = STATE.with_borrow_mut(|state| {
      state.runs.get_mut(&channel).filter(|run| run.running).map(|run| {
         run.running = false;
         (run.count, run.start)
      })
   });
   match stopped {
      Some((count, start)) => format!("Delete stopped | Deleted: {count} messages | Time: {}s", now().saturating_sub(start) / 1000),
      None => "No delete operation currently running.".to_owned(),
   }
}

struct KfoCleanupSuite;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [discord_read, discord_write],
   enabled: false,
   warning: "Deletes messages in bulk, including other people's with /delete-all. It can't be undone",
   description: "Delete your messages or all messages, plus cleanup of spam, media and messages between two points",
   version: "0.1.0",
   author: "HaloCord (from TestCord's Smart Cleanup Suite by SirPhantom89)",
   tags: Hook,
)]
impl Plugin for KfoCleanupSuite {
   async fn init() -> Result<(), String> {
      let between = [
         parameter("from", "Starting message ID", ParameterKind::Text, true),
         parameter("to", "Ending message ID", ParameterKind::Text, true),
      ];
      let commands = [
         declare(Hook::Delete.into(), "delete", "Delete only your messages in this conversation", None, &[]).ok(),
         declare(Hook::DeleteAll.into(), "delete-all", "Delete all messages (requires server permissions)", None, &[]).ok(),
         declare(Hook::StopDelete.into(), "stop-delete", "Stop the current delete operation", None, &[]).ok(),
         declare(Hook::CleanSpam.into(), "clean-spam", "Delete short/spam messages in this channel", None, &[]).ok(),
         declare(Hook::CleanMedia.into(), "clean-media", "Delete messages containing media (images/videos/files)", None, &[]).ok(),
         declare(Hook::CleanBetween.into(), "clean-between", "Delete messages between two messages (provide from-to IDs)", None, &between).ok(),
      ]
      .into_iter()
      .flatten()
      .collect();
      STATE.with_borrow_mut(|state| state.commands = commands);
      Ok(())
   }

   async fn deferred(tag: Hook, _id: u64) {
      if tag != Hook::Run {
         return;
      }
      let Some(pending) = STATE.with_borrow_mut(|state| state.pending.take()) else {
         return;
      };
      match pending.mode {
         Mode::Mine | Mode::All => run_delete(&pending).await,
         Mode::Spam | Mode::Media | Mode::Between => run_cleanup(&pending).await,
      }
   }

   async fn command_with(tag: Hook, arguments: Vec<Argument>, place: Place) -> Outcome {
      if tag == Hook::StopDelete {
         return Outcome::Reply(stop_delete(place.channel));
      }
      let mode = match tag {
         Hook::Delete => Mode::Mine,
         Hook::DeleteAll => Mode::All,
         Hook::CleanSpam => Mode::Spam,
         Hook::CleanMedia => Mode::Media,
         Hook::CleanBetween => Mode::Between,
         Hook::StopDelete | Hook::Run => return Outcome::Reply("Nothing to run.".to_owned()),
      };
      let Some(channel) = place.channel else {
         return Outcome::Reply("Run this in a channel.".to_owned());
      };
      let busy = STATE.with_borrow(|state| state.pending.is_some());
      if busy {
         return Outcome::Reply("A cleanup run is already waiting to start.".to_owned());
      }
      let (mut from, mut to) = (0u64, 0u64);
      if mode == Mode::Between {
         for argument in &arguments {
            if let CommandValue::Text(value) = &argument.value {
               match argument.name.as_str() {
                  "from" => from = value.trim().parse().unwrap_or(0),
                  "to" => to = value.trim().parse().unwrap_or(0),
                  _ => {},
               }
            }
         }
         if from == 0 || to == 0 {
            return Outcome::Reply("Give both message IDs.".to_owned());
         }
      }
      let options = Options::load();
      let what = match mode {
         Mode::Mine => "your messages in this conversation",
         Mode::All => "all messages in this conversation, including other people's",
         Mode::Spam => "short spam messages in this channel",
         Mode::Media => "media messages in this channel",
         Mode::Between => "messages between those two IDs",
      };
      if !confirm(&options, what).await {
         return Outcome::Reply("Nothing deleted.".to_owned());
      }
      let already = STATE.with_borrow(|state| state.runs.get(&channel).is_some_and(|run| run.running));
      if already && matches!(mode, Mode::Mine | Mode::All) {
         return Outcome::Reply("A delete operation is already running in this channel.".to_owned());
      }
      STATE.with_borrow_mut(|state| {
         state.pending = Some(Pending { mode, channel, guild: place.guild, from, to });
      });
      defer(Hook::Run.into(), 0);
      Outcome::Reply(
         "Started in the background. Progress shows as notes here. /stop-delete stops a delete run."
            .to_owned(),
      )
   }
}
