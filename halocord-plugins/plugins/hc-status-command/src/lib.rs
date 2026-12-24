//! Status Command (TestCord's StatusCommand idea): `/status dnd 1h` sets your
//! status for a while, then puts back the one you had. The pending revert is
//! saved, so closing Discord and coming back still puts it back on time.
mod logic;

use std::cell::Cell;

use logic::Revert;
use sunbird::plugin::{
   commands::{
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
   storage,
   types::Place,
   ui::toast,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "announce",
      title = "Say when it reverts",
      description = "Show a short note when a timed status ends and your old one is back",
      default = true
   )]
   announce: bool,
}

const COMMAND: u32 = 0;
const REVERT: u32 = 1;
const SAVED: &str = "statuscommand-revert";
/// Longest single sleep while waiting out a revert, so a new `/status` is
/// noticed within a minute instead of at the old deadline.
const STEP_MS: u32 = 60_000;

thread_local! {
   static COMMAND_HANDLE: std::cell::RefCell<Option<Command>> = const { std::cell::RefCell::new(None) };
   static BUSY: Cell<bool> = const { Cell::new(false) };
}

fn say(text: &str) {
   write(Level::Info, &format!("status-command: {text}"));
}

fn saved() -> Option<Revert> {
   storage::get(SAVED).and_then(|raw| logic::decode(&raw))
}

fn save(revert: &Revert) {
   if let Err(err) = storage::set(SAVED, &logic::encode(revert)) {
      write(Level::Warn, &format!("status-command: could not save the revert ({})", err.name()));
   }
}

fn clear() {
   let _ = storage::set(SAVED, "");
}

async fn picked() -> Result<String, String> {
   let response = get("/users/@me/settings".to_owned())
      .await
      .map_err(|err| err.name().to_owned())?;
   if response.status != 200 {
      return Err(format!("HTTP {}", response.status));
   }
   Value::parse(&response.body)
      .and_then(|json| json.get("status").and_then(|status| status.text()))
      .ok_or_else(|| "no status".to_owned())
}

async fn set(status: &str) -> Result<(), String> {
   let response = send(Write {
      method: WriteMethod::Patch,
      path: "/users/@me/settings".to_owned(),
      body: Some(format!("{{\"status\":\"{status}\"}}")),
   })
   .await
   .map_err(|err| err.name().to_owned())?;
   if response.status == 200 {
      Ok(())
   } else {
      Err(format!("HTTP {}", response.status))
   }
}

fn declare() -> Result<(), String> {
   let text = |name: &str, description: &str| CommandOption {
      name: name.to_owned(),
      description: description.to_owned(),
      kind: OptionKind::Text,
      required: true,
      ..Default::default()
   };
   let mut presence = text("presence", "The status to set");
   presence.choices = logic::STATUSES
      .iter()
      .map(|status| sunbird::plugin::commands::Choice {
         name: logic::label(status).to_owned(),
         value: ChoiceValue::Text((*status).to_owned()),
      })
      .collect();
   let shape = CommandShape::Options(vec![
      presence,
      text("duration", "How long, like 30s, 10m, 1h, 1h 30m or 2d"),
   ]);
   let command = declare_command(
      COMMAND,
      "status",
      "Set your status for a while, then put the old one back",
      None,
      &shape,
   )
   .map_err(|err| format!("/status: {err:?}"))?;
   COMMAND_HANDLE.with_borrow_mut(|handle| *handle = Some(command));
   Ok(())
}

fn argument(invocation: &Invocation, name: &str) -> Option<String> {
   invocation.arguments.iter().find(|argument| argument.name == name).and_then(|argument| match &argument.value {
      OptionValue::Text(text) => Some(text.clone()),
      _ => None,
   })
}

/// Runs one `/status`: reads the status you have now, sets the new one, saves
/// the way back and wakes the revert timer.
async fn run(invocation: &Invocation) -> String {
   let Some(want) = argument(invocation, "presence").and_then(|text| logic::status_of(&text).map(str::to_owned)) else {
      return "Pick a status first: Online, Idle, Do Not Disturb or Invisible.".to_owned();
   };
   let duration_text = argument(invocation, "duration").unwrap_or_default();
   let Some(duration) = logic::parse_duration(&duration_text) else {
      return format!("\"{duration_text}\" is not a time. Try 10m, 1h, 30s or 1h 30m.");
   };
   if duration == 0 {
      return "Give a time longer than zero.".to_owned();
   }
   let Some(me) = current_user() else {
      return "Discord is not signed in yet; try again in a moment.".to_owned();
   };
   let old = match picked().await {
      Ok(status) => logic::status_of(&status).unwrap_or("online").to_owned(),
      Err(err) => return format!("Could not read your status ({err}); nothing changed."),
   };
   if let Err(err) = set(&want).await {
      return format!("Discord refused the new status ({err}); nothing changed.");
   }
   let revert_at = now().saturating_add(duration);
   save(&Revert {
      revert_at,
      original: old.clone(),
      user: me,
   });
   defer(REVERT, revert_at);
   say(&format!("status set to {want} until {revert_at}"));
   format!(
      "Status set to {} for {}. You go back to {} afterwards.",
      logic::label(&want),
      duration_text.trim(),
      logic::label(&old)
   )
}

/// Puts a due revert back, while the saved line still matches `revert_at` and
/// the account signing in is the one that asked.
async fn revert(at: u64) {
   let already_due = saved().is_some_and(|revert| logic::due(&revert, now()));
   loop {
      let Some(pending) = saved() else { return };
      if pending.revert_at != at || current_user() != Some(pending.user) {
         return;
      }
      let Some(remaining) = pending.revert_at.checked_sub(now()) else {
         break;
      };
      if remaining == 0 {
         break;
      }
      sleep(remaining.min(u64::from(STEP_MS)) as u32).await;
   }
   let Some(pending) = saved() else { return };
   if pending.revert_at != at || current_user() != Some(pending.user) {
      return;
   }
   match set(&pending.original).await {
      Ok(()) => {
         clear();
         say(&format!("reverted to {}", pending.original));
         // A revert found already due at startup stays silent, like the original.
         if !already_due && Options::load().announce {
            toast(&format!(
               "Time's up: your status is back to {}.",
               logic::label(&pending.original)
            ));
         }
      },
      Err(err) => {
         // Keep the saved line: the next start tries again.
         write(Level::Warn, &format!("status-command: could not revert ({err})"));
      },
   }
}

struct StatusCommand;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, discord_write],
   enabled: false,
   warning: "/status changes your Discord status and changes it back after the time you give",
   description: "Status Command: /status sets your status for a while, then puts the old one back",
   version: "0.1.0",
   author: "Halo (from TestCord's StatusCommand)",
)]
impl Plugin for StatusCommand {
   async fn init() -> Result<(), String> {
      declare()?;
      if let Some(pending) = saved()
         && current_user() == Some(pending.user)
      {
         defer(REVERT, pending.revert_at);
      }
      Ok(())
   }

   async fn invoked(_tag: u32, invocation: Invocation, _place: Place) -> Outcome {
      if BUSY.replace(true) {
         return Outcome::Reply("Still setting the last status; try again in a moment.".to_owned());
      }
      let note = run(&invocation).await;
      BUSY.set(false);
      Outcome::Reply(note)
   }

   async fn deferred(_tag: u32, at: u64) {
      revert(at).await;
   }
}
