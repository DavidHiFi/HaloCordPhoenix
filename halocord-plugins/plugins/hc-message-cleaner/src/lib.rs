mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use logic::{
   Rules,
   Seen,
   Verdict,
   plural,
   retry_after_ms,
   summary,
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
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      choose,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Menu,
   Purge,
   Stop,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "delay",
      title = "Gap between deletes (ms)",
      description = "Wait between each delete so Discord doesn't slow you down. 200 to 10000",
      default = 1000.0
   )]
   delay:       f64,
   #[setting(key = "confirm", title = "Ask first", description = "Ask before deleting anything", default = true)]
   confirm:     bool,
   #[setting(
      key = "ignoreSystem",
      title = "Leave system messages",
      description = "Skip joins, pins, calls and other system messages",
      default = true
   )]
   skip_system: bool,
   #[setting(
      key = "maxAge",
      title = "Only messages newer than (days)",
      description = "Leave older messages alone. 0 means no limit",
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
      key = "progress",
      title = "Show progress",
      description = "Show a toast every 25 deletes",
      default = true
   )]
   progress:    bool,
   #[setting(
      key = "scanLimit",
      title = "Messages to look through",
      description = "Stop after looking through this many messages in the channel. 100 to 100000",
      default = 10000.0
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
   _menu:     Option<Action>,
   _commands: Vec<Command>,
}

thread_local! {
   static HELD: RefCell<Held> = RefCell::new(Held::default());
   static BUSY: Cell<bool> = const { Cell::new(false) };
   static STOP: Cell<bool> = const { Cell::new(false) };
}

/// The channel menu's rows: a label and how many of your messages it deletes (0 for all).
const ROWS: [(&str, usize); 5] = [
   ("Delete my last 10", 10),
   ("Delete my last 50", 50),
   ("Delete my last 200", 200),
   ("Delete all my messages here", 0),
   ("Stop cleaning", usize::MAX),
];

fn row(label: &str, icon: Option<&str>, danger: bool) -> Choice {
   Choice {
      label: label.to_owned(),
      icon: icon.map(|name| Icon::Mana(name.to_owned())),
      danger,
   }
}

fn snowflake(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
fn clamp(value: f64, low: f64, high: f64) -> u64 {
   value.clamp(low, high) as u64
}

async fn read(path: &str) -> Result<Value, String> {
   for attempt in 0..3 {
      let response = get(path.to_owned()).await.map_err(|err| format!("{err:?}"))?;
      match response.status {
         200..300 => return Value::parse(&response.body).ok_or_else(|| "Discord's answer is not JSON".to_owned()),
         429 if attempt < 2 => sleep(retry_after_ms(&response.body)).await,
         status => return Err(format!("Discord returned HTTP {status}")),
      }
   }
   Err("Discord kept saying slow down".to_owned())
}

async fn me() -> Option<u64> {
   if let Some(id) = current_user() {
      return Some(id);
   }
   read("/users/@me").await.ok()?.get("id").as_ref().and_then(snowflake)
}

/// Whether the message is still in the channel. Unknown counts as still there.
async fn still_there(channel: u64, message: u64) -> bool {
   match read(&format!("/channels/{channel}/messages?limit=1&around={message}")).await {
      Ok(page) => page.items().iter().any(|each| each.get("id").as_ref().and_then(snowflake) == Some(message)),
      Err(_) => true,
   }
}

/// Deletes one message, waiting out slow-downs and retrying failures.
async fn delete(channel: u64, message: u64, retries: u64, verify: bool) -> bool {
   let mut failures = 0;
   loop {
      let request = Write {
         method: WriteMethod::Delete,
         path:   format!("/channels/{channel}/messages/{message}"),
         body:   None,
      };
      match send(request).await {
         Ok(response) if (200..300).contains(&response.status) || response.status == 404 => return true,
         Ok(response) if response.status == 429 => {
            sleep(retry_after_ms(&response.body)).await;
            continue;
         },
         Ok(response) if response.status == 403 => return false,
         _ => {},
      }
      if verify && !still_there(channel, message).await {
         return true;
      }
      failures += 1;
      if failures > retries {
         return false;
      }
      sleep(1000).await;
   }
}

/// Deletes up to `amount` of your newest messages in `channel` (0 for all of them).
async fn clean(channel: u64, amount: usize, delay_ms: Option<u64>) -> String {
   let options = Options::load();
   let Some(me) = me().await else {
      return "Couldn't tell which account you're signed in as".to_owned();
   };
   let what = if amount == 0 {
      "all your messages".to_owned()
   } else {
      format!("your last {}", plural(amount, "message"))
   };
   if options.confirm {
      let picked = choose(
         Some("Delete your messages?".to_owned()),
         Some(format!("This deletes {what} in this channel. It can't be undone.")),
         vec![row("Delete", None, true), row("Cancel", None, false)],
      )
      .await;
      if picked != Some(0) {
         return "Nothing deleted".to_owned();
      }
   }
   let rules = Rules::new(me, clamp(options.max_age, 0.0, 36_500.0), now(), options.skip_system);
   let delay = delay_ms.unwrap_or_else(|| clamp(options.delay, 200.0, 10_000.0)).clamp(200, 10_000);
   let retries = clamp(options.retries, 0.0, 10.0);
   let scan_limit = usize::try_from(clamp(options.scan_limit, 100.0, 100_000.0)).unwrap_or(10_000);
   let wanted = if amount == 0 { usize::MAX } else { amount };
   toast(&format!("Deleting {what}..."));
   let (mut deleted, mut failed, mut scanned) = (0, 0, 0);
   let mut before = None;
   let mut stopped = false;
   'pages: loop {
      let path = match before {
         Some(id) => format!("/channels/{channel}/messages?limit=100&before={id}"),
         None => format!("/channels/{channel}/messages?limit=100"),
      };
      let page = match read(&path).await {
         Ok(page) => page.items(),
         Err(err) => {
            toast(&format!("Couldn't read the channel: {err}"));
            break;
         },
      };
      if page.is_empty() {
         break;
      }
      for each in &page {
         let Some(id) = each.get("id").as_ref().and_then(snowflake) else {
            continue;
         };
         before = Some(id);
         scanned += 1;
         let seen = Seen {
            id,
            author: each.get("author").and_then(|author| author.get("id")).as_ref().and_then(snowflake).unwrap_or(0),
            kind: each.get("type").and_then(|kind| kind.unsigned()).unwrap_or(0),
         };
         match rules.verdict(seen) {
            Verdict::Stop => break 'pages,
            Verdict::Skip => continue,
            Verdict::Delete => {},
         }
         if STOP.get() {
            stopped = true;
            break 'pages;
         }
         if deleted + failed > 0 {
            sleep(u32::try_from(delay).unwrap_or(1000)).await;
         }
         if delete(channel, id, retries, options.verify).await {
            deleted += 1;
            if options.progress && deleted % 25 == 0 {
               toast(&format!("Deleted {deleted} so far..."));
            }
         } else {
            failed += 1;
         }
         if deleted + failed >= wanted {
            break 'pages;
         }
      }
      if scanned >= scan_limit {
         stopped = true;
         break;
      }
   }
   summary(deleted, failed, stopped, scanned)
}

