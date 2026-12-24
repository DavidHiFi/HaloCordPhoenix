mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::Message,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "pinLabel", title = "Pin row", description = "What the row says on a message that is not pinned", default = "Pin Now")]
   pin:     String,
   #[setting(key = "unpinLabel", title = "Unpin row", description = "What the row says on a pinned message", default = "Unpin Now")]
   unpin:   String,
   #[setting(key = "toastDone", title = "Say when done", description = "A short note once the message is pinned or unpinned", default = true)]
   done:    bool,
   #[setting(key = "priority", title = "Row position", description = "Higher numbers sit nearer the top of the message menu, from -100 to 100", default = 0.0)]
   priority: f64,
}

const PIN: u32 = 1;
const UNPIN: u32 = 2;

#[derive(Default)]
struct State {
   _rows: Vec<Action>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn place_rows(options: &Options) {
   STATE.with_borrow_mut(|state| state._rows.clear());
   let priority = options.priority.clamp(-100.0, 100.0) as i32;
   for (tag, label) in [(PIN, &options.pin), (UNPIN, &options.unpin)] {
      let row = add_message_action(tag, &MessageAction {
         row: Choice { label: label.clone(), icon: None, danger: false },
         priority,
         conditional: true,
         children: Vec::new(),
      });
      match row {
         Ok(row) => STATE.with_borrow_mut(|state| state._rows.push(row)),
         Err(err) => {
            toast(&format!("Bypass Pin Prompt: no message menu row here ({})", err.name()));
            return;
         },
      }
   }
}

fn pinned(message: &Message) -> bool {
   message.json().get("pinned").and_then(|pinned| pinned.boolean()).unwrap_or(false)
}

struct BypassPinPrompt;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [discord_write],
   description: "Pins and unpins messages from the message menu without the confirm prompt",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
   warning: "Pins and unpins messages on the server the moment you press the row",
)]
impl Plugin for BypassPinPrompt {
   async fn init() -> Result<(), String> {
      place_rows(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      place_rows(&settings);
   }

   fn action_visible(tag: u32, message: &Message) -> bool {
      message.id().is_some() && message.channel().is_some() && logic::shows(tag == UNPIN, pinned(message))
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let (Some(channel), Some(id)) = (message.channel(), message.id()) else {
         return;
      };
      let unpin = pinned(message);
      let method = if unpin { WriteMethod::Delete } else { WriteMethod::Put };
      let mut last = 0;
      for path in logic::routes(channel, id) {
         match send(Write { method, path, body: None }).await {
            Ok(response) if response.status < 300 => {
               if Options::load().done {
                  toast(if unpin { "Unpinned" } else { "Pinned" });
               }
               return;
            },
            Ok(response) => {
               last = response.status;
               if response.status != 404 {
                  break;
               }
            },
            Err(err) => {
               toast(&format!("Bypass Pin Prompt: {}", err.name()));
               return;
            },
         }
      }
      toast(&format!("Could not {}: {}", if unpin { "unpin" } else { "pin" }, logic::refusal(last)));
   }
}
