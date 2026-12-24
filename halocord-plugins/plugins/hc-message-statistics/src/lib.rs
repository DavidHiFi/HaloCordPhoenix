mod logic;

use std::{
   cell::RefCell,
   collections::BTreeMap,
};

use exports::sunbird::plugin::messages_handler::Verdict;
use sunbird::plugin::{
   commands::{
      Choice as OptionChoice,
      ChoiceValue,
      Command,
      CommandOption,
      CommandShape,
      Invocation,
      OptionKind,
      OptionValue,
      Outcome,
      declare_command,
   },
   host::{
      local_offset,
      now,
   },
   messages::{
      SendHook,
      hook_send,
   },
   storage,
   types::Place,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "dailyGoal",
      title = "Daily goal",
      description = "How many messages you want to send per day",
      default = 100.0
   )]
   daily_goal: f64,
   #[setting(
      key = "counting",
      title = "Count messages",
      description = "Count each message you send. Off keeps the counts you have",
      default = true
   )]
   counting:   bool,
   #[setting(
      key = "full",
      title = "Full stats by default",
      description = "/mystats shows the whole panel instead of one line",
      default = false
   )]
   full:       bool,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Send,
   Stats,
}

thread_local! {
   static HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

fn today() -> i64 {
   let at = now();
   logic::day(at, local_offset(at).unwrap_or(0))
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to a sane range first")]
fn goal(options: &Options) -> u64 {
   if options.daily_goal.is_finite() { options.daily_goal.clamp(1.0, 1_000_000.0) as u64 } else { 100 }
}

/// Every stored day count.
fn days() -> BTreeMap<i64, u64> {
   storage::keys()
      .into_iter()
      .filter_map(|key| {
         let day = logic::day_of_key(&key)?;
         let count = storage::get(&key)?.trim().parse().ok()?;
         Some((day, count))
      })
      .collect()
}

fn record() {
   let today = today();
   let key = logic::key(today);
   let count = storage::get(&key).and_then(|json| json.trim().parse::<u64>().ok()).unwrap_or(0) + 1;
   let _ = storage::set(&key, &count.to_string());
   for day in days().keys().filter(|day| **day <= today - logic::KEEP_DAYS) {
      storage::delete(&logic::key(*day));
   }
}

fn shape() -> CommandShape {
   CommandShape::Options(vec![CommandOption {
      name: "show".to_owned(),
      description: "What to show (default: your setting)".to_owned(),
      kind: OptionKind::Text,
      required: false,
      choices: [("line", "One line"), ("full", "The whole panel"), ("reset", "Clear every count")]
         .iter()
         .map(|(value, name)| OptionChoice { name: (*name).to_owned(), value: ChoiceValue::Text((*value).to_owned()) })
         .collect(),
      ..Default::default()
   }])
}

fn show(invocation: &Invocation) -> Option<String> {
   invocation.arguments.iter().find(|argument| argument.name == "show").and_then(|argument| {
      match &argument.value {
         OptionValue::Text(text) => Some(text.clone()),
         _ => None,
      }
   })
}

struct MessageStatistics;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [messages],
   description: "Counts how many messages you send per day, week, month and year, with a daily goal and streaks. /mystats shows them",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for MessageStatistics {
   async fn init() -> Result<(), String> {
      HOOK.set(Some(hook_send(Hook::Send.into())));
      let command = declare_command(Hook::Stats.into(), "mystats", "Show your message stats here in chat", None, &shape())
         .map_err(|err| format!("/mystats: {err:?}"))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn invoked(_tag: Hook, invocation: Invocation, _place: Place) -> Outcome {
      let options = Options::load();
      let goal = goal(&options);
      let full = match show(&invocation).as_deref() {
         Some("reset") => {
            for day in days().keys() {
               storage::delete(&logic::key(*day));
            }
            return Outcome::Reply("Message stats cleared.".to_owned());
         },
         Some("full") => true,
         Some("line") => false,
         _ => options.full,
      };
      let sum = logic::summary(&days(), today(), goal);
      Outcome::Reply(if full { logic::panel(&sum, goal) } else { logic::line(&sum) })
   }

   fn send(_tag: Hook, text: String, _place: Place) -> Verdict {
      if Options::load().counting && !text.trim().is_empty() {
         record();
      }
      Verdict::Keep
   }
}
