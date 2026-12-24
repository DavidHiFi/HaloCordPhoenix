//! A port of TestCord's MessageCleaner: counts what it would delete in a channel, then deletes it
//! one message at a time, newest first, with progress as it goes.
//!
//! Three things differ from the original. It asks before it deletes, which a setting turns off.
//! `/purge` and `/stoppurge` do the same job from the message box. And it does not announce itself
//! when it starts, since Phoenix starts every plugin again with Discord and that would be a
//! notification at every launch.

mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use logic::{
   End,
   Rules,
   Seen,
   Stats,
   Verdict,
   cutoff_ms,
   page_size,
   question,
   retry_after_ms,
};
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      DeclareError,
      Outcome,
      Parameter,
      ParameterKind,
      Value as Arg,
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
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      choose,
      notify,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Clean,
   Status,
   StopRow,
   Purge,
   Stop,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "isEnabled",
      title = "Allow cleaning",
      description = "Turn this off to keep the plugin on without letting it delete anything",
      default = true
   )]
   allowed:     bool,
   #[setting(
      key = "targetChannelId",
      title = "Channel to clean",
      description = "The id of the channel /purge cleans when you don't pick one. Empty means the \
                     channel you're in",
      default = ""
   )]
   target:      String,
   #[setting(
      key = "delay",
      title = "Gap between deletes (ms)",
      description = "Wait between deletes so Discord doesn't slow you down. 100 to 10000",
      default = 1000.0
   )]
   delay:       f64,
   #[setting(
      key = "batchSize",
      title = "Messages per batch",
      description = "How many messages to fetch at once. 1 to 100, though Discord sends at most 50",
      default = 50.0
   )]
   batch:       f64,
   #[setting(
      key = "onlyOwnMessages",
      title = "Only your own messages",
      description = "Off also deletes other people's messages where you're allowed to",
      default = true
   )]
   only_mine:   bool,
   #[setting(
      key = "progress",
      title = "Show progress",
      description = "Show a notification with the count and time left every 10 deletes",
      default = true
   )]
   progress:    bool,
   #[setting(
      key = "debugMode",
      title = "Detailed log",
      description = "Write every step to Discord's log. It has message ids but never their text",
      default = false
   )]
   debug:       bool,
   #[setting(
      key = "ignoreSystem",
      title = "Leave system messages",
      description = "Skip calls, group changes and other messages nobody typed",
      default = true
   )]
   skip_system: bool,
   #[setting(
      key = "maxAge",
      title = "Only messages newer than (days)",
      description = "Leave older messages alone. 0 to 365, 0 means no limit",
      default = 0.0
   )]
   max_age:     f64,
   #[setting(
      key = "retries",
      title = "Retries per message",
      description = "How many times to try a delete again after it fails. 0 to 10",
      default = 3.0
   )]
   retries:     f64,
   #[setting(
      key = "verify",
      title = "Check before retrying",
      description = "After a failed delete, check whether the message is gone before trying again",
      default = true
   )]
   verify:      bool,
   #[setting(
      key = "confirm",
      title = "Ask first",
      description = "Show what will be deleted and ask before starting",
      default = true
   )]
   confirm:     bool,
   #[setting(
      key = "scanLimit",
      title = "Messages to look through",
      description = "Stop after looking through this many messages. 0 means the whole channel",
      default = 0.0
   )]
   scan_limit:  f64,
   #[setting(
      key = "commands",
      title = "Slash commands",
      description = "Add /purge and /stoppurge",
      default = true
   )]
   commands:    bool,
}

#[derive(Default)]
struct Held {
   /// The row that starts a run, or the status and stop rows during one.
   rows:     Vec<Action>,
   commands: Vec<Command>,
}

thread_local! {
   static HELD: RefCell<Held> = RefCell::new(Held::default());
   static STATS: Cell<Stats> = const { Cell::new(NO_STATS) };
   /// The account the run belongs to, 0 when nothing runs.
   static OWNER: Cell<u64> = const { Cell::new(0) };
   static BUSY: Cell<bool> = const { Cell::new(false) };
   static STOP: Cell<bool> = const { Cell::new(false) };
}

const NO_STATS: Stats = Stats {
   total:      0,
   deleted:    0,
   failed:     0,
   skipped:    0,
   started_ms: 0,
};

/// Pages the count looks at before a run.
const COUNT_PAGES: usize = 10;
const FETCH_TRIES: u32 = 3;
/// How often a wait looks for Stop.
const NAP_MS: u64 = 200;

