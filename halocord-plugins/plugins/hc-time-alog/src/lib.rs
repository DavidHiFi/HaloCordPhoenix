mod logic;

use std::{
   cell::{
      Cell,
      RefCell,
   },
   collections::BTreeSet,
};

use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      declare,
   },
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
      sleep,
   },
   log::{
      Level,
      write,
   },
   storage,
   types::Place,
   ui::toast,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "delaySeconds",
      title = "Delete after (seconds)",
      description = "How long your messages stay before they are deleted, 1 to 3600",
      default = 5.0
   )]
   delay:         f64,
   #[setting(
      key = "useMarker",
      title = "Send a stand-in",
      description = "Send a small ₓ in its place so message loggers log that instead",
      default = true
   )]
   marker:        bool,
   #[setting(
      key = "deleteReplacementMarker",
      title = "Delete the stand-in too",
      description = "Remove the ₓ right after it is sent instead of leaving it in chat",
      default = false
   )]
   delete_marker: bool,
}

const MESSAGES: u32 = 0;
const TOGGLE: u32 = 1;
const KEY: &str = "active";
const STEP_MS: u32 = 60_000;

#[derive(Default)]
struct State {
   watch:    Option<Subscription>,
   command:  Option<Command>,
   /// Originals whose stand-in is on its way, by id.
   markers:  BTreeSet<u64>,
   /// Messages waiting for their delay, so one is never deleted twice.
   pending:  BTreeSet<u64>,
   channels: Vec<(u64, u64)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static ACTIVE: Cell<bool> = const { Cell::new(false) };
}

async fn write_call(method: WriteMethod, path: String, body: Option<String>) -> Option<String> {
   match send(Write { method, path, body }).await {
      Ok(response) if (200..300).contains(&response.status) => Some(response.body),
      Ok(response) => {
         write(Level::Warn, &format!("time-alog: Discord answered {}", response.status));
         None
      },
      Err(err) => {
         write(Level::Warn, &format!("time-alog: {}", err.name()));
         None
      },
   }
}

async fn delete(channel: u64, id: u64) {
   let options = Options::load();
   let path = format!("/channels/{channel}/messages/{id}");
   if write_call(WriteMethod::Delete, path, None).await.is_none() || !options.marker {
      return;
   }
   if options.delete_marker {
      STATE.with_borrow_mut(|state| state.markers.insert(id));
   }
   sleep(50).await;
   let path = format!("/channels/{channel}/messages");
   if write_call(WriteMethod::Post, path, Some(logic::marker_body(id))).await.is_none() {
      STATE.with_borrow_mut(|state| state.markers.remove(&id));
   }
}

struct TimeAlog;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_write],
   description: "Deletes the messages you send after a delay, while switched on with /timealog",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for TimeAlog {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let watch = subscribe(MESSAGES, Event::MessageCreate.name(), all)
         .map_err(|err| format!("{err:?}"))?;
      let about = "Switch timed deleting of your messages on or off";
      let command =
         declare(TOGGLE, "timealog", about, None, &[]).map_err(|err| format!("{err:?}"))?;
      ACTIVE.set(storage::get(KEY).is_some_and(|value| value == "true"));
      STATE.with_borrow_mut(|state| {
         state.watch = Some(watch);
         state.command = Some(command);
      });
      Ok(())
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let (Some(me), Some(id), Some(channel)) = (current_user(), payload.id(), payload.channel())
      else {
         return;
      };
      if payload.author() != Some(me) {
         return;
      }
      let nonce = payload.json().get("nonce").and_then(|nonce| nonce.text());
      let nonce: Option<u64> = nonce.and_then(|nonce| nonce.parse().ok());
      if let Some(original) = nonce {
         let ours = STATE.with_borrow_mut(|state| state.markers.remove(&original));
         if ours {
            sleep(50).await;
            let path = format!("/channels/{channel}/messages/{id}");
            write_call(WriteMethod::Delete, path, None).await;
            return;
         }
         if payload.content().as_deref() == Some(logic::MARKER) {
            return;
         }
      }
      if !ACTIVE.get() || !STATE.with_borrow_mut(|state| state.pending.insert(id)) {
         return;
      }
      STATE.with_borrow_mut(|state| state.channels.push((id, channel)));
      defer(MESSAGES, id);
   }

   async fn deferred(_tag: u32, id: u64) {
      for step in logic::steps(logic::delay_ms(Options::load().delay), STEP_MS) {
         sleep(step).await;
      }
      let channel = STATE.with_borrow_mut(|state| {
         state.pending.remove(&id);
         let index = state.channels.iter().position(|(message, _)| *message == id)?;
         Some(state.channels.swap_remove(index).1)
      });
      if let Some(channel) = channel
         && ACTIVE.get()
      {
         delete(channel, id).await;
      }
   }

   async fn command_with(_tag: u32, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      let on = !ACTIVE.get();
      ACTIVE.set(on);
      if let Err(err) = storage::set(KEY, if on { "true" } else { "false" }) {
         write(Level::Warn, &format!("time-alog: saving failed: {}", err.name()));
      }
      if !on {
         STATE.with_borrow_mut(|state| {
            state.pending.clear();
            state.channels.clear();
         });
      }
      let seconds = f64::from(logic::delay_ms(Options::load().delay)) / 1000.0;
      let text = if on {
         format!("Time-a-log is on: your messages delete after {seconds} seconds.")
      } else {
         "Time-a-log is off.".to_owned()
      };
      toast(&text);
      Outcome::Reply(text)
   }
}
