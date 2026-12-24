mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::commands_handler::Outcome;
use logic::Row;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Parameter,
      ParameterKind,
      Suggestion,
      declare,
   },
   host::{
      defer,
      local_offset,
      now,
   },
   types::Place,
   ui::{
      insert_composer,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Clock {
   #[choice(value = "12", label = "12 hour (9:29 pm)")]
   Twelve,
   #[choice(value = "24", label = "24 hour (21:29)")]
   TwentyFour,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Picked {
   #[choice(value = "insert", label = "Put it in the message box")]
   Insert,
   #[choice(value = "reply", label = "Show it only to me")]
   Reply,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "command",
      title = "Command name",
      description = "Type /time 24m, /time UTC 02:45 or /time Europe/Berlin 15:00 and pick a timestamp",
      default = "time"
   )]
   command: String,
   #[setting(key = "clock", title = "Clock in the list", description = "How times are written in the list of timestamps", default = Clock::Twelve)]
   clock:   Clock,
   #[setting(
      key = "dayNotes",
      title = "Show Today and Tomorrow",
      description = "Notes the day next to the first timestamp, like Discord's own list",
      default = true
   )]
   notes:   bool,
   #[setting(key = "picked", title = "When one is picked", description = "Where the picked timestamp goes", default = Picked::Insert)]
   picked:  Picked,
   #[setting(key = "space", title = "Add a space after it", description = "So you can keep typing straight away", default = true)]
   space:   bool,
}

const COMMAND: u32 = 1;
const INSERT: u32 = 2;
/// Discord's limit on command names.
const MOST_NAME: usize = 32;

#[derive(Default)]
struct State {
   _command: Option<Command>,
   /// The mention waiting to go into the message box once Discord has cleared the command.
   pending:  Option<String>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

/// A name Discord takes: lowercase, no spaces, at most 32 characters, else `time`.
fn command_name(wanted: &str) -> String {
   let name: String = wanted
      .trim()
      .trim_start_matches('/')
      .to_lowercase()
      .chars()
      .filter(|char| char.is_alphanumeric() || *char == '-' || *char == '_')
      .take(MOST_NAME)
      .collect();
   if name.is_empty() { "time".to_owned() } else { name }
}

fn place_command(options: &Options) {
   let name = command_name(&options.command);
   STATE.with_borrow_mut(|state| state._command = None);
   let parameter = Parameter {
      name:        "when".to_owned(),
      description: "A duration like 24m or 2 hours, or a zoned time like UTC 02:45".to_owned(),
      kind:        ParameterKind::Text,
      required:    true,
   };
   let command = match declare(COMMAND, &name, "Makes a timestamp from a duration or a zoned time", None, &[parameter]) {
      Ok(command) => command,
      Err(err) => {
         toast(&format!("Better Time Mention: /{name} is unavailable ({err:?})"));
         return;
      },
   };
   if let Err(err) = command.suggest("when") {
      toast(&format!("Better Time Mention: /{name} offers no list here ({err})"));
   }
   STATE.with_borrow_mut(|state| state._command = Some(command));
}

/// Minutes east of UTC on this computer at `at_ms`.
fn local(at_ms: i64) -> i32 {
   local_offset(u64::try_from(at_ms).unwrap_or(0)).unwrap_or(0) / 60
}

fn label(row: &Row, options: &Options, now_ms: i64) -> String {
   let at_ms = row.seconds * 1000;
   let when = if row.style == 'R' {
      logic::relative(at_ms, now_ms)
   } else {
      logic::local_text(at_ms, local(at_ms), options.clock == Clock::TwentyFour, row.style == 'S' || row.style == 'T')
   };
   let style = logic::style_name(row.style);
   match row.note.filter(|_| options.notes) {
      Some(note) => format!("{note}: {when} ({style})"),
      None => format!("{when} ({style})"),
   }
}

/// The mention for what was typed or picked, or none when it is no time.
fn mention(typed: &str) -> Option<String> {
   let typed = typed.trim();
   if logic::is_mention(typed) {
      return Some(typed.to_owned());
   }
   logic::rows(typed, now() as i64, &local).into_iter().find(|row| row.note != Some("Time only")).map(|row| row.mention())
}

struct BetterTimeMention;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [],
   description: "Makes timestamps from durations like 24m or 2 hours and zoned times like UTC 02:45, 0300 GMT+2 or Europe/Berlin 15:00",
   version: "0.1.2",
   author: "DavidHiFi",
)]
impl Plugin for BetterTimeMention {
   async fn init() -> Result<(), String> {
      place_command(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if key == OptionsKey::Command {
         place_command(&settings);
      }
   }

   async fn command(_tag: u32, args: String, _place: Place) -> Outcome {
      let options = Options::load();
      let Some(found) = mention(&args) else {
         return Outcome::Reply(format!(
            "\"{}\" is not a time I can read. Try 24m, 2 hours, UTC 02:45, 0300 GMT+2 or Europe/Berlin 15:00",
            args.trim()
         ));
      };
      if options.picked == Picked::Reply {
         return Outcome::Reply(format!("{found}  `{found}`"));
      }
      let text = if options.space { format!("{found} ") } else { found };
      // Discord clears the message box after a command, so the mention goes in just after.
      STATE.with_borrow_mut(|state| state.pending = Some(text));
      defer(INSERT, 0);
      Outcome::None
   }

   async fn deferred(_tag: u32, _id: u64) {
      let Some(text) = STATE.with_borrow_mut(|state| state.pending.take()) else {
         return;
      };
      if let Err(err) = insert_composer(&text) {
         toast(&format!("Better Time Mention could not fill the message box ({}): {}", err.name(), text.trim_end()));
      }
   }

   async fn suggestions(
      _tag: u32,
      _parameter: String,
      typed: String,
      _arguments: Vec<Argument>,
      _place: Place,
   ) -> Vec<Suggestion> {
      let options = Options::load();
      let now_ms = now() as i64;
      logic::rows(&typed, now_ms, &local)
         .iter()
         .take(25)
         .map(|row| Suggestion { label: label(row, &options, now_ms), value: row.mention() })
         .collect()
   }
}