/// Runs one clean at a time.
async fn run(channel: u64, amount: usize, delay_ms: Option<u64>) -> String {
   if BUSY.replace(true) {
      return "Already cleaning. Use Stop cleaning first".to_owned();
   }
   STOP.set(false);
   let text = clean(channel, amount, delay_ms).await;
   BUSY.set(false);
   STOP.set(false);
   text
}

fn stop() -> String {
   if BUSY.get() {
      STOP.set(true);
      "Stopping after the current message".to_owned()
   } else {
      "Nothing is being cleaned".to_owned()
   }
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
      parameter("amount", "How many of your messages to delete, 0 for all", ParameterKind::Integer, true),
      parameter("channel", "The channel to clean, this one if left out", ParameterKind::Channel, false),
      parameter("delay", "Gap between deletes in milliseconds", ParameterKind::Integer, false),
   ];
   let add = |name: &str| declare(Hook::Purge.into(), name, "Deletes your newest messages in a channel", None, &purge);
   let clean = match add("purge") {
      Err(DeclareError::Taken) => add("cleanmessages"),
      result => result,
   };
   [
      clean.ok(),
      declare(Hook::Stop.into(), "stoppurge", "Stops Message Cleaner", None, &[]).ok(),
   ]
   .into_iter()
   .flatten()
   .collect()
}

struct MessageCleaner;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [discord_read, discord_write],
   description: "Deletes your own messages in a channel, newest first, from the channel's right-click menu or /purge",
   version: "0.1.1",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for MessageCleaner {
   async fn init() -> Result<(), String> {
      let menu = MenuAction {
         row:         row("Clean my messages", None, false),
         priority:    0,
         conditional: false,
         children:    ROWS.iter().map(|&(label, count)| row(label, None, count != usize::MAX)).collect(),
      };
      let action = add_menu_action(Hook::Menu.into(), MenuTarget::Channel, &menu).ok();
      let commands = if Options::load().commands {
         declare_commands()
      } else {
         Vec::new()
      };
      HELD.set(Held {
         _menu:     action,
         _commands: commands,
      });
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Commands) {
         if options.commands && HELD.with_borrow(|held| !held._commands.is_empty()) {
            return;
         }
         let commands = if options.commands {
            declare_commands()
         } else {
            Vec::new()
         };
         HELD.with_borrow_mut(|held| held._commands = commands);
      }
   }

   fn menu_action_visible(_tag: Hook, target: MenuTarget, _id: u64) -> bool {
      target == MenuTarget::Channel
   }

   async fn menu_action(_tag: Hook, child: Option<u32>, _target: MenuTarget, id: u64) {
      let Some(&(_, amount)) = child.and_then(|child| ROWS.get(usize::try_from(child).ok()?)) else {
         return;
      };
      let text = if amount == usize::MAX { stop() } else { run(id, amount, None).await };
      toast(&text);
   }

   async fn command_with(tag: Hook, arguments: Vec<Argument>, place: Place) -> Outcome {
      if tag == Hook::Stop {
         return Outcome::Reply(stop());
      }
      let mut amount = None;
      let mut channel = place.channel;
      let mut delay = None;
      for argument in arguments {
         match (argument.name.as_str(), argument.value) {
            ("amount", Arg::Integer(value)) => amount = Some(value),
            ("channel", Arg::Channel(value)) => channel = Some(value),
            ("delay", Arg::Integer(value)) => delay = u64::try_from(value).ok(),
            _ => {},
         }
      }
      let Some(amount) = amount.and_then(|value| usize::try_from(value).ok()) else {
         return Outcome::Reply("Give an amount of 0 or more".to_owned());
      };
      let Some(channel) = channel else {
         return Outcome::Reply("Run it in a channel or pick one".to_owned());
      };
      Outcome::Reply(run(channel, amount, delay).await)
   }
}
