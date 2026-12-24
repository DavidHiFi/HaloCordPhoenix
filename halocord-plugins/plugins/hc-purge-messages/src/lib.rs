//! Purge Messages (TestCord's purgeMessages by x2b): `/purge` deletes your
//! own last messages in a channel, newest first.
//!
//! The original read the messages already loaded on screen; this reads the
//! channel's history from Discord a page at a time, so it also finds messages
//! that were not loaded. Discord limits how fast messages can be deleted; a
//! "slow down" answer is waited out and the delete tried again.

mod logic;

use std::cell::Cell;

use logic::{
   Answer,
   Seen,
};
use sunbird::plugin::{
   commands::{
      Command,
      CommandOption,
      CommandShape,
      DeclareError,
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
      sleep,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   types::Place,
   ui::toast,
};

/// Tries per request before giving up on "slow down" answers.
const TRIES: u32 = 6;
/// Pause between pages of history.
const PAGE_GAP_MS: u32 = 100;

thread_local! {
   static COMMAND: Cell<Option<Command>> = const { Cell::new(None) };
   static BUSY: Cell<bool> = const { Cell::new(false) };
}

fn declare() -> Result<(), String> {
   let option = |name: &str, description: &str, kind: OptionKind, required: bool| CommandOption {
      name: name.to_owned(),
      description: description.to_owned(),
      kind,
      required,
      ..Default::default()
   };
   let options = vec![
      option("amount", "How many messages you wish to purge", OptionKind::Integer, true),
      option("channel", "Channel ID you wish to purge from", OptionKind::Channel, false),
      option("delay", "Delay inbetween deleting messages", OptionKind::Integer, false),
   ];
   let shape = CommandShape::Options(options);
   let add = |name: &str| declare_command(
      0,
      name,
      "Purge a chosen amount of messages from a channel",
      None,
      &shape,
   );
   let command = match add("purge") {
      Err(DeclareError::Taken) => add("purgemessages").map_err(|err| format!("/purgemessages: {err:?}")),
      result => result.map_err(|err| format!("/purge: {err:?}")),
   }?;
   COMMAND.set(Some(command));
   Ok(())
}

fn id_of(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn retry_after(body: &str) -> Option<f64> {
   Value::parse(body).and_then(|body| body.get("retry_after")).and_then(|value| value.number())
}

/// Reads a path, waiting and trying again when Discord asks it to slow down.
async fn read(path: &str) -> Result<Value, String> {
   for _ in 0..TRIES {
      let response = get(path.to_owned()).await.map_err(|err| err.name().to_owned())?;
      match logic::answer(response.status, retry_after(&response.body)) {
         Answer::Done => return Value::parse(&response.body).ok_or_else(|| "not JSON".to_owned()),
         Answer::Wait(ms) => sleep(ms).await,
         Answer::Gone => return Err("channel not found".to_owned()),
         Answer::Failed(status) => return Err(format!("Discord answered {status}")),
      }
   }
   Err("Discord kept asking to slow down".to_owned())
}

/// Deletes one message, waiting and trying again when Discord asks it to slow down.
async fn delete(channel: u64, id: u64) -> Answer {
   for _ in 0..TRIES {
      let request = Write { method: WriteMethod::Delete, path: logic::message_path(channel, id), body: None };
      let Ok(response) = send(request).await else {
         return Answer::Failed(0);
      };
      match logic::answer(response.status, retry_after(&response.body)) {
         Answer::Wait(ms) => sleep(ms).await,
         other => return other,
      }
   }
   Answer::Failed(429)
}

fn page(list: &Value) -> Vec<Seen> {
   list
      .items()
      .iter()
      .filter_map(|message| {
         Some(Seen {
            id:     message.get("id").as_ref().and_then(id_of)?,
            kind:   message.get("type").and_then(|value| value.unsigned()).unwrap_or(0),
            author: message.get("author")?.get("id").as_ref().and_then(id_of)?,
         })
      })
      .collect()
}

/// Deletes up to `amount` of your messages in `channel`, newest first, and says how many went.
async fn purge(me: u64, channel: u64, amount: usize, delay: u32) -> Result<usize, String> {
   let mut deleted = 0;
   let mut before = None;
   for _ in 0..logic::MAX_PAGES {
      let seen = page(&read(&logic::page_path(channel, before)).await?);
      for id in logic::own(&seen, me, amount - deleted) {
         if delete(channel, id).await == Answer::Done {
            deleted += 1;
         }
         if deleted < amount {
            sleep(delay).await;
         }
      }
      if deleted >= amount {
         break;
      }
      match logic::next_before(&seen) {
         Some(next) => before = Some(next),
         None => break,
      }
      sleep(PAGE_GAP_MS).await;
   }
   Ok(deleted)
}

async fn run(invocation: Invocation, place: Place) -> String {
   let mut amount = None;
   let mut channel = place.channel;
   let mut delay = None;
   for argument in invocation.arguments {
      match (argument.name.as_str(), argument.value) {
         ("amount", OptionValue::Integer(value)) => amount = Some(value),
         ("channel", OptionValue::Channel(value)) => channel = Some(value),
         ("delay", OptionValue::Integer(value)) => delay = Some(value),
         _ => {},
      }
   }
   let Some(amount) = logic::amount(amount) else {
      return logic::INVALID.to_owned();
   };
   let (Some(me), Some(channel)) = (current_user(), channel) else {
      return logic::FAILED.to_owned();
   };
   toast(&logic::deleting(amount));
   match purge(me, channel, amount, logic::delay(delay)).await {
      Ok(deleted) => logic::deleted(deleted),
      Err(why) => {
         write(Level::Warn, &format!("purge-messages: {why}"));
         logic::FAILED.to_owned()
      },
   }
}

struct PurgeMessages;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [discord_read, discord_write],
   enabled: false,
   warning: "We can't guarantee this plugin won't get you warned or banned.",
   description: "Purge a chosen amount of messages from a channel",
   version: "0.1.1",
   author: "HaloCord (from TestCord's PurgeMessages by x2b)",
)]
impl Plugin for PurgeMessages {
   async fn init() -> Result<(), String> {
      declare()
   }

   async fn invoked(_tag: u32, invocation: Invocation, place: Place) -> Outcome {
      if BUSY.get() {
         return Outcome::Reply("> Still purging; wait for it to finish.".to_owned());
      }
      BUSY.set(true);
      let said = run(invocation, place).await;
      BUSY.set(false);
      Outcome::Reply(said)
   }
}