/// What a run says when it ends: a title and a line of text.
type Report = (String, String);

fn row(label: &str, danger: bool) -> Choice {
   Choice {
      label: label.to_owned(),
      icon: None,
      danger,
   }
}

fn say((title, text): &Report) {
   notify(title, Some(text), false);
}

fn report(title: &str, text: impl Into<String>) -> Report {
   (title.to_owned(), text.into())
}

fn snowflake(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn id_of(value: &Value) -> Option<u64> {
   value.get("id").as_ref().and_then(snowflake)
}

#[expect(
   clippy::cast_possible_truncation,
   clippy::cast_sign_loss,
   reason = "clamped first"
)]
fn clamp(value: f64, low: f64, high: f64) -> u64 {
   value.clamp(low, high) as u64
}

/// How to run, read from the settings once so a change half way through waits for the next run.
#[derive(Clone, Copy)]
struct Plan {
   channel:   u64,
   rules:     Rules,
   /// Deletes to do, `u64::MAX` for all.
   wanted:    u64,
   delay:     u64,
   page:      u64,
   retries:   u64,
   verify:    bool,
   progress:  bool,
   debug:     bool,
   scan_most: u64,
}

impl Plan {
   fn trace(&self, text: impl FnOnce() -> String) {
      if self.debug {
         write(Level::Info, &text());
      }
   }
}

/// Waits, but gives up as soon as Stop is pressed.
async fn pause(ms: u64) {
   let until = now().saturating_add(ms);
   while !STOP.get() {
      let left = until.saturating_sub(now());
      if left == 0 {
         return;
      }
      sleep(u32::try_from(left.min(NAP_MS)).unwrap_or(200)).await;
   }
}

/// How long the body of a slow-down answer asks to wait.
fn asked_wait(body: &str, fallback: u64) -> u64 {
   let seconds = Value::parse(body)
      .and_then(|body| body.get("retry_after"))
      .and_then(|seconds| seconds.number());
   retry_after_ms(seconds, fallback)
}

/// Reads from Discord, trying again after a wait when it fails. The error is for the user.
async fn read(path: &str, wait: u64) -> Result<Value, String> {
   let mut problem = String::new();
   for attempt in 1..=FETCH_TRIES {
      let mut again = wait;
      match get(path.to_owned()).await {
         Ok(answer) => match answer.status {
            200..300 => {
               return Value::parse(&answer.body)
                  .ok_or_else(|| "Discord sent something unreadable".to_owned());
            },
            403 => return Err("You can't read that channel".to_owned()),
            404 => return Err("That channel doesn't exist any more".to_owned()),
            429 => {
               again = asked_wait(&answer.body, wait);
               "Discord kept asking to slow down".clone_into(&mut problem);
            },
            status => problem = format!("Discord answered with error {status}"),
         },
         Err(_) => "Discord didn't answer".clone_into(&mut problem),
      }
      if attempt < FETCH_TRIES {
         pause(again).await;
         if STOP.get() {
            break;
         }
      }
   }
   write(Level::Warn, &format!("could not read a page: {problem}"));
   Err(problem)
}

/// One page of messages, newest first. Empty means there is no more history.
async fn page(plan: &Plan, before: Option<u64>) -> Result<Vec<Value>, String> {
   let from = before.map_or_else(String::new, |id| format!("&before={id}"));
   let path = format!("/channels/{}/messages?limit={}{from}", plan.channel, plan.page);
   let messages = read(&path, plan.delay).await?.items();
   plan.trace(|| format!("fetched {} messages", messages.len()));
   Ok(messages)
}

fn seen(message: &Value) -> Option<Seen> {
   Some(Seen {
      id:     id_of(message)?,
      author: message.get("author").as_ref().and_then(id_of).unwrap_or(0),
      kind:   message.get("type").and_then(|kind| kind.unsigned()).unwrap_or(0),
   })
}

/// A channel's name as the user knows it.
async fn channel_name(channel: u64) -> Result<String, String> {
   let info = read(&format!("/channels/{channel}"), 1000).await?;
   let text = |value: &Value, key: &str| {
      value.get(key).and_then(|name| name.text()).filter(|name| !name.is_empty())
   };
   let people: Vec<String> = info
      .get("recipients")
      .map(|people| people.items())
      .unwrap_or_default()
      .iter()
      .filter_map(|person| text(person, "global_name").or_else(|| text(person, "username")))
      .collect();
   Ok(match text(&info, "name") {
      Some(name) if info.get("guild_id").is_some() => format!("#{name}"),
      Some(name) => name,
      None if people.is_empty() => "this private channel".to_owned(),
      None => format!("your messages with {}", people.join(", ")),
   })
}

/// Whether the message is still in the channel. Unknown counts as still there, since guessing
/// that it went would hide a failure.
async fn still_there(channel: u64, message: u64) -> bool {
   // Discord only lets bots fetch one message by its id, so this asks for the page around it.
   let path = format!("/channels/{channel}/messages?limit=1&around={message}");
   read(&path, 1000).await.map_or(true, |page| {
      page.items().iter().any(|each| id_of(each) == Some(message))
   })
}

/// Deletes one message, trying again while it is really still there. False when it stays.
async fn delete(plan: &Plan, message: u64) -> bool {
   let mut wait = plan.delay;
   for attempt in 0..=plan.retries {
      if attempt > 0 {
         plan.trace(|| format!("trying {message} again in {wait} ms ({attempt}/{})", plan.retries));
         pause(wait).await;
      }
      if STOP.get() {
         return false;
      }
      let request = Write {
         method: WriteMethod::Delete,
         path:   format!("/channels/{}/messages/{message}", plan.channel),
         body:   None,
      };
      wait = plan.delay;
      match send(request).await {
         Ok(answer) => match answer.status {
            200..300 | 404 => {
               plan.trace(|| format!("deleted {message}"));
               return true;
            },
            403 => {
               plan.trace(|| format!("not allowed to delete {message}"));
               return false;
            },
            429 => {
               wait = asked_wait(&answer.body, plan.delay);
               plan.trace(|| format!("slowed down for {wait} ms"));
               continue;
            },
            status => plan.trace(|| format!("deleting {message} failed with {status}")),
         },
         Err(_) => plan.trace(|| format!("no answer deleting {message}")),
      }
      if plan.verify && !still_there(plan.channel, message).await {
         return true;
      }
   }
   write(Level::Warn, &format!("gave up on message {message}"));
   false
}

/// About how many messages there are to delete, and whether the channel goes on past the count.
async fn count(plan: &Plan) -> Result<(u64, bool), String> {
   let mut found = 0;
   let mut before = None;
   for _ in 0..COUNT_PAGES {
      let messages = page(plan, before).await?;
      if messages.is_empty() || STOP.get() {
         return Ok((found, false));
      }
      for message in messages.iter().filter_map(seen) {
         before = Some(message.id);
         match plan.rules.verdict(message) {
            Verdict::Delete => found += 1,
            Verdict::Skip => {},
            Verdict::Stop => return Ok((found, false)),
         }
         if found >= plan.wanted {
            return Ok((found, false));
         }
      }
   }
   Ok((found, true))
}

fn bump(change: impl FnOnce(&mut Stats)) -> Stats {
   let mut stats = STATS.get();
   change(&mut stats);
   STATS.set(stats);
   stats
}

/// Walks the channel from the newest message and deletes what the rules pick.
async fn walk(plan: &Plan) -> End {
   let mut before = None;
   let mut looked = 0;
   loop {
      let Ok(messages) = page(plan, before).await else {
         return if STOP.get() { End::Stopped } else { End::Unreadable };
      };
      // A short page can still have history behind it. Only an empty one is the end.
      if messages.is_empty() {
         return End::Done;
      }
      let earlier = before;
      for message in messages.iter().filter_map(seen) {
         if STOP.get() {
            return End::Stopped;
         }
         if looked >= plan.scan_most {
            return End::Done;
         }
         looked += 1;
         before = Some(message.id);
         match plan.rules.verdict(message) {
            Verdict::Stop => return End::Done,
            Verdict::Skip => {
               bump(|stats| stats.skipped += 1);
               continue;
            },
            Verdict::Delete => {},
         }
         let gone = delete(plan, message.id).await;
         if STOP.get() && !gone {
            return End::Stopped;
         }
         let percent = STATS.get().percent();
         let stats = bump(|stats| {
            if gone {
               stats.deleted += 1;
            } else {
               stats.failed += 1;
            }
         });
         if stats.percent() != percent {
            place_rows();
         }
         if stats.tried() >= plan.wanted {
            return End::Done;
         }
         pause(plan.delay).await;
         if plan.progress && !STOP.get() && stats.tried() % 10 == 0 {
            say(&stats.progress(now()));
         }
      }
      if before == earlier {
         return End::Unreadable;
      }
   }
}

/// Counts, asks and deletes. `ask` asks even when the setting is off.
async fn clean(channel: u64, amount: u64, delay: Option<u64>, ask: bool) -> Report {
   let options = Options::load();
   if !options.allowed {
      return report("Nothing deleted", "Cleaning is turned off in Message Cleaner's settings");
   }
   let Some(me) = current_user() else {
      return report("Nothing deleted", "Discord hasn't signed in yet. Try again in a moment");
   };
   OWNER.set(me);
   let plan = Plan {
      channel,
      rules: Rules {
         me,
         only_mine: options.only_mine,
         skip_system: options.skip_system,
         cutoff_ms: cutoff_ms(clamp(options.max_age, 0.0, 365.0), now()),
      },
      wanted: if amount == 0 { u64::MAX } else { amount },
      delay: delay
         .unwrap_or_else(|| clamp(options.delay, 100.0, 10_000.0))
         .clamp(100, 10_000),
      page: page_size(clamp(options.batch, 1.0, 100.0)),
      retries: clamp(options.retries, 0.0, 10.0),
      verify: options.verify,
      progress: options.progress,
      debug: options.debug,
      scan_most: match clamp(options.scan_limit, 0.0, 10_000_000.0) {
         0 => u64::MAX,
         most => most,
      },
   };
   let name = match channel_name(channel).await {
      Ok(name) => name,
      Err(problem) => return report("Nothing deleted", problem),
   };
   say(&report("Analysis in progress", format!("Counting what there is to delete in {name}...")));
   let (total, more) = match count(&plan).await {
      Ok(found) => found,
      Err(problem) => return report("Nothing deleted", problem),
   };
   if STOP.get() {
      return report("Cleaning stopped", "Nothing deleted");
   }
   // The count only covers the newest pages, so none there does not mean none at all.
   if total == 0 && !more {
      return report("Message Cleaner", "No messages to delete in this channel");
   }
   if ask || options.confirm {
      let picked = choose(
         Some("Clean messages?".to_owned()),
         Some(question(&name, total, more, options.only_mine)),
         vec![row("Delete", true), row("Cancel", false)],
      )
      .await;
      if picked != Some(0) || STOP.get() {
         return report("Nothing deleted", "The messages are all still there");
      }
   }
   STATS.set(Stats {
      total,
      started_ms: now(),
      ..NO_STATS
   });
   place_rows();
   say(&report("Cleaning started", format!("Deleting about {total} messages in {name}...")));
   let end = walk(&plan).await;
   STATS.get().finished(end, now())
}

/// Runs one clean at a time.
async fn run(channel: u64, amount: u64, delay: Option<u64>, ask: bool) -> Report {
   if BUSY.replace(true) {
      return report("Cleaning in progress", "One is already running. Use Stop cleaning first");
   }
   STOP.set(false);
   STATS.set(NO_STATS);
   place_rows();
   let done = clean(channel, amount, delay, ask).await;
   OWNER.set(0);
   BUSY.set(false);
   STOP.set(false);
   place_rows();
   done
}

fn stop() -> Report {
   if BUSY.get() {
      STOP.set(true);
      report("Stopping in progress", "Cleaning will stop after the current message")
   } else {
      report("Message Cleaner", "Nothing is being cleaned")
   }
}

/// The open direct messages with `user`, if there are any.
async fn direct_channel(user: u64) -> Result<Option<u64>, String> {
   let channels = read("/users/@me/channels", 1000).await?.items();
   Ok(channels
      .iter()
      .find(|channel| {
         let people = channel.get("recipients").map(|people| people.items()).unwrap_or_default();
         channel.get("type").and_then(|kind| kind.unsigned()) == Some(1)
            && people.iter().any(|person| id_of(person) == Some(user))
      })
      .and_then(id_of))
}

/// Puts the right rows in the channel, group and person menus. A label is fixed once its row is
/// in, so the percentage changes by putting the row in again.
fn place_rows() {
   let status = STATS.get().status_row();
   let rows: &[(Hook, &str, bool)] = if BUSY.get() {
      &[
         (Hook::Status, &status, false),
         (Hook::StopRow, "Stop cleaning", true),
      ]
   } else {
      &[(Hook::Clean, "Clean messages", true)]
   };
   let mut placed = Vec::new();
   HELD.with_borrow_mut(|held| held.rows.clear());
   for target in [MenuTarget::Channel, MenuTarget::User] {
      for &(tag, label, danger) in rows {
         let action = MenuAction {
            row:         row(label, danger),
            priority:    0,
            conditional: true,
            children:    Vec::new(),
         };
         match add_menu_action(tag.into(), target, &action) {
            Ok(action) => placed.push(action),
            Err(err) => write(Level::Warn, &format!("no menu row: {}", err.name())),
         }
      }
   }
   HELD.with_borrow_mut(|held| held.rows = placed);
}

fn parameter(name: &str, description: &str, kind: ParameterKind, required: bool) -> Parameter {
   Parameter {
      name: name.to_owned(),
      description: description.to_owned(),
      kind,
      required,
   }
}

fn declare_commands() -> Vec<Command> {
   let purge = [
      parameter(
         "amount",
         "How many messages to delete, 0 for all",
         ParameterKind::Integer,
         true,
      ),
      parameter(
         "channel",
         "The channel to clean, this one if left out",
         ParameterKind::Channel,
         false,
      ),
      parameter(
         "delay",
         "Gap between deletes in milliseconds",
         ParameterKind::Integer,
         false,
      ),
   ];
   let about = "Deletes your newest messages in a channel";
   let add = |name: &str| declare(Hook::Purge.into(), name, about, None, &purge);
   let clean = match add("purge") {
      Err(DeclareError::Taken) => add("cleanmessages"),
      result => result,
   };
   let stop = declare(Hook::Stop.into(), "stoppurge", "Stops Message Cleaner", None, &[]);
   [clean.ok(), stop.ok()].into_iter().flatten().collect()
}

struct MessageCleaner;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [discord_read, discord_write],
   description: "Cleans all your messages in a channel, with a count first, live progress and a \
                 stop button. Right-click a channel, group or person, or use /purge",
   version: "0.2.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for MessageCleaner {
   async fn init() -> Result<(), String> {
      place_rows();
      if Options::load().commands {
         let commands = declare_commands();
         HELD.with_borrow_mut(|held| held.commands = commands);
      }
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Allowed) && !options.allowed && BUSY.get() {
         say(&stop());
      }
      if matches!(key, OptionsKey::Commands) {
         // The old ones have to go first, or their names are still taken.
         HELD.with_borrow_mut(|held| held.commands.clear());
         if options.commands {
            let commands = declare_commands();
            HELD.with_borrow_mut(|held| held.commands = commands);
         }
      }
   }

   async fn account_switched(user: u64) {
      if BUSY.get() && OWNER.get() != user {
         STOP.set(true);
      }
   }

   fn menu_action_visible(_tag: Hook, target: MenuTarget, id: u64) -> bool {
      target != MenuTarget::User || current_user() != Some(id)
   }

   async fn menu_action(tag: Hook, _child: Option<u32>, target: MenuTarget, id: u64) {
      let done = match tag {
         Hook::Status => STATS.get().progress(now()),
         Hook::StopRow => stop(),
         _ if target == MenuTarget::User => match direct_channel(id).await {
            Ok(Some(channel)) => run(channel, 0, None, false).await,
            Ok(None) => report("Nothing deleted", "You have no open direct messages with them"),
            Err(problem) => report("Nothing deleted", problem),
         },
         _ => run(id, 0, None, false).await,
      };
      say(&done);
   }

   async fn command_with(tag: Hook, arguments: Vec<Argument>, place: Place) -> Outcome {
      let reply = |(title, text): Report| Outcome::Reply(format!("**{title}**\n{text}"));
      if tag == Hook::Stop {
         return reply(stop());
      }
      let mut amount = None;
      let mut picked = None;
      let mut delay = None;
      for argument in arguments {
         match (argument.name.as_str(), argument.value) {
            ("amount", Arg::Integer(value)) => amount = u64::try_from(value).ok(),
            ("channel", Arg::Channel(value)) => picked = Some(value),
            ("delay", Arg::Integer(value)) => delay = u64::try_from(value).ok(),
            _ => {},
         }
      }
      let Some(amount) = amount else {
         return Outcome::Reply("Give an amount of 0 or more".to_owned());
      };
      let target = Options::load().target.trim().parse::<u64>().ok();
      // Cleaning a channel that is not on screen always asks first.
      let elsewhere = picked.is_none() && target.is_some() && target != place.channel;
      let Some(channel) = picked.or(target).or(place.channel) else {
         return Outcome::Reply("Run it in a channel or pick one".to_owned());
      };
      reply(run(channel, amount, delay, elsewhere).await)
   }
}
